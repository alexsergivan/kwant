//! reasoning-stays-between-steps: on an Anthropic API key, the content of a reply Claude thought in goes
//! back with its tools' results as it came: `thinking` (also empty, with its signature) and
//! `redacted_thinking` blocks included. Without them Claude starts its reasoning again at every step.
//! When the API refuses the blocks, the call is sent once more without them, and the rest of the
//! turn goes on without them. Other accounts are sent what they were sent before.
//! The model is a mock on 127.0.0.1: no network, no keys, no spend.

#[path = "common/logs.rs"]
mod logs;

use axum::{extract::State, http::StatusCode, routing::post, Json, Router};
use kwnt::{
    db::models::{Kwant, McpServer},
    drivers::{events::RuntimeEvent, ApiDriver, Driver, TurnInput, TurnOutput},
    mcp::{FixedApprover, McpTurnContext},
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

const MODEL: &str = "claude-opus-5-5";
const ANTHROPIC: &str = "/v1/messages";
const OPENAI: &str = "/v1/chat/completions";
/// How each signature and each redacted block's data starts here.
const SEALED: &str = "SealedReasoning";
/// The API's error for a block whose earlier messages changed, as its docs give it.
const BOUND: &str = "messages.1.content.0: Invalid `signature` in `thinking` block. The block is bound to a different conversation. \
    Remove the block, or set `thinking.block_binding.prefix_mismatch_behavior` to \"drop_block\".";

type Answer = (u16, Value);

#[derive(Clone)]
struct Mock {
    /// Answers in order; the last one repeats.
    answers: Arc<Vec<Answer>>,
    requests: Arc<Mutex<Vec<Value>>>,
}

async fn answer(State(mock): State<Mock>, Json(body): Json<Value>) -> (StatusCode, Json<Value>) {
    let n = {
        let mut seen = mock.requests.lock().unwrap();
        seen.push(body);
        seen.len()
    };
    let (status, reply) = mock.answers[(n - 1).min(mock.answers.len() - 1)].clone();
    (StatusCode::from_u16(status).unwrap(), Json(reply))
}

async fn mock(answers: Vec<Answer>) -> (String, Mock) {
    logs::install();
    let mock = Mock { answers: Arc::new(answers), requests: Arc::default() };
    let app = Router::new().route(OPENAI, post(answer)).route(ANTHROPIC, post(answer)).with_state(mock.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let root = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (root, mock)
}

/// A turn with the echo server's tools, every call allowed.
fn input() -> TurnInput {
    let mcp = McpTurnContext {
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
        max_tool_iterations: 20,
        approvals: kwnt::mcp::Approvals::Ask,
        records: Default::default(),
        kwnt_only: false,
        media: None,
        sign_ins: None,
    };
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
        mcp: Some(mcp),
        no_tools: false,
        read_only: false,
        delivery: None,
        plan_lock: None,
        prompt_message: None,
    }
}

/// One turn: what it ended with, and every event it sent.
async fn run(driver: ApiDriver) -> (TurnOutput, Vec<RuntimeEvent>) {
    let (tx, mut rx) = tokio::sync::mpsc::channel(256);
    let events = tokio::spawn(async move {
        let mut events = Vec::new();
        while let Some(e) = rx.recv().await {
            events.push(e);
        }
        events
    });
    let out = driver.stream_turn(input(), tx).await.unwrap();
    (out, events.await.unwrap())
}

fn with_key(root: &str, path: &str) -> ApiDriver {
    ApiDriver::new(Some("test-key-not-real".into()), Some(format!("{root}{path}")))
}

/// A turn on an Anthropic API key, and the requests it sent.
async fn turn(answers: Vec<Answer>) -> (TurnOutput, Vec<Value>) {
    let (root, mock) = mock(answers).await;
    let (out, _) = run(with_key(&root, ANTHROPIC)).await;
    let requests = mock.requests.lock().unwrap().clone();
    (out, requests)
}

fn thinking(text: &str, n: usize) -> Value {
    json!({"type": "thinking", "thinking": text, "signature": format!("{SEALED}{n}==")})
}

fn redacted(n: usize) -> Value {
    json!({"type": "redacted_thinking", "data": format!("{SEALED}{n}==")})
}

fn text(t: &str) -> Value {
    json!({"type": "text", "text": t})
}

/// A call as the API writes it, with a field kwant doesn't know.
fn echo(id: &str, says: &str) -> Value {
    json!({"type": "tool_use", "id": id, "name": "mcp__echo__echo", "input": {"text": says}, "caller": {"type": "direct"}})
}

/// The same call as kwant writes it itself.
fn plain_echo(id: &str, says: &str) -> Value {
    json!({"type": "tool_use", "id": id, "name": "mcp__echo__echo", "input": {"text": says}})
}

fn step(content: &[Value]) -> Answer {
    (200, json!({"content": content, "stop_reason": "tool_use", "usage": {"input_tokens": 6, "output_tokens": 4}}))
}

fn done() -> Answer {
    (200, json!({"content": [thinking("", 99), text("Done.")], "stop_reason": "end_turn", "usage": {"input_tokens": 6, "output_tokens": 4}}))
}

fn refused(message: &str) -> Answer {
    (400, json!({"type": "error", "error": {"type": "invalid_request_error", "message": message}}))
}

/// `v` without its cache breakpoints, which aren't content.
fn unmarked(v: &Value) -> Value {
    match v {
        Value::Array(a) => a.iter().map(unmarked).collect(),
        Value::Object(o) => Value::Object(o.iter().filter(|(k, _)| *k != "cache_control").map(|(k, v)| (k.clone(), unmarked(v))).collect()),
        v => v.clone(),
    }
}

fn messages(request: &Value) -> &[Value] {
    request["messages"].as_array().unwrap()
}

/// The content of each assistant message in `request`.
fn said(request: &Value) -> Vec<Value> {
    messages(request).iter().filter(|m| m["role"] == "assistant").map(|m| unmarked(&m["content"])).collect()
}

/// The ids of the calls each results message answers.
fn answered(request: &Value) -> Vec<Vec<&str>> {
    messages(request)
        .iter()
        .map(|m| m["content"].as_array().unwrap().iter().filter_map(|b| b["tool_use_id"].as_str()).collect::<Vec<_>>())
        .filter(|ids| !ids.is_empty())
        .collect()
}

/// Never more than the API's four breakpoints, and none on a thinking block.
fn assert_breakpoints(request: &Value) {
    assert!(request.to_string().matches("\"cache_control\"").count() <= 4, "{request}");
    for block in messages(request).iter().flat_map(|m| m["content"].as_array().unwrap()) {
        let thought = block["type"].as_str().is_some_and(|t| t.contains("thinking"));
        assert!(!(thought && block.get("cache_control").is_some()), "a breakpoint on a thinking block: {block}");
    }
}

#[tokio::test]
async fn thinking_goes_back_unchanged_over_three_tool_steps() {
    let steps = [
        vec![thinking("Look first.", 1), text("Looking."), text(" One moment."), echo("c1", "one")],
        // Empty is the default on newer models: the signature holds the reasoning
        vec![thinking("", 2), echo("c2", "two")],
        vec![redacted(3), thinking("", 4), text("Both now."), echo("c3", "three"), echo("c4", "four")],
    ];
    let (out, requests) = turn(steps.iter().map(|s| step(s)).chain([done()]).collect()).await;
    assert_eq!((out.text.as_str(), out.is_error), ("Done.", false));
    assert_eq!(requests.len(), 4, "a turn takes no more calls than before");
    assert_eq!(out.tokens_used, 40);
    for (n, request) in requests.iter().enumerate() {
        let expected: Vec<Value> = steps[..n].iter().map(|s| json!(s)).collect();
        assert_eq!(said(request), expected, "call {}", n + 1);
        assert_breakpoints(request);
    }
    assert_eq!(answered(&requests[3]), [vec!["c1"], vec!["c2"], vec!["c3", "c4"]]);
}

/// Guard: each thinking block is tied to the system prompt, the tools and every message before it, so
/// between two steps nothing already sent may change, also when results are long and when kwant
/// tells the model it goes round in circles and then takes its tools away.
#[tokio::test]
async fn nothing_already_sent_changes_between_steps() {
    // Seven times the same 11 KB: past the size other engines trim at, and new to the turn only once
    let long = "long result ".repeat(900);
    let step_no = |n: usize| {
        let call = echo(&format!("c{n}"), &long);
        match n {
            // A step Claude didn't think in
            4 => step(&[text("Again."), call]),
            n if n % 2 == 0 => step(&[thinking("", n), text("Next."), call]),
            n => step(&[redacted(n), call]),
        }
    };
    let (out, requests) = turn((0..7).map(step_no).chain([done()]).collect()).await;
    assert!(out.text.starts_with("Done."), "{}", out.text);
    assert_eq!(requests.len(), 8);
    assert!(requests[4].to_string().contains("Your last steps brought nothing new"), "the model wasn't told");
    assert_eq!(requests[7]["tool_choice"], json!({"type": "none"}), "the last call may only write");
    for request in &requests {
        assert_breakpoints(request);
    }
    for (n, pair) in requests.windows(2).enumerate() {
        let (before, after) = (unmarked(&pair[0]), unmarked(&pair[1]));
        for part in ["system", "tools"] {
            assert!(before[part].is_array(), "call {} has no {part}", n + 1);
            assert_eq!(before[part].to_string(), after[part].to_string(), "{part} changed after call {}", n + 1);
        }
        let (before, after) = (messages(&before), messages(&after));
        assert_eq!(after.len(), before.len() + 2, "call {} adds the reply and its results", n + 2);
        for (i, m) in before.iter().enumerate() {
            assert_eq!(m.to_string(), after[i].to_string(), "message {i} changed after call {}", n + 1);
        }
    }
}

#[tokio::test]
async fn refused_thinking_is_left_out_for_the_rest_of_the_turn() {
    for (error, says) in [
        (BOUND, "Looking."),
        ("messages.1.content.0: `thinking` or `redacted_thinking` blocks in the latest assistant message cannot be modified. These blocks \
            must remain as they were in the original response.", "Looking."),
        ("messages.1.content.0.thinking.signature: Field required", "Looking."),
        // A blank text next to the thinking, which kwant leaves out when it writes the message itself
        ("messages: text content blocks must contain non-whitespace text", "\n\n"),
    ] {
        let first = [thinking("", 1), text(says), echo("c1", "one")];
        let second = [redacted(2), text("More."), echo("c2", "two")];
        let (out, requests) = turn(vec![step(&first), refused(error), step(&second), done()]).await;
        assert_eq!((out.text.as_str(), out.is_error), ("Done.", false), "{error}");
        assert_eq!(requests.len(), 4, "one extra call: {error}");
        assert_eq!(out.tokens_used, 30, "the refused call used none");
        assert_eq!(said(&requests[1]), [json!(first)], "{error}");
        let mut plain = vec![plain_echo("c1", "one")];
        if !says.trim().is_empty() {
            plain.insert(0, text(says));
        }
        assert_eq!(said(&requests[2]), [json!(plain)], "{error}");
        assert_eq!(said(&requests[3]), [json!(plain), json!([text("More."), plain_echo("c2", "two")])], "{error}");
        let rest = |r: &Value| (unmarked(&r["system"]), unmarked(&r["tools"]), unmarked(&messages(r)[2]), r["max_tokens"].clone());
        assert_eq!(rest(&requests[1]), rest(&requests[2]), "only the thinking is left out");
        requests.iter().for_each(assert_breakpoints);
    }
}

#[tokio::test]
async fn thinking_refused_again_ends_the_turn_in_the_apis_words() {
    let (out, requests) = turn(vec![step(&[thinking("", 1), echo("c1", "one")]), refused(BOUND)]).await;
    assert_eq!(requests.len(), 3, "at most one extra call in a turn");
    assert!(out.is_error);
    assert!(out.text.contains("bound to a different conversation"), "{}", out.text);
}

/// Guard: any other 400 ends the turn as before, with no extra call.
#[tokio::test]
async fn another_400_is_not_sent_again() {
    for error in ["messages.2.content.0: tool_result is too large", "adaptive thinking is not supported on this model"] {
        let (out, requests) = turn(vec![step(&[thinking("", 1), echo("c1", "one")]), refused(error)]).await;
        assert_eq!(requests.len(), 2, "{error}");
        assert!(out.is_error && out.text.contains(error), "{}", out.text);
    }
}

/// Guard: a turn Claude never thought in is sent as before, down to the blank text left out.
#[tokio::test]
async fn a_reply_without_thinking_is_sent_as_before() {
    let steps = [step(&[text("Looking."), text(" Wait."), echo("c1", "one")]), step(&[text("\n"), echo("c2", "two")]), done()];
    let (out, requests) = turn(steps.to_vec()).await;
    assert_eq!(out.text, "Done.");
    assert_eq!(said(&requests[2]), [json!([text("Looking. Wait."), plain_echo("c1", "one")]), json!([plain_echo("c2", "two")])]);
}

/// Guard: a Custom API account, the hosted account and an OpenAI-style API are sent what they were,
/// and get no second call for an error about thinking.
#[tokio::test]
async fn other_accounts_are_sent_what_they_were() {
    let anthropic = step(&[thinking("Hm.", 1), text("Looking."), echo("c1", "one")]);
    let call = json!({"id": "c1", "type": "function", "function": {"name": "mcp__echo__echo", "arguments": "{\"text\":\"one\"}"}});
    let openai = (
        200,
        json!({"choices": [{"message": {"role": "assistant", "content": "Looking.", "reasoning_content": SEALED, "tool_calls": [call]},
            "finish_reason": "tool_calls"}], "usage": {"total_tokens": 10}}),
    );
    let blocks = json!({"role": "assistant", "content": [text("Looking."), plain_echo("c1", "one")]});
    let whole = json!({"role": "assistant", "content": "Looking.", "tool_calls": [call]});
    for (account, path, first, expected) in
        [("custom", ANTHROPIC, &anthropic, &blocks), ("hosted", ANTHROPIC, &anthropic, &blocks), ("openai", OPENAI, &openai, &whole)]
    {
        let (root, mock) = mock(vec![first.clone(), refused(BOUND)]).await;
        let driver = match account {
            "openai" => with_key(&root, path),
            _ => ApiDriver::for_custom(Some("test-key-not-real".into()), format!("{root}{path}"), root).hosted_ai(account == "hosted"),
        };
        run(driver).await;
        let requests = mock.requests.lock().unwrap().clone();
        assert_eq!(requests.len(), 2, "{account}");
        let sent: Vec<&Value> = messages(&requests[1]).iter().filter(|m| m["role"] == "assistant").collect();
        assert_eq!(sent, [expected], "{account}");
        assert!(!requests[1].to_string().contains(SEALED), "{account}");
    }
}

/// The blocks go to the API and nowhere else: not on screen, not in what is saved, not in the log.
#[tokio::test]
async fn sealed_reasoning_is_never_shown_saved_or_logged() {
    let log = logs::capture();
    let answers = vec![step(&[thinking("", 1), redacted(2), echo("c1", "one")]), refused(BOUND), step(&[redacted(3), echo("c2", "two")]), done()];
    let (root, mock) = mock(answers).await;
    let (out, events) = run(with_key(&root, ANTHROPIC)).await;
    assert!(mock.requests.lock().unwrap()[1].to_string().contains(SEALED), "it wasn't sent back");
    assert_eq!(out.text, "Done.");
    assert!(!format!("{out:?}").contains(SEALED));
    assert!(!events.is_empty() && !format!("{events:?}").contains(SEALED));
    assert_eq!(log.lines_with("refused the turn's own thinking").len(), 1, "the log says the thinking was left out");
    let leaked: Vec<String> = log.lines_with(SEALED).into_iter().filter(|l| l.contains("kwnt::")).collect();
    assert!(leaked.is_empty(), "{leaked:?}");
}
