//! declined-is-not-done: a model that declines a request still answers with HTTP 200 (Anthropic's
//! `stop_reason: "refusal"`, OpenAI's `finish_reason: "content_filter"` or a `refusal` in the
//! message), with no text or a part of one. The turn then ends as an error with one line that names
//! the model, never as a reply: a hand-off fails, and a routine run ends `error` and isn't run
//! again by itself. A streamed reply cut at the output limit says so, as one that isn't streamed does.
//!
//! no-second-ask-after-a-refusal: nothing kwant starts by itself after a reply asks that model again,
//! and a routine or hand-off whose one continuation was declined, or whose stream broke midway, fails.
//!
//! framework-step-stops-after-a-refusal: nor does the watchdog of a team's Framework: the change shows
//! Stuck at once, and goes on when the person writes.
//!
//! declined-task-isnt-sent-round-again: a lead whose teammate's model declined a task isn't told to
//! retry it, and a card whose review was declined gets no reminder.
//!
//! stopped-review-card-says-so: that card doesn't say it waits for the lead, also on an open board.
//! The model is a mock on 127.0.0.1: no network, no keys, no spend.

use axum::{
    body::{to_bytes, Body},
    extract::State,
    http::{Request, StatusCode},
    response::{IntoResponse, Response},
    routing::post,
    Json, Router,
};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{
        framework_changes::{Change, DriveState, NewChange, StepState},
        models::{Kwant, McpServer, MessageExtra, NewMessage, UpdateKwant},
        Database,
    },
    drivers::{events::RuntimeEvent, ApiDriver, Driver, TurnInput, TurnOutput},
    mcp::{FixedApprover, McpTurnContext},
    router::LayaRouter,
    server::{create_router, keep_going, missions, stage_engine, AppState},
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

const MODEL: &str = "claude-opus-5-5";
/// How the line opens, before the model's name.
const DECLINED: &str = "This request was declined by ";
/// What it adds when steps of the turn had run.
const STEPS_RAN: &str = "Steps already run weren't undone";
const HALF: &str = "Half of the answer";
/// What the provider says about it, which the person never reads as it is.
const EXPLANATION: &str = "raw words of the provider";
/// What stands under a part of an answer whose stream broke off.
const CUT_SHORT: &str = "The reply stopped early: the stream was cut off";

// The driver on its own

/// One answer of the mock: a JSON body, a stream of events, or one that breaks off after them.
#[derive(Clone)]
enum Reply {
    Whole(Value),
    Stream(Vec<Value>),
    Cut(Vec<Value>),
}

#[derive(Clone)]
struct Mock {
    /// Replies in order; the last one repeats.
    replies: Arc<Vec<Reply>>,
    requests: Arc<Mutex<Vec<Value>>>,
}

fn sse(events: &[Value]) -> Response {
    let body: String = events.iter().map(|e| format!("data: {e}\n\n")).collect();
    ([("content-type", "text/event-stream")], body).into_response()
}

/// A 200 whose stream sends `events` and then breaks off, as when the server fails while writing.
fn cut_after(events: &[Value]) -> Response {
    let sent: String = events.iter().map(|e| format!("data: {e}\n\n")).collect();
    let start = futures::stream::iter([Ok::<_, std::io::Error>(format!(": hello\n\n{sent}"))]);
    let cut = futures::stream::once(async {
        // Time for the 200 and the events to go out first
        tokio::time::sleep(Duration::from_millis(200)).await;
        Err(std::io::Error::other("the server failed"))
    });
    ([("content-type", "text/event-stream")], Body::from_stream(futures::StreamExt::chain(start, cut))).into_response()
}

async fn answer(State(mock): State<Mock>, Json(body): Json<Value>) -> Response {
    let n = {
        let mut seen = mock.requests.lock().unwrap();
        seen.push(body);
        seen.len()
    };
    match &mock.replies[(n - 1).min(mock.replies.len() - 1)] {
        Reply::Whole(v) => Json(v.clone()).into_response(),
        Reply::Stream(events) => sse(events),
        Reply::Cut(events) => cut_after(events),
    }
}

async fn serve(app: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let root = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    root
}

async fn mock(replies: Vec<Reply>) -> (String, Mock) {
    let mock = Mock { replies: Arc::new(replies), requests: Arc::default() };
    let app = Router::new().route("/v1/chat/completions", post(answer)).route("/v1/messages", post(answer)).with_state(mock.clone());
    (serve(app).await, mock)
}

fn input(mcp: Option<McpTurnContext>) -> TurnInput {
    TurnInput {
        linked_dirs: Vec::new(),
        fresh_eyes: false,
        expects: String::new(),
        continuity: String::new(),
        skills: String::new(),
        person: Default::default(),
        store: None,
        browser_api_url: None,
        thread_id: "t1".into(),
        kwant: Kwant {
            prompt_mode: Default::default(),
            memory_mode: Default::default(),
            browser_mode: Default::default(),
            space_id: kwnt::db::spaces::DEFAULT_SPACE_ID.into(),
            id: "k1".into(),
            name: "Ada".into(),
            title: "Lead".into(),
            persona_prompt: "p".into(),
            soul: String::new(),
            avatar_sprite: "s".into(),
            driver_type: "api".into(),
            preferred_model: MODEL.into(),
            temperature: 0.2,
            max_tokens: 256,
            level: 1,
            turns_completed: 0,
            created_at: None,
        },
        prompt: "do the thing".into(),
        history: vec![],
        model_override: None,
        model: Some(MODEL.into()),
        effort_level: Some("low".into()),
        team_context: None,
        workspace_dir: None,
        sandbox_id: None,
        teammates: vec![],
        mcp,
        no_tools: false,
        read_only: false,
        delivery: None,
        plan_lock: None,
        prompt_message: None,
    }
}

/// The echo server's tools, with every call allowed.
fn tools() -> McpTurnContext {
    McpTurnContext {
        servers: vec![McpServer {
            id: "s1".into(),
            name: "echo".into(),
            transport: "stdio".into(),
            command: Some(env!("CARGO_BIN_EXE_kwnt").into()),
            args: vec!["mcp-echo-server".into()],
            url: None,
            env: BTreeMap::new(),
            headers: BTreeMap::new(),
            enabled: true,
            timeout_secs: 30,
            created_at: None,
        }],
        approver: Arc::new(FixedApprover(true)),
        config_dir: std::env::temp_dir(),
        permission_url: None,
        gateway: None,
        max_tool_iterations: 8,
        approvals: kwnt::mcp::Approvals::Ask,
        records: Default::default(),
        kwnt_only: false,
        media: None,
        sign_ins: None,
    }
}

/// One turn, and the text it put on screen as it went.
async fn run(driver: ApiDriver, input: TurnInput) -> (TurnOutput, String) {
    let (tx, mut rx) = tokio::sync::mpsc::channel(256);
    let shown = tokio::spawn(async move {
        let mut shown = String::new();
        while let Some(e) = rx.recv().await {
            if let RuntimeEvent::TextDelta(t) = e {
                shown.push_str(&t);
            }
        }
        shown
    });
    let out = driver.stream_turn(input, tx).await.unwrap();
    (out, shown.await.unwrap())
}

const ANTHROPIC: &str = "/v1/messages";
const OPENAI: &str = "/v1/chat/completions";

/// A turn whose replies aren't streamed.
async fn whole(path: &str, replies: Vec<Value>, mcp: Option<McpTurnContext>) -> (TurnOutput, usize) {
    let (root, mock) = mock(replies.into_iter().map(Reply::Whole).collect()).await;
    let (out, _) = run(ApiDriver::new(Some("test-key-not-real".into()), Some(format!("{root}{path}"))), input(mcp)).await;
    let calls = mock.requests.lock().unwrap().len();
    (out, calls)
}

/// A turn of a Custom API account without tools: its reply is streamed. What it ended with, what it
/// put on screen and how many times the model was asked.
async fn streamed(path: &str, events: Vec<Value>) -> (TurnOutput, String, usize) {
    streamed_in_turn(path, vec![Reply::Stream(events)]).await
}

/// [`streamed`] with an answer for each call.
async fn streamed_in_turn(path: &str, replies: Vec<Reply>) -> (TurnOutput, String, usize) {
    let (root, mock) = mock(replies).await;
    let driver = ApiDriver::for_custom(Some("test-key-not-real".into()), format!("{root}{path}"), root);
    let (out, shown) = run(driver, input(None)).await;
    let calls = mock.requests.lock().unwrap().len();
    (out, shown, calls)
}

/// The turn failed with kwant's one line, which names the model and nothing the provider wrote.
fn says_it_was_declined(out: &TurnOutput) {
    assert!(out.is_error, "a declined request passed for a reply: {:?}", out.text);
    assert!(out.text.contains(DECLINED), "{}", out.text);
    assert!(out.text.contains("Claude Opus 5.5"), "the model isn't named: {}", out.text);
    assert_eq!(out.text.lines().count(), 1, "{}", out.text);
    for raw in [HALF, EXPLANATION, "cyber"] {
        assert!(!out.text.contains(raw), "{raw:?} is in it: {}", out.text);
    }
    assert!(out.failure.is_none(), "a declined request must not move the turn to another account");
}

fn refused(content: Value) -> Value {
    json!({"content": content, "stop_reason": "refusal", "usage": {"input_tokens": 5, "output_tokens": 2},
        "stop_details": {"type": "refusal", "category": "cyber", "explanation": EXPLANATION}})
}

fn text_block(text: &str) -> Value {
    json!({"type": "text", "text": text})
}

fn echo_call() -> Value {
    json!({"type": "tool_use", "id": "c1", "name": "mcp__echo__echo", "input": {"text": "hello"}})
}

#[tokio::test]
async fn a_declined_request_with_no_text_fails_the_turn() {
    let (out, calls) = whole(ANTHROPIC, vec![refused(json!([]))], None).await;
    says_it_was_declined(&out);
    assert_eq!(calls, 1, "one refusal is one attempt");
}

#[tokio::test]
async fn a_part_of_an_answer_before_a_refusal_is_not_kept() {
    let (out, calls) = whole(ANTHROPIC, vec![refused(json!([text_block(HALF)]))], None).await;
    says_it_was_declined(&out);
    assert_eq!(calls, 1, "one refusal is one attempt");
}

/// OpenAI's own ways to say it: the filter's finish reason, and a `refusal` in the message.
#[tokio::test]
async fn an_openai_style_refusal_fails_the_turn() {
    for (message, why) in [
        (json!({"role": "assistant", "content": HALF}), "content_filter"),
        (json!({"role": "assistant", "content": null, "refusal": EXPLANATION}), "stop"),
    ] {
        let reply = json!({"choices": [{"message": message, "finish_reason": why}], "usage": {"total_tokens": 7}});
        let (out, calls) = whole(OPENAI, vec![reply], None).await;
        says_it_was_declined(&out);
        assert_eq!(calls, 1, "{why}");
    }
}

#[tokio::test]
async fn a_refusal_after_a_tool_ran_says_the_steps_did_run() {
    let mcp = tools();
    let step = json!({"content": [echo_call()], "stop_reason": "tool_use", "usage": {"input_tokens": 6, "output_tokens": 4}});
    let (out, calls) = whole(ANTHROPIC, vec![step, refused(json!([text_block(HALF)]))], Some(mcp.clone())).await;
    says_it_was_declined(&out);
    assert!(out.text.contains(STEPS_RAN), "{}", out.text);
    assert_eq!(calls, 2);
    let ran = mcp.take_records();
    assert_eq!((ran.len(), ran[0]["status"].as_str()), (1, Some("ok")), "{ran:?}");
}

/// A declined reply can stop in the middle of a call; none of it is run.
#[tokio::test]
async fn a_call_in_a_declined_reply_is_not_run() {
    let mcp = tools();
    let (out, calls) = whole(ANTHROPIC, vec![refused(json!([echo_call()]))], Some(mcp.clone())).await;
    let ran = mcp.take_records();
    assert!(ran.is_empty(), "{ran:?}");
    says_it_was_declined(&out);
    assert!(!out.text.contains(STEPS_RAN), "nothing ran: {}", out.text);
    assert_eq!(calls, 1);
}

/// A streamed Anthropic reply: `text`, if any, then the stop reason.
fn anthropic_stream(text: Option<&str>, stop: &str) -> Vec<Value> {
    let mut events = vec![json!({"type": "message_start", "message": {"usage": {"input_tokens": 5}, "stop_reason": null}})];
    events.extend(text.map(|t| json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": t}})));
    let mut delta = json!({"stop_reason": stop, "stop_sequence": null});
    if stop == "refusal" {
        delta["stop_details"] = json!({"type": "refusal", "category": "cyber", "explanation": EXPLANATION});
    }
    events.push(json!({"type": "message_delta", "delta": delta, "usage": {"output_tokens": 6}}));
    events.push(json!({"type": "message_stop"}));
    events
}

/// The same from an OpenAI-style server, with the counts in a last chunk of their own.
fn openai_stream(text: Option<&str>, stop: &str) -> Vec<Value> {
    let mut events: Vec<Value> = text.map(|t| json!({"choices": [{"delta": {"content": t}, "finish_reason": null}]})).into_iter().collect();
    events.push(json!({"choices": [{"delta": {}, "finish_reason": stop}]}));
    events.push(json!({"choices": [], "usage": {"prompt_tokens": 5, "completion_tokens": 6, "total_tokens": 11}}));
    events
}

#[tokio::test]
async fn a_streamed_refusal_with_no_text_is_not_asked_again() {
    for (path, events) in [(ANTHROPIC, anthropic_stream(None, "refusal")), (OPENAI, openai_stream(None, "content_filter"))] {
        let (out, shown, calls) = streamed(path, events).await;
        assert_eq!(calls, 1, "{path}: the same request was sent again");
        says_it_was_declined(&out);
        assert_eq!(shown, out.text, "{path}");
    }
}

#[tokio::test]
async fn a_streamed_refusal_after_some_text_is_not_a_reply() {
    let in_its_own_field = vec![
        json!({"choices": [{"delta": {"content": HALF}, "finish_reason": null}]}),
        json!({"choices": [{"delta": {"refusal": EXPLANATION}, "finish_reason": null}]}),
        json!({"choices": [{"delta": {}, "finish_reason": "stop"}]}),
    ];
    for (path, events) in [(ANTHROPIC, anthropic_stream(Some(HALF), "refusal")), (OPENAI, openai_stream(Some(HALF), "content_filter")), (OPENAI, in_its_own_field)] {
        let (out, shown, calls) = streamed(path, events).await;
        says_it_was_declined(&out);
        assert_eq!(calls, 1, "{path}");
        assert!(shown.ends_with(&out.text), "{path}: the line isn't on screen: {shown}");
    }
}

#[tokio::test]
async fn a_streamed_reply_cut_at_the_output_limit_says_so() {
    for (path, events) in [(ANTHROPIC, anthropic_stream(Some(HALF), "max_tokens")), (OPENAI, openai_stream(Some(HALF), "length"))] {
        let (out, shown, calls) = streamed(path, events).await;
        assert!(out.text.starts_with(&format!("{HALF}\n\n(Cut off: this reply reached its output limit of ")), "{path}: {}", out.text);
        assert_eq!(shown, out.text, "{path}");
        assert!(!out.is_error, "{path}: what came is still the reply");
        assert_eq!(calls, 1, "{path}");
    }
}

/// What arrived stays on screen and in the reply, with the note, but it isn't a whole answer.
#[tokio::test]
async fn a_stream_that_broke_after_some_text_is_an_error() {
    let mut said_so = openai_stream(Some(HALF), "stop");
    said_so.truncate(1);
    said_so.push(json!({"error": {"message": "the stream was cut off"}}));
    let anthropic = anthropic_stream(Some(HALF), "end_turn")[..2].to_vec();
    let openai = openai_stream(Some(HALF), "stop")[..1].to_vec();
    for (path, reply) in [(ANTHROPIC, Reply::Cut(anthropic)), (OPENAI, Reply::Cut(openai)), (OPENAI, Reply::Stream(said_so))] {
        let (out, shown, calls) = streamed_in_turn(path, vec![reply]).await;
        assert_eq!(out.text, format!("{HALF}\n\n⚠️ {CUT_SHORT}"), "{path}");
        assert_eq!((shown.as_str(), calls), (out.text.as_str(), 1), "{path}");
        assert!(out.failure.is_none(), "{path}: it doesn't move to another account");
        assert!(out.is_error, "{path}: a part of an answer passed for a reply");
    }
}

/// A guard, green before the change too: nothing was shown yet, so it is asked for once more.
#[tokio::test]
async fn a_stream_that_broke_before_any_text_is_asked_for_once_more() {
    let (out, shown, calls) = streamed_in_turn(OPENAI, vec![Reply::Cut(vec![]), Reply::Stream(openai_stream(Some("Here."), "stop"))]).await;
    assert_eq!((out.text.as_str(), shown.as_str(), out.is_error, calls), ("Here.", "Here.", false, 2));
}

/// A guard, green before the change too.
#[tokio::test]
async fn a_finished_reply_is_kept_as_it_is() {
    let done = "The page says it declined a request.";
    let (out, calls) = whole(ANTHROPIC, vec![json!({"content": [text_block(done)], "stop_reason": "end_turn"})], None).await;
    assert_eq!((out.text.as_str(), out.is_error, calls), (done, false, 1));
    let reply = json!({"choices": [{"message": {"content": done, "refusal": null}, "finish_reason": "stop"}]});
    let (out, calls) = whole(OPENAI, vec![reply], None).await;
    assert_eq!((out.text.as_str(), out.is_error, calls), (done, false, 1));
    for (path, events) in [(ANTHROPIC, anthropic_stream(Some(done), "end_turn")), (OPENAI, openai_stream(Some(done), "stop"))] {
        let (out, shown, calls) = streamed(path, events).await;
        assert_eq!((out.text.as_str(), shown.as_str(), out.is_error, calls), (done, done, false, 1), "{path}");
    }
}

// In the app: hand-offs and routines

/// In a prompt, asks the app's model to decline it halfway.
const DECLINE_THIS: &str = "DECLINETHIS";
/// In a prompt, makes the model call itself fail.
const BREAK_THIS: &str = "BREAKTHIS";

/// The app's two bots.
const BOTS: [&str; 2] = ["Quill", "Wren"];

/// The line kwant itself posts when a bot's turn begins and its tools server can't be reached. No
/// kwant listens on a port here, so every turn of a bot gets it, whatever the model answers.
fn is_no_tools_line(text: &str) -> bool {
    BOTS.iter().any(|bot| text == format!("kwant's own tools didn't start for {bot}, so its tools weren't available."))
}

struct Env {
    app: Router,
    state: AppState,
    space: String,
    bots: [String; 2],
    /// The prompts the model was sent, whole bodies as text.
    asked: Arc<Mutex<Vec<String>>>,
    /// The model answers a call once there is a permit for it.
    gate: Arc<Semaphore>,
    stop: CancellationToken,
    _tmp: tempfile::TempDir,
}

impl Drop for Env {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

async fn call(app: &Router, method: &str, uri: &str, body: Option<Value>) -> Value {
    let req = Request::builder().method(method).uri(uri).header("content-type", "application/json");
    let body = body.map_or_else(Body::empty, |v| Body::from(v.to_string()));
    let resp = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    let v = serde_json::from_slice(&bytes).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into()));
    assert!(status.is_success(), "{method} {uri}: {status} {v}");
    v
}

/// What the app's model answers to a request, its whole body as text.
type Model = fn(&str) -> Response;

fn says(text: &str) -> Response {
    sse(&openai_stream(Some(text), "stop"))
}

fn declines() -> Response {
    sse(&openai_stream(Some(HALF), "content_filter"))
}

fn by_marker(prompt: &str) -> Response {
    if prompt.contains(BREAK_THIS) {
        return (StatusCode::BAD_REQUEST, Json(json!({"error": {"message": "no such model here"}}))).into_response();
    }
    if prompt.contains(DECLINE_THIS) { declines() } else { says("All done.") }
}

async fn setup() -> Env {
    setup_with(by_marker).await
}

/// Two bots without tools in a space whose only account is a Custom API server; the board listens,
/// as `serve` starts it, and AutoFix is on (a fresh install's default).
async fn setup_with(answers: Model) -> Env {
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let gate = Arc::new(Semaphore::new(0));
    let (seen, open) = (asked.clone(), gate.clone());
    let model = Router::new().route(
        "/v1/chat/completions",
        post(move |Json(body): Json<Value>| {
            let prompt = body.to_string();
            seen.lock().unwrap().push(prompt.clone());
            let open = open.clone();
            async move {
                open.acquire().await.unwrap().forget();
                answers(&prompt)
            }
        }),
    );
    let root = serve(model).await;

    let tmp = tempfile::tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    // Laya is unreachable: a bot runs on its own model
    let config = Config {
        data_dir: tmp.path().to_path_buf(),
        laya_url: "http://127.0.0.1:9".into(),
        browser_cdp_url: Some("http://127.0.0.1:9".into()),
        ..Config::default()
    };
    let state = AppState::new(
        config.clone(),
        db,
        ToolRunner::new(tmp.path().join("workspace")),
        PermissionBroker::new(),
        LayaRouter::new(config.laya_url.clone()),
    );
    let app = create_router(state.clone());
    let made = call(&app, "POST", "/api/spaces", Some(json!({"name": "Lab", "icon": "🧪", "this_machine_enabled": false}))).await;
    let space = made["id"].as_str().unwrap().to_string();
    let account = json!({"engine": "custom", "kind": "custom_api", "name": "Local", "protocol": "openai-chat",
        "base_url": format!("{root}/v1"), "api_key": "sk-test-not-real", "model": MODEL});
    call(&app, "POST", &format!("/api/profiles?space={space}"), Some(account)).await;
    let mut bots = [String::new(), String::new()];
    for (id, name) in bots.iter_mut().zip(BOTS) {
        let bot = json!({"name": name, "title": "Tester", "persona_prompt": "Test persona", "avatar_sprite": "s",
            "driver_type": "api", "preferred_model": "custom"});
        let made = call(&app, "POST", &format!("/api/kwants?space={space}"), Some(bot)).await;
        *id = made["id"].as_str().unwrap().to_string();
    }
    let stop = CancellationToken::new();
    missions::listener::spawn(state.clone(), stop.clone());
    Env { app, state, space, bots, asked, gate, stop, _tmp: tmp }
}

/// Asks `check` until it has an answer, for a minute at most.
async fn until<T, F, Fut>(what: &str, mut check: F) -> T
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Option<T>>,
{
    let found = async {
        loop {
            if let Some(v) = check().await {
                return v;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(60), found).await.unwrap_or_else(|_| panic!("timed out waiting for {what}"))
}

impl Env {
    /// Runs a new routine with `instructions` once, as Run now does, and returns its run's id and how
    /// it ended. The model answers only once the board has the run's task, as it does in real life.
    async fn routine_run(&self, instructions: &str) -> (String, kwnt::db::continuity::RoutineRun) {
        let routine = json!({"kwant_id": self.bots[0], "name": "Digest", "instructions": instructions,
            "schedule": {"type": "daily", "time": "09:00", "tz": "Europe/Kyiv"}});
        let made = call(&self.app, "POST", &format!("/api/routines?space={}", self.space), Some(routine)).await;
        let id = made["id"].as_str().unwrap().to_string();
        call(&self.app, "POST", &format!("/api/routines/{id}/run"), None).await;
        let db = &self.state.db;
        let run = until("the run to start", || async { db.list_routine_runs(&id, 10).await.unwrap().pop() }).await;
        until("the run's task", || async { db.task_by_source("routine", &run.id).await.unwrap() }).await;
        self.gate.add_permits(100);
        // Its first run: the oldest, whatever ran after it
        let ended = until("the run to end", || async {
            let first = db.list_routine_runs(&id, 10).await.unwrap().pop();
            first.filter(|r| r.status != "running")
        })
        .await;
        (id, ended)
    }

    /// What the bots said in `chat`, without [`is_no_tools_line`]'s line. Everything else counts.
    async fn said_in(&self, chat: &str) -> Vec<String> {
        let messages = self.state.db.list_messages(chat, 50).await.unwrap();
        messages.into_iter().filter(|m| m.sender_role == "kwant").map(|m| m.text).filter(|t| !is_no_tools_line(t)).collect()
    }

    /// Hands the second bot `task`, and returns the ended hand-off and what was said in its thread.
    async fn hand_off(&self, task: &str) -> (Value, Vec<String>) {
        self.gate.add_permits(100);
        let handed = json!({"lead_kwant_id": self.bots[0], "specialist_kwant_id": self.bots[1], "kwant_id": self.bots[0],
            "task": task, "title": "Digest", "continue_lead": false});
        let d = call(&self.app, "POST", "/api/delegations", Some(handed)).await;
        let id = d["id"].as_str().unwrap();
        let ended = until("the hand-off to end", || async {
            let d = call(&self.app, "GET", &format!("/api/delegations/{id}"), None).await;
            (!d["ended_at"].is_null()).then_some(d)
        })
        .await;
        let said = self.said_in(d["thread_id"].as_str().unwrap()).await;
        (ended, said)
    }

    /// Waits until a bot said something with `needle` in `chat` and nothing runs there any more.
    async fn rests(&self, chat: &str, needle: &str) -> Vec<String> {
        until("the chat to rest", || async {
            let turns = &self.state.turns;
            let said = self.said_in(chat).await;
            (said.iter().any(|t| t.contains(needle)) && !turns.has_job(chat) && turns.active_turns().is_empty()).then_some(())
        })
        .await;
        // Anything kwant starts by itself after the reply would run by now
        tokio::time::sleep(Duration::from_millis(500)).await;
        self.said_in(chat).await
    }

    /// The person writes `prompt` to the first bot; what the bot said once its reply has `needle`.
    async fn person_asks(&self, prompt: &str, needle: &str) -> Vec<String> {
        self.gate.add_permits(100);
        let body = json!({"kwant_id": self.bots[0], "prompt": prompt, "sender_id": "user"});
        call(&self.app, "POST", "/api/chat/send", Some(body)).await;
        self.rests(&self.bots[0], needle).await
    }

    /// How many requests to the model had `words` in them.
    fn calls_with(&self, words: &str) -> usize {
        self.asked.lock().unwrap().iter().filter(|p| p.contains(words)).count()
    }

    /// The requests with `words` in them, as a failed count shows them: the bot that was asked, and how
    /// its message starts. Before it stands only the date, the same in every request.
    fn asked_with(&self, words: &str) -> Vec<String> {
        let shown = |p: &String| {
            let body: Value = serde_json::from_str(p).unwrap();
            let last = body["messages"].as_array().and_then(|m| m.last()).and_then(|m| m["content"].as_str()).unwrap_or_default();
            let message = last.split_once("### Current User Request:\n").map_or(last, |(_, message)| message);
            let bot = BOTS.iter().find(|bot| p.contains(&format!("You are {bot}, "))).unwrap_or(&"?");
            format!("{bot}: {}", message.chars().take(200).collect::<String>())
        };
        self.asked.lock().unwrap().iter().filter(|p| p.contains(words)).map(shown).collect()
    }

    /// How many turns asked the model with `words`. A turn's first request asks for its token counts;
    /// when that one is refused, the driver sends it once more without them, in the same turn.
    fn turns_with(&self, words: &str) -> usize {
        self.asked.lock().unwrap().iter().filter(|p| p.contains(words) && p.contains("\"stream_options\":{")).count()
    }
}

/// The hand-off fails with the line, and its thread shows that as a failed turn, not as the
/// teammate's result.
#[tokio::test]
async fn a_hand_off_whose_teammate_was_declined_fails() {
    let env = setup().await;
    let (ended, said) = env.hand_off(&format!("Write the digest {DECLINE_THIS}")).await;
    assert_eq!(ended["status"], "failed", "{ended}");
    let line = said.iter().find(|t| t.contains(DECLINED)).unwrap_or_else(|| panic!("no line about it: {said:?}"));
    assert!(line.contains(&format!("Couldn't finish this reply: {DECLINED}")) && line.matches('⚠').count() == 1, "{line}");
    assert!(!said.iter().any(|t| t.contains(HALF)), "a part of the answer was kept: {said:?}");
}

#[tokio::test]
async fn a_routine_whose_request_was_declined_fails_and_is_not_run_again() {
    let env = setup().await;
    let mut rx = env.state.event_sender.subscribe();
    let (id, run) = env.routine_run(&format!("Write the digest {DECLINE_THIS}")).await;
    assert_eq!(run.status, "error", "{run:?}");
    let why = run.error.clone().unwrap_or_default();
    assert!(why.starts_with(&format!("the bot's turn failed: {DECLINED}")) && !why.contains(HALF), "{why}");

    // The notice goes out only when nothing will run it again
    let notice = async {
        loop {
            let Ok(event) = rx.recv().await else { continue };
            if let RuntimeEvent::Notify { kind, body, .. } = event.unscoped() {
                if kind == "routine_failed" {
                    return body.clone();
                }
            }
        }
    };
    let body = tokio::time::timeout(Duration::from_secs(60), notice).await.expect("no notice: it waits for a retry");
    assert!(body.contains(DECLINED) && !body.contains("retried"), "{body}");
    let db = &env.state.db;
    let task = db.task_by_source("routine", &run.id).await.unwrap().unwrap();
    let failures = db.failures_of(&task.id).await.unwrap();
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(db.attempts_of(&task.id).await.unwrap().is_empty(), "AutoFix planned something");
    assert_eq!(db.list_routine_runs(&id, 10).await.unwrap().len(), 1);
    let asked = env.asked.lock().unwrap().iter().filter(|p| p.contains(DECLINE_THIS)).count();
    assert_eq!(asked, 1, "one refusal is one attempt");
}

#[tokio::test]
async fn a_routine_whose_model_call_failed_fails() {
    let env = setup().await;
    let (_, run) = env.routine_run(&format!("Write the digest {BREAK_THIS}")).await;
    assert_eq!(run.status, "error", "{run:?}");
    assert!(run.error.as_deref().unwrap_or_default().contains("no such model here"), "{run:?}");
}

/// A guard, green before the change too.
#[tokio::test]
async fn a_routine_that_got_its_answer_is_ok() {
    let env = setup().await;
    let (_, run) = env.routine_run("Write the digest").await;
    assert_eq!((run.status.as_str(), run.error.as_deref()), ("ok", None), "{run:?}");
}

// no-second-ask-after-a-refusal: what kwant starts by itself after a reply

/// The person firmly asks to see something, so a reply without a picture gets one continuation.
const SHOW_ME: &str = "Make a mockup of the header";
const NO_PICTURE: &str = "No picture was attached";

#[tokio::test]
async fn a_declined_request_for_a_picture_is_not_asked_again() {
    let env = setup_with(|_| declines()).await;
    let said = env.person_asks(SHOW_ME, DECLINED).await;
    assert_eq!(env.calls_with(SHOW_ME), 1, "one refusal is one attempt: {said:?}");
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(!said[0].contains(NO_PICTURE), "the reply already says what happened: {said:?}");
}

/// A chat still shows what arrived, with the note.
#[tokio::test]
async fn a_broken_stream_in_a_chat_shows_what_came_and_is_not_continued() {
    let env = setup_with(|_| cut_after(&openai_stream(Some(HALF), "stop")[..1])).await;
    let said = env.person_asks(SHOW_ME, CUT_SHORT).await;
    assert_eq!(said, [format!("{HALF}\n\n⚠️ {CUT_SHORT}")]);
    assert_eq!(env.calls_with(SHOW_ME), 1);
}

/// A guard, green before the change too.
#[tokio::test]
async fn an_answer_without_its_picture_still_gets_its_one_continuation() {
    let env = setup_with(|_| says("Here is the header.")).await;
    let said = env.person_asks(SHOW_ME, NO_PICTURE).await;
    assert_eq!((env.calls_with(SHOW_ME), said.len()), (2, 2), "{said:?}");
}

/// A reply that ends on a choice is held while kwant asks the model to decide it. Half a reply isn't.
#[tokio::test]
async fn a_broken_stream_that_ends_on_a_choice_starts_no_hidden_round() {
    const CHOICE: &str = "Both drafts are ready.\n\nWhich do you want, the red one or the blue one?";
    let env = setup_with(|_| cut_after(&openai_stream(Some(CHOICE), "stop")[..1])).await;
    let said = env.person_asks("Write two drafts of the digest", CUT_SHORT).await;
    assert_eq!(said, [format!("{CHOICE}\n\n⚠️ {CUT_SHORT}")]);
    assert_eq!(env.calls_with("Write two drafts of the digest"), 1);
}

/// A lead whose results turn was declined isn't pushed on with keep-going turns.
#[tokio::test]
async fn a_lead_whose_model_declined_gets_no_keep_going_turn() {
    const RESULTS: &str = "The results are in the chat above";
    let env = setup_with(|prompt| if prompt.contains(RESULTS) { declines() } else { says("All done.") }).await;
    env.state.db.set_setting("mission_board", "false").await.unwrap();
    env.gate.add_permits(100);
    let team = json!({"name": "digest", "description": "x", "lead_kwant_id": env.bots[0], "member_kwants": env.bots});
    call(&env.app, "POST", &format!("/api/teams?space={}", env.space), Some(team)).await;
    let chats = call(&env.app, "GET", &format!("/api/channels?space={}", env.space), None).await;
    let chat = chats.as_array().unwrap().iter().find(|c| c["name"] == "team-digest").unwrap()["id"].as_str().unwrap().to_string();
    let handed = json!({"lead_kwant_id": env.bots[0], "specialist_kwant_id": env.bots[1], "channel_id": chat,
        "task": "Write the digest", "title": "Digest", "continue_lead": true});
    call(&env.app, "POST", "/api/delegations", Some(handed)).await;
    let said = env.rests(&chat, DECLINED).await;
    assert_eq!(env.calls_with(RESULTS), 1, "{said:?}");
    assert_eq!(env.calls_with(keep_going::PROMPT), 0, "asked again by itself: {said:?}");
}

/// The first turn's text, before it ran out of model calls.
const FIRST_PART: &str = "The first part is written.";
/// In the prompt of the one continuation kwant starts after that.
const CONTINUED: &str = "This is your one automatic continuation";

fn out_of_calls() -> Response {
    says(&format!("{FIRST_PART}\n\n(Stopped: reached the limit of 25 model calls for MCP tools this turn.)"))
}

fn declines_to_continue(prompt: &str) -> Response {
    if prompt.contains(CONTINUED) { declines() } else { out_of_calls() }
}

#[tokio::test]
async fn a_routine_whose_continuation_was_declined_fails() {
    let env = setup_with(declines_to_continue).await;
    let (_, run) = env.routine_run("Write the digest").await;
    assert_eq!(run.status, "error", "{run:?}");
    let why = run.error.clone().unwrap_or_default();
    assert!(why.starts_with(&format!("the bot's turn failed: {DECLINED}")), "{why}");
    assert_eq!(env.calls_with(CONTINUED), 1);
    let said = env.said_in(&env.bots[0]).await;
    assert!(said.iter().any(|t| t.starts_with(FIRST_PART)), "the first part is gone: {said:?}");
}

#[tokio::test]
async fn a_hand_off_whose_continuation_was_declined_fails() {
    let env = setup_with(declines_to_continue).await;
    let (ended, said) = env.hand_off("Write the digest").await;
    assert_eq!(ended["status"], "failed", "{ended}");
    assert_eq!(env.calls_with(CONTINUED), 1);
    assert!(said.iter().any(|t| t.starts_with(FIRST_PART)), "the first part is gone: {said:?}");
    assert!(said.iter().any(|t| t.contains(&format!("Couldn't finish this reply: {DECLINED}"))), "{said:?}");
}

/// A guard, green before the change too.
#[tokio::test]
async fn a_routine_that_finished_in_its_continuation_is_ok() {
    let env = setup_with(|prompt| if prompt.contains(CONTINUED) { says("The rest is written.") } else { out_of_calls() }).await;
    let (_, run) = env.routine_run("Write the digest").await;
    assert_eq!((run.status.as_str(), run.error.as_deref()), ("ok", None), "{run:?}");
    assert_eq!(env.calls_with(CONTINUED), 1);
}

#[tokio::test]
async fn a_routine_whose_stream_broke_fails_with_the_reason() {
    let env = setup_with(|_| cut_after(&openai_stream(Some(HALF), "stop")[..1])).await;
    let (_, run) = env.routine_run("Write the digest").await;
    assert_eq!(run.status, "error", "{run:?}");
    assert_eq!(run.error.as_deref(), Some(format!("the bot's turn failed: {CUT_SHORT}").as_str()));
}

#[tokio::test]
async fn a_hand_off_whose_stream_broke_fails_with_the_reason() {
    let env = setup_with(|_| cut_after(&openai_stream(Some(HALF), "stop")[..1])).await;
    let (ended, said) = env.hand_off("Write the digest").await;
    assert_eq!(ended["status"], "failed", "{ended}");
    assert!(said.iter().any(|t| t.contains(&format!("Couldn't finish this reply: {CUT_SHORT}"))), "{said:?}");
}

/// A guard, green before the change too: only the provider's own fields say a request was declined.
#[tokio::test]
async fn an_answer_that_says_no_in_words_is_still_an_answer() {
    let env = setup_with(|_| says("I can't help with that.")).await;
    // The Swarm Auditor (on by default) has the other bot check a new routine's first run, right after
    // it ends and with the routine's words in its prompt: not a second ask of the routine's own model
    call(&env.app, "POST", "/api/settings", Some(json!({"auditor": "off"}))).await;
    let (_, run) = env.routine_run("Write the digest").await;
    assert_eq!((run.status.as_str(), run.error.as_deref()), ("ok", None), "{run:?}");
    let asked = env.asked_with("Write the digest");
    assert_eq!(asked.len(), 1, "{asked:#?}");
}

// framework-step-stops-after-a-refusal: the watchdog of a team's Framework

/// In the prompt of every turn the watchdog gives a step.
const CARRY_ON: &str = "Carry on with the";
/// In the prompt of the lead's turn with what a hand-off ended with.
const RESULTS: &str = "The results are in the chat above";
/// In a prompt, makes the model answer although [`DECLINE_THIS`] is still in the chat above.
const GO_AHEAD: &str = "GOAHEAD";
/// A reply that doesn't end its step.
const SO_FAR: &str = "Here is what I have so far.";

fn unless_told(prompt: &str) -> Response {
    if prompt.contains(DECLINE_THIS) && !prompt.contains(GO_AHEAD) { declines() } else { says(SO_FAR) }
}

/// A team led by Quill, with Wren as its builder, and an open Superpowers change whose step `now` is on.
struct Stepping {
    env: Env,
    chat: String,
    change_id: String,
}

async fn stepping(answers: Model, stop_mode: &str, now: &str) -> Stepping {
    let env = setup_with(answers).await;
    let db = &env.state.db;
    db.set_setting("mission_board", "false").await.unwrap();
    db.set_setting("keep_going_turns", "0").await.unwrap();
    env.gate.add_permits(100);
    let builder = UpdateKwant {
        name: BOTS[1].into(),
        title: "Backend Engineer".into(),
        persona_prompt: "Test persona".into(),
        soul: String::new(),
        avatar_sprite: "s".into(),
        preferred_model: "custom".into(),
    };
    db.update_kwant(&env.bots[1], &builder).await.unwrap();
    let team = json!({"name": "export", "description": "x", "lead_kwant_id": env.bots[0], "member_kwants": env.bots});
    let made = call(&env.app, "POST", &format!("/api/teams?space={}", env.space), Some(team)).await;
    let team_id = made["id"].as_str().or(made["team"]["id"].as_str()).unwrap().to_string();
    let chats = call(&env.app, "GET", &format!("/api/channels?space={}", env.space), None).await;
    let chat = chats.as_array().unwrap().iter().find(|c| c["name"] == "team-export").unwrap()["id"].as_str().unwrap().to_string();
    db.set_team_framework(&team_id, Some("superpowers"), Some(stop_mode)).await.unwrap();
    let all = ["brainstorm", "plan", "build", "review", "finish"];
    let at = all.iter().position(|id| *id == now).unwrap();
    let status = |i: usize| match i.cmp(&at) {
        std::cmp::Ordering::Less => "done",
        std::cmp::Ordering::Equal => "now",
        std::cmp::Ordering::Greater => "upcoming",
    };
    let steps = all.iter().enumerate().map(|(i, id)| StepState { id: (*id).into(), status: status(i).into(), file_path: None, since: None }).collect();
    let change = NewChange {
        team_id,
        lead_bot_id: env.bots[0].clone(),
        context_id: chat.clone(),
        message_id: None,
        title: "Add an export".into(),
        framework_id: "superpowers".into(),
        stop_mode: stop_mode.into(),
        path: "all".into(),
        path_by: "person".into(),
        fallback_reason: None,
        steps,
    };
    let change_id = db.create_framework_change(&change).await.unwrap().change_id;
    Stepping { env, chat, change_id }
}

impl Stepping {
    /// The person writes `prompt` to Quill in the team's chat, which then rests with `needle` said.
    async fn person_asks(&self, prompt: &str, needle: &str) {
        let body = json!({"channel_id": self.chat, "prompt": format!("@Quill {prompt}"), "sender_id": "user"});
        call(&self.env.app, "POST", "/api/chat/send", Some(body)).await;
        self.env.rests(&self.chat, needle).await;
    }

    /// Quill hands Wren `task`; the chat rests once Quill answered the result with `needle`.
    async fn hand_off(&self, task: &str, needle: &str) {
        let handed = json!({"lead_kwant_id": self.env.bots[0], "specialist_kwant_id": self.env.bots[1], "channel_id": self.chat,
            "task": task, "title": "Export", "continue_lead": true});
        call(&self.env.app, "POST", "/api/delegations", Some(handed)).await;
        self.env.rests(&self.chat, needle).await;
    }

    /// The watchdog's look `minutes` from now; whether it gave the step a turn.
    async fn looks_in(&self, minutes: i64) -> bool {
        let given = stage_engine::drive(&self.env.state, chrono::Utc::now() + chrono::Duration::minutes(minutes)).await;
        assert!(given.iter().all(|id| *id == self.change_id), "{given:?}");
        !given.is_empty()
    }

    async fn change(&self) -> Change {
        self.env.state.db.framework_change(&self.change_id).await.unwrap().unwrap()
    }

    /// The change is Stuck at `step` because `bot`'s model declined, and the step got no turn, also later.
    async fn is_stuck(&self, step: &str, bot: &str) {
        assert!(!self.looks_in(0).await, "the step got another turn");
        let c = self.change().await;
        let line = format!("{bot}'s model declined the {step} step. To go on, write in the chat and word it differently.");
        assert_eq!((c.drive.stuck_line.as_deref(), c.drive.nudges), (Some(line.as_str()), 0));
        assert!(c.drive.stuck_at.is_some() && c.closed_at.is_none(), "{c:?}");
        assert!(!self.looks_in(11).await && !self.looks_in(60).await, "the step got another turn");
        assert_eq!(self.change().await.drive, c.drive, "it is said once");
        assert_eq!(self.env.calls_with(CARRY_ON), 0);
    }

    /// The step isn't Stuck, and the watchdog gives it a turn after its ten quiet minutes.
    async fn goes_on(&self) {
        assert!(!self.looks_in(0).await, "not quiet for ten minutes yet");
        assert!(self.looks_in(11).await, "the step got no turn");
        until("the watchdog's turn", || async { (self.env.calls_with(CARRY_ON) > 0).then_some(()) }).await;
        let c = self.change().await;
        assert_eq!((c.drive.stuck_line, c.drive.nudges), (None, 1));
    }
}

/// A note of kwant's own after the line doesn't hide it.
#[tokio::test]
async fn a_declined_step_gets_no_more_turns_and_shows_stuck() {
    let s = stepping(unless_told, "never", "plan").await;
    s.person_asks(&format!("write the plan {DECLINE_THIS}"), DECLINED).await;
    let note = NewMessage {
        channel_id: Some(s.chat.clone()),
        direct_kwant_id: None,
        sender_role: "system".into(),
        sender_id: "kwnt".into(),
        text: "A note.".into(),
        reasoning_content: None,
        tool_calls: None,
        tokens_used: 0,
    };
    s.env.state.db.insert_message_with(&note, &MessageExtra::default()).await.unwrap();
    s.is_stuck("Plan", "Quill").await;
}

/// The lead's reply to the result is the chat's last message.
#[tokio::test]
async fn a_step_whose_hand_off_was_declined_gets_no_more_turns_and_shows_stuck() {
    const LEAD_SAYS: &str = "Wren has no answer.";
    let s = stepping(|prompt| if prompt.contains(RESULTS) { says(LEAD_SAYS) } else { unless_told(prompt) }, "never", "build").await;
    s.hand_off(&format!("Build the export {DECLINE_THIS}"), LEAD_SAYS).await;
    s.is_stuck("Build", "Wren").await;
}

#[tokio::test]
async fn a_declined_step_goes_on_after_the_person_wrote() {
    let s = stepping(unless_told, "never", "plan").await;
    s.person_asks(&format!("write the plan {DECLINE_THIS}"), DECLINED).await;
    s.is_stuck("Plan", "Quill").await;
    // A message's time has whole seconds only, and this one has to be later than the Stuck
    tokio::time::sleep(Duration::from_millis(1100)).await;
    s.person_asks(&format!("write only the first part {GO_AHEAD}"), SO_FAR).await;
    s.goes_on().await;
}

/// A guard, green before the change too: outside "never" the step already waits for the person.
#[tokio::test]
async fn a_declined_step_that_stops_for_the_person_waits_for_them() {
    let s = stepping(unless_told, "before_build", "plan").await;
    s.person_asks(&format!("write the plan {DECLINE_THIS}"), DECLINED).await;
    assert!(!s.looks_in(0).await && !s.looks_in(11).await, "the step got another turn");
    assert_eq!(s.change().await.drive, DriveState::default());
    assert_eq!(s.env.calls_with(CARRY_ON), 0);
}

/// A guard, green before the change too.
#[tokio::test]
async fn a_step_whose_stream_broke_still_gets_its_next_turn() {
    let s = stepping(|_| cut_after(&openai_stream(Some(HALF), "stop")[..1]), "never", "plan").await;
    s.person_asks("write the plan", CUT_SHORT).await;
    s.goes_on().await;
}

/// A guard, green before the change too: the builder's own turn wasn't declined, only its lead's.
#[tokio::test]
async fn a_step_goes_on_when_only_its_leads_turn_was_declined() {
    let s = stepping(|prompt| if prompt.contains(RESULTS) { declines() } else { says(SO_FAR) }, "never", "build").await;
    s.hand_off("Build the export", DECLINED).await;
    s.goes_on().await;
}

// a-routine-isnt-the-person-writing: a routine in the team's chat is not the person's word on a step

impl Stepping {
    /// A routine of Quill's runs in the team's chat, and the chat rests. A message's time has whole
    /// seconds only, and its text has to be later than all that came before.
    async fn a_routine_runs(&self) {
        tokio::time::sleep(Duration::from_millis(1100)).await;
        let body = json!({"kwant_id": self.env.bots[0], "channel_id": self.chat, "name": "Check", "instructions": format!("How far is it? {GO_AHEAD}"),
            "schedule": {"type": "daily", "time": "09:00", "tz": "Europe/Kyiv"}});
        let made = call(&self.env.app, "POST", &format!("/api/routines?space={}", self.env.space), Some(body)).await;
        let id = made["id"].as_str().unwrap();
        call(&self.env.app, "POST", &format!("/api/routines/{id}/run"), None).await;
        let run = until("the routine's run to end", || async {
            self.env.state.db.list_routine_runs(id, 10).await.unwrap().pop().filter(|r| r.status != "running")
        })
        .await;
        assert_eq!(run.status, "ok", "{run:?}");
        self.env.rests(&self.chat, SO_FAR).await;
    }

    /// The step gets no turn, also not after a routine ran in the chat. Once the person writes, it goes on.
    async fn only_the_person_moves_it(&self) {
        assert!(!self.looks_in(11).await, "it doesn't rest");
        self.a_routine_runs().await;
        assert!(!self.looks_in(11).await && !self.looks_in(60).await, "the routine gave the step another turn");
        assert_eq!(self.env.calls_with(CARRY_ON), 0);
        tokio::time::sleep(Duration::from_millis(1100)).await;
        self.person_asks(&format!("go on with the step {GO_AHEAD}"), SO_FAR).await;
        self.goes_on().await;
    }
}

#[tokio::test]
async fn a_stuck_step_gets_no_turn_because_a_routine_ran() {
    let s = stepping(unless_told, "never", "plan").await;
    s.person_asks(&format!("write the plan {DECLINE_THIS}"), DECLINED).await;
    s.is_stuck("Plan", "Quill").await;
    s.only_the_person_moves_it().await;
}

#[tokio::test]
async fn a_step_whose_hand_off_the_person_stopped_waits_for_them_also_after_a_routine() {
    let s = stepping(|_| says(SO_FAR), "never", "build").await;
    s.hand_off("Build the export", SO_FAR).await;
    s.env.state.db.exec_raw_for_test("UPDATE delegations SET status = 'cancelled'").await.unwrap();
    s.only_the_person_moves_it().await;
}

#[tokio::test]
async fn a_step_whose_reply_the_person_stopped_waits_for_them_also_after_a_routine() {
    let s = stepping(|_| says(SO_FAR), "never", "plan").await;
    s.person_asks("write the plan", SO_FAR).await;
    let line = NewMessage {
        channel_id: Some(s.chat.clone()),
        direct_kwant_id: None,
        sender_role: "kwant".into(),
        sender_id: BOTS[0].into(),
        text: "You stopped this reply.".into(),
        reasoning_content: None,
        tool_calls: None,
        tokens_used: 0,
    };
    let meta = json!({"kind": "stopped_by_person", "pressed": true});
    s.env.state.db.insert_message_with(&line, &MessageExtra { thread_id: None, meta: Some(meta) }).await.unwrap();
    s.only_the_person_moves_it().await;
}

// declined-task-isnt-sent-round-again: what a lead hears, and its reminder to review

/// In the prompt of the lead's turn that reviews a hand-off's card.
const REVIEW_IT: &str = "Review each one now with task_review";
/// What kwant tells a lead about a hand-off that failed for any other reason.
const TRY_AGAIN: &str = "Decide whether to retry it";

impl Env {
    /// Quill hands Wren `task` in its own chat and is resumed with the result: the hand-off, once a
    /// request with `words` reached the model and nothing runs any more.
    async fn reports_back(&self, task: &str, words: &str) -> Value {
        self.state.db.set_setting("keep_going_turns", "0").await.unwrap();
        // The Swarm Auditor (on by default) holds a review during its audit
        call(&self.app, "POST", "/api/settings", Some(json!({"auditor": "off"}))).await;
        self.gate.add_permits(100);
        let handed = json!({"lead_kwant_id": self.bots[0], "specialist_kwant_id": self.bots[1], "kwant_id": self.bots[0],
            "task": task, "title": "Digest", "continue_lead": true});
        let d = call(&self.app, "POST", "/api/delegations", Some(handed)).await;
        self.asked_and_quiet(words, 1).await;
        call(&self.app, "GET", &format!("/api/delegations/{}", d["id"].as_str().unwrap()), None).await
    }

    /// Waits until `times` requests with `words` reached the model and nothing runs any more.
    async fn asked_and_quiet(&self, words: &str, times: usize) {
        until("the model to be asked", || async {
            let turns = &self.state.turns;
            let quiet = !turns.has_job(&self.bots[0]) && turns.active_turns().is_empty();
            (self.calls_with(words) >= times && quiet).then_some(())
        })
        .await;
        // Anything kwant starts by itself after it would run by now
        tokio::time::sleep(Duration::from_millis(500)).await;
    }

    /// The lead's prompt with the results.
    fn results_prompt(&self) -> String {
        let asked = self.asked.lock().unwrap();
        asked.iter().find(|p| p.contains(RESULTS)).cloned().expect("the lead wasn't resumed")
    }

    /// Hands out a task whose result is in, then has the board look for cards that wait too long.
    async fn review_and_look_again(&self) -> kwnt::db::missions::Task {
        let d = self.reports_back("Write the digest", REVIEW_IT).await;
        assert_eq!(d["status"], "completed", "{d}");
        assert_eq!(self.turns_with(REVIEW_IT), 1, "no reminder straight after the review turn");
        let id = d["id"].as_str().unwrap();
        // It registers a reminder's job before it returns
        missions::listener::sweep_unreviewed(&self.state, Duration::ZERO).await;
        until("the reminder to end", || async { (!self.state.turns.has_job(id)).then_some(()) }).await;
        self.state.db.task_by_source("delegation", id).await.unwrap().unwrap()
    }
}

#[tokio::test]
async fn a_lead_whose_teammate_was_declined_isnt_told_to_retry() {
    let env = setup_with(|prompt| if prompt.contains(RESULTS) { says("Wren has no answer.") } else { by_marker(prompt) }).await;
    let d = env.reports_back(&format!("Write the digest {DECLINE_THIS}"), RESULTS).await;
    assert_eq!(d["status"], "failed", "{d}");
    let p = env.results_prompt();
    assert!(p.contains(DECLINED), "the lead reads why: {p}");
    assert!(p.contains("Its model declined this task. Don't send the same task again, to anyone"), "{p}");
    assert!(p.contains("a failed task may be retried as it was, but not one its model declined"), "{p}");
    assert!(!p.contains(TRY_AGAIN), "{p}");
}

/// A guard, green before the change too.
#[tokio::test]
async fn a_lead_whose_teammate_failed_otherwise_still_decides_whether_to_retry() {
    let env = setup_with(|prompt| if prompt.contains(RESULTS) { says("Wren has no answer.") } else { by_marker(prompt) }).await;
    let d = env.reports_back(&format!("Write the digest {BREAK_THIS}"), RESULTS).await;
    assert_eq!(d["status"], "failed", "{d}");
    let p = env.results_prompt();
    assert!(p.contains(TRY_AGAIN) && !p.contains("Its model declined this task"), "{p}");
}

/// The card stays in Review, and says why it waits.
#[tokio::test]
async fn a_declined_review_gets_no_reminder() {
    let env = setup_with(|prompt| if prompt.contains(REVIEW_IT) { declines() } else { says("All done.") }).await;
    let card = env.review_and_look_again().await;
    assert_eq!(env.calls_with(REVIEW_IT), 1, "one refusal is one attempt");
    assert_eq!(card.state, "review");
    let events = env.state.db.task_events(&card.id, 100).await.unwrap();
    let notes: Vec<_> = events.iter().filter(|e| e.kind == "note" && e.detail.contains("Quill's model declined to review this")).collect();
    assert_eq!(notes.len(), 1, "{:?}", events.iter().map(|e| (&e.kind, &e.detail)).collect::<Vec<_>>());
}

/// A guard, green before the change too.
#[tokio::test]
async fn a_review_that_failed_otherwise_still_gets_its_reminder() {
    let env = setup_with(|prompt| {
        if prompt.contains(REVIEW_IT) {
            return (StatusCode::BAD_REQUEST, Json(json!({"error": {"message": "no such model here"}}))).into_response();
        }
        says("All done.")
    })
    .await;
    let card = env.review_and_look_again().await;
    assert_eq!((env.turns_with(REVIEW_IT), card.state.as_str()), (2, "review"));
    assert_eq!(env.calls_with(REVIEW_IT), 4, "each of the two turns sent its refused request once more, without the counts");
}

// stopped-review-card-says-so: a card nobody will review names no reviewer

/// The `reviewer` in every update of card `id` that an open board was sent since `rx` subscribed.
fn reviewers_sent(rx: &mut tokio::sync::broadcast::Receiver<RuntimeEvent>, id: &str) -> Vec<Value> {
    let mut sent = Vec::new();
    loop {
        match rx.try_recv() {
            Ok(event) => {
                if let RuntimeEvent::TaskUpdated { task } = event.unscoped() {
                    if task["id"] == id {
                        sent.push(task["reviewer"].clone());
                    }
                }
            }
            Err(tokio::sync::broadcast::error::TryRecvError::Lagged(_)) => {}
            Err(_) => return sent,
        }
    }
}

/// The board then says "Bot says done. Not checked yet" instead of "Waiting for Quill to review".
#[tokio::test]
async fn a_card_whose_review_was_declined_names_no_reviewer() {
    let env = setup_with(|prompt| if prompt.contains(REVIEW_IT) { declines() } else { says("All done.") }).await;
    let mut rx = env.state.event_sender.subscribe();
    let card = env.review_and_look_again().await;
    assert_eq!(card.state, "review");
    assert_eq!(missions::task_json(&env.state, &card).await["reviewer"], Value::Null);
    let sent = reviewers_sent(&mut rx, &card.id);
    assert!(sent.iter().any(|r| r["name"] == "Quill"), "it waited for Quill until then: {sent:?}");
    assert_eq!(sent.last(), Some(&Value::Null), "an open board shows it at once: {sent:?}");
}

/// A guard, green before the change too: a review that failed is asked for again, and after the
/// reminder the card still names the lead.
#[tokio::test]
async fn a_card_whose_review_failed_otherwise_still_names_its_reviewer() {
    let env = setup_with(|prompt| {
        if prompt.contains(REVIEW_IT) {
            return (StatusCode::BAD_REQUEST, Json(json!({"error": {"message": "no such model here"}}))).into_response();
        }
        says("All done.")
    })
    .await;
    let card = env.review_and_look_again().await;
    assert_eq!(card.state, "review");
    assert_eq!(missions::task_json(&env.state, &card).await["reviewer"]["name"], "Quill");
}
