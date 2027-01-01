//! prompt-blocks-scoped (#2055 point 3): a bot's `browser_mode`, "on" (default, today's behaviour)
//! or "off". An off bot's turn has no `[Bot Browser]` block, no browser speed rule, no `browser_*`
//! tools and no `request_human_step`, on a CLI engine and on an API engine, in both prompt modes; a
//! browser call that still arrives (its tools, or its own browser API) is refused in one plain
//! sentence. The `[Pocket apps]` note is left out of a turn whose tools leave the Pocket tools out.
//!
//! This file uses only APIs that exist on main plus the new setting, so it is also the red proof:
//! on main the setting is ignored and these tests fail on it.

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
    drivers::{ApiDriver, BrowserAccess, Driver, TurnInput},
    router::LayaRouter,
    server::{
        continuity::{self, prompt_block, SelfScope, TurnOrigin},
        create_router, mcp_runtime, AppState,
    },
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use tempfile::{tempdir, TempDir};
use tower::ServiceExt;

/// kwnt's browser tools a turn with its own browser is offered.
const BROWSER_TOOLS: [&str; 6] = ["browser_open", "browser_page", "browser_act", "browser_screenshot", "browser_cite", "browser_upload"];
const REFUSED: &str = "The browser is off for this bot.";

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
    bot["browser_mode"].as_str().unwrap_or("<missing>").to_string()
}

async fn set_mode(e: &Env, id: &str, name: &str, mode: &str) {
    let (status, v) = call(e, "PUT", &format!("/api/kwants/{id}"), with(blank(name), "browser_mode", json!(mode))).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["browser_mode"], mode, "{v}");
}

/// The turn's tools context and its kwnt_tools token, as a live turn prepares them.
async fn turn(e: &Env, id: &str) -> (Kwant, kwnt::mcp::McpTurnContext, String) {
    let k = kwant(e, id).await;
    let turn_id = format!("t-{}", uuid::Uuid::new_v4());
    // A turn with its own browser (the bot's sandbox), as a chat turn that shows the panel has
    let scope = SelfScope {
        kwant_id: k.id.clone(),
        kwant_name: k.name.clone(),
        turn_id: Some(turn_id.clone()),
        sandbox_target: Some(k.id.clone()),
        ..Default::default()
    };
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
        browser_api_url: Some("http://127.0.0.1:7878/api/sandbox/sbx/bot/k".into()),
        thread_id: "t1".into(),
        kwant: k,
        prompt: "open example.com and tell me the title".into(),
        history: vec![],
        model_override: None,
        model: None,
        effort_level: None,
        team_context: None,
        workspace_dir: None,
        sandbox_id: Some("sbx".into()),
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


fn listed(tools: &[String], name: &str) -> bool {
    tools.iter().any(|n| n == name)
}

fn assert_no_browser(prompt: &str, what: &str) {
    for gone in ["[Bot Browser]", "[Browser speed]", "browser_open", "browser_act", "curl -sS", "request_human_step"] {
        assert!(!prompt.contains(gone), "{what} still has {gone}:\n{prompt}");
    }
    assert_eq!(prompt.matches("[Browser off]").count(), 1, "{what}: one short note:\n{prompt}");
}

/// Done-when: on a CLI engine an off bot's prompt has no browser block and its tools no browser
/// tool; on again, both are back. Both prompt modes; only the browser goes.
#[tokio::test]
async fn a_browser_off_bot_has_no_browser_block_and_no_browser_tools_on_a_cli_engine() {
    let e = setup().await;
    for prompt_mode in ["standard", "lean"] {
        let name = format!("Offline{prompt_mode}");
        let id = create(&e, with(blank(&name), "prompt_mode", json!(prompt_mode))).await;
        let (prompt, tools) = cli_turn(&e, &id).await;
        assert!(prompt.contains("[Bot Browser]") && !prompt.contains("[Browser off]"), "{prompt_mode}: on keeps the block:\n{prompt}");
        for t in BROWSER_TOOLS {
            assert!(listed(&tools, t), "{prompt_mode}: on lists {t}: {tools:?}");
        }
        let on_len = prompt.len();

        set_mode(&e, &id, &name, "off").await;
        let (prompt, tools) = cli_turn(&e, &id).await;
        assert_no_browser(&prompt, prompt_mode);
        assert!(prompt.len() < on_len, "{prompt_mode}: shorter ({} vs {on_len})", prompt.len());
        for t in BROWSER_TOOLS.iter().copied().chain(["request_human_step"]) {
            assert!(!listed(&tools, t), "{prompt_mode}: off still lists {t}: {tools:?}");
        }
        for kept in ["memory_add", "routine_create", "search_history"] {
            assert!(listed(&tools, kept), "only the browser goes, {kept}: {tools:?}");
        }
        assert!(prompt.contains("[Who you are]"), "{prompt_mode}: the rest stays");
        assert_eq!(kwant(&e, &id).await.prompt_mode.as_str(), prompt_mode, "orthogonal to prompt_mode");

        // A turn without kwnt's tools (curl through the shell) gets no browser API either
        let (k, ctx, _) = turn(&e, &id).await;
        let continuity = prompt_block(&e.state, &k, None, None, true).await;
        let shell = TurnInput { mcp: None, ..turn_input(k, ctx, continuity) }.format_system_prompt_with(BrowserAccess::Shell);
        assert_no_browser(&shell, "shell");

        set_mode(&e, &id, &name, "on").await;
        let (prompt, tools) = cli_turn(&e, &id).await;
        assert!(prompt.contains("[Bot Browser]"), "{prompt_mode}: on again");
        assert!(listed(&tools, "browser_open"), "{tools:?}");
    }
}

/// Done-when: on an API engine (a real turn, kwnt's tools over HTTP) an off bot is sent no browser
/// tool, upfront or in the deferred list, and no browser block.
#[tokio::test]
async fn a_browser_off_bot_has_no_browser_block_and_no_browser_tools_on_an_api_engine() {
    let e = setup().await;
    for prompt_mode in ["standard", "lean"] {
        let name = format!("Api{prompt_mode}");
        let id = create(&e, with(blank(&name), "prompt_mode", json!(prompt_mode))).await;
        let (system, tools) = api_turn(&e, &id).await;
        assert!(tools.contains("browser_open"), "{prompt_mode}: on offers browser_open: {tools}");

        set_mode(&e, &id, &name, "off").await;
        let (system_off, tools) = api_turn(&e, &id).await;
        assert!(!system_off.contains("[Bot Browser]") && system_off.contains("[Browser off]"), "{prompt_mode}:\n{system_off}");
        assert!(system_off.len() < system.len(), "{prompt_mode}: shorter");
        for t in BROWSER_TOOLS.iter().copied().chain(["request_human_step"]) {
            assert!(!tools.contains(t), "{prompt_mode}: off still sends {t}: {tools}");
        }
        assert!(tools.contains("routine_create"), "only the browser goes: {tools}");
    }
}

/// A browser call that still arrives (an old transcript, a raw MCP client) is refused in one plain
/// sentence before it reaches the browser.
#[tokio::test]
async fn a_browser_call_from_an_off_bot_is_refused_in_one_sentence() {
    let e = setup().await;
    let id = create(&e, with(blank("Offline"), "browser_mode", json!("off"))).await;
    let (_, _, token) = turn(&e, &id).await;
    for (tool, args) in [
        ("browser_open", json!({"url": "http://127.0.0.1:1/"})),
        ("browser_page", json!({})),
        ("browser_act", json!({"action": "click", "ref": 1})),
        ("browser_screenshot", json!({})),
        ("browser_cite", json!({"text": "hello"})),
        ("browser_upload", json!({"files": ["downloads/x.txt"]})),
        ("request_human_step", json!({"instruction": "Sign in", "kind": "sign_in"})),
    ] {
        let (status, v) = rpc(&e, &token, json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": tool, "arguments": args}})).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        assert_eq!(v["result"]["content"][0]["text"], REFUSED, "{tool}: {v}");
        assert_eq!(v["result"]["isError"], true, "{tool}: {v}");
    }
}

/// The bot's own browser API (what a shell turn curls) refuses an off bot with a plain 403 on every
/// route, with and without a chat, before any browser starts.
#[tokio::test]
async fn the_bot_browser_api_refuses_an_off_bot() {
    let e = setup().await;
    let id = create(&e, with(blank("Offline"), "browser_mode", json!("off"))).await;
    for base in [format!("/api/sandbox/{id}/bot/{id}"), format!("/api/sandbox/{id}/bot/{id}/chat/c1")] {
        for (method, path, body) in [
            ("POST", "navigate", json!({"url": "http://127.0.0.1:1/"})),
            ("GET", "page", Value::Null),
            ("POST", "act", json!({"action": "click", "ref": 1})),
            ("POST", "cite", json!({"text": "hello"})),
        ] {
            let (status, v) = call(&e, method, &format!("{base}/{path}"), body).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{base}/{path}: {v}");
            assert_eq!(v["error"], REFUSED, "{base}/{path}: {v}");
        }
    }
}

/// `[Pocket apps]` is only for a turn that can call the Pocket tools: a fresh-eyes review and a
/// watch check (whose tool lists leave them out) don't get it; every other turn still does.
#[tokio::test]
async fn the_pocket_note_is_left_out_where_the_pocket_tools_are() {
    let e = setup().await;
    let id = create(&e, blank("Pockets")).await;
    let k = kwant(&e, &id).await;
    let with_note = continuity::prompt_block_memories(&e.state, &k, None, None, true, false, "", true, true, false).await;
    assert!(with_note.contains("[Pocket apps]"), "pocket apps are on by default:\n{with_note}");
    let without = continuity::prompt_block_memories(&e.state, &k, None, None, true, false, "", true, false, false).await;
    assert!(!without.contains("[Pocket apps]"), "{without}");
    assert!(prompt_block(&e.state, &k, None, None, true).await.contains("[Pocket apps]"), "a plain turn keeps it");
    // The turn route passes false for exactly these two kinds of turn
    let routes = include_str!("../src/server/routes.rs");
    assert!(
        routes.contains("!opts.fresh_eyes && opts.purpose.as_deref() != Some(super::missions::watch::PURPOSE)"),
        "fresh-eyes and watch turns leave the note out"
    );
}

/// The setting on create and edit, a plain 400 for anything but the two names, missing → on.
#[tokio::test]
async fn the_setting_is_set_on_create_and_edit_and_a_bad_value_is_a_plain_400() {
    let e = setup().await;
    let plain = create(&e, blank("Plain")).await;
    assert_eq!(mode_of(&e, &plain).await, "on", "a new bot has its browser");
    let offline = create(&e, with(blank("Offline"), "browser_mode", json!("off"))).await;
    assert_eq!(mode_of(&e, &offline).await, "off");
    let null = create(&e, with(blank("Nully"), "browser_mode", Value::Null)).await;
    assert_eq!(mode_of(&e, &null).await, "on");

    for bad in [json!("Off"), json!("false"), json!(""), json!(false), json!(0), json!(["off"])] {
        let (status, v) = call(&e, "POST", "/api/kwants", with(blank("Bad"), "browser_mode", bad.clone())).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}: {v}");
        assert!(v.to_string().contains("browser_mode must be \\\"on\\\" or \\\"off\\\""), "{bad}: {v}");
        let (status, v) = call(&e, "PUT", &format!("/api/kwants/{plain}"), with(blank("Plain"), "browser_mode", bad.clone())).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}: {v}");
    }
    assert!(e.state.db.list_kwants(&SpaceId::default_space()).await.unwrap().iter().all(|k| k.name != "Bad"), "nothing created");
    assert_eq!(mode_of(&e, &plain).await, "on", "a refused edit changes nothing");

    set_mode(&e, &plain, "Plain", "off").await;
    // An edit that leaves it out keeps it
    let (status, v) = call(&e, "PUT", &format!("/api/kwants/{plain}"), with(blank("Plain"), "title", json!("Helper"))).await;
    assert_eq!((status, v["browser_mode"].as_str()), (StatusCode::OK, Some("off")), "{v}");
    // Independent of the notes setting
    let (status, v) = call(&e, "PUT", &format!("/api/kwants/{plain}"), with(blank("Plain"), "memory_mode", json!("off"))).await;
    assert_eq!((status, v["browser_mode"].as_str(), v["memory_mode"].as_str()), (StatusCode::OK, Some("off"), Some("off")), "{v}");
}

/// Export and import carry an off bot's setting; an on bot's bundle is unchanged.
#[tokio::test]
async fn export_and_import_keep_the_setting() {
    let e = setup().await;
    let offline = create(&e, with(blank("Offline"), "browser_mode", json!("off"))).await;
    let plain = create(&e, blank("Plain")).await;
    let (status, bundle) = call(&e, "GET", &format!("/api/kwants/{offline}/export"), Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{bundle}");
    assert_eq!(bundle["bots"][0]["browser_mode"], "off", "{bundle}");
    let (_, plain_bundle) = call(&e, "GET", &format!("/api/kwants/{plain}/export"), Value::Null).await;
    assert!(plain_bundle["bots"][0].get("browser_mode").is_none(), "on is left out: {plain_bundle}");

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
    bad["bots"][0]["browser_mode"] = json!("sometimes");
    let (status, p) = preview(bad.to_string().into_bytes()).await;
    assert_eq!(status, StatusCode::OK, "{p}");
    assert_eq!(p["can_apply"], false, "{p}");
    assert!(p.to_string().contains("Odd's browser_mode must be"), "the bad value is named: {p}");

    let (status, p) = preview(bundle.to_string().into_bytes()).await;
    assert_eq!(status, StatusCode::OK, "{p}");
    let (status, applied) = call(&e, "POST", &format!("/api/import/apply?space={sid}"), json!({"bundle": p["bundle"], "skip": []})).await;
    assert_eq!(status, StatusCode::CREATED, "{applied}");
    let new_id = applied["import"]["created"]["kwants"][0]["id"].as_str().unwrap();
    assert_eq!(serde_json::to_value(kwant(&e, new_id).await).unwrap()["browser_mode"], "off");
}

/// A space move keeps the setting.
#[tokio::test]
async fn a_space_move_keeps_the_setting() {
    let (mac, server) = (setup().await, setup().await);
    let space = mac
        .state
        .db
        .create_space(&NewSpace { name: "Offline studio".into(), icon: "box".into(), color: None, this_machine_enabled: true })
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
    let offline = mac.state.db.create_kwant(&space, &bot("Offline")).await.unwrap();
    mac.state.db.create_kwant(&space, &bot("Plain")).await.unwrap();
    set_mode(&mac, &offline.id, "Offline", "off").await;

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
    let mode = |name: &str| serde_json::to_value(moved.iter().find(|k| k.name == name).unwrap()).unwrap()["browser_mode"].clone();
    assert_eq!(mode("Offline"), "off");
    assert_eq!(mode("Plain"), "on");
}

/// A stored value other than "off" reads as on, and a database from before the column gets "on"
/// from the additive migration: no bot loses its browser on upgrade.
#[tokio::test]
async fn an_unknown_stored_value_and_a_row_from_before_the_column_read_as_on() {
    let e = setup().await;
    let id = create(&e, with(blank("Odd"), "browser_mode", json!("off"))).await;
    let url = format!("sqlite://{}", e.tmp.path().join("kwnt.db").display());
    let pool = sqlx::SqlitePool::connect(&url).await.unwrap();
    sqlx::query("UPDATE kwants SET browser_mode = 'sometimes' WHERE id = ?").bind(&id).execute(&pool).await.unwrap();
    assert_eq!(mode_of(&e, &id).await, "on", "an unknown stored value is on");

    sqlx::query("ALTER TABLE kwants DROP COLUMN browser_mode").execute(&pool).await.unwrap();
    pool.close().await;
    let reopened = Database::init(e.tmp.path()).await.unwrap();
    let k = reopened.get_kwant(&id).await.unwrap().unwrap();
    assert_eq!(serde_json::to_value(&k).unwrap()["browser_mode"], "on");
}

/// The bot tools set it with their Undo card, and refuse a bad value.
#[tokio::test]
async fn bot_tools_set_the_setting_and_the_person_undoes_it() {
    let e = setup().await;
    let me = e.state.db.list_kwants(&SpaceId::default_space()).await.unwrap()[0].clone();
    let origin = TurnOrigin { direct_kwant_id: Some(me.id.clone()), ..Default::default() };
    let scope = SelfScope { kwant_id: me.id.clone(), kwant_name: me.name.clone(), origin: Some(origin), turn_id: Some("t-browser".into()), ..Default::default() };
    let token = mcp_runtime::prepare_turn_with_self(&e.state, &me, Some("t-browser".into()), None, Some(scope)).await.unwrap().1;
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

    let (text, err) = as_bot("bot_create", json!({"requested_by_person": true, "name": "Odd", "title": "x", "instructions": "x", "browser_mode": "sometimes"})).await;
    assert!(err && text.contains("browser_mode must be"), "{text}");
    assert!(find("Odd").await.is_none(), "nothing was created");

    let (text, err) = as_bot("bot_create", json!({"requested_by_person": true, "name": "Offline", "title": "Helper", "instructions": "You help.", "browser_mode": "off"})).await;
    assert!(!err, "{text}");
    let offline = find("Offline").await.expect("Offline");
    assert_eq!(mode_of(&e, &offline.id).await, "off");

    let (text, err) = as_bot("bot_update", json!({"bot": "Offline", "browser_mode": true})).await;
    assert!(err && text.contains("browser_mode must be"), "{text}");
    let (text, err) = as_bot("bot_update", json!({"bot": "Offline", "browser_mode": "on"})).await;
    assert!(!err && text.contains("browser_mode"), "{text}");
    assert_eq!(mode_of(&e, &offline.id).await, "on");

    let (status, list) = call(&e, "GET", "/api/bot-actions", Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{list}");
    let update = list.as_array().unwrap()[0].clone();
    assert_eq!(update["action"], "bot_update", "{update}");
    let (status, v) = call(&e, "POST", &format!("/api/bot-actions/{}/undo", update["id"].as_str().unwrap()), Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(mode_of(&e, &offline.id).await, "off", "Undo puts the setting back");
}
