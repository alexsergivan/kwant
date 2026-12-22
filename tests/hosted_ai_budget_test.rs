//! kwant Cloud AI4b: the hosted "kwant AI" engine keeps every call under the gateway's 100k rule
//! (spec §7.2 "How hosted kwant stays under 100k"). Before each call it estimates the prompt
//! the gateway's way (bytes ÷ 3): above 80k it trims older tool results and folds the conversation down to its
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
    /// Whether the switch for every kwant is on `light` (`x-kwant-ai-fleet`).
    light_for_everyone: Arc<Mutex<bool>>,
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
    fn light_for_everyone(&self, on: bool) {
        *self.light_for_everyone.lock().unwrap() = on;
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
                let mut resp = reply(&serde_json::from_str(&body).unwrap_or_default(), state);
                if *gw.light_for_everyone.lock().unwrap() {
                    resp.headers_mut().insert("x-kwant-ai-fleet", "light".parse().unwrap());
                }
                resp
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

/// The most messages a chat may hold when a turn reads it and still be sent without a summary
/// call: 20 (`drivers/api.rs` `HISTORY_WINDOW`), less one for the line "kwant's own tools didn't
/// start", which every turn here posts (this test runs no tools server). That line is saved while
/// the driver reads the chat, so a turn sees it or not by timing (hosted-budget-test-steady:
/// 5 of 60 and 2 of 40 runs saw it, CI 50562547179); a chat of 20 then makes a 2nd call.
const ONE_CALL_MESSAGES: usize = 19;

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
    ///
    /// A test that means its turn to make one call keeps the chat at most [`ONE_CALL_MESSAGES`]
    /// long, so the summary call (more than 20 unsummarised messages, `drivers/api.rs`
    /// `HISTORY_WINDOW`) never joins it.
    async fn conversation(&self, kwant_id: &str, count: usize, chars: usize) {
        self.conversation_of("words ", kwant_id, count, chars).await;
    }

    /// [`Kwant::conversation`] in Ukrainian: a letter is two bytes, so the gateway counts about
    /// twice as much for the same length.
    async fn cyrillic_conversation(&self, kwant_id: &str, count: usize, chars: usize) {
        self.conversation_of("слово ", kwant_id, count, chars).await;
    }

    /// `word` is six characters long, its space included.
    async fn conversation_of(&self, word: &str, kwant_id: &str, count: usize, chars: usize) {
        for i in 0..count {
            let (role, sender) = if i % 2 == 0 { ("user", "user") } else { ("kwant", BOT) };
            let marker = format!("M{i:02} ");
            let text = format!("{marker}{}", word.repeat((chars - marker.len()) / 6));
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

/// On a light month (the gateway says `x-kwant-ai-state: light`) a conversation of about 37k
/// tokens is folded, which a normal month sends as it is.
#[tokio::test]
async fn a_light_month_folds_sooner() {
    let _one = SERIAL.lock().await;
    let tmp = TempDir::new().unwrap();
    let (url, gw) = gateway().await;
    let kwant = start(config(tmp.path(), true, &url)).await;
    let bot = kwant.bot("auto").await;
    kwant.turn(&bot, "hi").await;
    // 12 of ~10.7k characters (~37k tokens): "hi", its line, its answer, these and the prompt
    // read as 16, clear of the summary call even with this turn's own line
    kwant.conversation(&bot, 12, 10_700).await;
    const _: () = assert!(3 + 12 + 1 < ONE_CALL_MESSAGES);

    kwant.turn(&bot, "Normal month").await;
    assert!(gw.calls().last().unwrap().contains("M00 "), "a normal month folded a 37k conversation");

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
    assert!(last.contains("Light month"));
    assert!(estimate(last) <= 32_000, "a light call of ~{} tokens", estimate(last));
}

/// The switch for every kwant on `light` folds the same conversation, although the kwant's own
/// month is normal, and once it is off the conversation is sent whole again.
#[tokio::test]
async fn the_light_setting_for_everyone_folds_sooner_too() {
    let _one = SERIAL.lock().await;
    let tmp = TempDir::new().unwrap();
    let (url, gw) = gateway().await;
    let kwant = start(config(tmp.path(), true, &url)).await;
    let bot = kwant.bot("auto").await;
    gw.light_for_everyone(true);
    kwant.turn(&bot, "hi").await;
    kwant.conversation(&bot, 12, 10_700).await;
    const _: () = assert!(3 + 12 + 1 < ONE_CALL_MESSAGES);
    gw.forget();
    kwant.turn(&bot, "Light for everyone").await;
    let light = gw.calls();
    // Back to normal for the next test: the next answer says so
    gw.light_for_everyone(false);
    kwant.turn(&bot, "bye").await;
    let last = light.last().expect("a call");
    assert!(!last.contains("M00 "), "the whole conversation was sent on the light setting");
    assert!(last.contains("Light for everyone"));
    assert!(estimate(last) <= 32_000, "a light call of ~{} tokens", estimate(last));
}

/// A conversation in Cyrillic of about 190k characters is over the gateway's limit in bytes: it is
/// folded before the first call, not after a refusal.
#[tokio::test]
async fn a_long_cyrillic_conversation_is_folded_before_it_is_sent() {
    let _one = SERIAL.lock().await;
    let tmp = TempDir::new().unwrap();
    let (url, gw) = gateway().await;
    let kwant = start(config(tmp.path(), true, &url)).await;
    let bot = kwant.bot("auto").await;
    // With the prompt 19 messages, clear of the summary call
    kwant.cyrillic_conversation(&bot, 18, 10_600).await;
    const _: () = assert!(18 < ONE_CALL_MESSAGES);

    kwant.turn(&bot, "Про що ми домовились?").await;
    assert_eq!(kwant.reply(&bot).await, format!("Hello from {EVERYDAY}"));
    let calls = gw.calls();
    assert_eq!(calls.len(), 1, "the first call was refused");
    assert!(estimate(&calls[0]) <= GATEWAY_LIMIT, "a call of ~{} tokens reached the gateway", estimate(&calls[0]));
    assert!(!calls[0].contains("M00 "), "the oldest message was sent");
    assert!(calls[0].contains("M17 ") && calls[0].contains("Про що ми домовились?"));
}

/// The call that summarises a long chat keeps to the same limit: its transcript is cut evenly.
#[tokio::test]
async fn the_summary_of_a_long_cyrillic_chat_stays_under_the_limit() {
    let _one = SERIAL.lock().await;
    let tmp = TempDir::new().unwrap();
    let (url, gw) = gateway().await;
    let kwant = start(config(tmp.path(), true, &url)).await;
    let bot = kwant.bot("auto").await;
    kwant.cyrillic_conversation(&bot, 60, 4_000).await;

    kwant.turn(&bot, "Про що ми домовились?").await;
    assert_eq!(kwant.reply(&bot).await, format!("Hello from {EVERYDAY}"));
    let calls = gw.calls();
    assert_eq!(calls.len(), 2, "one summary call and one reply");
    for body in &calls {
        assert!(estimate(body) <= GATEWAY_LIMIT, "a call of ~{} tokens reached the gateway", estimate(body));
    }
    assert!(calls[0].contains("M00 ") && calls[0].contains("M50 "), "the summary left messages out");
}

/// A light month counts Cyrillic the same way: nothing over its 32k is sent.
#[tokio::test]
async fn a_light_month_counts_cyrillic_the_same_way() {
    let _one = SERIAL.lock().await;
    let tmp = TempDir::new().unwrap();
    let (url, gw) = gateway().await;
    let kwant = start(config(tmp.path(), true, &url)).await;
    let bot = kwant.bot("auto").await;
    gw.state("light");
    kwant.turn(&bot, "hi").await;
    // ~53k characters: under the light limit by its length, over it in bytes
    kwant.cyrillic_conversation(&bot, 12, 4_400).await;
    const _: () = assert!(3 + 12 + 1 < ONE_CALL_MESSAGES);
    gw.forget();
    kwant.turn(&bot, "Легкий місяць").await;
    let light = gw.calls();
    // Back to normal for the next test: the next answer says so
    gw.state("normal");
    kwant.turn(&bot, "bye").await;
    assert_eq!(light.len(), 1);
    assert!(estimate(&light[0]) <= 32_000, "a light call of ~{} tokens", estimate(&light[0]));
    assert!(!light[0].contains("M00 ") && light[0].contains("M11 ") && light[0].contains("Легкий місяць"));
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
    // ~387k characters, past what the hosted budget sends (and past the stub's limit), in 15
    // messages: with the prompt they read as 16, clear of the summary call
    kwant.conversation(&bot, 15, 25_800).await;
    const _: () = assert!(15 + 1 < ONE_CALL_MESSAGES);

    kwant.turn(&bot, "What did we agree?").await;
    let calls = gw.calls();
    assert_eq!(calls.len(), 1, "a self-run kwant retried or refused");
    assert!(calls[0].contains("M00 ") && calls[0].contains("M14 "), "a self-run kwant folded its conversation");
    assert!(estimate(&calls[0]) > GATEWAY_LIMIT, "the conversation was too short to be refused");
}
