//! declined-is-not-done: a model that declines a request still answers with HTTP 200 (Anthropic's
//! `stop_reason: "refusal"`, OpenAI's `finish_reason: "content_filter"` or a `refusal` in the
//! message), with no text or a part of one. The turn then ends as an error with one line that names
//! the model, never as a reply: a hand-off fails, and a routine run ends `error` and isn't run
//! again by itself. A streamed reply cut at the output limit says so, as one that isn't streamed does.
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
        models::{Kwant, McpServer},
        Database,
    },
    drivers::{events::RuntimeEvent, ApiDriver, Driver, TurnInput, TurnOutput},
    mcp::{FixedApprover, McpTurnContext},
    router::LayaRouter,
    server::{create_router, missions, AppState},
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

// The driver on its own

/// One answer of the mock: a JSON body, or a stream of events.
#[derive(Clone)]
enum Reply {
    Whole(Value),
    Stream(Vec<Value>),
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

async fn answer(State(mock): State<Mock>, Json(body): Json<Value>) -> Response {
    let n = {
        let mut seen = mock.requests.lock().unwrap();
        seen.push(body);
        seen.len()
    };
    match &mock.replies[(n - 1).min(mock.replies.len() - 1)] {
        Reply::Whole(v) => Json(v.clone()).into_response(),
        Reply::Stream(events) => sse(events),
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
    let (root, mock) = mock(vec![Reply::Stream(events)]).await;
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

/// Two bots without tools in a space whose only account is a Custom API server; the board listens,
/// as `serve` starts it, and AutoFix is on (a fresh install's default).
async fn setup() -> Env {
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
                if prompt.contains(BREAK_THIS) {
                    return (StatusCode::BAD_REQUEST, Json(json!({"error": {"message": "no such model here"}}))).into_response();
                }
                let (text, stop) = if prompt.contains(DECLINE_THIS) { (HALF, "content_filter") } else { ("All done.", "stop") };
                sse(&openai_stream(Some(text), stop))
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
    for (id, name) in bots.iter_mut().zip(["Quill", "Wren"]) {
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
}

/// The hand-off fails with the line, and its thread shows that as a failed turn, not as the
/// teammate's result.
#[tokio::test]
async fn a_hand_off_whose_teammate_was_declined_fails() {
    let env = setup().await;
    env.gate.add_permits(100);
    let handed = json!({"lead_kwant_id": env.bots[0], "specialist_kwant_id": env.bots[1], "kwant_id": env.bots[0],
        "task": format!("Write the digest {DECLINE_THIS}"), "title": "Digest", "continue_lead": false});
    let d = call(&env.app, "POST", "/api/delegations", Some(handed)).await;
    let id = d["id"].as_str().unwrap();
    let ended = until("the hand-off to end", || async {
        let d = call(&env.app, "GET", &format!("/api/delegations/{id}"), None).await;
        (!d["ended_at"].is_null()).then_some(d)
    })
    .await;
    assert_eq!(ended["status"], "failed", "{ended}");
    let thread = env.state.db.list_messages(d["thread_id"].as_str().unwrap(), 20).await.unwrap();
    let said: Vec<&str> = thread.iter().filter(|m| m.sender_role == "kwant").map(|m| m.text.as_str()).collect();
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
