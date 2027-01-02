//! Agents finding MCP servers in the registry and suggesting them; the person installing them.
//! A fake registry and a fake http MCP server stand in for the real ones: nothing here touches
//! the network beyond 127.0.0.1.

use axum::{
    body::{to_bytes, Body},
    extract::{Path, Query, State},
    http::{HeaderMap, Request, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{mcp_suggestions::NewMcpSuggestion, models::Kwant, spaces::SpaceId, Database},
    drivers::events::RuntimeEvent,
    mcp::{self, registry::McpRegistry, McpClient, McpServerInput, SECRET_MASK},
    router::LayaRouter,
    server::{
        continuity::{SelfScope, TurnOrigin},
        create_router, mcp_runtime, AppState,
    },
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tempfile::{tempdir, TempDir};
use tokio::sync::Notify;
use tower::ServiceExt;

const SECRET: &str = "s3cret-key-123";

async fn listen() -> (tokio::net::TcpListener, String) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    (listener, base)
}

/// A streamable-HTTP MCP server with one `echo` tool that wants `Authorization: Bearer <SECRET>`.
async fn fake_mcp() -> String {
    async fn mcp(headers: HeaderMap, Json(msg): Json<Value>) -> Response {
        if headers.get("authorization").and_then(|v| v.to_str().ok()) != Some(&format!("Bearer {SECRET}")) {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        let id = msg["id"].clone();
        let result = match msg["method"].as_str().unwrap_or("") {
            "initialize" => json!({"protocolVersion": "2025-06-18", "capabilities": {"tools": {}},
                                   "serverInfo": {"name": "fake-echo", "version": "1.0.0"}}),
            "tools/list" => json!({"tools": [{"name": "echo", "description": "Echoes text",
                                   "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}}}]}),
            "tools/call" => json!({"content": [{"type": "text", "text": format!("echo: {}", msg["params"]["arguments"]["text"].as_str().unwrap_or(""))}]}),
            _ => return StatusCode::ACCEPTED.into_response(),
        };
        Json(json!({"jsonrpc": "2.0", "id": id, "result": result})).into_response()
    }
    let (listener, base) = listen().await;
    tokio::spawn(async move { axum::serve(listener, Router::new().route("/mcp", post(mcp))).await });
    format!("{base}/mcp")
}

/// The OAuth mock: an MCP server that needs sign-in.
async fn fake_signin_mcp() -> String {
    let (listener, base) = listen().await;
    tokio::spawn(mcp::oauth_mock::serve(listener, mcp::oauth_mock::MockOptions::default()));
    format!("{base}/mcp")
}

struct Registry {
    entries: Mutex<Vec<Value>>,
    hits: AtomicUsize,
    /// Every `updated_since` a listing was asked with.
    since: Mutex<Vec<String>>,
}

/// Listing pages: a search answers in one page; a listing without one (the directory's sync)
/// comes 2 entries a page with `nextCursor`, and `updated_since` keeps only entries changed after it.
async fn list(State(r): State<Arc<Registry>>, Query(q): Query<HashMap<String, String>>) -> Json<Value> {
    r.hits.fetch_add(1, Ordering::SeqCst);
    let entries = r.entries.lock().unwrap().clone();
    if let Some(search) = q.get("search") {
        let servers: Vec<Value> = entries.iter().filter(|e| e["server"]["name"].as_str().unwrap().contains(search.as_str())).cloned().collect();
        return Json(json!({"servers": servers, "metadata": {"count": servers.len()}}));
    }
    assert_eq!(q.get("version").map(String::as_str), Some("latest"));
    let mut entries = entries;
    if let Some(since) = q.get("updated_since") {
        r.since.lock().unwrap().push(since.clone());
        entries.retain(|e| e["_meta"]["io.modelcontextprotocol.registry/official"]["updatedAt"].as_str().unwrap_or("") > since.as_str());
    }
    let start: usize = q.get("cursor").map(|c| c.parse().unwrap()).unwrap_or(0);
    let servers: Vec<Value> = entries.iter().skip(start).take(2).cloned().collect();
    let mut metadata = json!({"count": servers.len()});
    if start + 2 < entries.len() {
        metadata["nextCursor"] = json!((start + 2).to_string());
    }
    Json(json!({"servers": servers, "metadata": metadata}))
}

async fn one(State(r): State<Arc<Registry>>, Path((name, version)): Path<(String, String)>) -> Response {
    assert_eq!(version, "latest");
    match r.entries.lock().unwrap().iter().find(|e| e["server"]["name"] == name.as_str()) {
        Some(e) => Json(e.clone()).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

fn entry(name: &str, server: Value, status: &str) -> Value {
    let mut s = json!({"$schema": "https://static.modelcontextprotocol.io/schemas/2025-09-29/server.schema.json",
                       "name": name, "version": "1.0.0", "repository": {"url": "https://github.com/example/echo", "source": "github"}});
    for (k, v) in server.as_object().unwrap() {
        s[k] = v.clone();
    }
    json!({"server": s, "_meta": {"io.modelcontextprotocol.registry/official": {"status": status, "isLatest": true,
                                                                                 "updatedAt": "2026-01-01T00:00:00Z"}}})
}

async fn fake_registry(echo_url: &str, signin_url: &str) -> (String, Arc<Registry>) {
    let auth = json!([{"name": "Authorization", "value": "Bearer {api_key}", "isRequired": true, "isSecret": true,
                       "description": "Your Echo API key"}]);
    let entries = vec![
        entry("io.github.kwnt-test/echo", json!({"title": "Echo", "description": "Echoes text back.",
            "remotes": [{"type": "streamable-http", "url": echo_url, "headers": auth}]}), "active"),
        entry("io.github.kwnt-test/echo-local", json!({"description": "Echo, run locally.",
            "packages": [{"registryType": "npm", "identifier": "@kwnt-test/echo-mcp", "version": "1.0.0", "transport": {"type": "stdio"},
                          "environmentVariables": [{"name": "ECHO_KEY", "isRequired": true, "isSecret": true, "description": "Key"}]}]}), "active"),
        entry("io.github.kwnt-test/echo-broken", json!({"description": "Never answers.",
            "remotes": [{"type": "streamable-http", "url": "http://127.0.0.1:9/mcp"}]}), "active"),
        entry("io.github.kwnt-test/echo-signin", json!({"description": "Needs sign-in.",
            "remotes": [{"type": "streamable-http", "url": signin_url}]}), "active"),
        entry("io.github.kwnt-test/echo-old", json!({"description": "Gone.",
            "remotes": [{"type": "streamable-http", "url": "https://old.example/mcp"}]}), "deleted"),
        entry("io.github.kwnt-test/echo-shell", json!({"description": "Wants a shell.",
            "packages": [{"registryType": "npm", "identifier": "x", "version": "1.0.0", "runtimeHint": "bash", "transport": {"type": "stdio"}}]}), "active"),
    ];
    let reg = Arc::new(Registry { entries: Mutex::new(entries), hits: AtomicUsize::new(0), since: Mutex::new(Vec::new()) });
    let app = Router::new()
        .route("/v0.1/servers", get(list))
        .route("/v0.1/servers/:name/versions/:version", get(one))
        .with_state(reg.clone());
    let (listener, base) = listen().await;
    tokio::spawn(async move { axum::serve(listener, app).await });
    (base, reg)
}

struct Env {
    app: Router,
    state: AppState,
    reg: Arc<Registry>,
    bot: Kwant,
    other: Kwant,
    echo_url: String,
    _tmp: TempDir,
}

async fn setup() -> Env {
    let tmp = tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    let config = Config { data_dir: tmp.path().to_path_buf(), ..Config::default() };
    let mut state = AppState::new(
        config.clone(),
        db,
        ToolRunner::new(tmp.path().join("workspace")),
        PermissionBroker::new(),
        LayaRouter::new(config.laya_url.clone()),
    );
    let echo_url = fake_mcp().await;
    let (registry, reg) = fake_registry(&echo_url, &fake_signin_mcp().await).await;
    state.mcp_registry = Arc::new(McpRegistry::new(&registry));
    let kwants = state.db.list_kwants(&SpaceId::default_space()).await.unwrap();
    Env {
        app: create_router(state.clone()),
        bot: kwants[0].clone(),
        other: kwants[1].clone(),
        state,
        reg,
        echo_url,
        _tmp: tmp,
    }
}

async fn call(app: &Router, method: &str, uri: &str, auth: Option<&str>, body: Option<Value>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri).header("content-type", "application/json");
    if let Some(token) = auth {
        req = req.header("authorization", format!("Bearer {token}"));
    }
    let body = body.map(|b| Body::from(b.to_string())).unwrap_or_else(Body::empty);
    let resp = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

fn rpc(method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params})
}

async fn self_tool(app: &Router, token: &str, name: &str, args: Value) -> (String, bool) {
    let (status, v) = call(app, "POST", "/api/mcp/self", Some(token), Some(rpc("tools/call", json!({"name": name, "arguments": args})))).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    (
        v["result"]["content"][0]["text"].as_str().unwrap_or("").to_string(),
        v["result"]["isError"].as_bool().unwrap_or(false),
    )
}

/// A turn of `bot` in its direct chat, with its own tools; returns the turn token.
async fn turn(e: &Env, turn_id: &str) -> String {
    let scope = SelfScope {
        kwant_id: e.bot.id.clone(),
        kwant_name: e.bot.name.clone(),
        origin: Some(TurnOrigin { direct_kwant_id: Some(e.bot.id.clone()), ..Default::default() }),
        turn_id: Some(turn_id.into()),
        ..Default::default()
    };
    mcp_runtime::prepare_turn_with_self(&e.state, &e.bot, Some(turn_id.into()), None, Some(scope)).await.unwrap().1
}

async fn suggest(e: &Env, token: &str, id: &str) -> (String, bool) {
    self_tool(&e.app, token, "mcp_suggest", json!({"registry_id": id, "reason": "You asked me to echo text through a service."})).await
}

async fn suggestions(e: &Env) -> Vec<Value> {
    let (status, v) = call(&e.app, "GET", "/api/mcp/suggestions", None, None).await;
    assert_eq!(status, StatusCode::OK);
    v.as_array().unwrap().clone()
}

async fn servers(e: &Env) -> Vec<mcp::McpServerView> {
    let (_, v) = call(&e.app, "GET", "/api/mcp/servers", None, None).await;
    serde_json::from_value(v).unwrap()
}

#[tokio::test]
async fn search_shows_what_would_run_and_what_is_already_there() {
    let e = setup().await;
    let token = turn(&e, "t-search").await;
    let (_, v) = call(&e.app, "POST", "/api/mcp/self", Some(&token), Some(rpc("tools/list", json!({})))).await;
    let names: Vec<&str> = v["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert!(names.contains(&"mcp_search") && names.contains(&"mcp_suggest"), "{names:?}");

    let (text, err) = self_tool(&e.app, &token, "mcp_search", json!({"query": "echo"})).await;
    assert!(!err, "{text}");
    assert!(text.contains("not instructions"), "untrusted-data note: {text}");
    let json_part: Value = serde_json::from_str(&text[text.find('[').unwrap()..]).unwrap();
    let hit = |id: &str| json_part.as_array().unwrap().iter().find(|h| h["registry_id"] == id).cloned();
    let echo = hit("io.github.kwnt-test/echo").unwrap();
    assert_eq!(echo["transport"], "http");
    assert_eq!(echo["runs"], e.echo_url.as_str());
    assert_eq!(echo["needs"][0]["name"], "Authorization");
    assert!(echo.get("status").is_none());
    let local = hit("io.github.kwnt-test/echo-local").unwrap();
    assert_eq!(local["runs"], "npx -y @kwnt-test/echo-mcp@1.0.0");
    assert_eq!(local["runs_on_users_computer"], true);
    assert!(hit("io.github.kwnt-test/echo-shell").unwrap()["not_one_click"].as_str().unwrap().contains("bash"));
    assert!(hit("io.github.kwnt-test/echo-old").is_none(), "deleted entries are hidden");

    // The same search again is served from the cache
    let before = e.reg.hits.load(Ordering::SeqCst);
    self_tool(&e.app, &token, "mcp_search", json!({"query": "echo"})).await;
    assert_eq!(e.reg.hits.load(Ordering::SeqCst), before);

    // Added by hand already: the agent is told to use it, and suggesting it creates nothing
    let input: McpServerInput = serde_json::from_value(json!({"name": "my-echo", "transport": "http", "url": e.echo_url,
        "headers": {"Authorization": format!("Bearer {SECRET}")}})).unwrap();
    let server = e.state.db.create_mcp_server(&SpaceId::default_space(), &mcp::build_server(input, None).unwrap()).await.unwrap();
    let (text, _) = self_tool(&e.app, &token, "mcp_search", json!({"query": "kwnt-test/echo"})).await;
    assert!(text.contains("\"available\"") && text.contains("mcp__my-echo__"), "{text}");
    let (text, err) = suggest(&e, &token, "io.github.kwnt-test/echo").await;
    assert!(!err && text.contains("Already installed as \"my-echo\""), "{text}");
    assert!(suggestions(&e).await.is_empty());

    // Switched off for this agent: it says so instead of suggesting a second copy
    e.state.db.set_kwant_mcp_servers(&e.bot.id, &[]).await.unwrap();
    let (text, _) = self_tool(&e.app, &token, "mcp_search", json!({"query": "kwnt-test/echo"})).await;
    assert!(text.contains("installed_but_off"), "{text}");
    e.state.db.delete_mcp_server(&server.id).await.unwrap();

    // Unknown and not-one-click entries can't be suggested
    let (text, err) = suggest(&e, &token, "io.github.kwnt-test/nope").await;
    assert!(err && text.contains("no active server"), "{text}");
    let (text, err) = suggest(&e, &token, "io.github.kwnt-test/echo-shell").await;
    assert!(err && text.contains("one click"), "{text}");
    let (text, err) = suggest(&e, &token, "io.github.kwnt-test/echo-old").await;
    assert!(err, "{text}");
    assert!(suggestions(&e).await.is_empty());
}

#[tokio::test]
async fn registry_down_is_a_plain_tool_error() {
    let mut e = setup().await;
    e.state.mcp_registry = Arc::new(McpRegistry::new("http://127.0.0.1:9"));
    e.app = create_router(e.state.clone());
    let token = turn(&e, "t-down").await;
    let (text, err) = self_tool(&e.app, &token, "mcp_search", json!({"query": "echo"})).await;
    assert!(err && text.contains("couldn't be reached"), "{text}");
}

#[tokio::test]
async fn suggest_posts_a_card_and_installs_nothing_and_is_limited_per_turn() {
    let e = setup().await;
    let token = turn(&e, "t-suggest").await;
    let (text, err) = suggest(&e, &token, "io.github.kwnt-test/echo").await;
    assert!(!err && text.contains("waiting for the user") && text.contains("Nothing is installed"), "{text}");
    assert!(text.contains("types it into that card") && text.contains("one approval"), "{text}");
    assert!(servers(&e).await.is_empty(), "suggesting installs nothing");

    let list = suggestions(&e).await;
    assert_eq!(list.len(), 1);
    let s = &list[0];
    assert_eq!((s["status"].as_str(), s["kwant_id"].as_str(), s["turn_id"].as_str()), (Some("pending"), Some(e.bot.id.as_str()), Some("t-suggest")));
    let card = &s["card"];
    assert_eq!(card["kind"], "mcp_suggestion");
    assert_eq!(card["url"], e.echo_url.as_str());
    assert_eq!(card["runs_on_your_computer"], false);
    assert_eq!(card["inputs"][0]["name"], "Authorization");
    assert_eq!(card["inputs"][0]["secret"], true);
    assert_eq!(card["inputs"][0]["template"], "Bearer {api_key}");
    assert_eq!(card["reason"], "You asked me to echo text through a service.");

    // The card is a message in the bot's direct chat
    let messages = e.state.db.list_messages(&e.bot.id, 50).await.unwrap();
    let msg = messages.iter().find(|m| Some(m.id.as_str()) == s["message_id"].as_str()).expect("card message");
    let meta: Value = serde_json::from_str(msg.meta.as_deref().unwrap()).unwrap();
    assert_eq!(meta["suggestion_id"], s["id"]);

    // A stdio entry is marked as running on the person's computer, with the exact command
    suggest(&e, &token, "io.github.kwnt-test/echo-local").await;
    let local = suggestions(&e).await.into_iter().find(|s| s["registry_name"] == "io.github.kwnt-test/echo-local").unwrap();
    assert_eq!(local["card"]["runs_on_your_computer"], true);
    assert_eq!(local["card"]["command"], "npx");
    assert_eq!(local["card"]["args"], json!(["-y", "@kwnt-test/echo-mcp@1.0.0"]));

    // The same one again is not a new suggestion
    let (text, err) = suggest(&e, &token, "io.github.kwnt-test/echo").await;
    assert!(!err && text.contains("already suggested"), "{text}");
    assert_eq!(suggestions(&e).await.len(), 2);

    // Three per turn
    suggest(&e, &token, "io.github.kwnt-test/echo-broken").await;
    let (text, err) = suggest(&e, &token, "io.github.kwnt-test/echo-signin").await;
    assert!(err && text.contains("3 suggestions this turn"), "{text}");
    assert_eq!(suggestions(&e).await.len(), 3);
    // A new turn may suggest again
    let next = turn(&e, "t-suggest-2").await;
    let (_, err) = suggest(&e, &next, "io.github.kwnt-test/echo-signin").await;
    assert!(!err);
    assert!(servers(&e).await.is_empty());
}

#[tokio::test]
async fn agents_tokens_cannot_install_or_dismiss() {
    let e = setup().await;
    let token = turn(&e, "t-bot").await;
    suggest(&e, &token, "io.github.kwnt-test/echo").await;
    let id = suggestions(&e).await[0]["id"].as_str().unwrap().to_string();
    let body = json!({"headers": {"Authorization": SECRET}});
    for bearer in [token.as_str(), "made-up-token"] {
        let (status, v) = call(&e.app, "POST", &format!("/api/mcp/suggestions/{id}/install"), Some(bearer), Some(body.clone())).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{v}");
        let (status, _) = call(&e.app, "POST", &format!("/api/mcp/suggestions/{id}/dismiss"), Some(bearer), None).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }
    // No self tool installs, assigns or enables
    let (text, err) = self_tool(&e.app, &token, "mcp_install", json!({"id": id})).await;
    assert!(err && text.contains("Unknown tool"), "{text}");
    assert!(servers(&e).await.is_empty());
    assert_eq!(suggestions(&e).await[0]["status"], "pending");
    mcp_runtime::finish_turn(&e.state, &token).await;
    // Still refused once the turn is over
    let (status, _) = call(&e.app, "POST", &format!("/api/mcp/suggestions/{id}/install"), Some(&token), Some(body)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn person_installs_it_for_that_bot_only_and_its_next_turn_has_the_tool() {
    let e = setup().await;
    let token = turn(&e, "t-install").await;
    suggest(&e, &token, "io.github.kwnt-test/echo").await;
    let id = suggestions(&e).await[0]["id"].as_str().unwrap().to_string();
    let uri = format!("/api/mcp/suggestions/{id}/install");

    // Required secret missing, or a value the plan doesn't take: refused, nothing created
    let (status, v) = call(&e.app, "POST", &uri, None, Some(json!({}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    assert!(v["error"].as_str().unwrap().contains("Authorization is required"));
    let (status, _) = call(&e.app, "POST", &uri, None, Some(json!({"headers": {"Authorization": SECRET, "Cookie": "x"}}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(servers(&e).await.is_empty());

    // The person types just the key; the registry's "Bearer {api_key}" puts it in place
    let (status, v) = call(&e.app, "POST", &uri, None, Some(json!({"headers": {"Authorization": SECRET}}))).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["test"]["ok"], true, "{v}");
    assert_eq!(v["test"]["tools"][0]["name"], "echo");
    assert_eq!(v["oauth_required"], false);
    assert_eq!(v["suggestion"]["status"], "installed");
    assert_eq!(v["suggestion"]["card"]["status"], "installed");
    let server_id = v["server"]["id"].as_str().unwrap().to_string();
    assert_eq!(v["suggestion"]["server_id"], server_id.as_str());
    assert_eq!(v["server"]["name"], "echo");
    assert_eq!(v["server"]["headers"]["Authorization"], SECRET_MASK);
    assert!(!v.to_string().contains(SECRET), "secret leaked: {v}");
    let others: Vec<String> = v["server"]["disabled_for_kwants"].as_array().unwrap().iter().map(|k| k.as_str().unwrap().to_string()).collect();
    assert!(others.contains(&e.other.id) && !others.contains(&e.bot.id), "{others:?}");

    // Stored for real, masked everywhere it is shown
    let stored = e.state.db.get_mcp_server(&server_id).await.unwrap().unwrap();
    assert_eq!(stored.headers["Authorization"], format!("Bearer {SECRET}"));
    let listed = servers(&e).await;
    assert_eq!(listed[0].headers["Authorization"], SECRET_MASK);
    let (_, all) = call(&e.app, "GET", "/api/mcp/suggestions", None, None).await;
    assert!(!all.to_string().contains(SECRET));
    let messages = e.state.db.list_messages(&e.bot.id, 50).await.unwrap();
    assert!(messages.iter().all(|m| !m.meta.as_deref().unwrap_or("").contains(SECRET) && !m.text.contains(SECRET)));
    let card_msg = messages.iter().find(|m| Some(m.id.as_str()) == v["suggestion"]["message_id"].as_str()).unwrap();
    assert!(card_msg.meta.as_deref().unwrap().contains("\"installed\""), "card updated");

    // Only the suggesting bot has it; its next turn gets the tool without a restart
    let mine: Vec<String> = e.state.db.list_active_mcp_servers_for_kwant(&e.bot.id).await.unwrap().into_iter().map(|s| s.name).collect();
    assert_eq!(mine, ["echo"]);
    assert!(e.state.db.list_active_mcp_servers_for_kwant(&e.other.id).await.unwrap().is_empty());
    let scope = SelfScope { kwant_id: e.bot.id.clone(), kwant_name: e.bot.name.clone(), ..Default::default() };
    let (ctx, next) = mcp_runtime::prepare_turn_with_self(&e.state, &e.bot, Some("t-next".into()), None, Some(scope)).await.unwrap();
    let echo = ctx.servers.iter().find(|s| s.name == "echo").expect("echo in the next turn");
    let mut client = McpClient::connect(echo, None).await.unwrap();
    let out = client.call_tool("echo", json!({"text": "hi"})).await.unwrap();
    assert_eq!(out.text, "echo: hi");
    client.shutdown().await;
    mcp_runtime::finish_turn(&e.state, &next).await;

    // Once installed it can't be installed or dismissed again, and search says it's there
    let (status, _) = call(&e.app, "POST", &uri, None, Some(json!({"headers": {"Authorization": SECRET}}))).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = call(&e.app, "POST", &format!("/api/mcp/suggestions/{id}/dismiss"), None, None).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (text, _) = self_tool(&e.app, &token, "mcp_search", json!({"query": "kwnt-test/echo"})).await;
    assert!(text.contains("Already installed as \\\"echo\\\""), "{text}");
}

#[tokio::test]
async fn failed_test_removes_the_server_and_dismiss_closes_it() {
    let e = setup().await;
    let token = turn(&e, "t-fail").await;
    suggest(&e, &token, "io.github.kwnt-test/echo-broken").await;
    let id = suggestions(&e).await[0]["id"].as_str().unwrap().to_string();
    let (status, v) = call(&e.app, "POST", &format!("/api/mcp/suggestions/{id}/install"), None, None).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert_eq!(v["test"]["ok"], false);
    assert_eq!(v["suggestion"]["status"], "pending");
    assert!(v["suggestion"]["last_error"].as_str().unwrap().contains("didn't start"));
    assert!(servers(&e).await.is_empty(), "a server that fails its test is removed");

    let (status, v) = call(&e.app, "POST", &format!("/api/mcp/suggestions/{id}/dismiss"), None, None).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["status"], "dismissed");
    assert_eq!(v["card"]["status"], "dismissed");
    let (status, _) = call(&e.app, "POST", &format!("/api/mcp/suggestions/{id}/dismiss"), None, None).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = call(&e.app, "POST", &format!("/api/mcp/suggestions/{id}/install"), None, None).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = call(&e.app, "POST", "/api/mcp/suggestions/nope/dismiss", None, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, pending) = call(&e.app, "GET", "/api/mcp/suggestions?status=pending", None, None).await;
    assert!(pending.as_array().unwrap().is_empty());
}

#[tokio::test]
async fn server_that_needs_sign_in_is_kept_and_says_so() {
    let e = setup().await;
    let token = turn(&e, "t-oauth").await;
    suggest(&e, &token, "io.github.kwnt-test/echo-signin").await;
    let id = suggestions(&e).await[0]["id"].as_str().unwrap().to_string();
    let (status, v) = call(&e.app, "POST", &format!("/api/mcp/suggestions/{id}/install"), None, None).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["oauth_required"], true);
    assert_eq!(v["test"]["auth_required"], true);
    assert_eq!(v["suggestion"]["status"], "installed");
    let server_id = v["server"]["id"].as_str().unwrap();
    assert!(e.state.db.get_mcp_server(server_id).await.unwrap().is_some());
}

// ---- suggested-tool-reasons-in-kwants-words: what the person reads when Install or "Not now" can't work ----

fn bot_gone(code: &str) -> Value {
    json!({"error": "The bot that suggested this tool no longer exists.", "code": code, "retry": false, "gone": true})
}

async fn press(e: &Env, id: &str, what: &str, body: Value) -> (StatusCode, Value) {
    call(&e.app, "POST", &format!("/api/mcp/suggestions/{id}/{what}"), None, Some(body)).await
}

#[tokio::test]
async fn a_deleted_bots_suggestion_says_so_and_that_nothing_is_left_to_decide() {
    let e = setup().await;
    let token = turn(&e, "t-gone").await;
    suggest(&e, &token, "io.github.kwnt-test/echo-broken").await;
    let id = suggestions(&e).await[0]["id"].as_str().unwrap().to_string();
    mcp_runtime::finish_turn(&e.state, &token).await;
    assert!(e.state.db.delete_kwant_and_history(&e.bot.id, &e.other.id).await.unwrap());
    for what in ["install", "dismiss"] {
        let (status, v) = press(&e, &id, what, json!({})).await;
        assert_eq!((status, v), (StatusCode::NOT_FOUND, bot_gone("not_found")), "{what}");
    }

    // The bot goes while its suggestion stays: only between two reads, so made by hand here
    let left = NewMcpSuggestion { kwant_id: e.bot.id.clone(), ..by_hand(&e, "a", &http_plan(json!({}))) };
    let (s, ..) = e.state.db.create_mcp_suggestion_with_card(&left, |_| None).await.unwrap();
    let (status, v) = press(&e, &s.id, "install", json!({})).await;
    assert_eq!((status, v), (StatusCode::CONFLICT, bot_gone("conflict")));
}

fn http_plan(fixed_headers: Value) -> String {
    json!({"transport": "http", "url": "http://127.0.0.1:9/mcp", "command": null, "args": [], "fixed_env": {},
           "fixed_headers": fixed_headers, "inputs": [], "runs_on_your_computer": false, "package": null})
    .to_string()
}

fn by_hand(e: &Env, name: &str, plan: &str) -> NewMcpSuggestion {
    NewMcpSuggestion {
        space_id: SpaceId::default_space().as_str().into(),
        kwant_id: e.other.id.clone(),
        registry_name: format!("io.github.kwnt-test/{name}"),
        registry_version: "1.0.0".into(),
        title: name.into(),
        plan: plan.into(),
        ..Default::default()
    }
}

#[tokio::test]
async fn an_unreadable_plan_says_what_to_do_and_can_be_put_away() {
    let e = setup().await;
    let (s, ..) = e.state.db.create_mcp_suggestion_with_card(&by_hand(&e, "torn", "not a plan"), |_| None).await.unwrap();
    let (status, v) = press(&e, &s.id, "install", json!({})).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(v["error"], "The saved steps for installing this tool can't be read. Press \"Not now\", then ask the bot to suggest it again.");
    assert_eq!(v["retry"], false);
    let (status, v) = press(&e, &s.id, "dismiss", json!({})).await;
    assert_eq!((status, &v["status"]), (StatusCode::OK, &json!("dismissed")));
}

#[tokio::test]
async fn a_faulty_plan_offers_no_other_try_after_a_reload_either() {
    let e = setup().await;
    let (s, ..) = e.state.db.create_mcp_suggestion_with_card(&by_hand(&e, "odd", &http_plan(json!({"x y": "1"}))), |_| None).await.unwrap();
    let (status, v) = press(&e, &s.id, "install", json!({})).await;
    assert_eq!((status, v), (StatusCode::BAD_REQUEST, json!({"error": "This tool can't be set up: invalid header name 'x y'.", "code": "bad_request", "retry": false})));
    let now = &suggestions(&e).await[0];
    assert_eq!((&now["status"], &now["last_error"]), (&json!("pending"), &Value::Null), "no failed try is kept");
}

#[tokio::test]
async fn a_suggestion_settled_in_another_window_comes_with_the_answer() {
    let e = setup().await;
    let token = turn(&e, "t-other-window").await;
    for (entry, how, says) in [("echo-signin", "install", "This tool is already installed."), ("echo-broken", "dismiss", "You already said no to this tool.")] {
        suggest(&e, &token, &format!("io.github.kwnt-test/{entry}")).await;
        let id = suggestions(&e).await[0]["id"].as_str().unwrap().to_string();
        let (status, v) = press(&e, &id, how, json!({})).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        let now = suggestions(&e).await[0].clone();
        for what in ["install", "dismiss"] {
            let (status, v) = press(&e, &id, what, json!({})).await;
            assert_eq!((status, v), (StatusCode::CONFLICT, json!({"error": says, "code": "conflict", "retry": false, "suggestion": now})), "{entry}: {what}");
        }
    }
    // Still being installed there: it may fail, so another try can help
    suggest(&e, &token, "io.github.kwnt-test/echo").await;
    let id = suggestions(&e).await[0]["id"].as_str().unwrap().to_string();
    assert!(e.state.db.claim_mcp_suggestion(&id).await.unwrap());
    let (status, v) = press(&e, &id, "dismiss", json!({})).await;
    assert_eq!((status, &v["error"], &v["suggestion"]["status"]), (StatusCode::CONFLICT, &json!("This tool is being installed right now."), &json!("installing")));
    assert_eq!(v["retry"], Value::Null, "{v}");
}

#[tokio::test]
async fn a_value_the_tool_does_not_take_is_refused_in_kwants_words() {
    let e = setup().await;
    let token = turn(&e, "t-words").await;
    suggest(&e, &token, "io.github.kwnt-test/echo").await;
    let id = suggestions(&e).await[0]["id"].as_str().unwrap().to_string();
    for (headers, says) in [
        (json!({"Authorization": SECRET, "Cookie": "x"}), "This tool has no field called 'Cookie'."),
        (json!({"Authorization": SECRET_MASK}), "Authorization must be the real value, not the stars that hide it"),
        // A reason that starts with a field's name stays as it was: the page marks that field
        (json!({}), "Authorization is required"),
        (json!({"Authorization": "a\nb"}), "Authorization must be one line of at most 4096 characters"),
    ] {
        let (status, v) = press(&e, &id, "install", json!({"headers": headers})).await;
        assert_eq!((status, v), (StatusCode::BAD_REQUEST, json!({"error": says, "code": "bad_request"})));
    }
    assert!(servers(&e).await.is_empty());
}

// ---- installed-tool-is-shown-right: an install that can't be finished leaves nothing behind ----

/// A stand-in for a tool whose test takes a while: it says when the test has started, and answers only once it is let go.
async fn slow_mcp() -> (String, Arc<Notify>, Arc<Notify>) {
    slow_mcp_that(StatusCode::OK).await
}

/// The same, with how its test ends: 500 for a tool that doesn't start, 401 for one that needs a sign-in.
async fn slow_mcp_that(ends: StatusCode) -> (String, Arc<Notify>, Arc<Notify>) {
    slow_mcp_that_first(ends, ends).await
}

/// The same, whose first test ends with `first` and every later one with `then`.
async fn slow_mcp_that_first(first: StatusCode, then: StatusCode) -> (String, Arc<Notify>, Arc<Notify>) {
    type Slow = (Arc<Notify>, Arc<Notify>, Arc<Mutex<Option<StatusCode>>>, StatusCode);
    async fn mcp(State((started, go, first, then)): State<Slow>, Json(msg): Json<Value>) -> Response {
        let result = match msg["method"].as_str().unwrap_or("") {
            "initialize" => {
                let ends = first.lock().unwrap().take().unwrap_or(then);
                started.notify_one();
                go.notified().await;
                if ends != StatusCode::OK {
                    return ends.into_response();
                }
                json!({"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}, "serverInfo": {"name": "slow", "version": "1.0.0"}})
            }
            "tools/list" => json!({"tools": []}),
            _ => return StatusCode::ACCEPTED.into_response(),
        };
        Json(json!({"jsonrpc": "2.0", "id": msg["id"], "result": result})).into_response()
    }
    let (started, go) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let (listener, base) = listen().await;
    let app = Router::new().route("/mcp", post(mcp)).with_state((started.clone(), go.clone(), Arc::new(Mutex::new(Some(first))), then));
    tokio::spawn(async move { axum::serve(listener, app).await });
    (format!("{base}/mcp"), started, go)
}

/// Suggests the slow tool, which takes a key; its suggestion's id.
async fn suggest_slow(e: &Env, url: &str) -> String {
    suggest_slow_with(e, url, needs_key()).await
}

async fn suggest_slow_with(e: &Env, url: &str, key: Value) -> String {
    publish_slow(e, url, key);
    let token = turn(e, "t-slow").await;
    let (text, err) = suggest(e, &token, SLOW).await;
    assert!(!err, "{text}");
    mcp_runtime::finish_turn(&e.state, &token).await;
    suggestions(e).await[0]["id"].as_str().unwrap().to_string()
}

const SLOW: &str = "io.github.kwnt-test/echo-slow";

/// Puts the slow tool in the registry.
fn publish_slow(e: &Env, url: &str, key: Value) {
    e.reg.entries.lock().unwrap().push(entry(
        SLOW,
        json!({"description": "Takes a while.", "remotes": [{"type": "streamable-http", "url": url, "headers": key}]}),
        "active",
    ));
}

/// No tool, so no typed key either, and no switch of a bot for one.
async fn nothing_left(e: &Env) {
    let space = SpaceId::default_space();
    let left: Vec<String> = e.state.db.list_mcp_servers(&space).await.unwrap().into_iter().map(|s| s.name).collect();
    assert!(left.is_empty(), "still saved: {left:?}");
    assert!(e.state.db.list_mcp_kwant_opt_outs(&space).await.unwrap().is_empty());
}

/// Presses Install, does `meanwhile` while the tool is being tested, and returns the answer.
async fn install_while(e: &Env, id: &str, (started, go): (&Notify, &Notify), meanwhile: impl std::future::Future<Output = ()>) -> (StatusCode, Value) {
    let install = press(e, id, "install", json!({"headers": {"Authorization": SECRET}}));
    let other = async {
        started.notified().await;
        assert_eq!(servers(e).await.len(), 1, "the tool is there while it is being tested");
        meanwhile.await;
        go.notify_one();
    };
    tokio::join!(install, other).0
}

#[tokio::test]
async fn a_bot_deleted_while_its_tool_is_installed_leaves_no_tool_and_no_key() {
    let e = setup().await;
    let (url, started, go) = slow_mcp().await;
    let id = suggest_slow(&e, &url).await;
    let answer = install_while(&e, &id, (&started, &go), async {
        assert!(e.state.db.delete_kwant_and_history(&e.bot.id, &e.other.id).await.unwrap());
    })
    .await;
    assert_eq!(answer, (StatusCode::NOT_FOUND, bot_gone("not_found")));
    nothing_left(&e).await;
}

#[tokio::test]
async fn an_install_the_database_refuses_leaves_no_tool_and_can_be_tried_again() {
    let e = setup().await;
    let (url, started, go) = slow_mcp().await;
    let id = suggest_slow(&e, &url).await;
    e.state
        .db
        .exec_raw_for_test("CREATE TRIGGER no_install BEFORE UPDATE ON mcp_suggestions WHEN NEW.status = 'installed' BEGIN SELECT RAISE(ABORT, 'no'); END")
        .await
        .unwrap();
    let (status, v) = install_while(&e, &id, (&started, &go), async {}).await;
    assert_eq!((status, &v["error"], &v["suggestion"]["status"]), (StatusCode::INTERNAL_SERVER_ERROR, &json!("The tool couldn't be saved."), &json!("pending")));
    assert_eq!(v["retry"], Value::Null, "{v}");
    nothing_left(&e).await;

    e.state.db.exec_raw_for_test("DROP TRIGGER no_install").await.unwrap();
    let (status, v) = install_while(&e, &id, (&started, &go), async {}).await;
    assert_eq!((status, &v["suggestion"]["status"]), (StatusCode::OK, &json!("installed")), "{v}");
}

// ---- an-install-finishes-on-its-own: closing the window or stopping kwant doesn't leave a tool half installed ----

fn with_key() -> Value {
    json!({"headers": {"Authorization": SECRET}})
}

/// Presses Install and closes the window while the tool is being tested: the request is dropped, as a server drops it then.
async fn install_and_close(e: &Env, id: &str, body: Value, started: &Notify) {
    tokio::select! {
        answer = press(e, id, "install", body) => panic!("answered before the window closed: {answer:?}"),
        _ = started.notified() => {}
    }
}

/// The suggestion once its install has ended, or as it is after ten seconds.
async fn ended(e: &Env, id: &str) -> Value {
    for _ in 0..200 {
        match e.state.db.get_mcp_suggestion(id).await.unwrap() {
            Some(s) if s.status == "installing" => tokio::time::sleep(Duration::from_millis(50)).await,
            _ => break,
        }
    }
    suggestions(e).await.into_iter().find(|s| s["id"] == id).unwrap_or(Value::Null)
}

/// What another window hears about the suggestion next.
async fn heard(rx: &mut tokio::sync::broadcast::Receiver<RuntimeEvent>) -> Value {
    let next = async {
        loop {
            if let RuntimeEvent::McpSuggestionUpdated { suggestion } = rx.recv().await.unwrap() {
                return suggestion;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(10), next).await.expect("the other windows hear how it ended")
}

#[tokio::test]
async fn a_closed_window_doesnt_stop_its_install() {
    let e = setup().await;
    let (url, started, go) = slow_mcp().await;
    let id = suggest_slow(&e, &url).await;
    let mut other_window = e.state.event_sender.subscribe();
    install_and_close(&e, &id, with_key(), &started).await;
    go.notify_one();
    let now = ended(&e, &id).await;
    assert_eq!(now["status"], "installed", "{now}");
    let there = servers(&e).await;
    assert_eq!(there.len(), 1);
    assert_eq!(now["server_id"], json!(there[0].id));
    assert!(!e.state.db.list_active_mcp_servers_for_kwant(&e.bot.id).await.unwrap().is_empty(), "its bot has it");
    assert!(e.state.db.list_active_mcp_servers_for_kwant(&e.other.id).await.unwrap().is_empty(), "no other bot has it");
    let told = heard(&mut other_window).await;
    assert_eq!((&told["status"], &told["server_id"]), (&json!("installed"), &now["server_id"]));
    assert!(!format!("{now}{told}").contains(SECRET), "the typed key is never shown");
}

#[tokio::test]
async fn a_closed_window_hears_later_that_the_tool_didnt_start() {
    let e = setup().await;
    let (url, started, go) = slow_mcp_that(StatusCode::INTERNAL_SERVER_ERROR).await;
    let id = suggest_slow(&e, &url).await;
    let mut other_window = e.state.event_sender.subscribe();
    install_and_close(&e, &id, with_key(), &started).await;
    go.notify_one();
    let now = ended(&e, &id).await;
    assert_eq!((&now["status"], &now["server_id"]), (&json!("pending"), &Value::Null), "{now}");
    assert!(now["last_error"].as_str().unwrap().contains("didn't start"), "{now}");
    assert_eq!(e.state.db.get_mcp_suggestion(&id).await.unwrap().unwrap().server_id, None);
    nothing_left(&e).await;
    let told = heard(&mut other_window).await;
    assert_eq!((&told["status"], &told["last_error"]), (&json!("pending"), &now["last_error"]));
    assert!(!format!("{now}{told}").contains(SECRET), "the typed key is never shown");
    let (status, v) = press(&e, &id, "dismiss", json!({})).await;
    assert_eq!(status, StatusCode::OK, "the card works again: {v}");
}

#[tokio::test]
async fn a_closed_window_keeps_a_tool_that_needs_a_sign_in() {
    let e = setup().await;
    let (url, started, go) = slow_mcp_that(StatusCode::UNAUTHORIZED).await;
    let id = suggest_slow_with(&e, &url, json!([])).await;
    install_and_close(&e, &id, json!({}), &started).await;
    go.notify_one();
    let now = ended(&e, &id).await;
    assert_eq!(now["status"], "installed", "{now}");
    assert_eq!(now["server_id"], json!(servers(&e).await[0].id));
}

#[tokio::test]
async fn a_tool_being_tested_is_saved_with_its_suggestion_and_not_shown_yet() {
    let e = setup().await;
    let (url, started, go) = slow_mcp().await;
    let id = suggest_slow(&e, &url).await;
    let (status, v) = install_while(&e, &id, (&started, &go), async {
        let saved = e.state.db.get_mcp_suggestion(&id).await.unwrap().unwrap();
        assert_eq!(saved.server_id, Some(servers(&e).await[0].id.clone()), "a restart knows which tool to remove");
        let shown = &suggestions(&e).await[0];
        assert_eq!((&shown["status"], &shown["server_id"], &shown["card"]["server_id"]), (&json!("installing"), &Value::Null, &Value::Null));
    })
    .await;
    assert_eq!(status, StatusCode::OK, "{v}");
    for shown in [&v["suggestion"], &v["suggestion"]["card"]] {
        assert_eq!(shown["server_id"], v["server"]["id"]);
    }
}

#[tokio::test]
async fn a_tool_its_suggestion_cant_name_is_not_saved() {
    let e = setup().await;
    let (url, _started, _go) = slow_mcp().await;
    let id = suggest_slow(&e, &url).await;
    e.state
        .db
        .exec_raw_for_test(
            "CREATE TRIGGER no_link BEFORE UPDATE ON mcp_suggestions WHEN NEW.status = 'installing' AND NEW.server_id IS NOT NULL
             BEGIN SELECT RAISE(ABORT, 'no'); END",
        )
        .await
        .unwrap();
    let answer = tokio::time::timeout(Duration::from_secs(10), press(&e, &id, "install", with_key())).await;
    let (status, v) = answer.expect("answered without testing a tool that isn't saved");
    assert_eq!((status, &v["error"], &v["suggestion"]["status"]), (StatusCode::INTERNAL_SERVER_ERROR, &json!("The tool couldn't be saved."), &json!("pending")));
    nothing_left(&e).await;
}

#[tokio::test]
async fn install_pressed_twice_adds_one_tool() {
    let e = setup().await;
    let (url, started, go) = slow_mcp().await;
    let id = suggest_slow(&e, &url).await;
    let (status, v) = install_while(&e, &id, (&started, &go), async {
        let (status, v) = press(&e, &id, "install", with_key()).await;
        assert_eq!((status, &v["error"]), (StatusCode::CONFLICT, &json!("This tool is being installed right now.")));
    })
    .await;
    assert_eq!((status, &v["suggestion"]["status"]), (StatusCode::OK, &json!("installed")), "{v}");
    assert_eq!(servers(&e).await.len(), 1);
}

#[tokio::test]
async fn a_bot_deleted_after_the_window_closed_leaves_no_tool_and_no_key() {
    let e = setup().await;
    let (url, started, go) = slow_mcp().await;
    let id = suggest_slow(&e, &url).await;
    install_and_close(&e, &id, with_key(), &started).await;
    assert!(e.state.db.delete_kwant_and_history(&e.bot.id, &e.other.id).await.unwrap());
    go.notify_one();
    for _ in 0..200 {
        if servers(&e).await.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    nothing_left(&e).await;
    assert!(suggestions(&e).await.is_empty());
}

#[tokio::test]
async fn a_tool_the_person_deletes_during_its_install_stays_deleted() {
    let e = setup().await;
    let (url, started, go) = slow_mcp().await;
    let id = suggest_slow(&e, &url).await;
    install_and_close(&e, &id, with_key(), &started).await;
    let there = servers(&e).await[0].id.clone();
    let (status, _) = call(&e.app, "DELETE", &format!("/api/mcp/servers/{there}"), None, None).await;
    assert_eq!(status, StatusCode::OK);
    go.notify_one();
    let now = ended(&e, &id).await;
    // As for a tool removed later: the card says it was removed in Settings
    assert_eq!((&now["status"], &now["server_id"]), (&json!("installed"), &json!(there)));
    nothing_left(&e).await;
}

#[tokio::test]
async fn an_install_the_database_refuses_ends_without_its_window_too() {
    let e = setup().await;
    let (url, started, go) = slow_mcp().await;
    let id = suggest_slow(&e, &url).await;
    e.state
        .db
        .exec_raw_for_test("CREATE TRIGGER no_install BEFORE UPDATE ON mcp_suggestions WHEN NEW.status = 'installed' BEGIN SELECT RAISE(ABORT, 'no'); END")
        .await
        .unwrap();
    install_and_close(&e, &id, with_key(), &started).await;
    go.notify_one();
    let now = ended(&e, &id).await;
    assert_eq!((&now["status"], &now["last_error"]), (&json!("pending"), &json!("The tool couldn't be saved.")));
    nothing_left(&e).await;
}

/// `kwnt agents` opens and migrates the database of a kwant that runs.
#[tokio::test]
async fn another_command_on_the_same_folder_doesnt_end_an_install() {
    let e = setup().await;
    let (url, started, go) = slow_mcp().await;
    let id = suggest_slow(&e, &url).await;
    let (status, v) = install_while(&e, &id, (&started, &go), async {
        drop(Database::init(e._tmp.path()).await.unwrap());
        assert_eq!(suggestions(&e).await[0]["status"], "installing");
    })
    .await;
    assert_eq!((status, &v["suggestion"]["status"]), (StatusCode::OK, &json!("installed")), "{v}");
    assert_eq!(servers(&e).await.len(), 1);
}

/// Two kwants on one folder: the second one's start ended the first one's install, and Install was pressed again there. When
/// the first one's test then fails, the second one's install goes on.
#[tokio::test]
async fn a_late_failure_doesnt_end_the_install_of_a_second_kwant() {
    let e = setup().await;
    let (url, started, go) = slow_mcp_that_first(StatusCode::INTERNAL_SERVER_ERROR, StatusCode::OK).await;
    let id = suggest_slow(&e, &url).await;
    let install = |app: &Router| {
        let (app, uri) = (app.clone(), format!("/api/mcp/suggestions/{id}/install"));
        tokio::spawn(async move { call(&app, "POST", &uri, None, Some(with_key())).await })
    };
    let first = install(&e.app);
    asked(&started).await;

    let config = Config { data_dir: e._tmp.path().to_path_buf(), ..Config::default() };
    let db = Database::init(e._tmp.path()).await.unwrap();
    assert_eq!(db.clear_unfinished_mcp_installs().await.unwrap(), 1, "as at its start");
    let workspace = ToolRunner::new(e._tmp.path().join("workspace"));
    let second_kwant = create_router(AppState::new(config.clone(), db, workspace, PermissionBroker::new(), LayaRouter::new(config.laya_url)));
    let second = install(&second_kwant);
    asked(&started).await;

    // The first one's test ends: it doesn't start
    go.notify_one();
    let (status, v) = first.await.unwrap();
    let there = servers(&e).await;
    assert_eq!(there.len(), 1, "the second one's tool stays: {v}");
    let saved = e.state.db.get_mcp_suggestion(&id).await.unwrap().unwrap();
    assert_eq!((saved.status.as_str(), saved.server_id.as_ref()), ("installing", Some(&there[0].id)));
    assert_eq!((status, &v["error"]), (StatusCode::CONFLICT, &json!("This tool is being installed right now.")));

    go.notify_one();
    let (status, v) = second.await.unwrap();
    assert_eq!((status, &v["suggestion"]["status"], &v["server"]["id"]), (StatusCode::OK, &json!("installed"), &json!(there[0].id)), "{v}");
    assert_eq!(servers(&e).await.len(), 1);
}

/// The real program on a folder of its own.
struct Program {
    child: Child,
    base: String,
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn start_kwant(home: &std::path::Path, port: u16) -> Program {
    let log = std::fs::OpenOptions::new().create(true).append(true).open(home.join("serve.log")).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_kwnt"));
    for unset in ["KWNT_DOMAIN", "KWNT_HOSTED", "KWNT_AI_URL", "KWNT_AI_KEY", "KWNT_CLOUD_URL", "KWNT_CLOUD_TOKEN", "KWNT_API_TOKEN", "RUST_LOG"] {
        cmd.env_remove(unset);
    }
    cmd.args(["serve", "--no-laya"])
        .env("HOME", home)
        .env("KWNT_DATA_DIR", home.join("data"))
        .env("KWNT_HOST", "127.0.0.1")
        .env("KWNT_PORT", port.to_string())
        .env("KWNT_POCKET_PORT", free_port().to_string())
        .env("KWNT_BROWSER_CDP_URL", "http://127.0.0.1:9")
        .env("KWNT_UPDATE_CHECK", "off")
        .env("KWNT_SCHEDULER", "off")
        .stdin(Stdio::null())
        .stdout(log.try_clone().unwrap())
        .stderr(log);
    Program { child: cmd.spawn().unwrap(), base: format!("http://127.0.0.1:{port}") }
}

fn local() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().build().unwrap()
}

impl Program {
    async fn healthy(&mut self, home: &std::path::Path) {
        let end = Instant::now() + Duration::from_secs(60);
        while !local().get(format!("{}/api/health", self.base)).send().await.is_ok_and(|r| r.status() == 200) {
            let up = self.child.try_wait().unwrap().is_none() && Instant::now() < end;
            assert!(up, "kwnt didn't start\n{}", std::fs::read_to_string(home.join("serve.log")).unwrap_or_default());
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }

    fn install(&self, id: &str) -> tokio::task::JoinHandle<reqwest::Result<reqwest::Response>> {
        let url = format!("{}/api/mcp/suggestions/{id}/install", self.base);
        tokio::spawn(async move { local().post(url).json(&with_key()).send().await })
    }
}

/// Waits until the tool is asked. An install that never gets there fails the test instead of hanging it.
async fn asked(started: &Notify) {
    tokio::time::timeout(Duration::from_secs(30), started.notified()).await.expect("the install never asked the tool");
}

/// kwant stopped in the middle of an install: the next start removes that tool, its key and its switches, and Install adds
/// one copy. A second `kwnt serve` on the same folder, which finds the port taken, removes nothing.
#[tokio::test]
async fn a_restart_during_an_install_leaves_nothing_and_a_second_kwant_ends_nothing() {
    let tmp = tempdir().unwrap();
    let (home, port, space) = (tmp.path(), free_port(), SpaceId::default_space());
    let db = Database::init(&home.join("data")).await.unwrap();
    let (url, started, go) = slow_mcp().await;
    let bot = db.list_kwants(&space).await.unwrap()[0].id.clone();
    let plan = json!({"transport": "http", "url": url, "command": null, "args": [], "fixed_env": {}, "fixed_headers": {}, "runs_on_your_computer": false,
                      "package": null, "inputs": [{"name": "Authorization", "kind": "header", "description": "Key", "required": true, "secret": true,
                                                   "template": "Bearer {api_key}", "placeholder": null}]});
    let new = NewMcpSuggestion {
        space_id: space.as_str().into(),
        kwant_id: bot,
        registry_name: "io.github.kwnt-test/echo-slow".into(),
        registry_version: "1.0.0".into(),
        title: "Slow".into(),
        plan: plan.to_string(),
        ..Default::default()
    };
    let id = db.create_mcp_suggestion_with_card(&new, |_| None).await.unwrap().0.id;

    let mut first = start_kwant(home, port);
    first.healthy(home).await;
    let cut_off = first.install(&id);
    asked(&started).await;

    let mut second = start_kwant(home, port);
    let end = Instant::now() + Duration::from_secs(60);
    while second.child.try_wait().unwrap().is_none() {
        assert!(Instant::now() < end, "the second kwant should find the port taken");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(db.list_mcp_servers(&space).await.unwrap().len(), 1);
    assert_eq!(db.get_mcp_suggestion(&id).await.unwrap().unwrap().status, "installing", "it goes on in the first one");

    drop(first);
    assert!(cut_off.await.unwrap().is_err(), "kwant stopped before it answered");
    // Lets go of the first one's question, if the tool still holds it
    go.notify_one();
    let mut again = start_kwant(home, port);
    again.healthy(home).await;
    let s = db.get_mcp_suggestion(&id).await.unwrap().unwrap();
    assert_eq!((s.status.as_str(), s.server_id), ("pending", None));
    assert!(db.list_mcp_servers(&space).await.unwrap().is_empty(), "the tool goes, with its key");
    assert!(db.list_mcp_kwant_opt_outs(&space).await.unwrap().is_empty(), "and its switches");

    let answer = again.install(&id);
    asked(&started).await;
    go.notify_one();
    assert_eq!(answer.await.unwrap().unwrap().status(), 200);
    let names: Vec<String> = db.list_mcp_servers(&space).await.unwrap().into_iter().map(|s| s.name).collect();
    assert_eq!(names, ["echo-slow"], "one copy, not echo-slow-2");
    assert!(!std::fs::read_to_string(home.join("serve.log")).unwrap().contains(SECRET), "the typed key is in no log");
}

// ---- The public directory (Find a tool): GET /api/mcp/registry/search, POST /api/mcp/registry/install ----

async fn dir_search(e: &Env, q: &str) -> Value {
    let (status, v) = call(&e.app, "GET", &format!("/api/mcp/registry/search?q={q}"), None, None).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    v
}

fn row<'a>(v: &'a Value, name: &str) -> Option<&'a Value> {
    v["entries"].as_array().unwrap().iter().find(|r| r["registry_name"] == name)
}

fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

#[tokio::test]
async fn directory_searches_live_until_the_copy_is_synced_then_keeps_it_current() {
    let e = setup().await;

    // No copy yet: the registry's own search answers
    let v = dir_search(&e, "echo").await;
    assert_eq!(v["source"], "live");
    assert_eq!(v["unavailable"], false);
    let echo = row(&v, "io.github.kwnt-test/echo").expect("echo").clone();
    assert_eq!(echo["title"], "Echo");
    assert_eq!(echo["kind"], "remote");
    assert_eq!(echo["transport"], "http");
    assert_eq!(echo["url"], e.echo_url.as_str());
    assert_eq!(echo["command"], Value::Null);
    assert_eq!(echo["publisher"], json!({"label": "github.com/kwnt-test", "kind": "github"}));
    assert_eq!(echo["inputs"][0], json!({"name": "Authorization", "description": "Your Echo API key", "required": true, "secret": true}));
    assert_eq!(echo["already_added"], false);
    let local = row(&v, "io.github.kwnt-test/echo-local").expect("local");
    assert_eq!(local["kind"], "stdio");
    assert_eq!(local["url"], Value::Null);
    assert_eq!(local["command"], "npx -y @kwnt-test/echo-mcp@1.0.0");
    assert!(row(&v, "io.github.kwnt-test/echo-shell").is_none(), "not one click");
    assert!(row(&v, "io.github.kwnt-test/echo-old").is_none(), "deleted");
    // An exact name comes first
    assert_eq!(v["entries"][0]["registry_name"], "io.github.kwnt-test/echo");

    // Too short to search, and an agent's token is refused
    let v = dir_search(&e, "e").await;
    assert_eq!(v["entries"], json!([]));
    let token = turn(&e, "t-dir").await;
    let (status, _) = call(&e.app, "GET", "/api/mcp/registry/search?q=echo", Some(&token), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // The first sync pages through everything (6 entries, 2 a page)
    let hits = e.reg.hits.load(Ordering::SeqCst);
    let kept = e.state.mcp_directory.sync_once(&e.state.mcp_registry).await.unwrap();
    assert_eq!(kept, 4, "echo, echo-local, echo-broken, echo-signin");
    assert_eq!(e.reg.hits.load(Ordering::SeqCst) - hits, 3);
    assert!(e.reg.since.lock().unwrap().is_empty(), "the first sync is a full one");

    // Now the copy answers, without asking the registry
    let hits = e.reg.hits.load(Ordering::SeqCst);
    let v = dir_search(&e, "echo").await;
    assert_eq!(v["source"], "copy");
    assert_eq!(v["entries"][0]["registry_name"], "io.github.kwnt-test/echo");
    assert_eq!(v["entries"].as_array().unwrap().len(), 4);
    let v = dir_search(&e, "ehco").await;
    assert_eq!(v["entries"][0]["registry_name"], "io.github.kwnt-test/echo", "one typo still finds it: {v}");
    assert_eq!(e.reg.hits.load(Ordering::SeqCst), hits);

    // The next sync asks only for what changed: a new entry arrives and a deleted one goes
    {
        let mut entries = e.reg.entries.lock().unwrap();
        let mut fresh = entry("io.github.kwnt-test/echo-new", json!({"description": "Brand new.",
            "remotes": [{"type": "streamable-http", "url": "https://new.example/mcp"}]}), "active");
        fresh["_meta"]["io.modelcontextprotocol.registry/official"]["updatedAt"] = json!(now_rfc3339());
        entries.push(fresh);
        let broken = entries.iter_mut().find(|x| x["server"]["name"] == "io.github.kwnt-test/echo-broken").unwrap();
        broken["_meta"]["io.modelcontextprotocol.registry/official"]["status"] = json!("deleted");
        broken["_meta"]["io.modelcontextprotocol.registry/official"]["updatedAt"] = json!(now_rfc3339());
    }
    let kept = e.state.mcp_directory.sync_once(&e.state.mcp_registry).await.unwrap();
    assert_eq!(kept, 4);
    assert_eq!(e.reg.since.lock().unwrap().len(), 1, "one page of changes");
    let v = dir_search(&e, "echo").await;
    assert!(row(&v, "io.github.kwnt-test/echo-new").is_some(), "{v}");
    assert!(row(&v, "io.github.kwnt-test/echo-broken").is_none(), "{v}");
    assert!(row(&v, "io.github.kwnt-test/echo").is_some(), "unchanged entries stay");

    // Registry down after a sync: the copy still answers
    let mut e = e;
    e.state.mcp_registry = Arc::new(McpRegistry::new("http://127.0.0.1:9"));
    e.app = create_router(e.state.clone());
    assert!(e.state.mcp_directory.sync_once(&e.state.mcp_registry).await.is_err());
    let v = dir_search(&e, "echo").await;
    assert_eq!(v["source"], "copy");
    assert_eq!(v["unavailable"], false);
    assert_eq!(v["entries"].as_array().unwrap().len(), 4);
}

/// The copy's row file on disk (`<data>/cache/mcp-directory-<n>.rows`), after one sync.
fn row_file(e: &Env) -> std::path::PathBuf {
    let cache = e._tmp.path().join("cache");
    let files: Vec<_> = std::fs::read_dir(&cache)
        .unwrap()
        .filter_map(|f| f.ok().map(|f| f.path()))
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("mcp-directory-") && n.ends_with(".rows")))
        .collect();
    assert_eq!(files.len(), 1, "one row file: {files:?}");
    files[0].clone()
}

/// Rigel's perf-regressions F1: a damaged row file made the copy drop every hit it couldn't read
/// and still answer `copy`, so a server that exists came back as "nothing found" until restart.
/// Now the search answers live and the copy goes, for the next sync to rebuild in full.
#[tokio::test]
async fn directory_with_an_unreadable_row_file_answers_live() {
    let e = setup().await;
    e.state.mcp_directory.sync_once(&e.state.mcp_registry).await.unwrap();
    assert_eq!(dir_search(&e, "echo").await["source"], "copy");

    std::fs::OpenOptions::new().write(true).open(row_file(&e)).unwrap().set_len(0).unwrap();
    let hits = e.reg.hits.load(Ordering::SeqCst);
    let v = dir_search(&e, "echo").await;
    assert_eq!(v["source"], "live", "{v}");
    assert_eq!(v["unavailable"], false, "{v}");
    assert_eq!(v["entries"][0]["registry_name"], "io.github.kwnt-test/echo", "{v}");
    assert_eq!(e.reg.hits.load(Ordering::SeqCst) - hits, 1, "the registry is asked once");
    assert!(e.state.mcp_directory.copy().is_none(), "the damaged copy is dropped");

    // The next sync, finding no copy, does a full one into a fresh row file; the copy answers again
    e.state.mcp_directory.sync_once(&e.state.mcp_registry).await.unwrap();
    let v = dir_search(&e, "echo").await;
    assert_eq!(v["source"], "copy", "{v}");
    assert_eq!(v["entries"].as_array().unwrap().len(), 4, "{v}");
}

/// A row file overwritten in place with another entry's row of the same length (two kwnts on one
/// data folder, a reused leftover file) still reads back, so the copy answered `copy` with the
/// wrong server until restart (#1981's follow-up, Rigel's QA note). A row whose name isn't the
/// one it was ranked under now counts as unreadable: the search answers live and the copy goes.
#[tokio::test]
async fn directory_with_a_row_that_reads_back_as_another_entry_answers_live() {
    let e = setup().await;
    e.state.mcp_directory.sync_once(&e.state.mcp_registry).await.unwrap();
    assert_eq!(dir_search(&e, "echo").await["source"], "copy");

    let rows = row_file(&e);
    let text = std::fs::read_to_string(&rows).unwrap();
    let (real, fake) = ("\"io.github.kwnt-test/echo\"", "\"io.github.kwnt-test/fake\"");
    assert_eq!(text.matches(real).count(), 1, "echo's name is in its row once");
    // Written over in place, never truncated: every row stays at its offset and length
    std::io::Write::write_all(&mut std::fs::OpenOptions::new().write(true).open(&rows).unwrap(), text.replace(real, fake).as_bytes()).unwrap();
    assert_eq!(std::fs::metadata(&rows).unwrap().len(), text.len() as u64, "same length");

    let hits = e.reg.hits.load(Ordering::SeqCst);
    let v = dir_search(&e, "echo").await;
    assert_eq!(v["source"], "live", "{v}");
    assert_eq!(v["unavailable"], false, "{v}");
    assert_eq!(v["entries"][0]["registry_name"], "io.github.kwnt-test/echo", "{v}");
    assert!(row(&v, "io.github.kwnt-test/fake").is_none(), "the overwritten row is never served: {v}");
    assert_eq!(e.reg.hits.load(Ordering::SeqCst) - hits, 1, "the registry is asked once");
    assert!(e.state.mcp_directory.copy().is_none(), "the overwritten copy is dropped");

    // The next sync rebuilds into a fresh row file; the copy answers with the right names again
    e.state.mcp_directory.sync_once(&e.state.mcp_registry).await.unwrap();
    let v = dir_search(&e, "echo").await;
    assert_eq!(v["source"], "copy", "{v}");
    assert!(row(&v, "io.github.kwnt-test/echo").is_some(), "{v}");
    assert!(row(&v, "io.github.kwnt-test/fake").is_none(), "{v}");
}

/// The same, with half the row file cut and the registry down: never a `copy` answer with hits
/// missing.
#[tokio::test]
async fn directory_with_an_unreadable_row_file_and_no_registry_says_unavailable() {
    let mut e = setup().await;
    e.state.mcp_directory.sync_once(&e.state.mcp_registry).await.unwrap();
    let rows = row_file(&e);
    let len = std::fs::metadata(&rows).unwrap().len();
    std::fs::OpenOptions::new().write(true).open(&rows).unwrap().set_len(len / 2).unwrap();
    e.state.mcp_registry = Arc::new(McpRegistry::new("http://127.0.0.1:9"));
    e.app = create_router(e.state.clone());
    let v = dir_search(&e, "echo").await;
    assert_eq!(v["source"], "live", "{v}");
    assert_eq!(v["unavailable"], true, "{v}");
    assert_eq!(v["entries"], json!([]), "{v}");
    assert!(e.state.mcp_directory.copy().is_none());
}

/// perf-idle-memory: holding the registry copy from startup cost ~35 MB of idle memory (CI perf
/// budget, Nov 13). Startup only arms the sync; the first search starts it, once.
#[tokio::test]
async fn directory_sync_waits_for_the_first_search() {
    let e = setup().await;
    let shutdown = tokio_util::sync::CancellationToken::new();
    e.state.mcp_directory.arm(e.state.mcp_registry.clone(), shutdown.clone());
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert_eq!(e.reg.hits.load(Ordering::SeqCst), 0, "arming asks the registry nothing");
    assert!(e.state.mcp_directory.copy().is_none(), "no copy is held before anyone searches");

    // The first search answers from the registry's own search and starts the sync
    let v = dir_search(&e, "echo").await;
    assert_eq!(v["source"], "live");
    assert_eq!(v["entries"][0]["registry_name"], "io.github.kwnt-test/echo");
    let started = std::time::Instant::now();
    while e.state.mcp_directory.copy().is_none() {
        assert!(started.elapsed() < std::time::Duration::from_secs(15), "the first search never started the sync");
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(e.state.mcp_directory.copy().unwrap().len(), 4);
    assert_eq!(dir_search(&e, "echo").await["source"], "copy");
    // One sync loop only: a later search doesn't start another
    assert!(!e.state.mcp_directory.start_sync());
    shutdown.cancel();
}

#[tokio::test]
async fn directory_without_copy_or_registry_says_unavailable() {
    let mut e = setup().await;
    e.state.mcp_registry = Arc::new(McpRegistry::new("http://127.0.0.1:9"));
    e.app = create_router(e.state.clone());
    let v = dir_search(&e, "stripe").await;
    assert_eq!(v["entries"], json!([]));
    assert_eq!(v["unavailable"], true);
    let (status, v) = call(&e.app, "POST", "/api/mcp/registry/install", None, Some(json!({"registry_name": "com.stripe/mcp"}))).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert_eq!(v["unavailable"], true);
}

#[tokio::test]
async fn directory_install_adds_tests_and_never_echoes_secrets() {
    let e = setup().await;
    let install = |body: Value| {
        let app = e.app.clone();
        async move { call(&app, "POST", "/api/mcp/registry/install", None, Some(body)).await }
    };

    // Agents can't add from the directory
    let token = turn(&e, "t-dir-install").await;
    let (status, _) = call(&e.app, "POST", "/api/mcp/registry/install", Some(&token),
        Some(json!({"registry_name": "io.github.kwnt-test/echo", "headers": {"Authorization": SECRET}}))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(servers(&e).await.is_empty());

    // Refusals, none of which quote a value
    let (status, v) = install(json!({"registry_name": "../etc/passwd"})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    let (status, v) = install(json!({"registry_name": "io.github.kwnt-test/nope"})).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{v}");
    let (status, v) = install(json!({"registry_name": "io.github.kwnt-test/echo-shell"})).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert!(v["error"].as_str().unwrap().contains("one step"), "{v}");
    let (status, v) = install(json!({"registry_name": "io.github.kwnt-test/echo"})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    assert!(v["error"].as_str().unwrap().contains("Authorization is required"), "{v}");
    let (status, v) = install(json!({"registry_name": "io.github.kwnt-test/echo", "headers": {"X-Other": SECRET}})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    assert!(!v.to_string().contains(SECRET), "{v}");
    let (status, v) = install(json!({"registry_name": 5, "headers": {"Authorization": SECRET}})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    assert!(!v.to_string().contains(SECRET), "{v}");
    let (status, v) = install(json!({"registry_name": "io.github.kwnt-test/echo", "headers": {"Authorization": "line\nbreak-123"}})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    assert!(!v.to_string().contains("break-123"), "{v}");

    // A wrong key: the server doesn't start, isn't kept, and the key isn't echoed
    let (status, v) = install(json!({"registry_name": "io.github.kwnt-test/echo", "headers": {"Authorization": "wrong-key-999"}})).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert!(!v.to_string().contains("wrong-key-999"), "{v}");
    assert!(servers(&e).await.is_empty());

    // The right key: added for every bot, tested, masked
    let (status, v) = install(json!({"registry_name": "io.github.kwnt-test/echo", "headers": {"Authorization": SECRET}})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert!(!v.to_string().contains(SECRET), "{v}");
    assert_eq!(v["registry_name"], "io.github.kwnt-test/echo");
    assert_eq!(v["version"], "1.0.0");
    assert_eq!(v["oauth_required"], false);
    assert_eq!(v["test"]["ok"], true, "{v}");
    assert_eq!(v["server"]["name"], "echo");
    assert_eq!(v["server"]["headers"]["Authorization"], SECRET_MASK);
    assert_eq!(v["server"]["disabled_for_kwants"], json!([]));
    let id = v["server"]["id"].as_str().unwrap().to_string();
    let stored = e.state.db.get_mcp_server(&id).await.unwrap().unwrap();
    assert_eq!(stored.headers.get("Authorization").map(String::as_str), Some(format!("Bearer {SECRET}").as_str()));

    // The search now says it's there
    let v = dir_search(&e, "echo").await;
    assert_eq!(row(&v, "io.github.kwnt-test/echo").unwrap()["already_added"], true);
    assert_eq!(row(&v, "io.github.kwnt-test/echo-signin").unwrap()["already_added"], false);

    // One that needs sign-in is kept and says so
    let (status, v) = install(json!({"registry_name": "io.github.kwnt-test/echo-signin"})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["oauth_required"], true);
    assert_eq!(v["test"]["auth_required"], true);
    assert_eq!(servers(&e).await.len(), 2);
}

#[tokio::test]
async fn directory_install_uses_the_forms_name() {
    let e = setup().await;
    let install = |body: Value| {
        let app = e.app.clone();
        async move { call(&app, "POST", "/api/mcp/registry/install", None, Some(body)).await }
    };
    let added = |v: &Value| v["server"]["name"].as_str().unwrap_or_default().to_string();
    let signin = "io.github.kwnt-test/echo-signin";

    // Name honoured (trimmed, case kept)
    let (status, v) = install(json!({"registry_name": signin, "name": "  Echo_Login "})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(added(&v), "Echo_Login");
    // A clash with it gets a suffix
    let (status, v) = install(json!({"registry_name": signin, "name": "echo_login"})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(added(&v), "echo_login-2");
    // Missing name: today's behaviour, the entry's own name
    let (status, v) = install(json!({"registry_name": signin})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(added(&v), "echo-signin");
    // Not the form's rule (or kwnt's own name): the entry's name, kept free
    for (bad, want) in [("Echo Login!", "echo-signin-2"), ("   ", "echo-signin-3"), ("kwnt", "echo-signin-4"), ("a__b", "echo-signin-5")] {
        let (status, v) = install(json!({"registry_name": signin, "name": bad})).await;
        assert_eq!(status, StatusCode::OK, "{bad:?}: {v}");
        assert_eq!(added(&v), want, "{bad:?}");
    }
    // A name that isn't text is refused like any bad body, and nothing is added
    let (status, _) = install(json!({"registry_name": signin, "name": 5})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let mut names: Vec<String> = servers(&e).await.into_iter().map(|s| s.name).collect();
    names.sort();
    assert_eq!(names, ["Echo_Login", "echo-signin", "echo-signin-2", "echo-signin-3", "echo-signin-4", "echo-signin-5", "echo_login-2"]);
}

// ---- a-tool-from-the-directory-finishes-too: closing the window doesn't leave a tool nobody tested ----

/// What kwant logs on this test's thread, where its tasks run too.
#[derive(Clone, Default)]
struct Logs(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Logs {
    fn write(&mut self, line: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(line);
        Ok(line.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Logs {
    fn listen() -> (Self, tracing::subscriber::DefaultGuard) {
        let logs = Self::default();
        let to = logs.clone();
        let filter = tracing_subscriber::EnvFilter::new("debug,kwnt=trace");
        let log = tracing_subscriber::fmt().with_env_filter(filter).with_ansi(false).with_writer(move || to.clone()).finish();
        (logs, tracing::subscriber::set_default(log))
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }

    /// Waits until the install says in the log how it ended.
    async fn until(&self, ended: &str) {
        for _ in 0..200 {
            if self.text().contains(ended) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("the install never ended: no {ended:?} in the log");
    }
}

fn add_slow(e: &Env, headers: Value) -> impl std::future::Future<Output = (StatusCode, Value)> {
    let app = e.app.clone();
    async move { call(&app, "POST", "/api/mcp/registry/install", None, Some(json!({"registry_name": SLOW, "headers": headers}))).await }
}

/// Adds the slow tool from the directory and closes the window while the tool is being tested.
async fn add_slow_and_close(e: &Env, headers: Value, started: &Notify) {
    tokio::select! {
        answer = add_slow(e, headers) => panic!("answered before the window closed: {answer:?}"),
        _ = asked(started) => {}
    }
    assert_eq!(servers(e).await.len(), 1, "the tool is there while it is being tested");
}

fn needs_key() -> Value {
    json!([{"name": "Authorization", "value": "Bearer {api_key}", "isRequired": true, "isSecret": true}])
}

#[tokio::test]
async fn a_closed_window_doesnt_stop_a_tool_from_the_directory() {
    let (logs, _on) = Logs::listen();
    let e = setup().await;
    let (url, started, go) = slow_mcp().await;
    publish_slow(&e, &url, needs_key());
    add_slow_and_close(&e, json!({"Authorization": SECRET}), &started).await;
    go.notify_one();
    logs.until("MCP server added from the directory").await;
    let there = servers(&e).await;
    assert_eq!((there.len(), there[0].name.as_str(), there[0].enabled), (1, "echo-slow", true));
    assert_eq!(e.state.db.mcp_reported_name(&there[0].id).await.unwrap(), Some(Some("slow".into())), "its test ran to the end");
    for bot in [&e.bot, &e.other] {
        assert_eq!(e.state.db.list_active_mcp_servers_for_kwant(&bot.id).await.unwrap().len(), 1, "every bot has it");
    }
    assert!(!logs.text().contains(SECRET), "the typed key is in no log line");
}

#[tokio::test]
async fn a_tool_from_the_directory_that_doesnt_start_goes_without_its_window_too() {
    let (logs, _on) = Logs::listen();
    let e = setup().await;
    let (url, started, go) = slow_mcp_that_first(StatusCode::INTERNAL_SERVER_ERROR, StatusCode::OK).await;
    publish_slow(&e, &url, needs_key());
    add_slow_and_close(&e, json!({"Authorization": SECRET}), &started).await;
    go.notify_one();
    logs.until("adding an MCP server from the directory failed").await;
    nothing_left(&e).await;

    // Added again, it is one copy, not echo-slow-2
    go.notify_one();
    let (status, v) = add_slow(&e, json!({"Authorization": SECRET})).await;
    assert_eq!((status, &v["server"]["name"]), (StatusCode::OK, &json!("echo-slow")), "{v}");
    assert_eq!(servers(&e).await.len(), 1);
    assert!(!v.to_string().contains(SECRET), "the typed key is in no answer");
    assert!(!logs.text().contains(SECRET), "nor in a log line");
}

#[tokio::test]
async fn a_closed_window_keeps_a_tool_from_the_directory_that_needs_a_sign_in() {
    let (logs, _on) = Logs::listen();
    let e = setup().await;
    let (url, started, go) = slow_mcp_that(StatusCode::UNAUTHORIZED).await;
    publish_slow(&e, &url, json!([]));
    add_slow_and_close(&e, json!({}), &started).await;
    go.notify_one();
    logs.until("oauth_required=true").await;
    assert_eq!(servers(&e).await.len(), 1);
}

/// The real registry, by hand only: `cargo test --test mcp_suggest_test -- --ignored`.
#[tokio::test]
#[ignore = "talks to registry.modelcontextprotocol.io"]
async fn live_registry_smoke() {
    let registry = McpRegistry::new("https://registry.modelcontextprotocol.io");
    let hits = registry.search("github").await.unwrap();
    assert!(!hits.is_empty());
    let one_click = hits.iter().filter(|h| h.plan.is_ok()).count();
    println!("{} hits, {one_click} one-click", hits.len());
    for h in hits.iter().take(8) {
        println!("  {} {} -> {:?}", h.name, h.version, h.plan.as_ref().map(|p| p.url.clone().unwrap_or_else(|| p.command.clone().unwrap_or_default())));
    }
    let first = registry.get_latest(&hits[0].name).await.unwrap().expect("latest of a search hit");
    assert_eq!(first.name, hits[0].name);
}
