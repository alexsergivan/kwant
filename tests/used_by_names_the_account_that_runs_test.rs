//! used-by-names-the-account-that-runs: on Connections, a bot on automatic is listed at the first account of an AI that
//! has the key it needs, not at one no turn can start on. A pinned bot, one kept on its account, and one whose account is
//! out of usage or signed out stay where they were, so the row still says who is affected.
//!
//! Accounts are made in the database with made-up keys; no turn runs and nothing leaves this computer.

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use chrono::{Duration, Utc};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{
        models::{NewLlmProfile, ProfileKey},
        spaces::SpaceId,
        Database,
    },
    drivers::engines::EngineId,
    profiles::ProfileStatus,
    router::LayaRouter,
    server::{create_router, AppState},
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::collections::HashSet;
use tower::ServiceExt;

const KEY: Option<&str> = Some("sk-made-up-0123456789");

/// One space without This machine, so only the accounts a test adds count.
struct Env {
    app: Router,
    state: AppState,
    space: SpaceId,
    tmp: tempfile::TempDir,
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
    let mut env = Env { app: create_router(state.clone()), state, space: SpaceId::new("unset"), tmp };
    let body = json!({"name": "Accounts", "icon": "🧪", "this_machine_enabled": false});
    let (s, v) = env.call("POST", "/api/spaces", Some(body)).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    env.space = SpaceId::new(v["id"].as_str().unwrap());
    env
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

    async fn add(&self, name: &str, kind: &str, priority: i64, key: Option<&str>) -> String {
        let home = self.tmp.path().join(format!("{name}-login"));
        let new = NewLlmProfile {
            engine: "claude".into(),
            name: name.into(),
            kind: kind.into(),
            home_dir: (kind == "cli_home").then(|| home.to_string_lossy().into_owned()),
            priority,
            enabled: true,
            is_default: false,
        };
        let id = self.state.db.create_profile(&self.space, &new).await.unwrap().id;
        if let Some(key) = key {
            self.state.db.set_profile_key(&id, &ProfileKey(key.into())).await.unwrap();
        }
        id
    }

    /// An account with a login of its own, whose last check said signed in or out.
    async fn login(&self, name: &str, priority: i64, signed_in: bool) -> String {
        let id = self.add(name, "cli_home", priority, None).await;
        self.state.profiles.set_status(&id, ProfileStatus { signed_in: Some(signed_in), ..Default::default() });
        id
    }

    async fn ben(&self, model: &str) -> String {
        let body = json!({"name": "Ben", "title": "Tester", "persona_prompt": "Test persona", "avatar_sprite": "s",
            "driver_type": "api", "preferred_model": model});
        let (s, v) = self.call("POST", &format!("/api/kwants?space={}", self.space.as_str()), Some(body)).await;
        assert!(s.is_success(), "{s} {v}");
        v["id"].as_str().unwrap().to_string()
    }

    async fn out_of_usage(&self, id: &str) {
        self.state.db.record_profile_failure(id, "quota", Some(Utc::now() + Duration::hours(3))).await.unwrap();
    }

    /// Every account that names Ben, with its status, in the list's order.
    async fn named(&self) -> Vec<(String, String)> {
        let (s, v) = self.call("GET", &format!("/api/connections?space={}", self.space.as_str()), None).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        let text = |c: &Value, key: &str| c[key].as_str().unwrap().to_string();
        v["connections"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c["kind"] == "account" && c["used_by"].as_array().unwrap().iter().any(|u| u["name"] == "Ben"))
            .map(|c| (text(c, "name"), text(c, "status")))
            .collect()
    }
}

fn at(name: &str, status: &str) -> Vec<(String, String)> {
    vec![(name.into(), status.into())]
}

// ---- must fail without the change ----

#[tokio::test]
async fn a_bot_on_automatic_is_listed_at_the_first_account_with_a_key() {
    let env = setup().await;
    env.add("No key", "api_key", 1, None).await;
    env.add("Has key", "api_key", 2, KEY).await;
    env.ben("auto").await;
    assert_eq!(env.named().await, at("Has key", "connected"));
}

#[tokio::test]
async fn it_passes_over_every_account_without_a_key() {
    let env = setup().await;
    env.add("No key", "api_key", 1, None).await;
    env.add("No key either", "api_key", 2, None).await;
    env.add("Has key", "api_key", 3, KEY).await;
    env.ben("auto").await;
    assert_eq!(env.named().await, at("Has key", "connected"));
}

#[tokio::test]
async fn it_is_listed_at_an_account_that_is_only_out_of_usage() {
    let env = setup().await;
    env.add("No key", "api_key", 1, None).await;
    let next = env.add("Has key", "api_key", 2, KEY).await;
    env.add("Spare", "api_key", 3, KEY).await;
    env.out_of_usage(&next).await;
    env.ben("auto").await;
    assert_eq!(env.named().await, at("Has key", "limited"), "the row says who waits for it");
}

#[tokio::test]
async fn it_is_never_moved_to_an_account_that_cant_run_it() {
    let env = setup().await;
    env.add("No key", "api_key", 1, None).await;
    env.login("Signed out", 2, false).await;
    let refused = env.add("Refused", "api_key", 3, KEY).await;
    env.state.db.record_profile_failure(&refused, "auth", None).await.unwrap();
    env.ben("auto").await;
    // Nothing can run it: the first account keeps it, and keeps asking for its key
    assert_eq!(env.named().await, at("No key", "needs_sign_in"));

    env.add("Works", "api_key", 4, KEY).await;
    assert_eq!(env.named().await, at("Works", "connected"));
    // An engine turned off in Settings is off for its accounts too
    env.state.engines.set_disabled(HashSet::from([EngineId::AnthropicApi]));
    assert_eq!(env.named().await, at("No key", "needs_sign_in"));
}

// ---- the same before and after ----

#[tokio::test]
async fn a_pinned_bot_stays_at_the_first_account() {
    let env = setup().await;
    env.add("No key", "api_key", 1, None).await;
    env.add("Has key", "api_key", 2, KEY).await;
    env.ben("claude").await;
    assert_eq!(env.named().await, at("No key", "needs_sign_in"));
}

#[tokio::test]
async fn a_bot_kept_on_its_account_stays_there() {
    let env = setup().await;
    let first = env.add("No key", "api_key", 1, None).await;
    env.add("Has key", "api_key", 2, KEY).await;
    let ben = env.ben("auto").await;
    env.state.db.set_kwant_binding(&ben, Some(Some(&first)), Some(false)).await.unwrap();
    assert_eq!(env.named().await, at("No key", "needs_sign_in"));
}

#[tokio::test]
async fn without_a_key_anywhere_it_stays_at_the_first_account() {
    let env = setup().await;
    env.add("No key", "api_key", 1, None).await;
    env.add("No key either", "api_key", 2, None).await;
    env.ben("auto").await;
    assert_eq!(env.named().await, at("No key", "needs_sign_in"));
}

#[tokio::test]
async fn out_of_usage_it_stays_at_the_first_account() {
    // With its key and without: either way the page shows the limit, and who it holds up
    for key in [KEY, None] {
        let env = setup().await;
        let first = env.add("First", "api_key", 1, key).await;
        env.add("Has key", "api_key", 2, KEY).await;
        env.out_of_usage(&first).await;
        env.ben("auto").await;
        assert_eq!(env.named().await, at("First", "limited"), "with its key: {}", key.is_some());
    }
}

/// Only a missing key moves a bot. A refused sign-in shows as signed out too, though a turn still tries it first.
#[tokio::test]
async fn signed_out_it_stays_at_the_first_account() {
    let env = setup().await;
    let first = env.login("First", 1, false).await;
    env.add("Has key", "api_key", 2, KEY).await;
    env.ben("auto").await;
    assert_eq!(env.named().await, at("First", "needs_sign_in"));

    env.state.profiles.set_status(&first, ProfileStatus { signed_in: Some(true), ..Default::default() });
    assert_eq!(env.named().await, at("First", "connected"));
    env.state.db.record_profile_failure(&first, "auth", None).await.unwrap();
    assert_eq!(env.named().await, at("First", "needs_sign_in"));
}

#[tokio::test]
async fn when_that_cant_be_read_it_stays_at_the_first_account() {
    let env = setup().await;
    env.add("No key", "api_key", 1, None).await;
    env.add("Has key", "api_key", 2, KEY).await;
    env.ben("auto").await;
    let opts = sqlx::sqlite::SqliteConnectOptions::new().filename(env.tmp.path().join("data").join("kwnt.db"));
    let raw = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect_with(opts).await.unwrap();
    sqlx::query("ALTER TABLE llm_profile_state RENAME TO llm_profile_state_away").execute(&raw).await.unwrap();
    raw.close().await;
    assert_eq!(env.named().await, at("No key", "needs_sign_in"));
}
