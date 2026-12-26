//! sign-in-ends-soon: the account list says when a Claude sign-in ends, and nothing else of what
//! `claude auth status` answers. Fake claude and codex CLIs on PATH, no real login. Its own test
//! binary: it changes PATH, HOME and the process env.
#![cfg(unix)]

#[path = "common/exe.rs"]
mod exe;
#[path = "common/logs.rs"]
mod logs;

use axum::{
    body::{to_bytes, Body},
    http::Request,
    Router,
};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::Database,
    router::LayaRouter,
    server::{create_router, AppState},
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::OnceLock;
use tokio::sync::{Mutex, MutexGuard};
use tower::ServiceExt;

/// `auth status` answers with `$FAKE_DIR/status.json`; a finished sign-in puts `next.json` there.
const FAKE_CLAUDE: &str = r#"#!/bin/sh
# A profile's claude gets kwnt's provider overrides first, as `claude --settings <json> auth …`
if [ "$1" = --settings ]; then shift 2; fi
case "$1 $2" in
  "--version "*) echo "2.1.358 (Claude Code)" ;;
  "auth status") cat "$FAKE_DIR/status.json" ;;
  "auth login")
    echo "If the browser didn't open, visit: https://claude.com/cai/oauth/authorize?code=true&state=STATE987"
    printf 'Paste code here if prompted > '
    read code
    cp "$FAKE_DIR/next.json" "$FAKE_DIR/status.json"; echo "Login successful." ;;
  "auth logout") echo '{"loggedIn":false,"authMethod":"none"}' > "$FAKE_DIR/status.json" ;;
esac
"#;

const FAKE_CODEX: &str = r#"#!/bin/sh
case "$1 $2" in
  "--version "*) echo "codex-cli 0.162.1" ;;
  "login status") echo "Logged in using ChatGPT, loginExpiresAt 2026-12-28T10:00:00.000Z" ;;
  "debug models") echo '{"models":[]}' ;;
esac
"#;

struct Env {
    app: Router,
    state: AppState,
    dir: &'static PathBuf,
    _tmp: tempfile::TempDir,
    _one_at_a_time: MutexGuard<'static, ()>,
}

async fn setup(hosted: bool) -> Env {
    static ONE: Mutex<()> = Mutex::const_new(());
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    logs::install();
    let one_at_a_time = ONE.lock().await;
    let dir = DIR.get_or_init(|| {
        let dir = tempfile::tempdir().unwrap().keep();
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        for (name, script) in [("claude", FAKE_CLAUDE), ("codex", FAKE_CODEX)] {
            exe::write_executable(bin.join(name), script);
        }
        std::env::set_var("PATH", format!("{}:/usr/bin:/bin", bin.display()));
        std::env::set_var("HOME", &dir);
        std::env::set_var("FAKE_DIR", &dir);
        for var in [
            "ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "OPENAI_API_KEY", "CODEX_API_KEY", "XAI_API_KEY", "MISTRAL_API_KEY",
            "OLLAMA_MODEL", "CLAUDE_CONFIG_DIR", "CODEX_HOME", "CLAUDE_CODE_OAUTH_TOKEN",
        ] {
            std::env::remove_var(var);
        }
        std::env::set_var("OLLAMA_URL", "http://127.0.0.1:9");
        dir
    });
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    let config = Config {
        data_dir: tmp.path().to_path_buf(),
        laya_url: "http://127.0.0.1:9".into(),
        browser_cdp_url: Some("http://127.0.0.1:9".into()),
        hosted,
        ..Config::default()
    };
    let state = AppState::new(
        config.clone(),
        db,
        ToolRunner::new(tmp.path().join("workspace")),
        PermissionBroker::new(),
        LayaRouter::new(config.laya_url.clone()),
    );
    Env { app: create_router(state.clone()), state, dir, _tmp: tmp, _one_at_a_time: one_at_a_time }
}

fn signed_in(ends: Value) -> Value {
    json!({"loggedIn": true, "authMethod": "claude.ai", "loginExpiresAt": ends})
}

impl Env {
    async fn text(&self, method: &str, uri: &str, body: Option<Value>) -> String {
        let req = Request::builder().method(method).uri(uri).header("content-type", "application/json");
        let body = body.map(|v| Body::from(v.to_string())).unwrap_or_else(Body::empty);
        let resp = self.app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
        let status = resp.status();
        let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let text = String::from_utf8(bytes.to_vec()).unwrap();
        assert!(status.is_success(), "{method} {uri}: {status} {text}");
        text
    }

    async fn call(&self, method: &str, uri: &str, body: Option<Value>) -> Value {
        let text = self.text(method, uri, body).await;
        serde_json::from_str(&text).unwrap_or(Value::Null)
    }

    /// What `claude auth status` answers from now on; kwnt asks it afresh.
    fn claude_says(&self, status: &Value) {
        std::fs::write(self.dir.join("status.json"), status.to_string()).unwrap();
        self.state.profiles.invalidate("prf_system_claude");
    }

    /// `sign_in_ends` of one account of the list, which always has the field.
    async fn ends(&self, list: &str, id: &str) -> Value {
        let profiles = self.call("GET", list, None).await;
        let p = profiles.as_array().unwrap().iter().find(|p| p["id"] == id).unwrap_or_else(|| panic!("no {id}: {profiles}"));
        p.get("sign_in_ends").unwrap_or_else(|| panic!("no sign_in_ends: {p}")).clone()
    }

    async fn claude_ends(&self) -> Value {
        self.ends("/api/profiles", "prf_system_claude").await
    }
}

#[tokio::test]
async fn the_account_list_says_when_a_claude_sign_in_ends() {
    let env = setup(false).await;
    for (says, want) in [
        ("2026-12-28T10:00:00.123Z", "2026-12-28T10:00:00Z"),
        ("2026-12-28T01:30:00+02:00", "2026-12-27T23:30:00Z"),
        // A plain date stays one: it is a day where the person is, not midnight in London
        ("2026-12-28", "2026-12-28"),
    ] {
        env.claude_says(&signed_in(json!(says)));
        assert_eq!(env.claude_ends().await, want, "{says}");
    }
    // An added account is asked with its own config dir
    let added = env.call("POST", "/api/profiles", Some(json!({"engine": "claude", "name": "Work", "kind": "cli_home"}))).await;
    assert_eq!(env.ends("/api/profiles", added["id"].as_str().unwrap()).await, "2026-12-28", "{added}");
}

#[tokio::test]
async fn anything_that_is_not_a_date_of_a_claude_sign_in_is_none() {
    let env = setup(false).await;
    let ends = "2026-12-28T10:00:00.000Z";
    for says in [
        json!({"loggedIn": true, "authMethod": "claude.ai"}),
        signed_in(Value::Null),
        signed_in(json!("")),
        signed_in(json!("soon")),
        signed_in(json!("2026-13-40")),
        signed_in(json!("2026-12-28 10:00")),
        signed_in(json!("2026-12-28T10:00:00")),
        signed_in(json!(1798452000000_i64)),
        signed_in(json!({"at": ends})),
        signed_in(json!(format!("{ends} me@example.com"))),
        // Not a sign-in someone can make again in Settings
        json!({"loggedIn": false, "authMethod": "none", "loginExpiresAt": ends}),
        json!({"loggedIn": true, "authMethod": "third_party", "apiProvider": "bedrock", "loginExpiresAt": ends}),
        json!({"loggedIn": true, "authMethod": "oauth_token", "loginExpiresAt": ends}),
    ] {
        env.claude_says(&says);
        assert_eq!(env.claude_ends().await, Value::Null, "{says}");
    }
    env.claude_says(&signed_in(json!(ends)));
    assert_eq!(env.ends("/api/profiles", "prf_system_codex").await, Value::Null, "only Claude Code gives a date");
    env.state.db.set_setting("anthropic_api_key", "sk-ant-made-up").await.unwrap();
    assert_eq!(env.claude_ends().await, Value::Null, "with a key saved, turns don't use the sign-in");
}

/// kwant Cloud: the account is the provider's, and nobody here can sign it in.
#[tokio::test]
async fn a_hosted_kwant_gives_no_date() {
    let env = setup(true).await;
    env.claude_says(&signed_in(json!("2026-12-28T10:00:00.000Z")));
    assert_eq!(env.claude_ends().await, Value::Null);
}

#[tokio::test]
async fn nothing_else_of_the_answer_gets_out() {
    let log = logs::capture();
    let env = setup(false).await;
    env.claude_says(&json!({
        "loggedIn": true, "authMethod": "claude.ai", "loginExpiresAt": "2026-12-28T10:00:00.000Z", "email": "ann@example.com",
        "orgId": "private-org-id", "orgName": "private-org-name", "planTier": "private-plan", "subscriptionType": "private-subscription",
        "configDirectory": "/private-config", "projectsDirectory": "/private-projects",
        "storedLoginOrganizationUuid": "private-uuid", "storedClaudeAiLogin": {"email": "private-stored"},
    }));
    let mut seen = String::new();
    for (method, uri) in [("GET", "/api/profiles"), ("POST", "/api/engines/recheck"), ("GET", "/api/engines"), ("GET", "/api/settings")] {
        seen.push_str(&env.text(method, uri, None).await);
    }
    assert!(seen.contains("2026-12-28T10:00:00Z"), "the date is there: {seen}");
    assert!(!seen.contains("private-"), "{seen}");
    for text in ["private-", "2026-12-28T10:00:00", "ann@example.com"] {
        assert_eq!(log.lines_with(text), Vec::<String>::new());
    }
}

/// "Sign in again" on this computer's own account: the list has the new date at once, in every
/// space, not when the last check is a minute old.
#[tokio::test]
async fn signing_in_again_shows_the_new_date_at_once() {
    let env = setup(false).await;
    let space = env.call("POST", "/api/spaces", Some(json!({"name": "Studio"}))).await;
    let space = space["id"].as_str().unwrap();
    let there = (format!("/api/profiles?space={space}"), format!("prf_system_claude_{space}"));
    env.claude_says(&signed_in(json!("2026-12-27T10:00:00.000Z")));
    assert_eq!(env.claude_ends().await, "2026-12-27T10:00:00Z");
    assert_eq!(env.ends(&there.0, &there.1).await, "2026-12-27T10:00:00Z");

    std::fs::write(env.dir.join("next.json"), signed_in(json!("2027-01-24T10:00:00.000Z")).to_string()).unwrap();
    let sid = env.call("POST", "/api/engines/claude/login", None).await["session_id"].as_str().unwrap().to_string();
    let done = env.call("POST", &format!("/api/engines/claude/login/{sid}/code"), Some(json!({"code": "GOODCODE123#STATE987"}))).await;
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(env.claude_ends().await, "2027-01-24T10:00:00Z");
    assert_eq!(env.ends(&there.0, &there.1).await, "2027-01-24T10:00:00Z");

    env.call("POST", "/api/engines/claude/logout", None).await;
    assert_eq!(env.claude_ends().await, Value::Null, "signed out: no date");
}
