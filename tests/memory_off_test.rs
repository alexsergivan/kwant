//! memory-off-per-bot (#2055 point 2): a bot's `memory_mode`, "on" (default, today's behaviour)
//! or "off". An off bot's turn has no `memory_*` tools, no notes block and no rule to save notes,
//! on a CLI engine and on an API engine, in both prompt modes; its saved notes stay, and turning
//! it back on shows them again. A memory call that still arrives is refused in one plain sentence.
//!
//! This file uses only APIs that exist on main, so it is also the red proof: on main the setting is
//! ignored and these tests fail on it.

use axum::{
    body::{to_bytes, Body},
    extract::State as AxState,
    http::{Request, StatusCode},
    routing::post,
    Json, Router,
};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{
        models::{Kwant, NewKwant},
        spaces::{NewSpace, SpaceId},
        Database,
    },
    drivers::{ApiDriver, Driver, TurnInput},
    router::LayaRouter,
    server::{
        continuity::{prompt_block, SelfScope, TurnOrigin},
        create_router, mcp_runtime, AppState,
    },
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use tempfile::{tempdir, TempDir};
use tower::ServiceExt;

const MEMORY_TOOLS: [&str; 4] = ["memory_add", "memory_update", "memory_remove", "memory_search"];
/// The words of the note the person saves before memory goes off.
const NOTE: &str = "Prefers oat milk in every recipe";
const REFUSED: &str = "Notes are off for this bot.";

struct Env {
    app: Router,
    state: AppState,
    tmp: TempDir,
}

/// The app, also served on a real port so an API engine's turn reaches kwnt's own tools over HTTP
/// like a live turn does.
async fn setup() -> Env {
    let tmp = tempdir().unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let db = Database::init(tmp.path()).await.unwrap();
    let config = Config { data_dir: tmp.path().to_path_buf(), host: "127.0.0.1".into(), port, ..Config::default() };
    let state = AppState::new(
        config.clone(),
        db,
        ToolRunner::new(tmp.path().join("workspace")),
        PermissionBroker::new(),
        LayaRouter::new(config.laya_url.clone()),
    );
    let app = create_router(state.clone());
    let served = app.clone();
    tokio::spawn(async move { axum::serve(listener, served).await.unwrap() });
    Env { app, state, tmp }
}

async fn call(e: &Env, method: &str, uri: &str, body: Value) -> (StatusCode, Value) {
    let body = if body.is_null() { vec![] } else { body.to_string().into_bytes() };
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {}", e.state.api_token.reveal()))
        .body(Body::from(body))
        .unwrap();
    let resp = e.app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

fn blank(name: &str) -> Value {
    json!({"name": name, "title": "", "persona_prompt": "", "soul": "", "avatar_sprite": "default", "driver_type": "api", "preferred_model": "auto"})
}

fn with(mut body: Value, key: &str, value: Value) -> Value {
    body[key] = value;
    body
}

async fn create(e: &Env, body: Value) -> String {
    let (status, v) = call(e, "POST", "/api/kwants", body).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    v["id"].as_str().unwrap().to_string()
}

async fn kwant(e: &Env, id: &str) -> Kwant {
    e.state.db.get_kwant(id).await.unwrap().unwrap()
}

async fn mode_of(e: &Env, id: &str) -> String {
    let (status, v) = call(e, "GET", "/api/kwants", Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let bot = v.as_array().unwrap().iter().find(|b| b["id"] == id).unwrap_or_else(|| panic!("{id} not listed: {v}")).clone();
    bot["memory_mode"].as_str().unwrap_or("<missing>").to_string()
}

async fn set_mode(e: &Env, id: &str, name: &str, mode: &str) {
    let (status, v) = call(e, "PUT", &format!("/api/kwants/{id}"), with(blank(name), "memory_mode", json!(mode))).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["memory_mode"], mode, "{v}");
}

async fn save_note(e: &Env, id: &str) {
    let (status, v) = call(e, "POST", &format!("/api/kwants/{id}/memories"), json!({"text": NOTE})).await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
}

/// The turn's tools context and its kwnt_tools token, as a live turn prepares them.
async fn turn(e: &Env, id: &str) -> (Kwant, kwnt::mcp::McpTurnContext, String) {
    let k = kwant(e, id).await;
    let turn_id = format!("t-{}", uuid::Uuid::new_v4());
    let scope = SelfScope { kwant_id: k.id.clone(), kwant_name: k.name.clone(), turn_id: Some(turn_id.clone()), ..Default::default() };
    let (ctx, token) = mcp_runtime::prepare_turn_with_self(&e.state, &k, Some(turn_id), None, Some(scope)).await.expect("kwnt's tools");
    (k, ctx, token)
}

fn turn_input(k: Kwant, ctx: kwnt::mcp::McpTurnContext, continuity: String) -> TurnInput {
    TurnInput {
        linked_dirs: Vec::new(),
        fresh_eyes: false,
        expects: String::new(),
        continuity,
        skills: String::new(),
        person: Default::default(),
        store: None,
        browser_api_url: None,
        thread_id: "t1".into(),
        kwant: k,
        prompt: "hi, what milk do I like?".into(),
        history: vec![],
        model_override: None,
        model: None,
        effort_level: None,
        team_context: None,
        workspace_dir: None,
        sandbox_id: None,
        teammates: vec![],
        mcp: Some(ctx),
        no_tools: false,
        read_only: false,
        delivery: None,
        plan_lock: None,
        prompt_message: None,
    }
}

/// A CLI engine's turn: the system prompt it is given, and the tools its kwnt_tools server lists.
async fn cli_turn(e: &Env, id: &str) -> (String, Vec<String>) {
    let (k, ctx, token) = turn(e, id).await;
    let continuity = prompt_block(&e.state, &k, None, None, true).await;
    let prompt = turn_input(k, ctx, continuity).format_system_prompt();
    let (_, v) = rpc(e, &token, json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"})).await;
    let names = v["result"]["tools"].as_array().unwrap_or_else(|| panic!("tools/list: {v}")).iter().map(|t| t["name"].as_str().unwrap().to_string()).collect();
    (prompt, names)
}

async fn rpc(e: &Env, token: &str, body: Value) -> (StatusCode, Value) {
    let req = Request::builder()
        .method("POST")
        .uri("/api/mcp/self")
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::from(body.to_string()))
        .unwrap();
    let resp = e.app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    (status, serde_json::from_slice(&to_bytes(resp.into_body(), usize::MAX).await.unwrap()).unwrap_or(Value::Null))
}

#[derive(Clone, Default)]
struct Mock {
    requests: Arc<Mutex<Vec<Value>>>,
}

async fn completions(AxState(mock): AxState<Mock>, Json(body): Json<Value>) -> Json<Value> {
    mock.requests.lock().unwrap().push(body);
    Json(json!({"choices": [{"message": {"role": "assistant", "content": "ok"}}], "usage": {"total_tokens": 7}}))
}

/// An API engine's turn against a stand-in model: the first request's system prompt and the
/// whole tools array it was sent (names, the deferred-tools lookup and its list of names).
async fn api_turn(e: &Env, id: &str) -> (String, String) {
    let (k, ctx, _) = turn(e, id).await;
    let continuity = prompt_block(&e.state, &k, None, None, true).await;
    let mock = Mock::default();
    let model = Router::new().route("/v1/chat/completions", post(completions)).with_state(mock.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1/chat/completions", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, model).await.unwrap() });
    let mut input = turn_input(k, ctx, continuity);
    input.kwant.preferred_model = "mock-model".into();
    let (tx, mut rx) = tokio::sync::mpsc::channel(256);
    tokio::spawn(async move { while rx.recv().await.is_some() {} });
    let out = ApiDriver::new(Some("test-key-not-real".into()), Some(url)).stream_turn(input, tx).await.unwrap();
    assert_eq!(out.text, "ok");
    let first = mock.requests.lock().unwrap()[0].clone();
    let system = first["messages"].as_array().unwrap().iter().filter(|m| m["role"] == "system").map(|m| m["content"].to_string()).collect();
    (system, first["tools"].to_string())
}

fn assert_no_memory(prompt: &str, what: &str) {
    for gone in MEMORY_TOOLS.iter().copied().chain(["[What you remember]", NOTE]) {
        assert!(!prompt.contains(gone), "{what} still has {gone}:\n{prompt}");
    }
}

/// Done-when: on a CLI engine an off bot gets no memory tools and no notes; on again, the note
/// saved before is back. Both prompt modes.
#[tokio::test]
async fn a_memory_off_bot_has_no_notes_and_no_memory_tools_on_a_cli_engine() {
    let e = setup().await;
    for prompt_mode in ["standard", "lean"] {
        let name = format!("Quiet{prompt_mode}");
        let id = create(&e, with(blank(&name), "prompt_mode", json!(prompt_mode))).await;
        save_note(&e, &id).await;
        let (prompt, tools) = cli_turn(&e, &id).await;
        assert!(prompt.contains(NOTE), "{prompt_mode}: on shows the note:\n{prompt}");
        for t in MEMORY_TOOLS {
            assert!(tools.iter().any(|n| n == t), "{prompt_mode}: on lists {t}: {tools:?}");
        }

        set_mode(&e, &id, &name, "off").await;
        let (prompt, tools) = cli_turn(&e, &id).await;
        assert_no_memory(&prompt, prompt_mode);
        assert!(!prompt.contains("without asking"), "{prompt_mode}: no rule to save notes unasked:\n{prompt}");
        for t in MEMORY_TOOLS {
            assert!(!tools.iter().any(|n| n == t), "{prompt_mode}: off still lists {t}: {tools:?}");
        }
        assert!(tools.iter().any(|n| n == "search_history"), "only notes go: {tools:?}");
        assert!(tools.iter().any(|n| n == "routine_create"), "only notes go: {tools:?}");
        assert_eq!(kwant(&e, &id).await.prompt_mode.as_str(), prompt_mode, "orthogonal to prompt_mode");

        // Nothing deleted: the person still sees the note, and on again it is back in the prompt
        let (status, notes) = call(&e, "GET", &format!("/api/kwants/{id}/memories"), Value::Null).await;
        assert_eq!(status, StatusCode::OK, "{notes}");
        assert!(notes.to_string().contains(NOTE), "the note is kept: {notes}");
        set_mode(&e, &id, &name, "on").await;
        let (prompt, tools) = cli_turn(&e, &id).await;
        assert!(prompt.contains(NOTE), "{prompt_mode}: on again shows the old note:\n{prompt}");
        assert!(tools.iter().any(|n| n == "memory_add"), "{tools:?}");
    }
}

/// Done-when: on an API engine (a real turn, kwnt's tools over HTTP) an off bot is sent no memory
/// tool, upfront or in the deferred list, and no notes.
#[tokio::test]
async fn a_memory_off_bot_has_no_notes_and_no_memory_tools_on_an_api_engine() {
    let e = setup().await;
    for prompt_mode in ["standard", "lean"] {
        let name = format!("Api{prompt_mode}");
        let id = create(&e, with(blank(&name), "prompt_mode", json!(prompt_mode))).await;
        save_note(&e, &id).await;
        let (system, tools) = api_turn(&e, &id).await;
        assert!(system.contains(NOTE), "{prompt_mode}: on shows the note:\n{system}");
        assert!(tools.contains("memory_add"), "{prompt_mode}: on offers memory_add: {tools}");

        set_mode(&e, &id, &name, "off").await;
        let (system, tools) = api_turn(&e, &id).await;
        assert_no_memory(&system, prompt_mode);
        for t in MEMORY_TOOLS {
            assert!(!tools.contains(t), "{prompt_mode}: off still sends {t}: {tools}");
        }
        assert!(tools.contains("routine_create"), "only notes go: {tools}");

        set_mode(&e, &id, &name, "on").await;
        let (system, _) = api_turn(&e, &id).await;
        assert!(system.contains(NOTE), "{prompt_mode}: on again shows the old note:\n{system}");
    }
}

/// A memory call that still arrives (an old transcript, a raw MCP client) is refused in one plain
/// sentence, and changes no note.
#[tokio::test]
async fn a_memory_call_from_an_off_bot_is_refused_in_one_sentence() {
    let e = setup().await;
    let id = create(&e, with(blank("Quiet"), "memory_mode", json!("off"))).await;
    let (_, _, token) = turn(&e, &id).await;
    for (tool, args) in [
        ("memory_add", json!({"text": "Likes tea"})),
        ("memory_update", json!({"id": "x", "text": "Likes tea"})),
        ("memory_remove", json!({"id": "x"})),
        ("memory_search", json!({"query": "tea"})),
    ] {
        let (status, v) = rpc(&e, &token, json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": tool, "arguments": args}})).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        assert_eq!(v["result"]["content"][0]["text"], REFUSED, "{tool}: {v}");
        assert_eq!(v["result"]["isError"], true, "{tool}: {v}");
    }
    assert!(e.state.db.list_memories(&id).await.unwrap().is_empty(), "nothing saved");
}

/// One kwnt tool call of the bot's turn: its reply and whether it was refused.
async fn tool(e: &Env, token: &str, name: &str, args: Value) -> (String, bool) {
    let (status, v) = rpc(e, token, json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args}})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    (v["result"]["content"][0]["text"].as_str().unwrap_or_default().to_string(), v["result"]["isError"] == json!(true))
}

/// The bot's note as the Truth Ledger holds it (the setting left at its default, on): its fact id.
async fn note_fact(e: &Env) -> String {
    let (status, v) = call(e, "GET", "/api/facts", Value::Null).await;
    assert_eq!((status, v["setting"].as_str()), (StatusCode::OK, Some("on")), "the ledger's default: {v}");
    let fact = v["facts"].as_array().unwrap().iter().find(|f| f["statement"] == NOTE).unwrap_or_else(|| panic!("no fact for the note: {v}")).clone();
    assert_eq!(fact["scope"], "bot", "{fact}");
    fact["id"].as_str().unwrap().to_string()
}

/// Every note is also a fact of the Truth Ledger: its tools don't read an off bot's notes, by words,
/// by note id or by fact id, and do again once notes are on. A live turn obeys the switch too.
#[tokio::test]
async fn the_fact_tools_do_not_read_an_off_bots_notes() {
    let e = setup().await;
    let id = create(&e, blank("Quiet")).await;
    save_note(&e, &id).await;
    let fact = note_fact(&e).await;
    let note = e.state.db.list_memories(&id).await.unwrap()[0].id.clone();
    let (_, _, token) = turn(&e, &id).await;

    for mode in ["on", "off", "on"] {
        set_mode(&e, &id, "Quiet", mode).await;
        let shown = mode == "on";
        let (found, _) = tool(&e, &token, "fact_search", json!({"q": "oat milk"})).await;
        assert_eq!(found.contains(NOTE), shown, "{mode}: fact_search: {found}");
        for by in [&note, &fact] {
            let (got, err) = tool(&e, &token, "fact_get", json!({"id": by})).await;
            assert_eq!((got.contains(NOTE), err), (shown, !shown), "{mode}: fact_get {by}: {got}");
        }
    }
}

/// `fact_propose` with scope `bot` saves a note, and so does one whose scope is missing, null, empty
/// or not text: all are refused for an off bot, with nothing saved.
#[tokio::test]
async fn fact_propose_saves_no_note_for_an_off_bot() {
    let e = setup().await;
    let id = create(&e, with(blank("Quiet"), "memory_mode", json!("off"))).await;
    let (_, _, token) = turn(&e, &id).await;
    let said = "Likes tea in the morning";
    let mut calls = vec![json!({"statement": said})];
    calls.extend([Value::Null, json!(""), json!("  "), json!(7), json!("bot"), json!(" bot ")].map(|s| json!({"statement": said, "scope": s})));
    for args in calls {
        let (text, err) = tool(&e, &token, "fact_propose", args.clone()).await;
        assert_eq!((text.as_str(), err), (REFUSED, true), "{args}");
    }
    assert!(e.state.db.list_memories(&id).await.unwrap().is_empty(), "no note saved");
    let (_, facts) = call(&e, "GET", "/api/facts", Value::Null).await;
    assert!(!facts.to_string().contains(said), "no fact saved: {facts}");

    // Notes on again: a missing scope is a note, as before
    set_mode(&e, &id, "Quiet", "on").await;
    let (text, err) = tool(&e, &token, "fact_propose", json!({"statement": said})).await;
    assert!(!err && text.starts_with("Saved as note ["), "{text}");
}

/// Only the bot's notes go: what the person accepted for the space stays in an off bot's prompt, and
/// it can still propose a shared fact. The reply doesn't quote a note that conflicts with it.
#[tokio::test]
async fn an_off_bot_keeps_shared_facts_and_proposing_one_quotes_no_note() {
    let e = setup().await;
    let shared = "Payroll runs on Fridays";
    let (status, v) = call(&e, "POST", "/api/facts", json!({"statement": shared, "scope": "space"})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    for prompt_mode in ["standard", "lean"] {
        let name = format!("Shared{prompt_mode}");
        let id = create(&e, with(with(blank(&name), "prompt_mode", json!(prompt_mode)), "memory_mode", json!("off"))).await;
        save_note(&e, &id).await;
        let (prompt, _) = cli_turn(&e, &id).await;
        assert!(prompt.contains("[What your team knows]") && prompt.contains(shared), "{prompt_mode}: the space's fact stays:\n{prompt}");
        assert_no_memory(&prompt, prompt_mode);
    }

    let id = create(&e, with(blank("Quiet"), "memory_mode", json!("off"))).await;
    let note = "The server has 4 GB of RAM";
    let (status, v) = call(&e, "POST", &format!("/api/kwants/{id}/memories"), json!({"text": note})).await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
    let (_, _, token) = turn(&e, &id).await;
    let (text, err) = tool(&e, &token, "fact_propose", json!({"statement": "The server has 12 GB of RAM", "scope": "space"})).await;
    assert!(!err && text.starts_with("Proposed "), "{text}");
    assert!(!text.contains(note) && !text.contains("disagree"), "the reply quotes no note: {text}");

    // The tools it is offered don't speak of notes either
    let (_, v) = rpc(&e, &token, json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"})).await;
    let tools = v["result"]["tools"].as_array().unwrap();
    let propose = tools.iter().find(|t| t["name"] == "fact_propose").expect("fact_propose");
    assert_eq!(propose["inputSchema"]["properties"]["scope"]["enum"], json!(["team", "space"]), "{propose}");
    for t in tools.iter().filter(|t| ["fact_propose", "fact_get", "fact_search"].contains(&t["name"].as_str().unwrap())) {
        let d = t["description"].as_str().unwrap();
        assert!(!d.contains("your notes") && !d.contains("memory_add") && !d.contains("memory block"), "{d}");
    }
}

/// The nightly notes tidy leaves an off bot's notes exactly as they are.
#[tokio::test]
async fn the_notes_tidy_skips_an_off_bot() {
    let e = setup().await;
    let id = create(&e, with(blank("Quiet"), "memory_mode", json!("off"))).await;
    let skip = kwnt::server::memory_tidy::skip_reason(&e.state, &kwant(&e, &id).await).await;
    assert_eq!(skip.map(|s| s.code()), Some("notes_off"));
}

/// The setting on create and edit, a plain 400 for anything but the two names, missing → on.
#[tokio::test]
async fn the_setting_is_set_on_create_and_edit_and_a_bad_value_is_a_plain_400() {
    let e = setup().await;
    let plain = create(&e, blank("Plain")).await;
    assert_eq!(mode_of(&e, &plain).await, "on", "a new bot keeps notes");
    let quiet = create(&e, with(blank("Quiet"), "memory_mode", json!("off"))).await;
    assert_eq!(mode_of(&e, &quiet).await, "off");
    let null = create(&e, with(blank("Nully"), "memory_mode", Value::Null)).await;
    assert_eq!(mode_of(&e, &null).await, "on");

    for bad in [json!("Off"), json!("false"), json!(""), json!(false), json!(0), json!(["off"])] {
        let (status, v) = call(&e, "POST", "/api/kwants", with(blank("Bad"), "memory_mode", bad.clone())).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}: {v}");
        assert!(v.to_string().contains("memory_mode must be \\\"on\\\" or \\\"off\\\""), "{bad}: {v}");
        let (status, v) = call(&e, "PUT", &format!("/api/kwants/{plain}"), with(blank("Plain"), "memory_mode", bad.clone())).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}: {v}");
    }
    assert!(e.state.db.list_kwants(&SpaceId::default_space()).await.unwrap().iter().all(|k| k.name != "Bad"), "nothing created");
    assert_eq!(mode_of(&e, &plain).await, "on", "a refused edit changes nothing");

    set_mode(&e, &plain, "Plain", "off").await;
    // An edit that leaves it out keeps it
    let (status, v) = call(&e, "PUT", &format!("/api/kwants/{plain}"), with(blank("Plain"), "title", json!("Helper"))).await;
    assert_eq!((status, v["memory_mode"].as_str()), (StatusCode::OK, Some("off")), "{v}");
}

/// Export and import carry an off bot's setting; an on bot's bundle is unchanged.
#[tokio::test]
async fn export_and_import_keep_the_setting() {
    let e = setup().await;
    let quiet = create(&e, with(blank("Quiet"), "memory_mode", json!("off"))).await;
    let plain = create(&e, blank("Plain")).await;
    let (status, bundle) = call(&e, "GET", &format!("/api/kwants/{quiet}/export"), Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{bundle}");
    assert_eq!(bundle["bots"][0]["memory_mode"], "off", "{bundle}");
    let (_, plain_bundle) = call(&e, "GET", &format!("/api/kwants/{plain}/export"), Value::Null).await;
    assert!(plain_bundle["bots"][0].get("memory_mode").is_none(), "on is left out: {plain_bundle}");

    let (status, space) = call(&e, "POST", "/api/spaces", json!({"name": "Elsewhere"})).await;
    assert!(status.is_success(), "{space}");
    let sid = space["id"].as_str().unwrap();
    let preview = |bytes: Vec<u8>| {
        let e = &e;
        async move {
            let req = Request::builder()
                .method("POST")
                .uri(format!("/api/import/preview?space={sid}&filename=x.kwant.json"))
                .header("content-type", "application/octet-stream")
                .header("authorization", format!("Bearer {}", e.state.api_token.reveal()))
                .body(Body::from(bytes))
                .unwrap();
            let resp = e.app.clone().oneshot(req).await.unwrap();
            let status = resp.status();
            (status, serde_json::from_slice::<Value>(&to_bytes(resp.into_body(), usize::MAX).await.unwrap()).unwrap_or(Value::Null))
        }
    };
    let mut bad = bundle.clone();
    bad["bots"][0]["name"] = json!("Odd");
    bad["bots"][0]["memory_mode"] = json!("sometimes");
    let (status, p) = preview(bad.to_string().into_bytes()).await;
    assert_eq!(status, StatusCode::OK, "{p}");
    assert_eq!(p["can_apply"], false, "{p}");
    assert!(p.to_string().contains("Odd's memory_mode must be"), "the bad value is named: {p}");
    let (status, v) = call(&e, "POST", &format!("/api/import/apply?space={sid}"), json!({"bundle": bad, "skip": []})).await;
    assert_eq!((status, v["code"].as_str()), (StatusCode::BAD_REQUEST, Some("problems")), "{v}");

    let (status, p) = preview(bundle.to_string().into_bytes()).await;
    assert_eq!(status, StatusCode::OK, "{p}");
    let (status, applied) = call(&e, "POST", &format!("/api/import/apply?space={sid}"), json!({"bundle": p["bundle"], "skip": []})).await;
    assert_eq!(status, StatusCode::CREATED, "{applied}");
    let new_id = applied["import"]["created"]["kwants"][0]["id"].as_str().unwrap();
    assert_eq!(serde_json::to_value(kwant(&e, new_id).await).unwrap()["memory_mode"], "off");
}

/// A space move keeps the setting.
#[tokio::test]
async fn a_space_move_keeps_the_setting() {
    let (mac, server) = (setup().await, setup().await);
    let space = mac
        .state
        .db
        .create_space(&NewSpace { name: "Quiet studio".into(), icon: "box".into(), color: None, this_machine_enabled: true })
        .await
        .unwrap();
    let space = SpaceId::new(&space.id);
    let bot = |name: &str| NewKwant {
        name: name.into(),
        title: "Helper".into(),
        persona_prompt: String::new(),
        soul: String::new(),
        avatar_sprite: "fox".into(),
        driver_type: "api".into(),
        preferred_model: "auto".into(),
    };
    let quiet = mac.state.db.create_kwant(&space, &bot("Quiet")).await.unwrap();
    mac.state.db.create_kwant(&space, &bot("Plain")).await.unwrap();
    set_mode(&mac, &quiet.id, "Quiet", "off").await;

    let get = Request::builder()
        .method("GET")
        .uri(format!("/api/spaces/{}/move/archive", space.as_str()))
        .header("authorization", format!("Bearer {}", mac.state.api_token.reveal()))
        .body(Body::empty())
        .unwrap();
    let resp = mac.app.clone().oneshot(get).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let archive = to_bytes(resp.into_body(), usize::MAX).await.unwrap().to_vec();
    let put = Request::builder()
        .method("POST")
        .uri("/api/spaces/move/import")
        .header("content-type", "application/zip")
        .header("authorization", format!("Bearer {}", server.state.api_token.reveal()))
        .body(Body::from(archive))
        .unwrap();
    let resp = server.app.clone().oneshot(put).await.unwrap();
    let status = resp.status();
    let got: Value = serde_json::from_slice(&to_bytes(resp.into_body(), usize::MAX).await.unwrap()).unwrap_or(Value::Null);
    assert_eq!(status, StatusCode::CREATED, "{got}");
    let moved = server.state.db.list_kwants(&SpaceId::new(got["space_id"].as_str().unwrap())).await.unwrap();
    let mode = |name: &str| serde_json::to_value(moved.iter().find(|k| k.name == name).unwrap()).unwrap()["memory_mode"].clone();
    assert_eq!(mode("Quiet"), "off");
    assert_eq!(mode("Plain"), "on");
}

/// A stored value other than "off" reads as on, and a database from before the column gets "on"
/// from the additive migration: no bot loses its notes on upgrade.
#[tokio::test]
async fn an_unknown_stored_value_and_a_row_from_before_the_column_read_as_on() {
    let e = setup().await;
    let id = create(&e, with(blank("Odd"), "memory_mode", json!("off"))).await;
    let url = format!("sqlite://{}", e.tmp.path().join("kwnt.db").display());
    let pool = sqlx::SqlitePool::connect(&url).await.unwrap();
    sqlx::query("UPDATE kwants SET memory_mode = 'sometimes' WHERE id = ?").bind(&id).execute(&pool).await.unwrap();
    assert_eq!(mode_of(&e, &id).await, "on", "an unknown stored value is on");

    sqlx::query("ALTER TABLE kwants DROP COLUMN memory_mode").execute(&pool).await.unwrap();
    pool.close().await;
    let reopened = Database::init(e.tmp.path()).await.unwrap();
    let k = reopened.get_kwant(&id).await.unwrap().unwrap();
    assert_eq!(serde_json::to_value(&k).unwrap()["memory_mode"], "on");
}

/// The bot tools set it with their Undo card, and refuse a bad value.
#[tokio::test]
async fn bot_tools_set_the_setting_and_the_person_undoes_it() {
    let e = setup().await;
    let me = e.state.db.list_kwants(&SpaceId::default_space()).await.unwrap()[0].clone();
    let origin = TurnOrigin { direct_kwant_id: Some(me.id.clone()), ..Default::default() };
    let scope = SelfScope { kwant_id: me.id.clone(), kwant_name: me.name.clone(), origin: Some(origin), turn_id: Some("t-notes".into()), ..Default::default() };
    let token = mcp_runtime::prepare_turn_with_self(&e.state, &me, Some("t-notes".into()), None, Some(scope)).await.unwrap().1;
    let as_bot = |name: &'static str, args: Value| {
        let (e, token) = (&e, token.clone());
        async move {
            let (_, v) = rpc(e, &token, json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args}})).await;
            (v["result"]["content"][0]["text"].as_str().unwrap_or("").to_string(), v["result"]["isError"].as_bool().unwrap_or(false))
        }
    };
    let find = |name: &'static str| {
        let e = &e;
        async move { e.state.db.list_kwants(&SpaceId::default_space()).await.unwrap().into_iter().find(|k| k.name == name) }
    };

    let (text, err) = as_bot("bot_create", json!({"requested_by_person": true, "name": "Odd", "title": "x", "instructions": "x", "memory_mode": "sometimes"})).await;
    assert!(err && text.contains("memory_mode must be"), "{text}");
    assert!(find("Odd").await.is_none(), "nothing was created");

    let (text, err) = as_bot("bot_create", json!({"requested_by_person": true, "name": "Quiet", "title": "Helper", "instructions": "You help.", "memory_mode": "off"})).await;
    assert!(!err, "{text}");
    let quiet = find("Quiet").await.expect("Quiet");
    assert_eq!(mode_of(&e, &quiet.id).await, "off");

    let (text, err) = as_bot("bot_update", json!({"bot": "Quiet", "memory_mode": true})).await;
    assert!(err && text.contains("memory_mode must be"), "{text}");
    let (text, err) = as_bot("bot_update", json!({"bot": "Quiet", "memory_mode": "on"})).await;
    assert!(!err && text.contains("memory_mode"), "{text}");
    assert_eq!(mode_of(&e, &quiet.id).await, "on");

    let (status, list) = call(&e, "GET", "/api/bot-actions", Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{list}");
    let update = list.as_array().unwrap()[0].clone();
    assert_eq!(update["action"], "bot_update", "{update}");
    let (status, v) = call(&e, "POST", &format!("/api/bot-actions/{}/undo", update["id"].as_str().unwrap()), Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(mode_of(&e, &quiet.id).await, "off", "Undo puts the setting back");
}
