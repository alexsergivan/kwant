//! api-dollars-count: a bot on an API key counts toward the daily and monthly dollar limits at list
//! price. kwant only gives list prices when the account talks to the provider's own host, so this
//! binary sends outgoing http through a local proxy (`http_proxy`) that answers as
//! `api.openai.com`: the whole turn is real, with no test hook in the product. Its own test
//! binary: the proxy and PATH are process-wide.

#[path = "common/exe.rs"]
mod exe;

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    routing::{get, post},
    Json, Router,
};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::Database,
    router::LayaRouter,
    server::{create_router, spend_stop, AppState},
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::sync::OnceLock;
use std::time::Duration;
use tower::ServiceExt;

/// $2/M in and $10/M out at list price.
const MODEL: &str = "gpt-6-sol";
/// What every fake call costs at list price: 5,000 tokens in and 9,000 out on [`MODEL`], or 5,000
/// out on Claude Opus 5.5.
const CALL_USD: f64 = 0.10;
const CALL_TOKENS: u64 = 14_000;

/// One model call of Claude Opus 5.5 ($0.10 at list price), then a result that reports $0.42;
/// with STAYOPEN it never finishes.
const FAKE_CLAUDE: &str = r#"#!/bin/sh
case "$1" in
  auth) echo '{"loggedIn":true}'; exit 0 ;;
esac
for a; do last="$a"; done
echo '{"type":"assistant","message":{"id":"msg_1","model":"claude-opus-5-5","usage":{"input_tokens":0,"output_tokens":5000}}}'
case "${last##*Current User Request:}" in *STAYOPEN*) exec sleep 120 ;; esac
echo '{"type":"result","is_error":false,"num_turns":1,"result":"answer","total_cost_usd":0.42,"usage":{"input_tokens":0,"cache_creation_input_tokens":0,"cache_read_input_tokens":0,"output_tokens":5000},"modelUsage":{"claude-opus-5-5":{"outputTokens":5000}}}'
"#;

/// An OpenAI Chat Completions server. Each reply reports [`CALL_TOKENS`]. With STAYOPEN in the prompt
/// the first call answers without text, and the call that asks again never answers.
async fn completions(Json(body): Json<Value>) -> Json<Value> {
    let hang = body["messages"].to_string().contains("STAYOPEN");
    if hang && body["stream"] != true {
        std::future::pending::<()>().await;
    }
    let content = if hang { Value::Null } else { json!("answer") };
    Json(json!({
        "choices": [{"message": {"role": "assistant", "content": content}, "finish_reason": "stop"}],
        "usage": {"prompt_tokens": 5_000, "completion_tokens": 9_000, "total_tokens": CALL_TOKENS},
    }))
}

/// Starts the fake server once, on its own thread so it outlives each test's runtime, makes it
/// the http proxy for everything but loopback, and puts the fake claude on PATH. Returns its root.
fn fakes() -> &'static str {
    static ROOT: OnceLock<String> = OnceLock::new();
    ROOT.get_or_init(|| {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let root = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
                let app = Router::new()
                    .route("/v1/models", get(|| async { Json(json!({"data": [{"id": MODEL}]})) }))
                    .route("/v1/chat/completions", post(completions));
                axum::serve(tokio::net::TcpListener::from_std(listener).unwrap(), app).await.unwrap();
            })
        });
        for var in ["http_proxy", "HTTP_PROXY"] {
            std::env::set_var(var, &root);
        }
        for var in ["all_proxy", "ALL_PROXY"] {
            std::env::remove_var(var);
        }
        for var in ["no_proxy", "NO_PROXY"] {
            std::env::set_var(var, "127.0.0.1,localhost");
        }
        let bin = tempfile::tempdir().unwrap().keep().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        exe::write_executable(bin.join("claude"), FAKE_CLAUDE);
        std::env::set_var("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()));
        root
    })
}

async fn ok(app: &Router, method: &str, uri: &str, body: Option<Value>) -> Value {
    let req = Request::builder().method(method).uri(uri).header("content-type", "application/json");
    let body = body.map(|v| Body::from(v.to_string())).unwrap_or_else(Body::empty);
    let resp = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let s: StatusCode = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    let v = serde_json::from_slice(&bytes).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into()));
    assert!(s.is_success(), "{method} {uri}: {s} {v}");
    v
}

struct Env {
    app: Router,
    state: AppState,
    /// The bot under test and its space.
    bot: String,
    space: String,
    _tmp: tempfile::TempDir,
}

async fn setup() -> Env {
    fakes();
    let tmp = tempfile::tempdir().unwrap();
    let config = Config {
        data_dir: tmp.path().to_path_buf(),
        laya_url: "http://127.0.0.1:9".into(),
        browser_cdp_url: Some("http://127.0.0.1:9".into()),
        ..Config::default()
    };
    let db = Database::init(tmp.path()).await.unwrap();
    let tools = ToolRunner::new(tmp.path().join("workspace"));
    let state = AppState::new(config.clone(), db, tools, PermissionBroker::new(), LayaRouter::new(config.laya_url.clone()));
    // No server listens for kwant's own tools here
    state.db.set_setting("agent_tools", "off").await.unwrap();
    Env { app: create_router(state.clone()), state, bot: String::new(), space: "default".into(), _tmp: tmp }
}

/// A bot with an API key on the OpenAI-format server at `base_url`, in its own space.
async fn api_bot(base_url: &str) -> Env {
    let mut env = setup().await;
    let space = ok(&env.app, "POST", "/api/spaces", Some(json!({"name": "Keys", "icon": "🔑", "this_machine_enabled": false}))).await;
    env.space = space["id"].as_str().unwrap().to_string();
    let account = json!({"engine": "custom", "kind": "custom_api", "name": "Key", "protocol": "openai-chat",
        "base_url": base_url, "api_key": "sk-test-0123456789", "model": MODEL});
    ok(&env.app, "POST", &format!("/api/profiles?space={}", env.space), Some(account)).await;
    env.add_bot("api", "custom").await;
    env
}

/// A bot on this computer's claude CLI (the fake one).
async fn claude_bot() -> Env {
    let mut env = setup().await;
    env.add_bot("cli", "claude").await;
    env
}

impl Env {
    async fn add_bot(&mut self, driver: &str, model: &str) {
        let bot = json!({"name": "Ann", "title": "Tester", "persona_prompt": "Test persona", "avatar_sprite": "s",
            "driver_type": driver, "preferred_model": model});
        self.bot = ok(&self.app, "POST", &self.scoped("/api/kwants"), Some(bot)).await["id"].as_str().unwrap().to_string();
    }

    fn scoped(&self, path: &str) -> String {
        if self.space == "default" {
            path.into()
        } else {
            format!("{path}?space={}", self.space)
        }
    }

    async fn say(&self, prompt: &str) {
        ok(&self.app, "POST", "/api/chat/send", Some(json!({"kwant_id": self.bot, "prompt": prompt, "sender_id": "user"}))).await;
    }

    async fn budget(&self) -> Value {
        ok(&self.app, "GET", &format!("/api/kwants/{}/budget", self.bot), None).await
    }

    /// The bot's running turn, if any.
    async fn running(&self) -> Option<Value> {
        let turns = ok(&self.app, "GET", &self.scoped("/api/turns"), None).await;
        turns["turns"].as_array().unwrap().iter().find(|t| t["kwant_id"] == self.bot.as_str()).cloned()
    }

    /// Waits until the bot's turn is over and booked: `tokens` or `usd` moved past what it was.
    async fn booked_after(&self, tokens: u64, usd: f64) -> Value {
        let mut b = Value::Null;
        for _ in 0..300 {
            b = self.budget().await;
            let moved = b["used_tokens"].as_u64().unwrap() > tokens || b["used_usd"].as_f64().unwrap() > usd;
            if moved && self.running().await.is_none() {
                return self.budget().await;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let said = self.state.db.list_messages(&self.bot, 50).await.unwrap();
        panic!("the turn booked nothing: {b}\n{:#?}", said.iter().map(|m| (&m.sender_id, &m.text)).collect::<Vec<_>>());
    }

    /// Starts a turn that hangs after one priced call, and stops it once its live cost shows.
    async fn stop_after_one_call(&self) -> Value {
        self.say("STAYOPEN please").await;
        let mut seen = Value::Null;
        for _ in 0..300 {
            if let Some(t) = self.running().await {
                seen = t;
                if near(&seen["live"]["cost_usd"], CALL_USD) {
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(near(&seen["live"]["cost_usd"], CALL_USD), "the running turn shows what it cost so far: {seen}");
        let stopped = ok(&self.app, "POST", "/api/chat/cancel", Some(json!({"kwant_id": self.bot}))).await;
        assert_eq!(stopped["cancelled"].as_u64(), Some(1), "{stopped}");
        self.booked_after(0, 0.0).await
    }

    async fn today_usd(&self) -> Value {
        ok(&self.app, "GET", "/api/usage/today", None).await["today_usd"].clone()
    }
}

fn near(v: &Value, want: f64) -> bool {
    v.as_f64().is_some_and(|got| (got - want).abs() < 1e-9)
}

#[tokio::test]
async fn an_api_bot_counts_at_list_price_and_pauses_at_its_dollar_budget() {
    let env = api_bot("http://api.openai.com/v1").await;
    spend_stop::book_turn(&env.state, &env.bot, 0, Some(0.95), true).await;
    let b = ok(&env.app, "POST", &format!("/api/kwants/{}/budget", env.bot), Some(json!({"budget_usd": 1.0}))).await;
    assert_eq!(b["state"], "warn", "{b}");

    env.say("hello").await;
    let b = env.booked_after(0, 0.95).await;
    assert_eq!(b["used_tokens"].as_u64(), Some(CALL_TOKENS), "one call: {b}");
    assert!(near(&b["used_usd"], 0.95 + CALL_USD), "the month goes up by the list price, once: {b}");
    let today = env.today_usd().await;
    assert!(near(&today, 0.95 + CALL_USD), "and so does the day: {today}");
    assert_eq!((b["state"].as_str(), b["over"].as_str()), (Some("paused"), Some("usd")), "{b}");
}

#[tokio::test]
async fn a_stopped_api_turn_books_what_it_cost_so_far() {
    let env = api_bot("http://api.openai.com/v1").await;
    let b = env.stop_after_one_call().await;
    assert!(near(&b["used_usd"], CALL_USD), "{b}");
    let today = env.today_usd().await;
    assert!(near(&today, CALL_USD), "{today}");
}

#[tokio::test]
async fn a_stopped_claude_turn_books_what_it_cost_so_far() {
    let env = claude_bot().await;
    let b = env.stop_after_one_call().await;
    assert_eq!(b["used_tokens"].as_u64(), Some(5_000), "{b}");
    assert!(near(&b["used_usd"], CALL_USD), "{b}");
    let today = env.today_usd().await;
    assert!(near(&today, CALL_USD), "{today}");
}

/// The engine's own number wins: $0.42, not the $0.10 its call costs at list price, nor both.
#[tokio::test]
async fn a_reported_cost_wins_over_the_list_price() {
    let env = claude_bot().await;
    env.say("hello").await;
    let b = env.booked_after(0, 0.0).await;
    assert!(near(&b["used_usd"], 0.42), "{b}");
}

/// The same model through another server: its price there isn't known, so only tokens count.
#[tokio::test]
async fn an_unknown_price_books_tokens_and_no_dollars() {
    let env = api_bot(&format!("{}/v1", fakes())).await;
    env.say("hello").await;
    let b = env.booked_after(0, 0.0).await;
    assert_eq!(b["used_tokens"].as_u64(), Some(CALL_TOKENS), "{b}");
    assert_eq!((b["used_usd"].as_f64(), b["cost_reported"].as_bool()), (Some(0.0), Some(false)), "{b}");
}
