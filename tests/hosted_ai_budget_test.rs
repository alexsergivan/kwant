//! kwant Cloud AI4b: the hosted "kwant AI" engine keeps every call under the gateway's 100k rule
//! (spec §7.2 "How hosted kwant stays under 100k"). Before each call it estimates the prompt
//! (chars ÷ 3.5): above 80k it trims older tool results and folds the conversation down to its
//! newest 8 messages, above 90k it shortens the latest tool results, and above 95k it sends
//! nothing and says so in one plain sentence. A light month uses 28k / 32k. When the gateway still
//! answers 413 `kwant_ai_too_long`, kwant compacts once and tries once more. A kwant you run
//! yourself sends its conversation as before.
//!
//! The gateway is a stub server inside the test that applies the real gateway's size rule (body
//! bytes ÷ 3 over 100k is refused with 413): no real provider, no keys, no spend.

use axum::{
    body::{to_bytes, Body},
    extract::State,
    http::{Request, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{models::NewMessage, Database},
    drivers::RuntimeEvent,
    router::LayaRouter,
    server::{create_router, AppState},
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tempfile::TempDir;
use tower::ServiceExt;

const KEY: &str = "kai_test_HOSTEDAI0123456789abcdef";
const EVERYDAY: &str = "kwant-ai/everyday";
const HARD: &str = "kwant-ai/hard";
const TOO_LONG: &str = "This conversation got too long for one answer. Start a new thread, or ask me to summarise it first.";
/// The gateway's own estimate of a body's prompt (§7.2: bytes ÷ 3, conservative), and its limit.
const GATEWAY_LIMIT: usize = 100_000;

#[derive(Clone, Default)]
struct Gateway {
    /// Every `/v1/messages` body, as sent.
    seen: Arc<Mutex<Vec<String>>>,
    /// How many of the next calls get 413 whatever their size.
    refuse_next: Arc<Mutex<usize>>,
    /// The `x-kwant-ai-state` the replies carry.
    state: Arc<Mutex<&'static str>>,
    /// Replies for the next calls that fit, in order (`Value::Null` is a 413 `kwant_ai_too_long`);
    /// once empty, the plain reply.
    script: Arc<Mutex<std::collections::VecDeque<Value>>>,
}

impl Gateway {
    fn calls(&self) -> Vec<String> {
        self.seen.lock().unwrap().clone()
    }
    fn forget(&self) {
        self.seen.lock().unwrap().clear();
    }
    fn state(&self, s: &'static str) {
        *self.state.lock().unwrap() = s;
    }
    fn script(&self, replies: Vec<Value>) {
        *self.script.lock().unwrap() = replies.into();
    }
}

fn too_long() -> Response {
    let error = json!({"type": "error", "error": {"type": "kwant_ai_too_long", "message": TOO_LONG}});
    (StatusCode::PAYLOAD_TOO_LARGE, Json(error)).into_response()
}

/// A reply naming the model it was asked for, streamed or as one JSON body, carrying the month's
/// state the way the gateway does.
fn reply(body: &Value, state: &str) -> Response {
    let model = body["model"].as_str().unwrap_or("?").to_string();
    let text = format!("Hello from {model}");
    let mut resp = if body["stream"] == true {
        let events = [
            format!("event: message_start\ndata: {}", json!({"type": "message_start", "message": {"usage": {"input_tokens": 5}}})),
            format!(
                "event: content_block_delta\ndata: {}",
                json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": text}})
            ),
            format!("event: message_delta\ndata: {}", json!({"type": "message_delta", "usage": {"output_tokens": 6}})),
            format!("event: message_stop\ndata: {}", json!({"type": "message_stop"})),
        ];
        let sse: String = events.into_iter().map(|e| format!("{e}\n\n")).collect();
        ([("content-type", "text/event-stream")], sse).into_response()
    } else {
        Json(json!({
            "type": "message", "role": "assistant", "model": model,
            "content": [{"type": "text", "text": text}],
            "stop_reason": "end_turn",
            "usage": {"input_tokens": 5, "output_tokens": 6},
        }))
        .into_response()
    };
    resp.headers_mut().insert("x-kwant-ai-state", state.parse().unwrap());
    resp
}

/// The stub gateway; its base URL (what `KWNT_AI_URL` holds) and its handle.
async fn gateway() -> (String, Gateway) {
    let gw = Gateway { state: Arc::new(Mutex::new("normal")), ..Default::default() };
    let app = Router::new()
        .route("/v1/models", get(|| async { Json(json!({"data": [{"id": EVERYDAY}, {"id": HARD}]})) }))
        .route(
            "/v1/messages",
            post(|State(gw): State<Gateway>, body: String| async move {
                gw.seen.lock().unwrap().push(body.clone());
                let refuse = {
                    let mut n = gw.refuse_next.lock().unwrap();
                    let now = *n > 0;
                    *n = n.saturating_sub(1);
                    now
                };
                if refuse || body.len() / 3 > GATEWAY_LIMIT {
                    return too_long();
                }
                let state = *gw.state.lock().unwrap();
                match gw.script.lock().unwrap().pop_front() {
                    Some(Value::Null) => return too_long(),
                    Some(scripted) => {
                        let mut resp = Json(scripted).into_response();
                        resp.headers_mut().insert("x-kwant-ai-state", state.parse().unwrap());
                        return resp;
                    }
                    None => {}
                }
                reply(&serde_json::from_str(&body).unwrap_or_default(), state)
            }),
        )
        .with_state(gw.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (base, gw)
}

/// One test at a time: the environment is the process's, and so is the month's light setting
/// kwant last heard from the gateway.
static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// A config as a hosted (or self-run) kwant starts with: `KWNT_AI_URL` and `KWNT_AI_KEY` in its
/// environment.
fn config(dir: &Path, hosted: bool, url: &str) -> Config {
    let file = dir.join("config.toml");
    std::fs::write(&file, if hosted { "hosted = true\n" } else { "" }).unwrap();
    let mut cfg = Config {
        data_dir: dir.join("data"),
        // Laya is unreachable: routing falls back to the bot's own setting
        laya_url: "http://127.0.0.1:9".into(),
        browser_cdp_url: Some("http://127.0.0.1:9".into()),
        ..Config::from_file(&file).unwrap()
    };
    std::env::set_var("KWNT_AI_URL", url);
    std::env::set_var("KWNT_AI_KEY", KEY);
    cfg.take_cloud_env();
    std::env::remove_var("KWNT_AI_URL");
    std::env::remove_var("KWNT_AI_KEY");
    cfg
}

async fn call(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .body(body.map(|v| Body::from(v.to_string())).unwrap_or_else(Body::empty))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into())))
}

struct Kwant {
    app: Router,
    state: AppState,
}

async fn start(config: Config) -> Kwant {
    let data = config.data_dir.clone();
    let db = Database::init(&data).await.unwrap();
    let state = AppState::new(
        config.clone(),
        db,
        ToolRunner::new(data.join("workspace")),
        PermissionBroker::new(),
        LayaRouter::new(config.laya_url.clone()),
    );
    Kwant { app: create_router(state.clone()), state }
}

const BOT: &str = "Quill";

impl Kwant {
    async fn bot(&self, model: &str) -> String {
        let (s, v) = call(
            &self.app,
            "POST",
            &format!("/api/kwants?space={}", kwnt::db::spaces::DEFAULT_SPACE_ID),
            Some(json!({
                "name": BOT, "title": "Tester", "persona_prompt": "Test persona",
                "avatar_sprite": "s", "driver_type": "api", "preferred_model": model,
            })),
        )
        .await;
        assert!(s.is_success(), "{s} {v}");
        v["id"].as_str().unwrap().to_string()
    }

    /// Sends `prompt` to the bot and waits for the turn to end.
    async fn turn(&self, kwant_id: &str, prompt: &str) {
        let mut rx = self.state.event_sender.subscribe();
        let (s, v) = call(&self.app, "POST", "/api/chat/send", Some(json!({"kwant_id": kwant_id, "prompt": prompt, "sender_id": "user"}))).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        tokio::time::timeout(Duration::from_secs(90), async {
            while let Ok(e) = rx.recv().await {
                if matches!(e.unscoped(), RuntimeEvent::TurnEnded { kwant_id: k, .. } if k == kwant_id) {
                    break;
                }
            }
        })
        .await
        .expect("the turn did not end");
    }

    /// The bot's newest saved reply.
    async fn reply(&self, kwant_id: &str) -> String {
        let saved = self.state.db.list_messages(kwant_id, 20).await.unwrap();
        saved.iter().rev().find(|m| m.sender_role == "kwant").expect("a saved reply").text.clone()
    }

    /// `count` earlier messages of the chat, the person and the bot in turn, each `chars` long
    /// and starting with its marker `M00 `, `M01 `, …
    async fn conversation(&self, kwant_id: &str, count: usize, chars: usize) {
        for i in 0..count {
            let (role, sender) = if i % 2 == 0 { ("user", "user") } else { ("kwant", BOT) };
            let marker = format!("M{i:02} ");
            let text = format!("{marker}{}", "words ".repeat((chars - marker.len()) / 6));
            let m = NewMessage {
                channel_id: None,
                direct_kwant_id: Some(kwant_id.to_string()),
                sender_role: role.into(),
                sender_id: sender.into(),
                text,
                reasoning_content: None,
                tool_calls: None,
                tokens_used: 0,
            };
            self.state.db.insert_message(&m).await.unwrap();
        }
    }
}

/// The gateway's estimate of what a call sent.
fn estimate(body: &str) -> usize {
    body.len() / 3
}

/// A conversation of about 110k tokens is folded to its newest messages before the call, so the
/// gateway gets one call under its limit and the person gets an answer.
#[tokio::test]
async fn a_long_conversation_is_folded_before_it_is_sent() {
    let _one = SERIAL.lock().await;
    let tmp = TempDir::new().unwrap();
    let (url, gw) = gateway().await;
    let kwant = start(config(tmp.path(), true, &url)).await;
    let bot = kwant.bot("auto").await;
    kwant.conversation(&bot, 19, 20_000).await;

    kwant.turn(&bot, "What did we agree?").await;
    assert_eq!(kwant.reply(&bot).await, format!("Hello from {EVERYDAY}"));
    let calls = gw.calls();
    assert!(!calls.is_empty(), "nothing reached the gateway");
    for body in &calls {
        assert!(estimate(body) <= GATEWAY_LIMIT, "a call of ~{} tokens reached the gateway", estimate(body));
    }
    let last = calls.last().unwrap();
    assert!(!last.contains("M00 "), "the oldest message was sent");
    assert!(last.contains("M18 "), "the newest message was folded away");
    assert!(last.contains("What did we agree?"), "the prompt was not sent");
}

/// A prompt that is too long on its own is never sent: the person gets the plain sentence.
#[tokio::test]
async fn a_prompt_too_long_for_one_answer_is_not_sent() {
    let _one = SERIAL.lock().await;
    let tmp = TempDir::new().unwrap();
    let (url, gw) = gateway().await;
    let kwant = start(config(tmp.path(), true, &url)).await;
    let bot = kwant.bot("auto").await;

    kwant.turn(&bot, &"Please read all of this. ".repeat(17_000)).await;
    assert_eq!(kwant.reply(&bot).await.trim(), TOO_LONG);
    assert_eq!(gw.calls().len(), 0, "the call was sent anyway");
}

/// When the gateway answers 413 `kwant_ai_too_long`, kwant compacts once and tries once more.
#[tokio::test]
async fn a_too_long_answer_is_compacted_once_and_retried() {
    let _one = SERIAL.lock().await;
    let tmp = TempDir::new().unwrap();
    let (url, gw) = gateway().await;
    let kwant = start(config(tmp.path(), true, &url)).await;
    let bot = kwant.bot("auto").await;
    kwant.conversation(&bot, 12, 500).await;

    *gw.refuse_next.lock().unwrap() = 1;
    kwant.turn(&bot, "And now?").await;
    assert_eq!(kwant.reply(&bot).await, format!("Hello from {EVERYDAY}"));
    let calls = gw.calls();
    assert_eq!(calls.len(), 2, "one call, then one retry");
    assert!(calls[0].contains("M00 "), "the first call was compacted already");
    assert!(!calls[1].contains("M00 "), "the retry was not compacted");
    assert!(calls[1].contains("M11 ") && calls[1].contains("And now?"));

    // Twice too long: one retry only, then the gateway's sentence
    gw.forget();
    *gw.refuse_next.lock().unwrap() = 2;
    kwant.turn(&bot, "Once more").await;
    assert_eq!(kwant.reply(&bot).await.trim(), TOO_LONG);
    assert_eq!(gw.calls().len(), 2, "more than one retry");
}

/// On a light month (the gateway says `x-kwant-ai-state: light`) a conversation of about 35k
/// tokens is folded, which a normal month sends as it is. The chat stays at 16 earlier messages,
/// under `HISTORY_WINDOW` (20), so only the light budget can drop the oldest of them: with more,
/// the window alone would (Rigel's AI4 QA, follow-up 1: the old 24-message version passed on red
/// proof #2201).
#[tokio::test]
async fn a_light_month_folds_sooner() {
    let _one = SERIAL.lock().await;
    let tmp = TempDir::new().unwrap();
    let (url, gw) = gateway().await;
    let kwant = start(config(tmp.path(), true, &url)).await;
    let bot = kwant.bot("auto").await;
    kwant.turn(&bot, "hi").await;
    // 2 + 10 + 2 + 2 = 16 messages before the light call's prompt
    kwant.conversation(&bot, 10, 12_000).await;

    kwant.turn(&bot, "Normal month").await;
    let normal = gw.calls().last().unwrap().clone();
    assert!(normal.contains("M00 ") && normal.contains("M09 "), "a normal month folded a 35k conversation");

    gw.state("light");
    kwant.turn(&bot, "hi again").await;
    gw.forget();
    kwant.turn(&bot, "Light month").await;
    let light = gw.calls();
    gw.state("normal");
    // Back to normal for the next test: the next answer says so
    kwant.turn(&bot, "bye").await;
    let last = light.last().expect("a call");
    assert!(!last.contains("M00 "), "a light month sent the whole conversation");
    assert!(last.contains("M09 "), "a light month folded away the newest message");
    assert!(last.contains("Light month"));
    assert!(estimate(last) <= 32_000 * 35 / 30, "a light call of ~{} tokens", estimate(last));
}

/// A kwant you run yourself, on your own Custom API account, sends its conversation as before.
#[tokio::test]
async fn a_self_run_kwant_sends_its_conversation_as_before() {
    let _one = SERIAL.lock().await;
    let tmp = TempDir::new().unwrap();
    let (url, gw) = gateway().await;
    let kwant = start(config(tmp.path(), false, &url)).await;
    let (s, v) = call(
        &kwant.app,
        "POST",
        "/api/profiles",
        Some(json!({
            "name": "My gateway", "engine": "custom", "kind": "custom_api",
            "protocol": "anthropic-messages", "base_url": url, "api_key": KEY, "model": "claude-haiku-5-5",
        })),
    )
    .await;
    assert!(s.is_success(), "{s} {v}");
    let bot = kwant.bot("custom").await;
    kwant.conversation(&bot, 19, 20_000).await;

    kwant.turn(&bot, "What did we agree?").await;
    let calls = gw.calls();
    assert_eq!(calls.len(), 1, "a self-run kwant retried or refused");
    assert!(calls[0].contains("M00 ") && calls[0].contains("M18 "), "a self-run kwant folded its conversation");
}

// A bot with tools (Rigel's AI4 QA, follow-up 2): the API driver itself, on the hosted account,
// with the `kwnt mcp-echo-server` tool server. Its `env` tool answers with one of the server's
// environment variables, so a small call brings back a big result.

const KWNT: &str = env!("CARGO_BIN_EXE_kwnt");
/// How long each big result is: three of them are over the 90k budget, one is far under it.
const BIG: usize = 110_000;
/// The start of the sentence a call that failed after tools ran begins with (`FAILED_AFTER_TOOLS`).
const FAILED_AFTER_TOOLS: &str = "⚠️ The model request failed after running tools: ";

/// A reply asking for one `env` call per name, each its own tool_use block.
fn read_vars(names: &[&str]) -> Value {
    let mut content = vec![json!({"type": "text", "text": "Let me read those."})];
    for name in names {
        content.push(json!({"type": "tool_use", "id": format!("id_{name}"), "name": "mcp__echo__env", "input": {"name": name}}));
    }
    json!({"type": "message", "role": "assistant", "model": EVERYDAY, "content": content, "stop_reason": "tool_use",
        "usage": {"input_tokens": 6, "output_tokens": 4}})
}

/// A reply asking for one tool call by `name` with `input`.
fn tool_use(id: &str, name: &str, input: Value) -> Value {
    json!({"type": "message", "role": "assistant", "model": EVERYDAY, "stop_reason": "tool_use",
        "content": [{"type": "tool_use", "id": id, "name": name, "input": input}],
        "usage": {"input_tokens": 6, "output_tokens": 4}})
}

/// The value of the echo server's variable `name`: `BIG` characters, all `name`'s first letter.
fn big(name: &str) -> String {
    name[..1].repeat(BIG)
}

fn tool_turn(prompt: &str, vars: &[&str]) -> kwnt::drivers::TurnInput {
    use kwnt::db::models::{Kwant as Bot, McpServer};
    let mut env = std::collections::BTreeMap::new();
    for name in vars {
        env.insert(name.to_string(), big(name));
    }
    let echo = McpServer {
        id: "s1".into(),
        name: "echo".into(),
        transport: "stdio".into(),
        command: Some(KWNT.into()),
        args: vec!["mcp-echo-server".into()],
        url: None,
        env,
        headers: Default::default(),
        enabled: true,
        timeout_secs: 30,
        created_at: None,
    };
    let mcp = kwnt::mcp::McpTurnContext {
        servers: vec![echo],
        approver: Arc::new(kwnt::mcp::FixedApprover(true)),
        config_dir: std::env::temp_dir(),
        permission_url: None,
        gateway: None,
        max_tool_iterations: 8,
        approvals: kwnt::mcp::Approvals::Ask,
        records: Default::default(),
        kwnt_only: false,
        media: None,
    };
    kwnt::drivers::TurnInput {
        linked_dirs: Vec::new(),
        fresh_eyes: false,
        expects: String::new(),
        continuity: String::new(),
        skills: String::new(),
        person: Default::default(),
        store: None,
        browser_api_url: None,
        thread_id: "t1".into(),
        kwant: Bot {
            prompt_mode: Default::default(),
            space_id: kwnt::db::spaces::DEFAULT_SPACE_ID.into(),
            id: "k1".into(),
            name: BOT.into(),
            title: "Tester".into(),
            persona_prompt: "p".into(),
            soul: String::new(),
            avatar_sprite: "s".into(),
            driver_type: "api".into(),
            preferred_model: EVERYDAY.into(),
            temperature: 0.2,
            max_tokens: 256,
            level: 1,
            turns_completed: 0,
            created_at: None,
        },
        prompt: prompt.into(),
        history: vec![],
        model_override: None,
        model: None,
        effort_level: Some("low".into()),
        team_context: None,
        workspace_dir: None,
        sandbox_id: None,
        teammates: vec![],
        mcp: Some(mcp),
        no_tools: false,
        read_only: false,
        delivery: None,
    }
}

/// Runs `input` on the hosted account's API driver against the stub gateway at `url`; its reply.
async fn hosted_turn(url: &str, input: kwnt::drivers::TurnInput) -> String {
    use kwnt::drivers::{ApiDriver, Driver};
    let driver = ApiDriver::new(Some(KEY.into()), Some(format!("{url}/messages"))).hosted_ai(true);
    let (tx, mut rx) = tokio::sync::mpsc::channel(256);
    let drain = tokio::spawn(async move { while rx.recv().await.is_some() {} });
    let out = driver.stream_turn(input, tx).await.expect("the turn ran");
    drain.await.unwrap();
    out.text
}

/// One round of three big results (about 94k tokens) is over the 90k budget: before the next call
/// each is shortened to its first 2,000 characters with a note, the call stays under the
/// gateway's limit, and `kwnt_read_tool_result` still gives the full text back.
#[tokio::test]
async fn a_round_of_big_tool_results_is_shortened_and_can_be_read_back() {
    let _one = SERIAL.lock().await;
    let (url, gw) = gateway().await;
    gw.script(vec![read_vars(&["ALPHA", "BRAVO", "CHARLIE"]), tool_use("id_read", "kwnt_read_tool_result", json!({"id": "id_BRAVO"}))]);

    let text = hosted_turn(&url, tool_turn("Read the three files", &["ALPHA", "BRAVO", "CHARLIE"])).await;
    assert_eq!(text, format!("Hello from {EVERYDAY}"));
    let calls = gw.calls();
    assert_eq!(calls.len(), 3, "tools, read back, answer");
    for body in &calls {
        assert!(estimate(body) <= GATEWAY_LIMIT, "a call of ~{} tokens reached the gateway", estimate(body));
    }
    let second = &calls[1];
    for name in ["ALPHA", "BRAVO", "CHARLIE"] {
        assert!(second.contains(&big(name)[..2_000]) && !second.contains(&big(name)[..2_001]), "{name} kept more than 2,000 chars");
    }
    assert_eq!(second.matches("trimmed to its first 2000 of 110000 chars").count(), 3, "three notes");
    assert!(second.contains("kwnt_read_tool_result"), "the read-back tool is offered");
    assert!(calls[2].contains(&big("BRAVO")), "the read back result is not the full text");
}

/// Results of earlier rounds are trimmed to a note first: by the fourth call three big results
/// (about 94k tokens) are over the 80k budget, the two older ones go, and the newest reaches the
/// model whole.
#[tokio::test]
async fn older_rounds_results_are_trimmed_before_the_next_call() {
    let _one = SERIAL.lock().await;
    let (url, gw) = gateway().await;
    gw.script(vec![read_vars(&["ALPHA"]), read_vars(&["BRAVO"]), read_vars(&["CHARLIE"])]);

    let text = hosted_turn(&url, tool_turn("Read them one by one", &["ALPHA", "BRAVO", "CHARLIE"])).await;
    assert_eq!(text, format!("Hello from {EVERYDAY}"));
    let calls = gw.calls();
    assert_eq!(calls.len(), 4, "three rounds of tools, then the answer");
    for body in &calls {
        assert!(estimate(body) <= GATEWAY_LIMIT, "a call of ~{} tokens reached the gateway", estimate(body));
    }
    assert!(calls[2].contains(&big("ALPHA")) && calls[2].contains(&big("BRAVO")), "trimmed under the budget");
    let last = &calls[3];
    assert_eq!(last.matches("[Earlier result of mcp__echo__env (110000 chars)").count(), 2, "the two older results were not trimmed");
    assert!(!last.contains(&big("ALPHA")) && !last.contains(&big("BRAVO")));
    assert!(last.contains(&big("CHARLIE")), "the newest result was not sent whole");
}

/// The once-only guard on the tool rounds: a 413 `kwant_ai_too_long` is compacted and retried
/// once a turn, so two refusals, even in different rounds, end the turn with the gateway's own
/// sentence after the tools that ran, and nothing more is sent.
#[tokio::test]
async fn a_tool_turn_is_compacted_once_then_ends_with_the_gateways_sentence() {
    let _one = SERIAL.lock().await;
    let (url, gw) = gateway().await;
    let echo = |id: &str| tool_use(id, "mcp__echo__echo", json!({"text": "hello"}));
    // Round 1 calls a tool; round 2 is refused, compacted and retried, and calls a tool again;
    // round 3 is refused once more
    gw.script(vec![echo("id_1"), Value::Null, echo("id_2"), Value::Null]);

    let text = hosted_turn(&url, tool_turn("Use the tool twice", &[])).await;
    assert_eq!(text, format!("{FAILED_AFTER_TOOLS}{TOO_LONG}"));
    assert_eq!(gw.calls().len(), 4, "a second refusal was retried, or the first one was not");

    // One refusal: compacted, retried, answered
    gw.forget();
    gw.script(vec![echo("id_1"), Value::Null]);
    let text = hosted_turn(&url, tool_turn("Use the tool once", &[])).await;
    assert_eq!(text, format!("Hello from {EVERYDAY}"));
    assert_eq!(gw.calls().len(), 3, "tool, refused, retried");
}
