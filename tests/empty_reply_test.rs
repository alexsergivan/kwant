//! #1807 replies-never-empty: a finished turn whose model sent back no words (an Anthropic reply
//! that was all thinking, a claude CLI whose result is blank) is not saved as a blank reply with
//! 👍/👎 and Copy. It ends as a failed turn with a plain reason and the normal Retry, said once:
//! one line in the chat and one ask in Needs you.

#[path = "common/exe.rs"]
mod exe;

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::Database,
    drivers::RuntimeEvent,
    router::LayaRouter,
    server::{create_router, AppState},
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;
use tower::ServiceExt;

/// A claude CLI that prints `stream-json` like the real one: a blank result for EMPTY_REPLY,
/// else a short answer.
const FAKE_CLAUDE: &str = r#"#!/bin/sh
case "$1" in
  auth) echo '{"loggedIn":true}'; exit 0 ;;
esac
echo '{"type":"system","subtype":"init"}'
prompt=""; prev=""
for a in "$@"; do [ "$prev" = "-p" ] && prompt="$a"; prev="$a"; done
[ -n "$prompt" ] || prompt="$*"
last=$(printf '%s\n' "$prompt" | awk 'NF { l = $0 } END { print l }')
case "$last" in
  *EMPTY_REPLY*) echo '{"type":"result","is_error":false,"num_turns":1,"result":"   "}' ;;
  *) echo '{"type":"result","is_error":false,"num_turns":1,"result":"answer ok"}' ;;
esac
"#;

fn fake_claude() {
    static DONE: OnceLock<PathBuf> = OnceLock::new();
    DONE.get_or_init(|| {
        let bin = tempfile::tempdir().unwrap().keep().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        exe::write_executable(bin.join("claude"), FAKE_CLAUDE);
        std::env::set_var("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()));
        bin
    });
}

const THOUGHT: &str = "The person wants a short answer. I should think about it carefully first";

/// An Anthropic Messages server whose model thinks and writes nothing: a stream with one thinking
/// block and `stop_reason` `stop`, or the same as one JSON body. With `end_turn` the model just
/// stopped with no text block; with `max_tokens` it ran out of room thinking (#1636 asks it once
/// more to write, then says so).
async fn all_thinking_server(stop: &'static str) -> String {
    let app = Router::new()
        .route(
            "/v1/models",
            get(|| async { Json(json!({"data": [{"id": "claude-haiku-4-5", "display_name": "Claude Haiku 4.5"}]})) }),
        )
        .route(
            "/v1/messages",
            post(move |Json(body): Json<Value>| async move {
                if body["stream"] != true {
                    return Json(json!({
                        "type": "message", "role": "assistant",
                        "content": [{"type": "thinking", "thinking": THOUGHT, "signature": "sig"}],
                        "stop_reason": stop,
                        "usage": {"input_tokens": 40, "output_tokens": 512},
                    }))
                    .into_response();
                }
                let event = |kind: &str, data: Value| format!("event: {kind}\ndata: {data}\n\n");
                let body: String = [
                    event("message_start", json!({"type": "message_start", "message": {"usage": {"input_tokens": 40}}})),
                    event("content_block_start", json!({"type": "content_block_start", "index": 0, "content_block": {"type": "thinking", "thinking": ""}})),
                    event("content_block_delta", json!({"type": "content_block_delta", "index": 0, "delta": {"type": "thinking_delta", "thinking": THOUGHT}})),
                    event("content_block_stop", json!({"type": "content_block_stop", "index": 0})),
                    event("message_delta", json!({"type": "message_delta", "delta": {"stop_reason": stop}, "usage": {"output_tokens": 512}})),
                    event("message_stop", json!({"type": "message_stop"})),
                ]
                .concat();
                let resp: Response = ([("content-type", "text/event-stream")], body).into_response();
                resp
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let root = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    root
}

async fn call(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(uri)
                .header("content-type", "application/json")
                .body(body.map(|v| Body::from(v.to_string())).unwrap_or_else(Body::empty))
                .unwrap(),
        )
        .await
        .unwrap();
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
    fake_claude();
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
    // kwant's own tools stay off: no server listens for them here, and a turn that can't reach
    // them leaves its own "didn't start" line (on CI), which isn't what these tests are about
    state.db.set_setting("agent_tools", "off").await.unwrap();
    Env { app: create_router(state.clone()), state, _tmp: tmp }
}

impl Env {
    /// A bot on a custom Anthropic-format account that points at `root`, in its own space:
    /// `(bot id, space id)`.
    async fn anthropic_bot(&self, root: &str) -> (String, String) {
        let (s, v) = call(&self.app, "POST", "/api/spaces", Some(json!({"name": "Empty", "icon": "🧪", "this_machine_enabled": false}))).await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
        let space = v["id"].as_str().unwrap().to_string();
        let (s, v) = call(
            &self.app,
            "POST",
            &format!("/api/profiles?space={space}"),
            Some(json!({
                "engine": "custom", "kind": "custom_api", "name": "Thinker",
                "protocol": "anthropic-messages", "base_url": root,
                "api_key": "sk-test-0123456789", "model": "claude-haiku-4-5",
            })),
        )
        .await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
        (self.bot(&format!("/api/kwants?space={space}"), "Haiku", "custom").await, space)
    }

    /// A bot on this machine's claude CLI (the fake one on PATH).
    async fn claude_bot(&self) -> String {
        self.bot("/api/kwants", "Clio", "claude").await
    }

    async fn bot(&self, uri: &str, name: &str, model: &str) -> String {
        let (s, v) = call(
            &self.app,
            "POST",
            uri,
            Some(json!({
                "name": name, "title": "Tester", "persona_prompt": "Test persona",
                "avatar_sprite": "s", "driver_type": "api", "preferred_model": model,
            })),
        )
        .await;
        assert!(s.is_success(), "{s} {v}");
        v["id"].as_str().unwrap().to_string()
    }

    /// Sends `prompt` and collects the turn's events up to `turn_ended`.
    async fn turn(&self, kwant_id: &str, prompt: &str) -> Vec<RuntimeEvent> {
        let mut rx = self.state.event_sender.subscribe();
        let (s, v) = call(
            &self.app,
            "POST",
            "/api/chat/send",
            Some(json!({"kwant_id": kwant_id, "prompt": prompt, "sender_id": "user"})),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        let mut events = Vec::new();
        tokio::time::timeout(Duration::from_secs(60), async {
            while let Ok(e) = rx.recv().await {
                let end = matches!(&e, RuntimeEvent::TurnEnded { kwant_id: k, .. } if k == kwant_id);
                events.push(e.unscoped().clone());
                if end {
                    break;
                }
            }
        })
        .await
        .expect("the turn did not end");
        // The Needs-you ask is recorded right after the line is saved
        tokio::time::sleep(Duration::from_millis(300)).await;
        events
    }

    /// The bot's own saved messages in its direct chat, oldest first.
    async fn bot_messages(&self, kwant_id: &str) -> Vec<Value> {
        let (s, msgs) = call(&self.app, "GET", &format!("/api/channels/{kwant_id}/messages"), None).await;
        assert_eq!(s, StatusCode::OK, "{msgs}");
        msgs.as_array().unwrap().iter().filter(|m| m["sender_role"] == "kwant").cloned().collect()
    }

    /// The `stopped` asks in Needs you of `space` (None: the default space). Needs you is per
    /// space, so a bot in its own space has its asks there.
    async fn stopped_asks(&self, space: Option<&str>) -> Vec<Value> {
        let uri = space.map_or("/api/away".to_string(), |s| format!("/api/away?space={s}"));
        let (s, away) = call(&self.app, "GET", &uri, None).await;
        assert_eq!(s, StatusCode::OK, "{away}");
        away["waiting"].as_array().unwrap().iter().filter(|i| i["kind"] == "stopped").cloned().collect()
    }
}

fn meta(m: &Value) -> Value {
    serde_json::from_str(m["meta"].as_str().unwrap_or("null")).unwrap_or(Value::Null)
}

fn streamed(events: &[RuntimeEvent]) -> String {
    events
        .iter()
        .filter_map(|e| match e {
            RuntimeEvent::TextDelta(t) => Some(t.as_str()),
            _ => None,
        })
        .collect()
}

/// The one failed line an empty reply leaves: kwant's plain reason, Retry (meta kind
/// `turn_failed`), and one ask in Needs you (of the bot's `space`) that points at it. Nothing
/// blank is saved.
async fn assert_failed_once(env: &Env, kwant_id: &str, space: Option<&str>, name: &str) -> Value {
    let saved = env.bot_messages(kwant_id).await;
    assert!(saved.iter().all(|m| !m["text"].as_str().unwrap_or("").trim().is_empty()), "a blank reply was saved: {saved:?}");
    assert_eq!(saved.len(), 1, "one line for the failed turn, nothing else: {saved:?}");
    let failed = &saved[0];
    assert_eq!(
        failed["text"],
        format!("⚠️ [{name}] Couldn't finish this reply: its model returned an empty reply. If it keeps happening, switch its model."),
        "{failed}"
    );
    let m = meta(failed);
    assert_eq!(m["kind"], "turn_failed", "the chat offers Retry on it: {m}");
    assert_eq!(m["reason"], "empty_reply", "{m}");
    // The ask is recorded right after the line: allow it a moment on a slow runner
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut asks = env.stopped_asks(space).await;
    while asks.is_empty() && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(100)).await;
        asks = env.stopped_asks(space).await;
    }
    assert_eq!(asks.len(), 1, "{asks:?}");
    assert_eq!(asks[0]["message_id"], failed["id"]);
    failed.clone()
}

#[tokio::test]
async fn an_anthropic_reply_with_no_text_ends_as_a_failed_turn_not_a_blank_message() {
    let env = setup().await;
    let root = all_thinking_server("end_turn").await;
    let (kid, space) = env.anthropic_bot(&root).await;

    let events = env.turn(&kid, "what's 2+2? answer in one word").await;
    let shown = streamed(&events);
    assert!(!shown.contains("No response content"), "no stand-in text is streamed: {shown:?}");
    assert!(shown.trim().is_empty(), "{shown:?}");
    assert_failed_once(&env, &kid, Some(&space), "Haiku").await;
}

/// With #1636 on main, a model that thought until its room was gone is asked once more to write;
/// when it still writes nothing, the one line says so. Never blank, never "No response content".
#[tokio::test]
async fn an_anthropic_reply_that_ran_out_of_room_thinking_says_so_not_a_blank_message() {
    let env = setup().await;
    let root = all_thinking_server("max_tokens").await;
    let (kid, _space) = env.anthropic_bot(&root).await;

    let events = env.turn(&kid, "what's 2+2? answer in one word").await;
    assert!(!streamed(&events).contains("No response content"), "no stand-in text is streamed");
    let saved = env.bot_messages(&kid).await;
    assert_eq!(saved.len(), 1, "{saved:?}");
    let text = saved[0]["text"].as_str().unwrap_or("");
    assert!(text.contains("The model used all its room for thinking and wrote no reply"), "{text:?}");
    assert!(!text.contains("No response content"), "{text:?}");
}

#[tokio::test]
async fn a_claude_cli_with_a_blank_result_ends_as_a_failed_turn_not_a_blank_message() {
    let env = setup().await;
    let kid = env.claude_bot().await;
    env.turn(&kid, "please EMPTY_REPLY").await;
    assert_failed_once(&env, &kid, None, "Clio").await;
}

/// A reply with words is saved as before, with no failed line and nothing in Needs you.
#[tokio::test]
async fn a_reply_with_words_is_saved_as_a_reply() {
    let env = setup().await;
    let kid = env.claude_bot().await;
    env.turn(&kid, "hello").await;
    let saved = env.bot_messages(&kid).await;
    assert_eq!(saved.len(), 1, "{saved:?}");
    assert_eq!(saved[0]["text"], "answer ok");
    assert_ne!(meta(&saved[0])["kind"], "turn_failed");
    assert!(env.stopped_asks(None).await.is_empty());
}
