//! no-key-is-skipped-everywhere: an account on a service that needs a key (OpenRouter, NVIDIA) and has none is left out
//! wherever an API-key account without its key is, by the web app's own list of those services. A server of one's own
//! needs no key and is still tried. And saved keys that can't be read are never shown as missing.
//!
//! Accounts are made in the database, as adding one through the API would check its server over the internet. Made-up
//! keys; nothing leaves this computer.

use axum::{
    body::{to_bytes, Body},
    http::{HeaderMap, Request, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use chrono::{DateTime, Duration, Utc};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{
        custom_api::ProfileEndpoint,
        models::{NewLlmProfile, ProfileKey},
        spaces::SpaceId,
        Database,
    },
    drivers::custom::{CheckStatus, CustomCheck},
    profiles::{Engine, GlobalPlan},
    router::LayaRouter,
    server::{create_router, profile_turn, AppState},
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use tower::ServiceExt;

const OPENROUTER: &str = "https://openrouter.ai/api/v1";
const NVIDIA: &str = "https://integrate.api.nvidia.com/v1";
const OWN: &str = "http://localhost:8000/v1";
const KEY: &str = "sk-made-up-0123456789";

struct Env {
    app: Router,
    state: AppState,
    tmp: tempfile::TempDir,
}

/// A space without This machine, so only the accounts a test adds count.
struct Space<'a> {
    env: &'a Env,
    id: SpaceId,
}

async fn setup() -> Env {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let db = Database::init(&data).await.unwrap();
    let config = Config {
        data_dir: data.clone(),
        laya_url: "http://127.0.0.1:9".into(),
        browser_cdp_url: Some("http://127.0.0.1:9".into()),
        ..Config::default()
    };
    let state = AppState::new(
        config.clone(),
        db,
        ToolRunner::new(data.join("workspace")),
        PermissionBroker::new(),
        LayaRouter::new(config.laya_url.clone()),
    );
    Env { app: create_router(state.clone()), state, tmp }
}

impl Env {
    async fn call(&self, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        let body = body.map(|v| Body::from(v.to_string())).unwrap_or_else(Body::empty);
        let req = Request::builder().method(method).uri(uri).header("content-type", "application/json").body(body).unwrap();
        let resp = self.app.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    async fn space(&self, name: &str) -> Space<'_> {
        let body = json!({"name": name, "icon": "🧪", "this_machine_enabled": false});
        let (s, v) = self.call("POST", "/api/spaces", Some(body)).await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
        Space { env: self, id: SpaceId::new(v["id"].as_str().unwrap()) }
    }

    /// Runs `sql` over a connection of its own, as if something else changed the database.
    async fn sql(&self, sql: &str) {
        let opts = sqlx::sqlite::SqliteConnectOptions::new().filename(self.tmp.path().join("data").join("kwnt.db"));
        let raw = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect_with(opts).await.unwrap();
        sqlx::query(sql).execute(&raw).await.unwrap();
        raw.close().await;
    }
}

impl Space<'_> {
    async fn add(&self, engine: &str, name: &str, kind: &str, priority: i64, key: Option<&str>) -> String {
        let db = &self.env.state.db;
        let new = NewLlmProfile {
            engine: engine.into(),
            name: name.into(),
            kind: kind.into(),
            home_dir: None,
            priority,
            enabled: true,
            is_default: false,
        };
        let id = db.create_profile(&self.id, &new).await.unwrap().id;
        if let Some(key) = key {
            db.set_profile_key(&id, &ProfileKey(key.into())).await.unwrap();
        }
        id
    }

    async fn server(&self, name: &str, base_url: &str, priority: i64, key: Option<&str>) -> String {
        let id = self.add("custom", name, "custom_api", priority, key).await;
        let endpoint = ProfileEndpoint {
            profile_id: id.clone(),
            protocol: "openai-chat".into(),
            base_url: base_url.into(),
            model: Some("m".into()),
        };
        self.env.state.db.set_profile_endpoint(&endpoint).await.unwrap();
        id
    }

    async fn bot(&self, model: &str) -> String {
        let body = json!({"name": "Ben", "title": "Tester", "persona_prompt": "Test persona", "avatar_sprite": "s",
            "driver_type": "api", "preferred_model": model});
        let (s, v) = self.env.call("POST", &format!("/api/kwants?space={}", self.id.as_str()), Some(body)).await;
        assert!(s.is_success(), "{s} {v}");
        v["id"].as_str().unwrap().to_string()
    }

    /// The accounts a turn on `engine` tries across the space, and those on that engine alone.
    async fn tried(&self, engine: Engine, bot: &str) -> (Vec<String>, Vec<String>) {
        let own = profile_turn::plan(&self.env.state, Some(engine), bot).await;
        (names(&self.plan(engine, bot).await), own.into_iter().map(|p| p.name).collect())
    }

    async fn plan(&self, engine: Engine, bot: &str) -> GlobalPlan {
        profile_turn::plan_global(&self.env.state, Some(engine), bot).await
    }
}

fn names(plan: &GlobalPlan) -> Vec<String> {
    plan.attempts.iter().map(|a| a.as_ref().map_or("This machine".into(), |p| p.name.clone())).collect()
}

fn both(list: &[&str]) -> (Vec<String>, Vec<String>) {
    let list: Vec<String> = list.iter().map(|s| s.to_string()).collect();
    (list.clone(), list)
}

/// Its last check passed: OpenRouter and NVIDIA list their models to anyone.
fn passed_its_check(env: &Env, id: &str) {
    env.state.profiles.set_custom(id, CustomCheck::new(CheckStatus::Ready, "Connected · 1 model", Vec::new()));
}

async fn out_of_usage(env: &Env, id: &str, until: DateTime<Utc>) {
    env.state.db.record_profile_failure(id, "quota", Some(until)).await.unwrap();
}

// ---- must fail without the change ----

#[tokio::test]
async fn a_service_without_its_key_is_skipped_when_another_account_can_run() {
    let env = setup().await;
    for (space, url) in [("Router", OPENROUTER), ("Nvidia", NVIDIA)] {
        let s = env.space(space).await;
        s.server("No key yet", url, 1, None).await;
        s.server("Home server", OWN, 2, None).await;
        let ben = s.bot("custom").await;
        assert_eq!(s.tried(Engine::Custom, &ben).await, both(&["Home server"]), "{url}");
    }
}

#[tokio::test]
async fn every_service_the_web_app_says_needs_a_key_is_skipped_without_one() {
    let ts = include_str!("../frontend/src/profiles.ts");
    let list = &ts[ts.find("export const CUSTOM_PRESETS").unwrap()..];
    let list = &list[list.find("= [").unwrap()..list.find("\n];").unwrap()];
    let env = setup().await;
    let mut skipped = Vec::new();
    for (i, preset) in list.split(" id: '").skip(1).enumerate() {
        let id = preset.split('\'').next().unwrap();
        let url = preset.split('\'').find(|s| s.starts_with("http")).unwrap();
        let needs = preset.split("needsKey:").nth(1).unwrap().trim_start().starts_with("true");
        let s = env.space(&format!("Space {i}")).await;
        s.server("Preset", url, 1, None).await;
        s.server("Another", "http://localhost:9999/v1", 2, None).await;
        let ben = s.bot("custom").await;
        let want: &[&str] = if needs { &["Another"] } else { &["Preset", "Another"] };
        assert_eq!(s.tried(Engine::Custom, &ben).await, both(want), "{id}");
        if needs {
            skipped.push(id.to_string());
        }
    }
    assert!(skipped.contains(&"openrouter".into()) && skipped.contains(&"nvidia".into()), "{skipped:?}");
}

#[tokio::test]
async fn alone_a_service_without_its_key_does_what_an_api_key_account_does() {
    let env = setup().await;
    let mut seen = Vec::new();
    for (engine, model, name) in [(Engine::Claude, "claude", "Keys"), (Engine::Custom, "custom", "Services")] {
        let s = env.space(name).await;
        match engine {
            Engine::Custom => passed_its_check(&env, &s.server("Only one", OPENROUTER, 1, None).await),
            _ => drop(s.add("claude", "Only one", "api_key", 1, None).await),
        }
        let ben = s.bot(model).await;
        let plan = s.plan(engine, &ben).await;
        seen.push((
            s.tried(engine, &ben).await,
            plan.skipped.map(|p| p.name),
            plan.all_out_until,
            profile_turn::unusable_engines(&env.state, &s.id).await.contains(&engine),
            profile_turn::profile_engines(&env.state, &s.id).await.contains(&engine),
            profile_turn::ready_accounts(&env.state, &s.id).await,
            profile_turn::call_accounts(&env.state, &s.id).await.ready.len(),
        ));
    }
    // Still tried, so its turn says what is wrong; and not counted as able to run
    assert_eq!(seen[0], (both(&["Only one"]), None, None, true, false, 0, 0));
    assert_eq!(seen[1], seen[0]);
}

#[tokio::test]
async fn a_service_without_its_key_doesnt_keep_a_turn_from_waiting_for_the_limit() {
    let env = setup().await;
    let s = env.space("Limits").await;
    let router = s.server("No key yet", OPENROUTER, 1, None).await;
    passed_its_check(&env, &router);
    let home = s.server("Home server", OWN, 2, None).await;
    passed_its_check(&env, &home);
    let ben = s.bot("custom").await;
    let reset = Utc::now() + Duration::hours(3);
    out_of_usage(&env, &home, reset).await;
    let plan = s.plan(Engine::Custom, &ben).await;
    assert_eq!(names(&plan), Vec::<String>::new());
    assert_eq!(plan.all_out_until.map(|t| t.timestamp()), Some(reset.timestamp()));
    // Nor is it the account that comes back first, when it has a limit of its own
    out_of_usage(&env, &router, Utc::now() + Duration::hours(1)).await;
    let calls = profile_turn::call_accounts(&env.state, &s.id).await;
    assert_eq!(calls.limited.map(|(name, _)| name), Some("Home server".into()));
}

/// A server of one's own that wants [`KEY`], and how many times it was asked without it.
async fn own_server() -> (String, Arc<AtomicUsize>) {
    let keyless = Arc::new(AtomicUsize::new(0));
    let count = keyless.clone();
    let models = move |headers: HeaderMap| {
        let count = count.clone();
        async move { answer(&headers, &count) }
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let app = Router::new().route("/v1/models", get(models));
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (url, keyless)
}

fn answer(headers: &HeaderMap, keyless: &AtomicUsize) -> Response {
    if headers.get("authorization").is_some_and(|v| v.as_bytes() == format!("Bearer {KEY}").as_bytes()) {
        return Json(json!({"object": "list", "data": [{"id": "m"}]})).into_response();
    }
    keyless.fetch_add(1, Ordering::SeqCst);
    (StatusCode::UNAUTHORIZED, Json(json!({"error": {"message": "no key"}}))).into_response()
}

const KEYS_AWAY: &str = "ALTER TABLE llm_profile_secrets RENAME TO llm_profile_secrets_away";
const KEYS_BACK: &str = "ALTER TABLE llm_profile_secrets_away RENAME TO llm_profile_secrets";

#[tokio::test]
async fn keys_that_cant_be_read_fail_the_list_as_unreadable_accounts_do() {
    let env = setup().await;
    let s = env.space("Reads").await;
    let (url, _) = own_server().await;
    s.add("claude", "Team key", "api_key", 1, Some(KEY)).await;
    let own = s.server("Home server", &url, 2, Some(KEY)).await;
    let list = format!("/api/profiles?space={}", s.id.as_str());

    env.sql(KEYS_AWAY).await;
    let unreadable = env.call("GET", &list, None).await;
    let body = json!({"code": "server_error", "error": "database error"});
    assert_eq!(unreadable, (StatusCode::INTERNAL_SERVER_ERROR, body));
    // One account's own answer goes by the same rule
    assert_eq!(env.call("POST", &format!("/api/profiles/{own}/check"), None).await, unreadable);
    env.sql(KEYS_BACK).await;

    let (status, v) = env.call("GET", &list, None).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let added: Vec<&Value> = v.as_array().unwrap().iter().filter(|p| p["kind"] != "system").collect();
    assert_eq!(added.len(), 2, "{v}");
    assert!(added.iter().all(|p| p["has_key"] == true), "{v}");

    env.sql("ALTER TABLE llm_profiles RENAME TO llm_profiles_away").await;
    assert_eq!(env.call("GET", &list, None).await, unreadable);
}

#[tokio::test]
async fn keys_that_cant_be_read_leave_no_refusal_behind() {
    let env = setup().await;
    let s = env.space("Checks").await;
    let (url, keyless) = own_server().await;
    let own = s.server("Home server", &url, 1, Some(KEY)).await;
    let list = format!("/api/profiles?space={}", s.id.as_str());
    env.sql(KEYS_AWAY).await;
    env.call("GET", &list, None).await;
    env.call("POST", &format!("/api/profiles/{own}/check"), None).await;
    env.sql(KEYS_BACK).await;
    assert_eq!(keyless.load(Ordering::SeqCst), 0, "its server isn't asked without the key it has");
    let (_, v) = env.call("GET", &list, None).await;
    let own = v.as_array().unwrap().iter().find(|p| p["name"] == "Home server").unwrap();
    assert_eq!((&own["has_key"], &own["custom"]["status"]), (&json!(true), &json!("ready")), "{own}");
}

#[tokio::test]
async fn keys_that_cant_be_read_never_ask_for_a_sign_in() {
    let env = setup().await;
    let s = env.space("Connections").await;
    s.add("claude", "Team key", "api_key", 1, Some(KEY)).await;
    let uri = format!("/api/connections?space={}", s.id.as_str());
    let asks = |v: &Value| {
        let all = v["connections"].as_array().unwrap();
        all.iter().filter(|c| c["name"] == "Team key").map(|c| c["status"].clone()).collect::<Vec<_>>()
    };
    let (status, v) = env.call("GET", &uri, None).await;
    assert_eq!((status, asks(&v)), (StatusCode::OK, vec![json!("connected")]), "{v}");
    env.sql(KEYS_AWAY).await;
    let (status, v) = env.call("GET", &uri, None).await;
    assert_eq!((status, asks(&v)), (StatusCode::OK, vec![]), "{v}");
}

// ---- guards: pass with and without the change ----

#[tokio::test]
async fn guard_a_service_with_its_key_is_tried_first() {
    let env = setup().await;
    for (space, url) in [("Router", OPENROUTER), ("Nvidia", NVIDIA)] {
        let s = env.space(space).await;
        let id = s.server("Has its key", url, 1, Some(KEY)).await;
        s.server("Home server", OWN, 2, None).await;
        let ben = s.bot("custom").await;
        assert_eq!(s.tried(Engine::Custom, &ben).await, both(&["Has its key", "Home server"]), "{url}");
        passed_its_check(&env, &id);
        assert_eq!(profile_turn::ready_accounts(&env.state, &s.id).await, 1, "{url}");
    }
}

#[tokio::test]
async fn guard_a_server_of_ones_own_is_tried_without_a_key() {
    let env = setup().await;
    let own = [
        "http://localhost:23333/api/openai/v1",
        OWN,
        "http://192.168.1.5:1234/v1",
        "https://openrouter.ai.example.com/api/v1",
    ];
    for (i, url) in own.into_iter().enumerate() {
        let s = env.space(&format!("Own {i}")).await;
        let id = s.server("Home server", url, 1, None).await;
        s.server("Another", "http://localhost:9999/v1", 2, None).await;
        let ben = s.bot("custom").await;
        assert_eq!(s.tried(Engine::Custom, &ben).await, both(&["Home server", "Another"]), "{url}");
        passed_its_check(&env, &id);
        assert_eq!(profile_turn::ready_accounts(&env.state, &s.id).await, 1, "{url}");
    }
}
