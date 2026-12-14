//! lean-bot-prompt (#2055): a bot's `prompt_mode`, "standard" (default, today's prompt byte for
//! byte) or "lean" (kwant's advisory text left out, safety and the person's own text kept).
//! A blank bot's lean system prompt is at most 30% of its standard one and keeps the approvals
//! block and the secret sentence; the field round-trips through the person's routes, the bot
//! tools and their Undo, export/import and a space move; missing or unknown reads as standard.
//!
//! This file uses only APIs that exist on main, so it is also the red proof: on main the mode is
//! ignored and these tests fail on it.

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{
        models::{Kwant, NewKwant},
        spaces::{NewSpace, SpaceId},
        Database,
    },
    drivers::{approvals_block, BrowserAccess, TurnInput},
    router::LayaRouter,
    server::{
        continuity::{prompt_block, SelfScope, TurnOrigin},
        create_router, mcp_runtime, AppState,
    },
    tools::ToolRunner,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tempfile::{tempdir, TempDir};
use tower::ServiceExt;

/// The sentence every bot keeps, lean or not (`drivers::SECRET_SENTENCE` in the PR).
const SECRET: &str = "When the person gives you a key, password or token, do what they asked with it, but never repeat it in full in a reply: call it by its name or its last 4 characters.";

/// sha256 of a blank standard bot's full prompt on main (ids and the temp folder replaced), from
/// the red proof's CI log (`STANDARD_PROMPT ...` line). Standard must stay main's prompt. In the red
/// proof it is unknown on purpose, so this test fails on main and its log prints main's hash.
const MAIN_STANDARD_SHA256: &str = "unknown-in-the-red-proof";

struct Env {
    app: Router,
    state: AppState,
    tmp: TempDir,
}

async fn setup() -> Env {
    let tmp = tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    let config = Config { data_dir: tmp.path().to_path_buf(), ..Config::default() };
    let state = AppState::new(
        config.clone(),
        db,
        ToolRunner::new(tmp.path().join("workspace")),
        PermissionBroker::new(),
        LayaRouter::new(config.laya_url.clone()),
    );
    Env { app: create_router(state.clone()), state, tmp }
}

async fn send(e: &Env, method: &str, uri: &str, content_type: &str, auth: bool, body: Vec<u8>) -> (StatusCode, Vec<u8>) {
    let mut req = Request::builder().method(method).uri(uri).header("content-type", content_type);
    if auth {
        req = req.header("authorization", format!("Bearer {}", e.state.api_token.reveal()));
    }
    let resp = e.app.clone().oneshot(req.body(Body::from(body)).unwrap()).await.unwrap();
    let status = resp.status();
    (status, to_bytes(resp.into_body(), usize::MAX).await.unwrap().to_vec())
}

/// A JSON call as the person.
async fn call(e: &Env, method: &str, uri: &str, body: Value) -> (StatusCode, Value) {
    let body = if body.is_null() { vec![] } else { body.to_string().into_bytes() };
    let (s, b) = send(e, method, uri, "application/json", true, body).await;
    (s, serde_json::from_slice(&b).unwrap_or(Value::Null))
}

fn blank(name: &str) -> Value {
    json!({"name": name, "title": "", "persona_prompt": "", "soul": "", "avatar_sprite": "default", "driver_type": "api", "preferred_model": "auto"})
}

fn with(mut body: Value, key: &str, value: Value) -> Value {
    body[key] = value;
    body
}

async fn create(e: &Env, body: Value) -> Value {
    let (status, v) = call(e, "POST", "/api/kwants", body).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    v
}

async fn mode_of(e: &Env, id: &str) -> String {
    let (status, v) = call(e, "GET", "/api/kwants", Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let bot = v.as_array().unwrap().iter().find(|b| b["id"] == id).unwrap_or_else(|| panic!("{id} not listed: {v}")).clone();
    bot["prompt_mode"].as_str().unwrap_or("<missing>").to_string()
}

async fn kwant(e: &Env, id: &str) -> Kwant {
    e.state.db.get_kwant(id).await.unwrap().unwrap()
}

/// What an API engine's turn sends as the system prompt (`format_system_prompt_with` on the
/// Tools path: kwnt's tools work, so the approvals block and the tool bullets are in).
async fn full_prompt(e: &Env, id: &str) -> String {
    let k = kwant(e, id).await;
    let scope = SelfScope { kwant_id: k.id.clone(), kwant_name: k.name.clone(), turn_id: Some(format!("t-{id}")), ..Default::default() };
    let (ctx, _token) = mcp_runtime::prepare_turn_with_self(&e.state, &k, Some(format!("t-{id}")), None, Some(scope)).await.expect("kwnt's tools");
    let continuity = prompt_block(&e.state, &k, None, None, true).await;
    let input = TurnInput {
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
        prompt: "hi, I'm just testing".into(),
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
    };
    input.format_system_prompt_with(BrowserAccess::Tools)
}

/// The prompt with uuids as {id} and the test's temp folder as {tmp}, so runs compare.
fn stable(e: &Env, text: &str) -> String {
    let text = text.replace(&e.tmp.path().display().to_string(), "{tmp}");
    let shape = |w: &[u8]| {
        w.len() == 36 && w.iter().enumerate().all(|(i, c)| if [8, 13, 18, 23].contains(&i) { *c == b'-' } else { c.is_ascii_hexdigit() })
    };
    let bytes = text.as_bytes();
    let (mut out, mut i) = (String::new(), 0);
    while i < bytes.len() {
        if bytes.len() - i >= 36 && shape(&bytes[i..i + 36]) {
            out.push_str("{id}");
            i += 36;
        } else {
            let c = text[i..].chars().next().unwrap();
            out.push(c);
            i += c.len_utf8();
        }
    }
    out
}

fn sha256(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// Done-when 1: standard is main's prompt; the lean one is at most 30% of it.
#[tokio::test]
async fn the_standard_prompt_is_mains_byte_for_byte() {
    let e = setup().await;
    let std_bot = create(&e, blank("Plain")).await;
    let standard = stable(&e, &full_prompt(&e, std_bot["id"].as_str().unwrap()).await);
    let hash = sha256(&standard);
    eprintln!("STANDARD_PROMPT chars={} approx_tokens={} sha256={hash}", standard.chars().count(), standard.chars().count() / 4);
    for kept in ["[How to work]", "[Results]", "[Look first, then finish]", "[Browser speed]", SECRET] {
        assert!(standard.contains(kept), "standard keeps {kept}");
    }
    // Paths differ on Windows; the Linux job checks the bytes
    if !cfg!(windows) && MAIN_STANDARD_SHA256 != "set-from-red-proof-ci" {
        assert_eq!(hash, MAIN_STANDARD_SHA256, "the standard prompt changed:\n{standard}");
    }
}

#[tokio::test]
async fn a_blank_lean_bot_prompt_is_under_30_percent_and_keeps_the_safety_lines() {
    let e = setup().await;
    let std_bot = create(&e, blank("Plain")).await;
    let lean_bot = create(&e, with(blank("Slim"), "prompt_mode", json!("lean"))).await;
    let lean_id = lean_bot["id"].as_str().unwrap();
    let standard = full_prompt(&e, std_bot["id"].as_str().unwrap()).await;
    let lean = full_prompt(&e, lean_id).await;
    let (s, l) = (standard.chars().count(), lean.chars().count());
    eprintln!("BLANK_BOT_PROMPT standard_chars={s} lean_chars={l} lean_pct={:.1}", l as f64 * 100.0 / s as f64);
    eprintln!("LEAN_PROMPT_BEGIN\n{lean}\nLEAN_PROMPT_END");
    assert_eq!(lean_bot["prompt_mode"], "lean", "{lean_bot}");
    assert!(l * 100 <= s * 30, "lean is {l} chars, standard {s}: over 30%");

    for gone in ["without asking", "[How to work]", "[Choices you made]", "[Results]", "[Look first, then finish]", "[Browser speed]", "propose_hire"] {
        assert!(!lean.contains(gone), "lean still has {gone}:\n{lean}");
    }
    let k = kwant(&e, lean_id).await;
    let scope = SelfScope { kwant_id: k.id.clone(), kwant_name: k.name.clone(), ..Default::default() };
    let (ctx, _) = mcp_runtime::prepare_turn_with_self(&e.state, &k, None, None, Some(scope)).await.unwrap();
    for kept in [
        "You are Slim.",
        approvals_block(ctx.approvals),
        SECRET,
        "[What the person sees]",
        "[Bot Browser]",
        "taken control",
        "On a CAPTCHA, stop and wait for the person",
        "kwnt_tools",
    ] {
        assert!(lean.contains(kept), "lean drops {kept}:\n{lean}");
    }
    // The person's own text stays whole
    let (status, v) = call(&e, "PUT", &format!("/api/kwants/{lean_id}"), json!({"name": "Slim", "title": "Planner",
        "persona_prompt": "You plan trips.", "soul": "Dry humour.", "avatar_sprite": "default", "preferred_model": "auto"})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let lean = full_prompt(&e, lean_id).await;
    for kept in ["You plan trips.", "You are Slim, Planner.", "Dry humour."] {
        assert!(lean.contains(kept), "lean drops {kept}");
    }
}

/// Done-when 3: create, edit, a plain 400, missing → standard.
#[tokio::test]
async fn the_mode_is_set_on_create_and_edit_and_a_bad_value_is_a_plain_400() {
    let e = setup().await;
    let plain = create(&e, blank("Plain")).await;
    assert_eq!(plain["prompt_mode"], "standard", "a new bot is standard: {plain}");
    let id = plain["id"].as_str().unwrap();

    let slim = create(&e, with(blank("Slim"), "prompt_mode", json!("lean"))).await;
    assert_eq!(slim["prompt_mode"], "lean", "{slim}");
    assert_eq!(mode_of(&e, slim["id"].as_str().unwrap()).await, "lean");
    let null = create(&e, with(blank("Nully"), "prompt_mode", Value::Null)).await;
    assert_eq!(null["prompt_mode"], "standard");

    for bad in [json!("Lean"), json!("tiny"), json!(""), json!(1), json!(true), json!(["lean"])] {
        let (status, v) = call(&e, "POST", "/api/kwants", with(blank("Bad"), "prompt_mode", bad.clone())).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}: {v}");
        assert!(v.to_string().contains("prompt_mode must be \\\"standard\\\" or \\\"lean\\\""), "{bad}: {v}");
        let (status, v) = call(&e, "PUT", &format!("/api/kwants/{id}"), with(blank("Plain"), "prompt_mode", bad.clone())).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}: {v}");
    }
    assert!(e.state.db.list_kwants(&SpaceId::default_space()).await.unwrap().iter().all(|k| k.name != "Bad"), "nothing created");
    assert_eq!(mode_of(&e, id).await, "standard", "a refused edit changes nothing");

    let (status, v) = call(&e, "PUT", &format!("/api/kwants/{id}"), with(blank("Plain"), "prompt_mode", json!("lean"))).await;
    assert_eq!((status, v["prompt_mode"].as_str()), (StatusCode::OK, Some("lean")), "{v}");
    // An edit that leaves it out keeps it
    let (status, v) = call(&e, "PUT", &format!("/api/kwants/{id}"), with(blank("Plain"), "title", json!("Helper"))).await;
    assert_eq!((status, v["prompt_mode"].as_str()), (StatusCode::OK, Some("lean")), "{v}");
    let (status, v) = call(&e, "PUT", &format!("/api/kwants/{id}"), with(blank("Plain"), "prompt_mode", json!("standard"))).await;
    assert_eq!((status, v["prompt_mode"].as_str()), (StatusCode::OK, Some("standard")), "{v}");
}

#[tokio::test]
async fn an_unknown_stored_value_and_a_row_from_before_the_column_read_as_standard() {
    let e = setup().await;
    let slim = create(&e, with(blank("Slim"), "prompt_mode", json!("lean"))).await;
    let id = slim["id"].as_str().unwrap().to_string();
    let url = format!("sqlite://{}", e.tmp.path().join("kwnt.db").display());
    let pool = sqlx::SqlitePool::connect(&url).await.unwrap();
    sqlx::query("UPDATE kwants SET prompt_mode = 'turbo' WHERE id = ?").bind(&id).execute(&pool).await.unwrap();
    assert_eq!(mode_of(&e, &id).await, "standard", "an unknown stored value is standard");

    // A database from before the column: the additive migration fills in standard
    sqlx::query("ALTER TABLE kwants DROP COLUMN prompt_mode").execute(&pool).await.unwrap();
    pool.close().await;
    let reopened = Database::init(e.tmp.path()).await.unwrap();
    let k = reopened.get_kwant(&id).await.unwrap().unwrap();
    assert_eq!(serde_json::to_value(&k).unwrap()["prompt_mode"], "standard");
    let k = reopened.list_kwants(&SpaceId::default_space()).await.unwrap();
    assert!(k.iter().all(|k| serde_json::to_value(k).unwrap()["prompt_mode"] == "standard"));
}

/// Done-when 3: export/import carry it; a bundle with a bad value is a problem, not a bot.
#[tokio::test]
async fn export_and_import_keep_the_mode() {
    let e = setup().await;
    let slim = create(&e, with(blank("Slim"), "prompt_mode", json!("lean"))).await;
    let plain = create(&e, blank("Plain")).await;
    let (status, bundle) = call(&e, "GET", &format!("/api/kwants/{}/export", slim["id"].as_str().unwrap()), Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{bundle}");
    assert_eq!(bundle["bots"][0]["prompt_mode"], "lean", "{bundle}");
    let (_, plain_bundle) = call(&e, "GET", &format!("/api/kwants/{}/export", plain["id"].as_str().unwrap()), Value::Null).await;
    assert!(plain_bundle["bots"][0].get("prompt_mode").is_none(), "standard is left out, as before: {plain_bundle}");

    let (status, space) = call(&e, "POST", "/api/spaces", json!({"name": "Elsewhere"})).await;
    assert!(status.is_success(), "{space}");
    let sid = space["id"].as_str().unwrap();
    let preview = |bytes: Vec<u8>| {
        let e = &e;
        async move {
            let (s, b) = send(e, "POST", &format!("/api/import/preview?space={sid}&filename=x.kwant.json"), "application/octet-stream", true, bytes).await;
            (s, serde_json::from_slice::<Value>(&b).unwrap_or(Value::Null))
        }
    };
    let (status, p) = preview(bundle.to_string().into_bytes()).await;
    assert_eq!(status, StatusCode::OK, "{p}");
    let (status, applied) = call(&e, "POST", &format!("/api/import/apply?space={sid}"), json!({"bundle": p["bundle"], "skip": []})).await;
    assert_eq!(status, StatusCode::CREATED, "{applied}");
    let new_id = applied["import"]["created"]["kwants"][0]["id"].as_str().unwrap();
    assert_eq!(serde_json::to_value(kwant(&e, new_id).await).unwrap()["prompt_mode"], "lean");

    let (_, p) = preview(plain_bundle.to_string().into_bytes()).await;
    let (status, applied) = call(&e, "POST", &format!("/api/import/apply?space={sid}"), json!({"bundle": p["bundle"], "skip": []})).await;
    assert_eq!(status, StatusCode::CREATED, "{applied}");
    let new_id = applied["import"]["created"]["kwants"][0]["id"].as_str().unwrap();
    assert_eq!(serde_json::to_value(kwant(&e, new_id).await).unwrap()["prompt_mode"], "standard", "missing → standard");

    let mut bad = bundle.clone();
    bad["bots"][0]["name"] = json!("Odd");
    bad["bots"][0]["prompt_mode"] = json!("turbo");
    let (status, p) = preview(bad.to_string().into_bytes()).await;
    assert_eq!(status, StatusCode::OK, "{p}");
    assert_eq!(p["can_apply"], false, "{p}");
    assert!(p.to_string().contains("Odd's prompt_mode must be"), "the bad value is named: {p}");
    let (status, v) = call(&e, "POST", &format!("/api/import/apply?space={sid}"), json!({"bundle": bad, "skip": []})).await;
    assert_eq!((status, v["code"].as_str()), (StatusCode::BAD_REQUEST, Some("problems")), "{v}");
    assert!(e.state.db.list_kwants(&SpaceId::new(sid)).await.unwrap().iter().all(|k| k.name != "Odd"));
}

/// Done-when 3: a space move keeps it.
#[tokio::test]
async fn a_space_move_keeps_the_mode() {
    let (mac, server) = (setup().await, setup().await);
    let space = mac
        .state
        .db
        .create_space(&NewSpace { name: "Lean studio".into(), icon: "box".into(), color: None, this_machine_enabled: true })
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
    let slim = mac.state.db.create_kwant(&space, &bot("Slim")).await.unwrap();
    mac.state.db.create_kwant(&space, &bot("Plain")).await.unwrap();
    let (status, v) = call(&mac, "PUT", &format!("/api/kwants/{}", slim.id), with(blank("Slim"), "prompt_mode", json!("lean"))).await;
    assert_eq!(status, StatusCode::OK, "{v}");

    let (status, archive) = send(&mac, "GET", &format!("/api/spaces/{}/move/archive", space.as_str()), "application/json", true, vec![]).await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&archive));
    let (status, got) = send(&server, "POST", "/api/spaces/move/import", "application/zip", true, archive).await;
    let got: Value = serde_json::from_slice(&got).unwrap_or(Value::Null);
    assert_eq!(status, StatusCode::CREATED, "{got}");
    let moved = server.state.db.list_kwants(&SpaceId::new(got["space_id"].as_str().unwrap())).await.unwrap();
    let mode = |name: &str| serde_json::to_value(moved.iter().find(|k| k.name == name).unwrap()).unwrap()["prompt_mode"].clone();
    assert_eq!(mode("Slim"), "lean");
    assert_eq!(mode("Plain"), "standard");
}

/// The bot tools set it with their Undo card, and refuse a bad value.
#[tokio::test]
async fn bot_tools_set_the_mode_and_the_person_undoes_it() {
    let e = setup().await;
    let me = e.state.db.list_kwants(&SpaceId::default_space()).await.unwrap()[0].clone();
    let origin = TurnOrigin { direct_kwant_id: Some(me.id.clone()), ..Default::default() };
    let scope = SelfScope { kwant_id: me.id.clone(), kwant_name: me.name.clone(), origin: Some(origin), turn_id: Some("t-lean".into()), ..Default::default() };
    let token = mcp_runtime::prepare_turn_with_self(&e.state, &me, Some("t-lean".into()), None, Some(scope)).await.unwrap().1;
    let as_bot = |name: &'static str, args: Value| {
        let (e, token) = (&e, token.clone());
        async move {
            let rpc = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args}});
            let req = Request::builder()
                .method("POST")
                .uri("/api/mcp/self")
                .header("content-type", "application/json")
                .header("authorization", format!("Bearer {token}"))
                .body(Body::from(rpc.to_string()))
                .unwrap();
            let resp = e.app.clone().oneshot(req).await.unwrap();
            let v: Value = serde_json::from_slice(&to_bytes(resp.into_body(), usize::MAX).await.unwrap()).unwrap_or(Value::Null);
            (v["result"]["content"][0]["text"].as_str().unwrap_or("").to_string(), v["result"]["isError"].as_bool().unwrap_or(false))
        }
    };

    let (text, err) = as_bot("bot_create", json!({"requested_by_person": true, "name": "Odd", "title": "x", "instructions": "x", "prompt_mode": "turbo"})).await;
    assert!(err && text.contains("prompt_mode must be"), "{text}");
    assert!(e.state.db.list_kwants(&SpaceId::default_space()).await.unwrap().iter().all(|k| k.name != "Odd"));

    let (text, err) = as_bot("bot_create", json!({"requested_by_person": true, "name": "Slim", "title": "Helper", "instructions": "You help.", "prompt_mode": "lean"})).await;
    assert!(!err, "{text}");
    let slim = e.state.db.list_kwants(&SpaceId::default_space()).await.unwrap().into_iter().find(|k| k.name == "Slim").expect("Slim");
    assert_eq!(mode_of(&e, &slim.id).await, "lean");

    let (text, err) = as_bot("bot_update", json!({"bot": "Slim", "prompt_mode": 3})).await;
    assert!(err && text.contains("prompt_mode must be"), "{text}");
    let (text, err) = as_bot("bot_update", json!({"bot": "Slim", "prompt_mode": "standard"})).await;
    assert!(!err && text.contains("prompt_mode"), "{text}");
    assert_eq!(mode_of(&e, &slim.id).await, "standard");

    let (status, list) = call(&e, "GET", "/api/bot-actions", Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{list}");
    let update = list.as_array().unwrap()[0].clone();
    assert_eq!(update["action"], "bot_update", "{update}");
    let (status, v) = call(&e, "POST", &format!("/api/bot-actions/{}/undo", update["id"].as_str().unwrap()), Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(mode_of(&e, &slim.id).await, "lean", "Undo puts the mode back");
}
