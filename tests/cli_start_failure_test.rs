//! cli-start-failure-is-a-failure: a claude that can't be started at all ends the turn as a failed
//! one, with a plain sentence and Retry, and a hand-off on it shows as failed. The system's error
//! used to be saved as the bot's reply, and the hand-off carried on as if it were done.
//! The claude on PATH is a script whose interpreter doesn't exist, so it is found but can't be
//! started. Its own test binary: it changes PATH.

#[path = "common/exe.rs"]
mod exe;

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::Database,
    drivers::{engines::EngineId, RuntimeEvent},
    router::LayaRouter,
    server::{create_router, AppState},
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;
use tower::ServiceExt;

const UNSTARTABLE_CLAUDE: &str = "#!/nonexistent/kwnt-test-interpreter\n";

fn unstartable_claude() {
    static DONE: OnceLock<PathBuf> = OnceLock::new();
    DONE.get_or_init(|| {
        let bin = tempfile::tempdir().unwrap().keep().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        exe::write_executable(bin.join("claude"), UNSTARTABLE_CLAUDE);
        std::env::set_var("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()));
        bin
    });
}

/// The whole sentence, with the place only where it is right (the tests may run in a container).
fn couldnt_start() -> String {
    let place = match kwnt::doctor::Platform::detect() {
        kwnt::doctor::Platform::Docker => "",
        _ => " on this computer",
    };
    format!("kwant couldn't start Claude{place}. Check that it's installed, then try again. If it still doesn't start, the reason is in kwant's log.")
}

/// Nothing of the system's error or kwant's inner layers.
fn assert_plain(text: &str) {
    for internal in ["driver failed", "Driver execution error", "Execution error", "os error", "No such file"] {
        assert!(!text.contains(internal), "{internal:?} in {text:?}");
    }
}

async fn call(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let req = Request::builder().method(method).uri(uri).header("content-type", "application/json");
    let body = body.map(|v| Body::from(v.to_string())).unwrap_or_else(Body::empty);
    let resp = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let s = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (s, serde_json::from_slice(&bytes).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into())))
}

struct Env {
    app: Router,
    state: AppState,
    _tmp: tempfile::TempDir,
}

async fn setup() -> Env {
    unstartable_claude();
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let db = Database::init(&data).await.unwrap();
    // Laya is unreachable: turns use the bot's preferred model, the claude on PATH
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
    // No server listens for kwant's own tools here, and a turn that can't reach them says so
    state.db.set_setting("agent_tools", "off").await.unwrap();
    Env { app: create_router(state.clone()), state, _tmp: tmp }
}

impl Env {
    async fn bot(&self, name: &str) -> String {
        let body = json!({
            "name": name, "title": "Tester", "persona_prompt": "Test persona",
            "avatar_sprite": "s", "driver_type": "cli", "preferred_model": "claude",
        });
        let (s, v) = call(&self.app, "POST", "/api/kwants", Some(body)).await;
        assert!(s.is_success(), "{s} {v}");
        v["id"].as_str().unwrap().to_string()
    }

    /// Sends `prompt` in the bot's own chat and waits for its turn to end.
    async fn turn(&self, kwant_id: &str, prompt: &str) {
        let mut rx = self.state.event_sender.subscribe();
        let body = json!({"kwant_id": kwant_id, "prompt": prompt, "sender_id": "user"});
        let (s, v) = call(&self.app, "POST", "/api/chat/send", Some(body)).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        tokio::time::timeout(Duration::from_secs(60), async {
            while let Ok(e) = rx.recv().await {
                if matches!(&e, RuntimeEvent::TurnEnded { kwant_id: k, .. } if k == kwant_id) {
                    break;
                }
            }
        })
        .await
        .expect("the turn did not end");
    }

    /// The `stopped` asks in Needs you.
    async fn stopped_asks(&self) -> Vec<Value> {
        let (s, away) = call(&self.app, "GET", "/api/away", None).await;
        assert_eq!(s, StatusCode::OK, "{away}");
        away["waiting"].as_array().unwrap().iter().filter(|i| i["kind"] == "stopped").cloned().collect()
    }
}

#[tokio::test]
async fn a_chat_turn_whose_claude_cant_start_is_saved_as_a_failed_turn() {
    let env = setup().await;
    let kid = env.bot("Clio").await;
    let before = env.state.engines.status(EngineId::Claude);
    env.turn(&kid, "hello").await;

    let (s, msgs) = call(&env.app, "GET", &format!("/api/channels/{kid}/messages"), None).await;
    assert_eq!(s, StatusCode::OK, "{msgs}");
    let saved: Vec<&Value> = msgs.as_array().unwrap().iter().filter(|m| m["sender_role"] == "kwant").collect();
    assert_eq!(saved.len(), 1, "one line, tried once: {saved:?}");
    let text = saved[0]["text"].as_str().unwrap();
    assert_plain(text);
    assert_eq!(text, format!("⚠️ [Clio] Couldn't finish this reply: {}", couldnt_start()));
    let meta: Value = serde_json::from_str(saved[0]["meta"].as_str().unwrap_or("null")).unwrap();
    assert_eq!(meta["kind"], "turn_failed", "the chat offers Retry on it: {meta}");

    // The ask is recorded right after the line: allow it a moment on a slow runner
    let mut asks = env.stopped_asks().await;
    for _ in 0..50 {
        if !asks.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        asks = env.stopped_asks().await;
    }
    assert_eq!(asks.len(), 1, "{asks:?}");
    assert_eq!(asks[0]["message_id"], saved[0]["id"]);
    // A missing program says nothing about the account: claude isn't marked signed out or used up
    assert_eq!(env.state.engines.status(EngineId::Claude), before);
}

#[tokio::test]
async fn a_hand_off_whose_claude_cant_start_is_failed_not_done() {
    let env = setup().await;
    let (lead, specialist) = (env.bot("Lead").await, env.bot("Clio").await);
    let body = json!({
        "lead_kwant_id": lead, "specialist_kwant_id": specialist, "kwant_id": lead,
        "task": "Read the launch notes", "title": "Launch notes", "continue_lead": false,
    });
    let (s, d) = call(&env.app, "POST", "/api/delegations", Some(body)).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{d}");
    let id = d["id"].as_str().unwrap();
    let mut ended = None;
    for _ in 0..600 {
        let d = env.state.db.get_delegation(id).await.unwrap().unwrap();
        if !matches!(d.status.as_str(), "queued" | "running") {
            ended = Some(d);
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let ended = ended.expect("the hand-off did not end");
    assert_eq!(ended.status, "failed");
    let error = ended.error.unwrap_or_default();
    assert_plain(&error);
    assert!(error.contains(&couldnt_start()), "{error:?}");
}
