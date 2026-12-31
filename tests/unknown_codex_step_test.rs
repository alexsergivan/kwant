//! Codex reports a step of a kind kwant doesn't know (a helper bot of its own, say). It may have done
//! something, so the turn isn't started over: not on another account, and not at a limit's reset.
//! Fake claude and codex CLIs on PATH. Its own test binary: it changes PATH, HOME and the process env.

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
    router::LayaRouter,
    server::{create_router, routes, AppState},
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::Duration;
use tokio::sync::{Mutex, MutexGuard};
use tower::ServiceExt;

const FAKE_CLAUDE: &str = r#"#!/bin/sh
case "$1" in
  --version) echo "7.0.1 (Claude Code)"; exit 0 ;;
  auth) echo '{"loggedIn":true,"authMethod":"claude.ai"}'; exit 0 ;;
esac
echo claude >> "$FAKE_DIR/runs"
echo '{"type":"result","is_error":false,"num_turns":1,"result":"hello from fake claude","usage":{"input_tokens":3,"output_tokens":4}}'
"#;

/// `$FAKE_DIR/does` says what it does, in this order: `step` starts a step of an unknown kind, `slow`
/// says nothing for 6 s, `limit` ends the turn at its usage limit.
const FAKE_CODEX: &str = r#"#!/bin/sh
case "$1 $2" in
  "--version "*) echo "codex-cli 0.162.1"; exit 0 ;;
  "login status") echo "Logged in using ChatGPT"; exit 0 ;;
  "debug models") echo '{"models":[{"slug":"gpt-6.1-sol","display_name":"GPT-6.1 Sol","description":"Latest workhorse model","visibility":"list","priority":1}]}'; exit 0 ;;
  "mcp list") echo '[]'; exit 0 ;;
esac
echo codex >> "$FAKE_DIR/runs"
out=""
prev=""
for a in "$@"; do
  if [ "$prev" = "-o" ]; then out="$a"; fi
  prev="$a"
done
does=$(cat "$FAKE_DIR/does")
case "$does" in *step*) echo '{"type":"item.started","item":{"id":"i1","type":"collab_tool_call","tool":"spawn_agent","status":"in_progress"}}' ;; esac
case "$does" in *slow*) sleep 6 ;; esac
case "$does" in *limit*)
  echo '{"type":"turn.failed","error":{"message":"You have hit your usage limit. Upgrade to Pro or try again in 3 hours 20 minutes."}}'
  exit 1 ;;
esac
[ -n "$out" ] && echo "hello from fake codex" > "$out"
exit 0
"#;

struct Env {
    app: Router,
    state: AppState,
    bot: String,
    tmp: tempfile::TempDir,
    _one_at_a_time: MutexGuard<'static, ()>,
}

async fn call(app: &Router, method: &str, uri: &str, body: Option<Value>) -> Value {
    let req = Request::builder().method(method).uri(uri).header("content-type", "application/json");
    let body = body.map(|v| Body::from(v.to_string())).unwrap_or_else(Body::empty);
    let resp = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    let v = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    assert_eq!(status, StatusCode::OK, "{method} {uri}: {v}");
    v
}

/// A bot on Codex, which `does` what the fake says. With `claude`, Claude is the next account.
async fn setup(does: &str, claude: bool) -> Env {
    static ONE: Mutex<()> = Mutex::const_new(());
    let one_at_a_time = ONE.lock().await;
    let tmp = tempfile::tempdir().unwrap();
    let bin = tmp.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    for (name, script) in [("claude", FAKE_CLAUDE), ("codex", FAKE_CODEX)] {
        exe::write_executable(bin.join(name), script);
    }
    std::fs::write(tmp.path().join("does"), does).unwrap();
    std::fs::write(tmp.path().join("runs"), "").unwrap();
    std::env::set_var("PATH", format!("{}:/usr/bin:/bin", bin.display()));
    std::env::set_var("HOME", tmp.path());
    std::env::set_var("FAKE_DIR", tmp.path());
    for var in ["ANTHROPIC_API_KEY", "OPENAI_API_KEY", "XAI_API_KEY", "MISTRAL_API_KEY", "OLLAMA_MODEL", "CLAUDE_CONFIG_DIR", "CODEX_HOME"] {
        std::env::remove_var(var);
    }
    std::env::set_var("OLLAMA_URL", "http://127.0.0.1:9");

    let data: PathBuf = tmp.path().join("data");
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
    let app = create_router(state.clone());
    call(&app, "POST", "/api/engines/recheck", None).await;
    call(&app, "PATCH", "/api/profiles/prf_system_codex", Some(json!({"priority": 10}))).await;
    call(&app, "PATCH", "/api/profiles/prf_system_claude", Some(json!({"priority": 20}))).await;
    if !claude {
        // Not by the API: it keeps an engine's default account on
        let off = "UPDATE llm_profiles SET enabled = 0 WHERE id = 'prf_system_claude'";
        assert_eq!(state.db.exec_raw_for_test(off).await.unwrap(), 1);
    }
    let kwants = call(&app, "GET", "/api/kwants", None).await;
    let mut body = kwants[0].clone();
    let bot = body["id"].as_str().unwrap().to_string();
    body.as_object_mut().unwrap().retain(|key, _| ["name", "title", "persona_prompt", "soul", "avatar_sprite"].contains(&key.as_str()));
    body["preferred_model"] = json!("codex");
    call(&app, "PUT", &format!("/api/kwants/{bot}"), Some(body)).await;
    Env { app, state, bot, tmp, _one_at_a_time: one_at_a_time }
}

impl Env {
    /// Asks the bot once and waits until its turn has ended. The engines that ran, oldest first,
    /// and the bot's last line.
    async fn ask(&self) -> (Vec<String>, String) {
        call(&self.app, "POST", "/api/chat/send", Some(json!({"kwant_id": self.bot, "prompt": "hi", "sender_id": "user"}))).await;
        for _ in 0..600 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            let said = self.state.db.list_messages(&self.bot, 50).await.unwrap().into_iter().rev().find(|m| m.sender_role == "kwant");
            if let Some(m) = said.filter(|_| self.state.turns.active_turns().is_empty()) {
                let runs = std::fs::read_to_string(self.tmp.path().join("runs")).unwrap();
                return (runs.lines().map(String::from).collect(), m.text);
            }
        }
        panic!("the turn didn't end");
    }

    async fn waiting(&self) -> usize {
        self.state.db.list_parked().await.unwrap().len()
    }
}

#[tokio::test]
async fn a_used_up_account_after_an_unknown_codex_step_does_not_move_the_turn() {
    let env = setup("step limit", true).await;
    let (runs, said) = env.ask().await;
    assert_eq!(runs, ["codex"], "{said}");
    assert!(said.contains("out of usage"), "it says why: {said}");
    assert_eq!(env.waiting().await, 0);
}

#[tokio::test]
async fn a_used_up_account_after_an_unknown_codex_step_does_not_wait_for_the_reset() {
    let env = setup("step limit", false).await;
    let (runs, said) = env.ask().await;
    assert_eq!((runs, env.waiting().await), (vec!["codex".to_string()], 0), "{said}");
    assert!(said.contains("out of usage"), "it says why: {said}");
}

// Guards, green before the change too

#[tokio::test]
async fn a_used_up_account_without_such_a_step_still_moves_the_turn() {
    let env = setup("limit", true).await;
    let (runs, said) = env.ask().await;
    assert_eq!(runs, ["codex", "claude"], "{said}");
    assert_eq!(said.trim(), "hello from fake claude");
}

#[tokio::test]
async fn a_used_up_account_without_such_a_step_still_waits_for_the_reset() {
    let env = setup("limit", false).await;
    let (runs, said) = env.ask().await;
    assert_eq!((runs, env.waiting().await), (vec!["codex".to_string()], 1), "{said}");
}

/// Codex says nothing while it works, so its silence is never taken for a stall.
#[tokio::test]
async fn a_silence_after_an_unknown_codex_step_does_not_start_the_turn_over() {
    let env = setup("step slow", true).await;
    env.state.db.set_setting(routes::STALL_SETTING, "2").await.unwrap();
    let (runs, said) = env.ask().await;
    assert_eq!(runs, ["codex"], "{said}");
    assert_eq!(said.trim(), "hello from fake codex");
}
