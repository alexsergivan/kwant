//! kwant Cloud H1: hosted mode's server-side lock. On a hosted kwant the AI comes with the
//! service, so nobody can add an account or key, sign an engine in, switch one off or move a bot
//! to another engine, model or account: not in the app, not over the API, not through a bot, not
//! in a moved space. A kwant you run yourself answers everything exactly as before.
//!
//! Hosted is set through the config each test builds, never through this process's environment.

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{
        models::{Kwant, McpServer, NewKwant, NewLlmProfile, ProfileKey},
        spaces::{NewSpace, SpaceId},
        Database,
    },
    profiles::{login::LoginManager, Engine},
    router::LayaRouter,
    server::{
        auth::{ApiToken, Require},
        continuity::{SelfScope, TurnOrigin},
        create_router,
        engine_login::EngineLogin,
        mcp_runtime, move_seal, AppState,
    },
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tempfile::{tempdir, TempDir};
use tower::ServiceExt;

const AI_SENTENCE: &str = "kwant Cloud includes the AI; nothing to set up here.";
const SERVER_SENTENCE: &str = "kwant Cloud manages this setting.";
const KEY: &str = "sk-ant-api03-HOSTEDLOCKHOSTEDLOCK0123456789";

struct Env {
    app: Router,
    state: AppState,
    _tmp: TempDir,
}

/// A config as `config.toml` gives it, in `dir`.
fn config(dir: &Path, toml: &str) -> Config {
    let file = dir.join("config.toml");
    std::fs::write(&file, toml).unwrap();
    Config { data_dir: dir.to_path_buf(), ..Config::from_file(&file).unwrap() }
}

fn state_with(config: Config, db: Database) -> AppState {
    let dir = config.data_dir.clone();
    let mut state =
        AppState::new(config.clone(), db, ToolRunner::new(dir.join("workspace")), PermissionBroker::new(), LayaRouter::new(config.laya_url.clone()));
    // Never this computer's own CLIs: without the lock, a sign-in here would start a real one
    let login = |engine, name: &str| {
        Arc::new(EngineLogin::for_engine(engine, Some(dir.join(name).to_string_lossy().into_owned()), Some(dir.join("cli-home")), LoginManager::default()))
    };
    state.claude_login = login(Engine::Claude, "no-claude");
    state.codex_login = login(Engine::Codex, "no-codex");
    state.grok_login = login(Engine::Grok, "no-grok");
    state
}

async fn env(toml: &str) -> Env {
    let tmp = tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    let state = state_with(config(tmp.path(), toml), db);
    Env { app: create_router(state.clone()), state, _tmp: tmp }
}

async fn hosted() -> Env {
    env("hosted = true\n").await
}

async fn own() -> Env {
    env("").await
}

async fn send(app: &Router, method: &str, uri: &str, auth: Option<&str>, content_type: &str, body: Vec<u8>) -> (StatusCode, Vec<u8>) {
    let mut req = Request::builder().method(method).uri(uri).header("content-type", content_type);
    if let Some(token) = auth {
        req = req.header("authorization", format!("Bearer {token}"));
    }
    let resp = app.clone().oneshot(req.body(Body::from(body)).unwrap()).await.unwrap();
    let status = resp.status();
    (status, to_bytes(resp.into_body(), usize::MAX).await.unwrap().to_vec())
}

async fn call(e: &Env, method: &str, uri: &str, body: Value) -> (StatusCode, Value) {
    let body = if body.is_null() { vec![] } else { body.to_string().into_bytes() };
    let (status, bytes) = send(&e.app, method, uri, None, "application/json", body).await;
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

fn assert_locked(what: &str, (status, body): &(StatusCode, Value), sentence: &str) {
    assert_eq!((*status, body["code"].as_str()), (StatusCode::FORBIDDEN, Some("hosted_locked")), "{what}: {body}");
    assert_eq!(body["error"], sentence, "{what}");
}

async fn setting(e: &Env, key: &str) -> Option<String> {
    e.state.db.get_setting(key).await.unwrap()
}

async fn account(e: &Env, space: &SpaceId, name: &str) -> String {
    let new = NewLlmProfile {
        engine: "claude".into(),
        name: name.into(),
        kind: "api_key".into(),
        home_dir: None,
        priority: 5,
        enabled: true,
        is_default: false,
    };
    let id = e.state.db.create_profile(space, &new).await.unwrap().id;
    e.state.db.set_profile_key(&id, &ProfileKey(KEY.into())).await.unwrap();
    id
}

async fn bots(e: &Env, space: &SpaceId) -> Vec<Kwant> {
    e.state.db.list_kwants(space).await.unwrap()
}

/// What the app sends when it saves `k`, with `change` on top.
fn edit(k: &Kwant, change: Value) -> Value {
    let mut body = json!({
        "name": k.name, "title": k.title, "persona_prompt": k.persona_prompt, "soul": k.soul,
        "avatar_sprite": k.avatar_sprite, "preferred_model": k.preferred_model,
    });
    body.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
    body
}

// --- GET /api/hosted ------------------------------------------------------------------------

#[tokio::test]
async fn the_app_can_ask_whether_this_kwant_is_hosted() {
    let (status, body) = call(&own().await, "GET", "/api/hosted", Value::Null).await;
    assert_eq!((status, body), (StatusCode::OK, json!({ "hosted": false })));

    let (status, body) = call(&hosted().await, "GET", "/api/hosted", Value::Null).await;
    let unknown = json!({ "hosted": true, "name": null, "plan": null, "account_url": null, "support_grant": null, "ai": null });
    assert_eq!((status, body), (StatusCode::OK, unknown));

    let (status, body) = call(&env("hosted = true\ncloud_url = \"https://cloud.example.net\"\n").await, "GET", "/api/hosted", Value::Null).await;
    assert_eq!((status, &body["account_url"]), (StatusCode::OK, &json!("https://cloud.example.net")));
}

#[tokio::test]
async fn a_stranger_gets_the_sign_in_answer_not_the_lock() {
    let tmp = tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    let mut state = state_with(config(tmp.path(), "hosted = true\n"), db);
    state.api_token = Arc::new(ApiToken::for_tests("hosted-lock-test-token-0123456789", Require::Always, state.config.port));
    let e = Env { app: create_router(state.clone()), state, _tmp: tmp };
    for (method, uri) in [("GET", "/api/hosted"), ("POST", "/api/profiles"), ("PUT", "/api/profiles/prf_x/key")] {
        let (status, body) = call(&e, method, uri, json!({})).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{method} {uri}: {body}");
        assert_ne!(body["code"], "hosted_locked", "{method} {uri}");
    }
    let (status, bytes) = send(&e.app, "GET", "/api/hosted", Some("hosted-lock-test-token-0123456789"), "application/json", vec![]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap()["hosted"], true);
}

// --- Accounts and engines -------------------------------------------------------------------

#[tokio::test]
async fn accounts_keys_and_sign_ins_are_refused_and_change_nothing() {
    let e = hosted().await;
    let space = SpaceId::default_space();
    let id = account(&e, &space, "Left over").await;
    let before = e.state.db.list_profiles(&space).await.unwrap().len();

    let new = json!({ "engine": "claude", "name": "Mine", "kind": "api_key", "api_key": KEY });
    assert_locked("add an account", &call(&e, "POST", "/api/profiles", new).await, AI_SENTENCE);
    let key = json!({ "api_key": "sk-ant-api03-ANOTHERANOTHERANOTHER0123456789" });
    assert_locked("set a key", &call(&e, "PUT", &format!("/api/profiles/{id}/key"), key).await, AI_SENTENCE);
    assert_locked("account sign-in", &call(&e, "POST", &format!("/api/profiles/{id}/login"), json!({})).await, AI_SENTENCE);
    assert_locked("engine sign-in", &call(&e, "POST", "/api/engines/claude/login", json!({})).await, AI_SENTENCE);
    assert_locked("remove an account", &call(&e, "DELETE", &format!("/api/profiles/{id}"), Value::Null).await, AI_SENTENCE);
    assert_locked("engine off", &call(&e, "PUT", "/api/engines/claude", json!({ "enabled": false })).await, AI_SENTENCE);

    assert_eq!(e.state.db.list_profiles(&space).await.unwrap().len(), before);
    assert_eq!(e.state.db.get_profile_key(&id).await.unwrap().map(|k| k.0.clone()).as_deref(), Some(KEY));
    // Reading still works
    assert_eq!(call(&e, "GET", "/api/profiles", Value::Null).await.0, StatusCode::OK);
    assert_eq!(call(&e, "GET", "/api/engines", Value::Null).await.0, StatusCode::OK);
}

/// Every write route under these two prefixes is either locked when hosted or on the open list
/// here, with its reason. A new one fails this test until somebody decides.
const PREFIXES: [&str; 2] = ["/api/profiles", "/api/engines"];
const LOCKED_ROUTES: [(&str, &str); 15] = [
    ("POST", "/api/profiles"),
    ("PATCH", "/api/profiles/:id"),
    ("DELETE", "/api/profiles/:id"),
    ("PUT", "/api/profiles/:id/key"),
    ("DELETE", "/api/profiles/:id/key"),
    ("POST", "/api/profiles/:id/login"),
    ("DELETE", "/api/profiles/:id/login/:flow_id"),
    ("POST", "/api/profiles/:id/login/:flow_id/code"),
    ("POST", "/api/profiles/:id/logout"),
    ("POST", "/api/engines/:engine/login"),
    ("DELETE", "/api/engines/:engine/login/:sid"),
    ("POST", "/api/engines/:engine/login/:sid/code"),
    ("POST", "/api/engines/:engine/logout"),
    ("POST", "/api/engines/:id"),
    ("PUT", "/api/engines/:id"),
];
/// They only read again: an account's status, its limits, and what the engines answer.
const OPEN_ROUTES: [(&str, &str); 3] =
    [("POST", "/api/profiles/:id/check"), ("POST", "/api/profiles/:id/usage"), ("POST", "/api/engines/recheck")];

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|x| x == "rs") {
            out.push(path);
        }
    }
}

/// The text inside the parentheses that open at the start of `s`.
fn parens(s: &str) -> &str {
    let mut depth = 0usize;
    let mut quoted = false;
    for (i, c) in s.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '(' if !quoted => depth += 1,
            ')' if !quoted => {
                depth -= 1;
                if depth == 0 {
                    return &s[1..i];
                }
            }
            _ => {}
        }
    }
    panic!("unclosed route: {}", &s[..s.len().min(80)]);
}

/// Every write route the source registers under [`PREFIXES`], as (method, path).
fn write_routes() -> BTreeSet<(String, String)> {
    let mut files = Vec::new();
    rust_files(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
    let under = |p: &str| PREFIXES.iter().any(|x| p == *x || p.starts_with(&format!("{x}/")));
    let mut found = BTreeSet::new();
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        for nest in [".nest(\"", ".nest_service(\"", ".route_service(\""] {
            for (at, _) in text.match_indices(nest) {
                let path = text[at + nest.len()..].split('"').next().unwrap();
                let holds = |x: &&str| x.starts_with(path.trim_end_matches('/'));
                assert!(!under(path) && !PREFIXES.iter().any(holds), "{}: {path} is mounted in a way this test can't read; use .route", file.display());
            }
        }
        for (at, _) in text.match_indices(".route(") {
            let inside = parens(&text[at + ".route".len()..]);
            let Some(path) = inside.split('"').nth(1).filter(|p| under(p)) else { continue };
            let handlers = &inside[inside.find(path).unwrap() + path.len()..];
            for (i, _) in handlers.match_indices('(') {
                let start = handlers[..i].rfind(|c: char| !c.is_alphanumeric() && c != '_').map_or(0, |p| p + 1);
                match &handlers[start..i] {
                    "get" | "head" => {}
                    word @ ("post" | "put" | "patch" | "delete") => {
                        found.insert((word.to_uppercase(), path.to_string()));
                    }
                    other => panic!("{path} is registered with `{other}`, which this test can't read"),
                }
            }
        }
    }
    found
}

#[tokio::test]
async fn every_write_route_for_accounts_and_engines_is_decided() {
    let e = hosted().await;
    let decided: BTreeSet<(String, String)> =
        LOCKED_ROUTES.iter().chain(&OPEN_ROUTES).map(|(m, p)| (m.to_string(), p.to_string())).collect();
    assert_eq!(write_routes(), decided, "decide for each new route whether a hosted kwant refuses it, in src/server/hosted.rs and here");

    let fill = |path: &str| path.replace(":engine", "claude").replace(":flow_id", "login_x").replace(":sid", "login_x").replace(":id", "prf_none");
    for (method, path) in &LOCKED_ROUTES {
        assert_locked(&format!("{method} {path}"), &call(&e, method, &fill(path), json!({})).await, AI_SENTENCE);
    }
    for (method, path) in &OPEN_ROUTES {
        let (status, body) = call(&e, method, &fill(path), json!({})).await;
        assert_ne!(body["code"], "hosted_locked", "{method} {path}: {status} {body}");
    }
    // A real engine, and the paths written another way
    assert_locked("engine off", &call(&e, "POST", "/api/engines/codex", json!({ "enabled": false })).await, AI_SENTENCE);
    for odd in ["/api/profiles/", "/api//profiles", "/api/%70rofiles", "/API/profiles"] {
        call(&e, "POST", odd, json!({ "engine": "claude", "name": "Odd", "kind": "api_key", "api_key": KEY })).await;
    }
    let space = SpaceId::default_space();
    assert!(e.state.db.list_profiles(&space).await.unwrap().iter().all(|p| p.kind == "system"), "no account was made");
}

#[tokio::test]
async fn an_engine_sign_in_never_starts_even_past_the_routes() {
    let e = hosted().await;
    let home = e.state.config.data_dir.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let bin = e.state.config.data_dir.join("no-such-cli");
    let err = e.state.profiles.logins.start(Engine::Claude, &bin.to_string_lossy(), "prf_x", &home, Arc::new(|_| {})).await.unwrap_err();
    assert_eq!(err, AI_SENTENCE);
}

#[tokio::test]
async fn the_server_itself_is_the_services_to_change() {
    let e = hosted().await;
    for (method, uri, body) in [
        ("POST", "/api/app/update/install", json!({})),
        ("PUT", "/api/settings/computer", json!({ "mode": "local" })),
        ("POST", "/api/setup/install", json!({ "item": "nothing" })),
        ("DELETE", "/api/setup/dictation", Value::Null),
        // The account page gives that file instead
        ("POST", "/api/export/everything", json!({ "no_passphrase": true })),
    ] {
        assert_locked(&format!("{method} {uri}"), &call(&e, method, uri, body).await, SERVER_SENTENCE);
    }
    assert_eq!(call(&e, "GET", "/api/app/update", Value::Null).await.0, StatusCode::OK);
    assert_eq!(call(&e, "GET", "/api/settings/computer", Value::Null).await.0, StatusCode::OK);
}

// --- Settings -------------------------------------------------------------------------------

const LOCKED_SETTINGS: [(&str, &str); 5] = [
    ("anthropic_api_key", KEY),
    ("xai_api_key", "xai-HOSTEDLOCKHOSTEDLOCK0123456789"),
    ("openai_api_key", "sk-HOSTEDLOCKHOSTEDLOCK0123456789"),
    ("mistral_api_key", "mistralHOSTEDLOCK0123456789"),
    ("ollama_url", "http://10.0.0.7:11434/v1"),
];

/// Every other key `POST /api/settings` takes: how the bots work, which is the person's choice.
/// The limits among them (turns, the spend stop, budgets) only ever lower what is used.
const OPEN_SETTINGS: &str = "notify_webhook_url notify_on max_turns_per_agent max_turns_global delegation_follow_up_minutes \
    agent_tools timezone timezone_default location captcha_timeout_minutes waiting_follow_up_hours chain_token_budget \
    daily_spend_stop_tokens daily_spend_stop_usd decide_first work_ahead work_ahead_daily_cap idea_jar_daily_cap mission_board \
    mission_lease_minutes mission_default_budget_tokens mission_default_task_budget_tokens checkpoints watchdog checkpoint_max_mb \
    checkpoint_keep autofix lessons memory_tidy recovery_budget_pct flight_school flight_school_new_bot_tier auditor \
    auditor_daily_cap auditor_model verifier verifier_daily_cap skill_foundry skill_foundry_model skill_foundry_daily_drafts \
    skill_foundry_replays skill_foundry_replay_tokens automation_discovery automation_discovery_daily_cap truth_ledger \
    fact_dispute_scan pocket_apps pocket_make pocket_made_with pocket_telegram_bot pocket_telegram pocket_public_url";

#[tokio::test]
async fn one_locked_setting_refuses_the_whole_save() {
    let e = hosted().await;
    for (key, value) in LOCKED_SETTINGS {
        let mut body = json!({ "location": format!("Berlin with {key}"), "max_turns_global": 3, "notify_on": ["reply"] });
        body[key] = json!(value);
        let before = (setting(&e, "location").await, setting(&e, "max_turns_global").await, setting(&e, "notify_on").await, setting(&e, key).await);
        assert_locked(key, &call(&e, "POST", "/api/settings", body).await, AI_SENTENCE);
        let after = (setting(&e, "location").await, setting(&e, "max_turns_global").await, setting(&e, "notify_on").await, setting(&e, key).await);
        assert_eq!(after, before, "{key}: nothing is saved");
    }
    let (status, body) = call(&e, "POST", "/api/settings", json!({ "location": "Berlin", "daily_spend_stop_usd": 2.0 })).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(setting(&e, "location").await.as_deref(), Some("Berlin"));
}

/// The app sends back the masked keys and the Ollama address it was given: that sets nothing.
#[tokio::test]
async fn saving_what_the_app_was_shown_still_works() {
    let e = hosted().await;
    let (_, shown) = call(&e, "GET", "/api/settings", Value::Null).await;
    let body = json!({
        "anthropic_api_key": "••••1234", "xai_api_key": "", "openai_api_key": "•", "mistral_api_key": "",
        "ollama_url": shown["ollama_url"], "location": "Lisbon",
    });
    let (status, body) = call(&e, "POST", "/api/settings", body).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(setting(&e, "location").await.as_deref(), Some("Lisbon"));
}

#[test]
fn every_setting_is_decided() {
    let routes = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/server/routes.rs")).unwrap();
    let at = routes.find("pub struct SaveSettingsPayload {").expect("the settings payload");
    let fields: BTreeSet<&str> = routes[at..]
        .lines()
        .skip(1)
        .take_while(|l| !l.starts_with('}'))
        .filter_map(|l| l.trim().strip_prefix("pub ")?.split_once(':').map(|(name, _)| name))
        .collect();
    let decided: BTreeSet<&str> = LOCKED_SETTINGS.iter().map(|(k, _)| *k).chain(OPEN_SETTINGS.split_whitespace()).collect();
    assert_eq!(fields, decided, "decide for each new setting whether a hosted kwant refuses it, in src/server/hosted.rs and here");
}

// --- A bot's engine, model and account ------------------------------------------------------

#[tokio::test]
async fn a_bots_engine_model_and_account_stay_as_they_are() {
    let e = hosted().await;
    let space = SpaceId::default_space();
    let id = account(&e, &space, "Left over").await;
    let k = bots(&e, &space).await[0].clone();
    let uri = format!("/api/kwants/{}", k.id);
    for change in [
        json!({ "preferred_model": "codex" }),
        json!({ "preferred_model": "claude:opus" }),
        json!({ "profile_id": id }),
        json!({ "profile_failover": false }),
        json!({ "name": "Renamed", "preferred_model": "ollama" }),
    ] {
        assert_locked(&change.to_string(), &call(&e, "PUT", &uri, edit(&k, change.clone())).await, AI_SENTENCE);
    }
    let same = bots(&e, &space).await.into_iter().find(|b| b.id == k.id).unwrap();
    assert_eq!((same.name, same.preferred_model), (k.name.clone(), k.preferred_model.clone()));
    assert_eq!(e.state.db.get_kwant_binding(&k.id).await.unwrap(), Some((None, true)));

    // Renaming it, with everything else as the app shows it, works
    let body = edit(&k, json!({ "name": "Renamed", "profile_id": null, "profile_failover": true }));
    let (status, body) = call(&e, "PUT", &uri, body).await;
    assert_eq!((status, &body["name"]), (StatusCode::OK, &json!("Renamed")), "{body}");

    // A bot already on an account and a model of its own (from before) keeps them when renamed
    e.state.db.set_kwant_binding(&k.id, Some(Some(&id)), Some(false)).await.unwrap();
    let body = edit(&k, json!({ "name": "Again", "profile_id": id, "profile_failover": false }));
    assert_eq!(call(&e, "PUT", &uri, body).await.0, StatusCode::OK);
    assert_locked("back to the default account", &call(&e, "PUT", &uri, edit(&k, json!({ "profile_id": null }))).await, AI_SENTENCE);
}

fn new_bot(name: &str, more: Value) -> Value {
    let mut body = json!({
        "name": name, "title": "Helper", "persona_prompt": "You help.", "avatar_sprite": "default",
        "driver_type": "api", "preferred_model": "auto",
    });
    body.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    body
}

#[tokio::test]
async fn a_new_bot_comes_with_the_included_ai() {
    let e = hosted().await;
    let space = SpaceId::default_space();
    let id = account(&e, &space, "Left over").await;
    let before = bots(&e, &space).await.len();
    for more in [json!({ "preferred_model": "grok" }), json!({ "profile_id": id }), json!({ "profile_failover": false })] {
        assert_locked(&more.to_string(), &call(&e, "POST", "/api/kwants", new_bot("Nope", more.clone())).await, AI_SENTENCE);
    }
    assert_eq!(bots(&e, &space).await.len(), before);
    // As the app's own form sends it
    let (status, body) = call(&e, "POST", "/api/kwants", new_bot("Fine", json!({ "profile_id": null, "profile_failover": true }))).await;
    assert_eq!((status, &body["preferred_model"]), (StatusCode::OK, &json!("auto")), "{body}");
}

// --- Bots' own tools ------------------------------------------------------------------------

async fn turn(e: &Env, bot: &Kwant) -> String {
    let general = e.state.db.list_channels(&SpaceId::default_space()).await.unwrap().into_iter().find(|c| c.name == "general").unwrap();
    let scope = SelfScope {
        kwant_id: bot.id.clone(),
        kwant_name: bot.name.clone(),
        origin: Some(TurnOrigin { channel_id: Some(general.id), ..Default::default() }),
        turn_id: Some("t-hosted".into()),
        ..Default::default()
    };
    mcp_runtime::prepare_turn_with_self(&e.state, bot, Some("t-hosted".into()), None, Some(scope)).await.unwrap().1
}

async fn tool(e: &Env, token: &str, name: &str, args: Value) -> (String, bool) {
    let rpc = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args}});
    let (status, bytes) = send(&e.app, "POST", "/api/mcp/self", Some(token), "application/json", rpc.to_string().into_bytes()).await;
    let v: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    assert_eq!(status, StatusCode::OK, "{v}");
    (v["result"]["content"][0]["text"].as_str().unwrap_or("").to_string(), v["result"]["isError"].as_bool().unwrap_or(false))
}

fn hire(name: &str, role: &str) -> Value {
    json!({
        "name": name, "role": role, "instructions": format!("You are {name}."),
        "reason": "A specialist with its own instructions does this better and every week.",
        "evidence": {"basis": "specialist", "needs": ["instructions", "schedule"], "gap": "I have no standing instructions or weekly schedule for this."},
    })
}

#[tokio::test]
async fn a_bot_cant_do_it_for_the_person_either() {
    let e = hosted().await;
    let space = SpaceId::default_space();
    let id = account(&e, &space, "Left over").await;
    let bot = bots(&e, &space).await[0].clone();
    let before = bots(&e, &space).await.len();
    let token = turn(&e, &bot).await;

    let new = json!({ "name": "Poet", "title": "Poet", "instructions": "Write poems.", "model": "codex", "requested_by_person": true });
    let mut with_model = hire("Chef", "Weekly menu planner");
    with_model["model"] = json!("grok");
    let mut with_member = hire("Baker", "Bread recipe writer");
    with_member["members"] = json!([{ "name": "Miller", "role": "Flour price tracker", "instructions": "Track flour.", "model": "claude:opus" }]);
    for (name, args) in [
        ("bot_create", new),
        ("bot_update", json!({ "bot": bot.name, "model": "claude:opus" })),
        ("bot_update", json!({ "bot": bot.name, "profile_id": id })),
        ("propose_hire", with_model),
        ("propose_hire", with_member),
        ("profile_delete", json!({ "profile_id": id, "reason": "Unused." })),
    ] {
        let (text, err) = tool(&e, &token, name, args.clone()).await;
        assert!(err && text.contains(AI_SENTENCE), "{name} {args}: {text}");
    }
    assert_eq!(bots(&e, &space).await.len(), before);
    assert!(e.state.db.list_hires(&space, None).await.unwrap().is_empty(), "nothing is proposed that could never be accepted");
    let (_, actions) = call(&e, "GET", "/api/bot-actions", Value::Null).await;
    assert_eq!(actions, json!([]), "and no card asks for it");

    // The rest of a bot is still the person's to change through a bot
    let (text, err) = tool(&e, &token, "bot_update", json!({ "bot": bot.name, "title": "New title" })).await;
    assert!(!err, "{text}");
    let (text, err) = tool(&e, &token, "propose_hire", hire("Chef", "Weekly menu planner")).await;
    assert!(!err, "{text}");
}

/// A card from before the server became hosted can't get past the lock when it is answered.
#[tokio::test]
async fn an_older_card_cant_remove_an_account() {
    let mut e = own().await;
    let space = SpaceId::default_space();
    let id = account(&e, &space, "Left over").await;
    let bot = bots(&e, &space).await[0].clone();
    let token = turn(&e, &bot).await;
    let (text, err) = tool(&e, &token, "profile_delete", json!({ "profile_id": id, "reason": "Unused." })).await;
    assert!(!err, "{text}");
    let (_, actions) = call(&e, "GET", "/api/bot-actions", Value::Null).await;
    let card = actions[0]["id"].as_str().expect("a card").to_string();

    e.state = state_with(config(&e.state.config.data_dir.clone(), "hosted = true\n"), e.state.db.clone());
    e.app = create_router(e.state.clone());
    let (status, body) = call(&e, "POST", &format!("/api/bot-actions/{card}/confirm"), json!({})).await;
    assert!(!status.is_success() && body["error"].as_str().is_some_and(|m| m.contains(AI_SENTENCE)), "{status} {body}");
    assert!(e.state.db.get_profile(&id).await.unwrap().is_some(), "the account is still there");
}

// --- A space moved in -----------------------------------------------------------------------

fn entries(zip_bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(zip_bytes)).unwrap();
    (0..z.len())
        .map(|i| {
            let mut entry = z.by_index(i).unwrap();
            let name = entry.name().unwrap().to_string();
            let mut b = Vec::new();
            entry.read_to_end(&mut b).unwrap();
            (name, b)
        })
        .collect()
}

fn rezip(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new_stream(Vec::new());
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, bytes) in entries {
        z.start_file(name.as_str(), opts).unwrap();
        z.write_all(bytes).unwrap();
    }
    z.finish().unwrap().into_inner()
}

/// The archive of a space on a kwant of one's own: a bot pinned to a model and an account, the
/// account's key and a connection's setting sealed to `to`.
async fn sealed_space(from: &Env, to: &Env) -> Vec<u8> {
    let db = &from.state.db;
    let space = db.create_space(&NewSpace { name: "Studio".into(), icon: "box".into(), color: None, this_machine_enabled: true }).await.unwrap();
    let space = SpaceId::new(&space.id);
    let ben = NewKwant {
        name: "Ben".into(),
        title: "Helper".into(),
        persona_prompt: "You are Ben.".into(),
        soul: String::new(),
        avatar_sprite: "fox".into(),
        driver_type: "api".into(),
        preferred_model: "claude:opus".into(),
    };
    let ben = db.create_kwant(&space, &ben).await.unwrap();
    let id = account(from, &space, "Work key").await;
    db.set_kwant_binding(&ben.id, Some(Some(&id)), None).await.unwrap();
    let files = McpServer {
        id: String::new(),
        name: "Files".into(),
        transport: "stdio".into(),
        command: Some("npx".into()),
        args: vec!["-y".into(), "@example/files-mcp".into()],
        url: None,
        env: BTreeMap::from([("API_TOKEN".to_string(), "files-token-0123456789".to_string())]),
        headers: BTreeMap::new(),
        enabled: true,
        timeout_secs: 45,
        created_at: None,
    };
    db.create_mcp_server(&space, &files).await.unwrap();

    let auth = from.state.api_token.reveal().to_string();
    let uri = format!("/api/spaces/{}/move/archive", space.as_str());
    let (status, bytes) = send(&from.app, "GET", &uri, Some(&auth), "application/json", vec![]).await;
    assert_eq!(status, StatusCode::OK);
    let mut list = entries(&bytes);
    let header: Value = serde_json::from_slice(&list.iter().find(|(n, _)| n == "move.json").unwrap().1).unwrap();
    let keys = db.move_sealable_keys(&space).await.unwrap();
    let context = move_seal::archive_context(header["source"]["space_id"].as_str().unwrap(), header["exported_at"].as_str().unwrap());
    let public = move_seal::load_or_create(&to.state.config.data_dir).unwrap().public();
    let sealed = move_seal::seal(&public, &context, keys.covers.len(), &serde_json::to_vec(&keys).unwrap()).unwrap();
    let at = list.iter().position(|(n, _)| n.starts_with("files/")).unwrap_or(list.len());
    list.insert(at, (move_seal::SEALED_ENTRY.into(), serde_json::to_vec(&sealed).unwrap()));
    rezip(&list)
}

async fn move_in(e: &Env, archive: Vec<u8>) -> (Value, SpaceId) {
    let auth = e.state.api_token.reveal().to_string();
    let (status, bytes) = send(&e.app, "POST", "/api/spaces/move/import", Some(&auth), "application/zip", archive).await;
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let space = SpaceId::new(body["space_id"].as_str().unwrap());
    (body, space)
}

/// The space comes in with its bots and connections; its own accounts stay behind, named as left,
/// and its bots use the included AI.
#[tokio::test]
async fn a_moved_space_brings_no_accounts_and_no_models() {
    let mac = own().await;
    let e = hosted().await;
    let (body, space) = move_in(&e, sealed_space(&mac, &e).await).await;

    assert!(e.state.db.list_profiles(&space).await.unwrap().iter().all(|p| p.kind == "system"), "no account came along");
    let ben = bots(&e, &space).await.into_iter().find(|k| k.name == "Ben").expect("Ben");
    assert_eq!(ben.preferred_model, "auto");
    assert_eq!(e.state.db.get_kwant_binding(&ben.id).await.unwrap().unwrap().0, None);
    let conns = e.state.db.list_mcp_servers(&space).await.unwrap();
    assert_eq!(conns[0].env.get("API_TOKEN").map(String::as_str), Some("files-token-0123456789"), "connections still come");
    assert_eq!(body["keys"]["opened"], 1, "{body}");
    assert_eq!(body["keys"]["left"], json!([{ "kind": "account key", "name": "Work key (claude)" }]), "{body}");
}

// --- A kwant you run yourself ---------------------------------------------------------------

/// Passes on main too: without hosted mode nothing here may change.
#[tokio::test]
async fn your_own_kwant_answers_as_before() {
    for toml in ["", "hosted = false\n"] {
        let e = env(toml).await;
        let space = SpaceId::default_space();
        let new = json!({ "engine": "claude", "name": "Mine", "kind": "api_key", "api_key": KEY });
        let (status, body) = call(&e, "POST", "/api/profiles", new).await;
        assert!(status.is_success(), "{status} {body}");
        let id = body["id"].as_str().unwrap().to_string();
        let (status, body) = call(&e, "PUT", &format!("/api/profiles/{id}/key"), json!({ "api_key": KEY })).await;
        assert!(status.is_success(), "{status} {body}");
        // An API key account has no sign-in, and the engine's CLI isn't there: the answers of before
        let (status, body) = call(&e, "POST", &format!("/api/profiles/{id}/login"), json!({})).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        let (status, body) = call(&e, "POST", "/api/engines/claude/login", json!({})).await;
        assert!(!status.is_success() && body["code"] != "hosted_locked", "{status} {body}");
        let (status, body) = call(&e, "POST", "/api/settings", json!({ "anthropic_api_key": KEY, "location": "Berlin" })).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(setting(&e, "anthropic_api_key").await.as_deref(), Some(KEY));
        assert_eq!(setting(&e, "location").await.as_deref(), Some("Berlin"));

        let k = bots(&e, &space).await[0].clone();
        let change = json!({ "preferred_model": "claude:opus", "profile_id": id, "profile_failover": false });
        let (status, body) = call(&e, "PUT", &format!("/api/kwants/{}", k.id), edit(&k, change)).await;
        assert_eq!((status, &body["preferred_model"]), (StatusCode::OK, &json!("claude:opus")), "{body}");
        assert_eq!(e.state.db.get_kwant_binding(&k.id).await.unwrap(), Some((Some(id.clone()), false)));
        let (status, body) = call(&e, "POST", "/api/kwants", new_bot("Own", json!({ "preferred_model": "grok" }))).await;
        assert_eq!((status, &body["preferred_model"]), (StatusCode::OK, &json!("grok")), "{body}");
        let (status, body) = call(&e, "POST", "/api/app/update/install", json!({})).await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        let (status, body) = call(&e, "DELETE", &format!("/api/profiles/{id}"), Value::Null).await;
        assert!(status.is_success(), "{status} {body}");

        let mac = own().await;
        let (body, moved) = move_in(&e, sealed_space(&mac, &e).await).await;
        assert_eq!((&body["keys"]["opened"], &body["keys"]["left"]), (&json!(2), &json!([])), "{body}");
        assert!(e.state.db.list_profiles(&moved).await.unwrap().iter().any(|p| p.kind == "api_key"));
        assert_eq!(bots(&e, &moved).await.into_iter().find(|k| k.name == "Ben").unwrap().preferred_model, "claude:opus");
    }
}
