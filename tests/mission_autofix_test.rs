//! Mission Control Phase B3: AutoFix. A failure is recorded with a class and redacted
//! diagnostics; with `autofix` on, a retryable one gets a bounded attempt (its own strategy, the
//! task's attempts, a recovery budget), and a permanent change is only ever proposed until the
//! person approves it. These are the contract's 10 acceptance tests (docs/mission-control.md §13),
//! numbered as there. Its own test binary: it changes PATH and listens on a real port the
//! stand-in CLI calls back on.

#[path = "common/exe.rs"]
mod exe;
#[path = "support/number_browser.rs"]
mod number_browser;

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use chrono::{DateTime, Utc};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{autofix::NewAttempt, continuity::NewRoutine, models::Kwant, spaces::SpaceId, Database},
    drivers::events::RuntimeEvent,
    router::LayaRouter,
    server::{
        continuity::{self, SelfScope, TurnOrigin},
        create_router, mcp_runtime,
        missions::{autofix::classify, listener, runner},
        AppState,
    },
    tools::ToolRunner,
};
use number_browser::{Click, NumberBrowser, Reads};
use serde_json::{json, Value};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;
use tempfile::{tempdir, TempDir};
use tower::ServiceExt;

/// On a Mission Control prompt: logs the prompt (with the task it holds) to prompts.log next to
/// itself, streams its usage so far (10 input, 10 output), moves the task to review through its
/// kwant tools, then reports the same final usage: 20 fresh tokens a turn, all known at hand-in.
/// A task titled SLOWBUSY: works 3 s, then ends without handing it in. One titled with a key of
/// MODEL_ERRORS: its model fails after a few steps with that error (three model calls, so it is the
/// turn's result and not a refusal); with HANDSIN in the title too, only after handing the task in.
/// With SLOWBUSY too: a tool call, 3 s of work, then the error (HITSLIMIT's text is a refusal however
/// many calls it made). SLOWBUSY and PROGRAMDIES: 3 s, then the program exits with no answer.
/// LINGERS: hands the task in, then works 3 s more.
const FAKE_CLAUDE: &str = r#"#!/usr/bin/env python3
import json, os, re, sys, time, urllib.request
args = sys.argv[1:]
MODEL_ERRORS = {
    "MODELFAILS": "API Error: 500 Internal server error",
    "OUTOFCREDIT": "API Error: 400 Your credit balance is too low to run this model",
    "SIGNEDOUT": "API Error: 401 Invalid authentication credentials",
    "HITSLIMIT": "You've hit your 5-hour limit \u00b7 resets 9pm (UTC)",
    "SAYSSTOPPED": "stopped by the user",
}
if args[:1] == ["auth"]:
    print('{"loggedIn":true}')
    sys.exit(0)
prompt = args[-1] if args else ""
error = next((text for key, text in MODEL_ERRORS.items() if key in prompt), None)
def model_error():
    print(json.dumps({"type": "result", "is_error": True, "num_turns": 3, "result": error,
                      "usage": {"input_tokens": 10, "output_tokens": 10}}))
    sys.exit(0)
held = re.search(r"You hold task (\S+) of", prompt)
if held and "--mcp-config" in args:
    with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "prompts.log"), "a") as f:
        f.write(json.dumps({"task": held.group(1), "prompt": prompt}) + "\n")
    if "SLOWBUSY" in prompt:
        # A turn that works a while (for a test to see it running), then ends without hand-in
        if error:
            tool = {"type": "tool_use", "id": "toolu_1", "name": "Bash", "input": {"command": "echo working"}}
            print(json.dumps({"type": "assistant", "message": {"id": "msg_1", "content": [tool]}}), flush=True)
        time.sleep(3)
        if error:
            model_error()
        if "PROGRAMDIES" in prompt:
            sys.exit(3)
        print(json.dumps({"type": "result", "is_error": False, "num_turns": 1, "result": "still on it",
                          "usage": {"input_tokens": 10, "output_tokens": 10}}))
        sys.exit(0)
    if error and "HANDSIN" not in prompt:
        model_error()
    start = {"type": "message_start", "message": {"id": "msg_1", "usage": {"input_tokens": 10, "output_tokens": 1}}}
    print(json.dumps({"type": "stream_event", "event": start}), flush=True)
    print(json.dumps({"type": "stream_event", "event": {"type": "message_delta", "usage": {"output_tokens": 10}}}), flush=True)
    with open(args[args.index("--mcp-config") + 1]) as f:
        servers = json.load(f).get("mcpServers", {})
    for s in servers.values():
        if s.get("url", "").endswith("/api/mcp/self"):
            call = {"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                    "params": {"name": "task_update", "arguments": {"task_id": held.group(1), "status": "review"}}}
            headers = dict(s.get("headers", {}), **{"content-type": "application/json"})
            req = urllib.request.Request(s["url"], data=json.dumps(call).encode(), headers=headers)
            urllib.request.urlopen(req, timeout=30).read()
    if "LINGERS" in prompt:
        time.sleep(3)
    if error:
        model_error()
print(json.dumps({"type": "result", "is_error": False, "num_turns": 1, "result": "done, sent for review",
                  "usage": {"input_tokens": 10, "output_tokens": 10}}))
"#;

/// Fresh tokens of one stand-in CLI turn.
const PER_TURN: i64 = 20;

fn fake_cli() -> PathBuf {
    static DONE: OnceLock<PathBuf> = OnceLock::new();
    DONE.get_or_init(|| {
        let bin = tempfile::tempdir().unwrap().keep().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let fake = bin.join("claude");
        exe::write_executable(&fake, FAKE_CLAUDE);
        std::env::set_var("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()));
        bin
    })
    .clone()
}

/// The prompts the stand-in CLI got for `tid`, in order.
fn prompts(tid: &str) -> Vec<String> {
    let log = std::fs::read_to_string(fake_cli().join("prompts.log")).unwrap_or_default();
    log.lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|v| v["task"] == tid)
        .map(|v| v["prompt"].as_str().unwrap_or("").to_string())
        .collect()
}

struct Env {
    app: Router,
    state: AppState,
    bot: Kwant,
    general: String,
    tmp: TempDir,
}

/// kwant on a real port (the stand-in CLI calls back), with the mission board on.
async fn setup() -> Env {
    setup_on(None).await
}

/// [`setup`], with the bots' browser served at `browser`.
async fn setup_on(browser: Option<String>) -> Env {
    // The CLI lookup is cached per process: put the stand-in first before any test can resolve `claude`
    fake_cli();
    let tmp = tempdir().unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let db = Database::init(tmp.path()).await.unwrap();
    let mut state = state_on(&tmp, port, db);
    if let Some(url) = browser {
        state.browser_service = std::sync::Arc::new(kwnt::sandbox::service::BrowserService::new(state.config.data_dir.clone(), Some(url)));
        state.job_pages.set_retry_window(Duration::from_millis(1));
        // The isolated browser on every platform, never this computer's own
        state.browser_service.set_mode(kwnt::sandbox::computer::ComputerMode::Vm).await;
    }
    let app = create_router(state.clone());
    let served = app.clone();
    tokio::spawn(async move { axum::serve(listener, served).await.unwrap() });
    let space = SpaceId::default_space();
    let bot = state.db.list_kwants(&space).await.unwrap()[0].clone();
    let general = state.db.list_channels(&space).await.unwrap().into_iter().find(|c| c.name == "general").unwrap().id;
    let e = Env { app, state, bot, general, tmp };
    person(&e, "POST", "/api/settings", Some(json!({"mission_board": true}))).await;
    e
}

fn state_on(tmp: &TempDir, port: u16, db: Database) -> AppState {
    let config = Config {
        data_dir: tmp.path().to_path_buf(),
        host: "127.0.0.1".into(),
        port,
        laya_url: "http://127.0.0.1:9".into(),
        browser_cdp_url: Some("http://127.0.0.1:9".into()),
        ..Config::default()
    };
    AppState::new(
        config.clone(),
        db,
        ToolRunner::new(tmp.path().join("workspace")),
        PermissionBroker::new(),
        LayaRouter::new(config.laya_url.clone()),
    )
}

async fn send(app: &Router, method: &str, uri: &str, auth: Option<&str>, body: Option<Value>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri).header("content-type", "application/json");
    if let Some(token) = auth {
        req = req.header("authorization", format!("Bearer {token}"));
    }
    let body = body.map(|b| Body::from(b.to_string())).unwrap_or_else(Body::empty);
    let resp = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn person(e: &Env, method: &str, uri: &str, body: Option<Value>) -> Value {
    let (status, v) = send(&e.app, method, uri, None, body).await;
    assert!(status.is_success(), "{method} {uri}: {status} {v}");
    v
}

async fn ok(e: &Env, token: &str, name: &str, args: Value) -> Value {
    let rpc = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args}});
    let (status, v) = send(&e.app, "POST", "/api/mcp/self", Some(token), Some(rpc)).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let text = v["result"]["content"][0]["text"].as_str().unwrap_or("").to_string();
    assert!(!v["result"]["isError"].as_bool().unwrap_or(false), "{name} {args} failed: {text}");
    serde_json::from_str(&text).unwrap_or(Value::Null)
}

/// A turn of `bot` in #general with its own tools; returns the turn token.
async fn turn(e: &Env, bot: &Kwant, turn_id: &str) -> String {
    let origin = TurnOrigin { channel_id: Some(e.general.clone()), ..Default::default() };
    let scope = SelfScope {
        kwant_id: bot.id.clone(),
        kwant_name: bot.name.clone(),
        origin: Some(origin),
        turn_id: Some(turn_id.into()),
        ..Default::default()
    };
    mcp_runtime::prepare_turn_with_self(&e.state, bot, Some(turn_id.into()), None, Some(scope)).await.unwrap().1
}

fn id(v: &Value) -> String {
    v["id"].as_str().unwrap().to_string()
}

async fn task(e: &Env, id: &str) -> Value {
    person(e, "GET", &format!("/api/tasks/{id}"), None).await["task"].clone()
}

async fn failures(e: &Env, tid: &str) -> Vec<Value> {
    person(e, "GET", &format!("/api/tasks/{tid}/failures"), None).await.as_array().unwrap().clone()
}

async fn autofix(e: &Env, mode: &str, pct: i64) {
    person(e, "POST", "/api/settings", Some(json!({"autofix": mode, "recovery_budget_pct": pct}))).await;
}

/// Waits until `tid` is in `want` (up to ~15 s).
async fn wait_state(e: &Env, tid: &str, want: &str) -> Value {
    for _ in 0..300 {
        let t = task(e, tid).await;
        if t["state"] == want {
            return t;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{tid} never got to {want}: {}", task(e, tid).await);
}

/// A person task of the default bot with `checks`, outside any mission (no runner turns start),
/// and its folder.
async fn person_task(e: &Env, checks: Value) -> String {
    let body = json!({"title": "Fix it", "acceptance": "works", "owner_kwant_id": e.bot.id, "checks": checks});
    let t = person(e, "POST", "/api/tasks", Some(body)).await;
    let tid = id(&t);
    let row = e.state.db.get_task(&tid).await.unwrap().unwrap();
    std::fs::create_dir_all(kwnt::server::missions::task_folder(&e.state, &row).await.unwrap()).unwrap();
    tid
}

/// The default bot claims `tid` in a new turn; returns the turn id and its token.
async fn claim(e: &Env, tid: &str) -> (String, String) {
    let turn_id = format!("t-{}", uuid::Uuid::new_v4());
    let token = turn(e, &e.bot, &turn_id).await;
    ok(e, &token, "task_claim", json!({"task_id": tid})).await;
    (turn_id, token)
}

/// Claims `tid` and hands it in; its checks run.
async fn hand_in(e: &Env, tid: &str) {
    let (_, token) = claim(e, tid).await;
    ok(e, &token, "task_update", json!({"task_id": tid, "status": "review"})).await;
}

/// A failing command check whose output says what went wrong.
fn failing_check() -> Value {
    json!([{"kind": "command", "spec": {"command": "echo expected 42 got 41; exit 1"}}])
}

/// A bot that runs on the stand-in claude CLI, with approvals off for the space.
async fn cli_bot(e: &Env) -> String {
    fake_cli();
    e.state.db.set_space_approvals(&SpaceId::default_space(), "off").await.unwrap();
    let bot = json!({"name": "Ann", "title": "Ann the tester", "persona_prompt": "Test persona",
                     "avatar_sprite": "s", "driver_type": "cli", "preferred_model": "claude"});
    id(&person(e, "POST", "/api/kwants", Some(bot)).await)
}

/// A mission of one task for the stand-in CLI bot with the failing check; returns its ids.
async fn cli_mission(e: &Env, budget: i64) -> (String, String) {
    let ann = cli_bot(e).await;
    let body = json!({"title": "Ship it", "goal": "a release", "lead_kwant_id": ann, "budget_tokens": 900_000,
                      "channel_id": e.general, "tasks": [{"title": "A", "owner": ann, "budget_tokens": budget, "checks": failing_check()}]});
    let m = person(e, "POST", "/api/missions", Some(body)).await;
    let mid = id(&m);
    let detail = person(e, "GET", &format!("/api/missions/{mid}"), None).await;
    let tid = id(&detail["tasks"][0]);
    let row = e.state.db.get_mission(&mid).await.unwrap().unwrap();
    std::fs::create_dir_all(&row.workspace_path).unwrap();
    (mid, tid)
}

/// Waits until the mission's runner turn is over and its spend has landed.
async fn runner_idle(state: &AppState, mid: &str) {
    for _ in 0..300 {
        if !runner::is_running(state, mid) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
}

async fn attempts(e: &Env, tid: &str) -> Vec<kwnt::db::autofix::Attempt> {
    e.state.db.attempts_of(tid).await.unwrap()
}

fn kinds(items: &Value) -> Vec<String> {
    items.as_array().unwrap().iter().map(|i| i["kind"].as_str().unwrap().to_string()).collect()
}

fn at(v: &Value) -> DateTime<Utc> {
    v.as_str().unwrap().parse().unwrap()
}

// 1
#[test]
fn classify_maps_every_signal_to_its_class() {
    let rows = [
        // engine drivers (claude CLI, codex, grok, the API driver) and routine runs
        ("turn", "error", "Not logged in · Please run /login", "auth"),
        ("turn", "error", "Not signed in: run `claude auth login` and try again", "auth"),
        ("turn", "error", "OAuth token has expired. Please obtain a new token or refresh your existing token.", "auth"),
        ("turn", "error", "API key rejected (401)", "auth"),
        ("turn", "error", "unexpected status 401 Unauthorized: Reconnecting… timed out", "auth"),
        ("turn", "error", "Credit balance is too low", "quota"),
        ("turn", "error", "Claude AI usage limit reached|1792162800", "quota"),
        ("turn", "error", "You've hit your limit · resets 5pm", "quota"),
        ("turn", "error", "5-hour limit reached ∙ resets 3pm", "quota"),
        ("turn", "error", "API Error: 429 usage limit reached", "quota"),
        ("turn", "error", "Error: insufficient_quota: You exceeded your current quota", "quota"),
        ("turn", "error", "API Error: 529 {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\"}}", "transient"),
        ("turn", "error", "stream error: rate-limiting (HTTP 429)", "transient"),
        ("routine", "error", "Quota exceeded (429)", "quota"),
        ("handoff", "error", "error sending request: connection refused", "transient"),
        ("turn", "error", "upstream 503 Service Unavailable", "transient"),
        ("turn", "error", "the model said something odd", "unknown"),
        ("turn", "error", "ran 4290 steps", "unknown"),
        // checks
        ("check", "failed", "command echo\nexit code 1\nexpected 42 got 41", "check_failed"),
        ("check", "failed", "command nosuchcmd\nexit code 127\nsh: 1: nosuchcmd: not found", "bad_spec"),
        ("check", "failed", "command x\nexit code 1\nbash: x: command not found", "bad_spec"),
        ("check", "error", "Check timed out after 30s", "transient"),
        ("check", "error", "file out.csv: path escapes the task folder", "bad_spec"),
        // what the board itself saw
        ("lease", "stalled", "", "stalled"),
        ("budget", "error", "over budget: 120 of 100 tokens", "budget"),
        ("turn", "stalled", "", "stalled"),
        ("turn", "denied", "mcp__gmail__send: send to bob", "denied"),
        ("turn", "needs_input", "", "needs_input"),
    ];
    for (source, status, text, want) in rows {
        assert_eq!(classify(source, status, text), want, "{source}/{status}: {text}");
    }
}

// 2
#[tokio::test]
async fn a_failing_check_is_retried_with_its_diagnostics_until_the_attempts_run_out() {
    let e = setup().await;
    autofix(&e, "on", 25).await;
    let (mid, tid) = cli_mission(&e, 50_000).await;
    person(&e, "POST", &format!("/api/missions/{mid}/run"), Some(json!({"max_tasks": 1}))).await;
    // Three runs: the first, then two AutoFix retries; the last failure has no attempt left
    for _ in 0..600 {
        let t = task(&e, &tid).await;
        if t["state"] == "failed" && t["attempts"] == 3 && failures(&e, &tid).await.len() == 3 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    runner_idle(&e.state, &mid).await;
    let t = task(&e, &tid).await;
    assert_eq!((t["state"].as_str(), t["attempts"].as_i64()), (Some("failed"), Some(3)), "{t}");
    let fs = failures(&e, &tid).await;
    assert_eq!(fs.len(), 3, "{fs:?}");
    assert!(fs.iter().all(|f| f["class"] == "check_failed" && f["source"] == "check"), "{fs:?}");
    assert!(fs[0]["excerpt"].as_str().unwrap().contains("expected 42 got 41"), "{fs:?}");
    let a = attempts(&e, &tid).await;
    let got: Vec<(&str, &str)> = a.iter().map(|a| (a.strategy.as_str(), a.status.as_str())).collect();
    assert_eq!(
        got,
        [("retry_with_diagnostics", "failed"), ("retry_with_diagnostics", "failed"), ("retry_with_diagnostics", "skipped")],
        "{a:?}"
    );
    assert!(a[2].reason.starts_with("no_attempts_left"), "{a:?}");
    assert_eq!(t["autofix_attempts"], 2, "two retries ran; the skipped one doesn't count: {t}");
    let ins = person(&e, "GET", "/api/missions/insights", None).await;
    assert_eq!(ins["failures_by_class_7d"]["check_failed"], 3, "{ins}");
    assert_eq!(ins["autofix_7d"]["attempts"], 2, "{ins}");
    // The retries' prompts carry the check's output and the attempt's idempotency key
    let p = prompts(&tid);
    assert_eq!(p.len(), 3, "{p:?}");
    assert!(!p[0].contains("[AutoFix]"), "{}", p[0]);
    for (n, prompt) in p.iter().enumerate().skip(1) {
        assert!(prompt.contains(&format!("[AutoFix] This is attempt {} of 3", n + 1)), "{prompt}");
        assert!(prompt.contains("expected 42 got 41"), "{prompt}");
        assert!(prompt.contains("KWANT_IDEMPOTENCY_KEY="), "{prompt}");
    }
    assert!(t["needs_you"].as_array().unwrap().iter().all(|i| i["kind"] != "autofix_suggested"), "{t}");
    // No attempt can be scheduled past max_attempts, even in SQL
    let sql = format!(
        "INSERT INTO autofix_attempts (id, task_id, failure_id, strategy, idempotency_key, status, reason, created_at) \
         VALUES ('extra', '{tid}', '{}', 'retry_same', 'extra-key', 'scheduled', 'more', '2026-10-27T00:00:00Z')",
        fs[2]["id"].as_str().unwrap()
    );
    let err = e.state.db.exec_raw_for_test(&sql).await.unwrap_err().to_string();
    assert!(err.contains("within the task's attempts"), "{err}");
}

/// The notifier, and the `turn_finished` notifications of `bot` it sends, collected as they come
/// (the event bus holds only 128 events, so they can't be read afterwards).
fn finished_notes(state: &AppState, bot: &str) -> (tokio::task::JoinHandle<()>, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    let notes = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let (mut rx, seen, bot) = (state.event_sender.subscribe(), notes.clone(), bot.to_string());
    let notifier = continuity::spawn_notifier(state.clone());
    let collector = tokio::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(RuntimeEvent::Notify { kind, kwant_id, body, .. }) if kind == "turn_finished" && kwant_id == bot => seen.lock().unwrap().push(body),
                Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => return,
            }
        }
    });
    let both = tokio::spawn(async move {
        let _ = collector.await;
        notifier.abort();
    });
    (both, notes)
}

// M1 of the 0.6.5 defaults-on QA: AutoFix is on by default, and its retries are background turns
#[tokio::test]
async fn a_failing_task_notifies_once_for_its_outcome_and_a_passing_one_still_notifies() {
    let e = setup().await;
    autofix(&e, "on", 25).await;
    let (mid, tid) = cli_mission(&e, 50_000).await;
    let ann = e.state.db.get_mission(&mid).await.unwrap().unwrap().lead_kwant_id;
    let (watch, notes) = finished_notes(&e.state, &ann);
    person(&e, "POST", &format!("/api/missions/{mid}/run"), Some(json!({"max_tasks": 1}))).await;
    // Three runs: the first, then two AutoFix retries; the last one has no attempt left
    for _ in 0..600 {
        let t = task(&e, &tid).await;
        if t["state"] == "failed" && t["attempts"] == 3 && attempts(&e, &tid).await.iter().any(|a| a.status == "skipped") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    runner_idle(&e.state, &mid).await;
    assert_eq!(prompts(&tid).len(), 3, "three runner turns ran");
    for _ in 0..40 {
        if !notes.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // Late ones would show up here
    tokio::time::sleep(Duration::from_millis(500)).await;
    let got = notes.lock().unwrap().clone();
    assert_eq!(got.len(), 1, "one notification for the task's final outcome, not one per attempt: {got:?}");
    assert!(got[0].contains("#general"), "{got:?}");

    // A task that passes on its first run still notifies, once
    let body = json!({"title": "Ship more", "goal": "another release", "lead_kwant_id": ann, "budget_tokens": 900_000,
                      "channel_id": e.general, "tasks": [{"title": "B", "owner": ann, "budget_tokens": 50_000,
                      "checks": [{"kind": "command", "spec": {"command": "echo fine"}}]}]});
    let m2 = id(&person(&e, "POST", "/api/missions", Some(body)).await);
    let t2 = id(&person(&e, "GET", &format!("/api/missions/{m2}"), None).await["tasks"][0]);
    let row = e.state.db.get_mission(&m2).await.unwrap().unwrap();
    std::fs::create_dir_all(&row.workspace_path).unwrap();
    person(&e, "POST", &format!("/api/missions/{m2}/run"), Some(json!({"max_tasks": 1}))).await;
    wait_state(&e, &t2, "verified").await;
    runner_idle(&e.state, &m2).await;
    for _ in 0..40 {
        if notes.lock().unwrap().len() >= 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    let got = notes.lock().unwrap().clone();
    assert_eq!(got.len(), 2, "the passing task's turn notified once: {got:?}");
    assert!(attempts(&e, &t2).await.is_empty(), "no AutoFix attempt for a passing task");
    watch.abort();
}

/// A mission of one task titled `title` with `checks` for the stand-in CLI bot, run once;
/// returns the bot's, the mission's and the task's ids.
async fn run_titled(e: &Env, title: &str, checks: Value) -> (String, String, String) {
    let ann = cli_bot(e).await;
    let body = json!({"title": "Ship it", "goal": "a release", "lead_kwant_id": ann, "budget_tokens": 900_000,
                      "channel_id": e.general, "tasks": [{"title": title, "owner": ann, "budget_tokens": 50_000, "checks": checks}]});
    let mid = id(&person(e, "POST", "/api/missions", Some(body)).await);
    let tid = id(&person(e, "GET", &format!("/api/missions/{mid}"), None).await["tasks"][0]);
    let row = e.state.db.get_mission(&mid).await.unwrap().unwrap();
    std::fs::create_dir_all(&row.workspace_path).unwrap();
    (ann, mid, tid)
}

/// Runs `mid` once and waits for `tid`'s first failure and AutoFix's answer to it.
async fn first_failure(e: &Env, mid: &str, tid: &str) -> (Value, kwnt::db::autofix::Attempt) {
    person(e, "POST", &format!("/api/missions/{mid}/run"), Some(json!({"max_tasks": 1}))).await;
    for _ in 0..600 {
        if let (Some(f), Some(a)) = (failures(e, tid).await.first(), attempts(e, tid).await.first()) {
            return (f.clone(), a.clone());
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{tid} never failed: {}", task(e, tid).await);
}

// background-turns-keep-the-model-error: the model failed, so that is what the task's failure
// says, and AutoFix waits before it tries again instead of calling the bot stalled
#[tokio::test]
async fn a_model_error_in_a_task_turn_is_the_tasks_failure_and_waits_to_retry() {
    let e = setup().await;
    autofix(&e, "on", 25).await;
    let (_, mid, tid) = run_titled(&e, "MODELFAILS", failing_check()).await;
    let (f, a) = first_failure(&e, &mid, &tid).await;
    assert_eq!(f["class"], "transient", "{f}");
    assert!(f["summary"].as_str().unwrap().contains("API Error: 500"), "{f}");
    assert_eq!((a.strategy.as_str(), a.status.as_str()), ("wait_and_retry", "scheduled"), "{a:?}");
    runner_idle(&e.state, &mid).await;
    assert_eq!(prompts(&tid).len(), 1, "it waits a minute first");
}

// ...and an empty balance or a lost sign-in keeps its own class: AutoFix never runs those again
#[tokio::test]
async fn a_task_turn_out_of_credit_or_signed_out_keeps_that_class_and_is_not_retried() {
    for (title, class, says) in [("OUTOFCREDIT", "quota", "credit balance is too low"), ("SIGNEDOUT", "auth", "API Error: 401")] {
        let e = setup().await;
        autofix(&e, "on", 25).await;
        let (_, mid, tid) = run_titled(&e, title, failing_check()).await;
        let (f, a) = first_failure(&e, &mid, &tid).await;
        assert_eq!(f["class"], class, "{title}: {f}");
        assert!(f["summary"].as_str().unwrap().contains(says), "{title}: {f}");
        assert_eq!((a.strategy.as_str(), a.status.as_str()), ("none", "skipped"), "{title}: {a:?}");
        runner_idle(&e.state, &mid).await;
        assert_eq!(prompts(&tid).len(), 1, "{title}: no second run");
    }
}

// failed-runs-remember-a-busy-send: the browser was busy on the turn's last step, then the model
// failed in the same turn

/// Runs `mid` once; Ann's turn ends on the busy browser step `args` and then fails. Waits for
/// `tid`'s first failure and AutoFix's answer to it, and for the runner to be done.
async fn fails_after_a_busy_step(e: &Env, ann: &str, mid: &str, tid: &str, args: Value) -> (Value, kwnt::db::autofix::Attempt) {
    let busy = async {
        for _ in 0..600 {
            if let Some(t) = e.state.turns.active_turns().into_iter().find(|t| t.kwant_id == ann && t.state == "running") {
                kwnt::server::busy_retry::note(&t.turn_id, "browser_act", &args, true);
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("Ann's runner turn never started");
    };
    let (failed, ()) = tokio::join!(first_failure(e, mid, tid), busy);
    runner_idle(&e.state, mid).await;
    failed
}

/// A task titled `title` whose turn fails after a busy step that may have sent something: the
/// failure says to check the send and why the model failed (`says`), and nothing runs it again.
async fn a_busy_send_is_not_forgotten(title: &str, says: &str) {
    let e = setup().await;
    autofix(&e, "on", 25).await;
    let (ann, mid, tid) = run_titled(&e, title, failing_check()).await;
    let (f, a) = fails_after_a_busy_step(&e, &ann, &mid, &tid, json!({"action": "click", "name": "Send"})).await;
    waits_for_a_look(&e, &tid, &f, &a, title, says).await;
}

/// The task's one failure says to check the send first, and nothing runs it again.
async fn waits_for_a_look(e: &Env, tid: &str, f: &Value, a: &kwnt::db::autofix::Attempt, title: &str, says: &str) {
    let (summary, excerpt) = (f["summary"].as_str().unwrap(), f["excerpt"].as_str().unwrap());
    assert!(summary.contains("Check whether it went through"), "{title}: {f}");
    let (check, reason) = (excerpt.find("Check whether it went through"), excerpt.find(says));
    assert!(check.is_some() && check < reason, "{title}: what to check first, then the model's reason: {f}");
    let t = task(e, tid).await;
    assert_eq!(t["state"], "failed", "{title}: {t}");
    let fix: Vec<&Value> = t["needs_you"].as_array().unwrap().iter().filter(|i| i["kind"] == "fix_needed").collect();
    assert_eq!(fix.len(), 1, "{title}: {t}");
    assert_eq!(fix[0]["text"], kwnt::server::missions::autofix::BUSY_OUTWARD_FIX, "{title}: {t}");

    assert_eq!((a.strategy.as_str(), a.status.as_str()), ("none", "skipped"), "{title}: {a:?}");
    assert!(a.reason.starts_with("not_retryable: "), "{title}: {a:?}");
    kwnt::server::missions::autofix::run_due(&e.state).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(prompts(tid).len(), 1, "{title}: it isn't run again by itself");
    assert_eq!(failures(e, tid).await.len(), 1, "{title}: one failure");
}

/// Runs `mid` once; in Ann's turn she clicks control 3 by its number, which gets no answer, and
/// the turn then fails. Waits for `tid`'s first failure and AutoFix's answer to it.
async fn fails_after_a_click_by_number(e: &Env, ann: &str, mid: &str, tid: &str) -> (Value, kwnt::db::autofix::Attempt) {
    let click = async {
        for _ in 0..600 {
            let Some(t) = e.state.turns.active_turns().into_iter().find(|t| t.kwant_id == ann && t.state == "running") else {
                tokio::time::sleep(Duration::from_millis(25)).await;
                continue;
            };
            let kwant = e.state.db.get_kwant(ann).await.unwrap().unwrap();
            let scope = SelfScope {
                kwant_id: ann.into(),
                kwant_name: kwant.name.clone(),
                turn_id: Some(t.turn_id.clone()),
                sandbox_target: Some(ann.into()),
                ..Default::default()
            };
            kwnt::server::step_pass::give(&t.turn_id, &json!({"action": "click", "ref": 3}));
            let token = mcp_runtime::prepare_turn_with_self(&e.state, &kwant, Some(t.turn_id), None, Some(scope)).await.unwrap().1;
            let args = json!({"name": "browser_act", "arguments": {"action": "click", "ref": 3}});
            let rpc = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": args});
            let (status, v) = send(&e.app, "POST", "/api/mcp/self", Some(&token), Some(rpc)).await;
            assert!(status == StatusCode::OK && v["result"]["isError"] == true, "the answer never came: {v}");
            return;
        }
        panic!("Ann's runner turn never started");
    };
    let (failed, ()) = tokio::join!(first_failure(e, mid, tid), click);
    runner_idle(&e.state, mid).await;
    failed
}

// send-clicked-by-number: the click says only a number; what it sends is on the page

#[tokio::test]
async fn a_task_whose_model_fails_after_a_lost_click_by_number_on_send_says_to_check_it_and_is_not_run_again() {
    let browser = NumberBrowser::new(Reads::Label("Send"), Click::Lost);
    let e = setup_on(Some(browser.serve().await)).await;
    autofix(&e, "on", 25).await;
    let (ann, mid, tid) = run_titled(&e, "SLOWBUSY MODELFAILS", failing_check()).await;
    let (f, a) = fails_after_a_click_by_number(&e, &ann, &mid, &tid).await;
    waits_for_a_look(&e, &tid, &f, &a, "by number", "API Error: 500 Internal server error").await;
    assert_eq!(browser.clicks(), 1, "Send was clicked once");
}

// A guard, green before the change too
#[tokio::test]
async fn a_task_whose_model_fails_after_a_lost_click_by_number_on_next_page_is_retried_as_before() {
    let browser = NumberBrowser::new(Reads::Label("Next page"), Click::Lost);
    let e = setup_on(Some(browser.serve().await)).await;
    autofix(&e, "on", 25).await;
    let (ann, mid, tid) = run_titled(&e, "SLOWBUSY MODELFAILS", failing_check()).await;
    let (f, a) = fails_after_a_click_by_number(&e, &ann, &mid, &tid).await;
    assert!(f["summary"].as_str().unwrap().starts_with("API Error: 500"), "{f}");
    assert_eq!((a.strategy.as_str(), a.status.as_str()), ("wait_and_retry", "scheduled"), "{a:?}");
}

#[tokio::test]
async fn a_task_whose_model_fails_after_a_busy_send_says_to_check_it_and_is_not_run_again() {
    a_busy_send_is_not_forgotten("SLOWBUSY MODELFAILS", "API Error: 500 Internal server error").await;
}

#[tokio::test]
async fn a_task_that_runs_out_of_credit_after_a_busy_send_says_to_check_it() {
    a_busy_send_is_not_forgotten("SLOWBUSY OUTOFCREDIT", "credit balance is too low").await;
}

#[tokio::test]
async fn a_task_that_hits_a_usage_limit_after_a_busy_send_says_to_check_it() {
    a_busy_send_is_not_forgotten("SLOWBUSY HITSLIMIT", "is out of usage").await;
}

#[tokio::test]
async fn a_task_whose_sign_in_is_lost_after_a_busy_send_says_to_check_it() {
    a_busy_send_is_not_forgotten("SLOWBUSY SIGNEDOUT", "API Error: 401").await;
}

#[tokio::test]
async fn a_task_whose_models_program_dies_after_a_busy_send_says_to_check_it_and_is_not_run_again() {
    a_busy_send_is_not_forgotten("SLOWBUSY PROGRAMDIES", "its model stopped without an answer").await;
}

// A guard, green before the change too: a step that can't reach outside changes nothing, the
// model's error is the task's failure and AutoFix answers it as ever
#[tokio::test]
async fn a_model_error_after_a_busy_step_that_reaches_nothing_is_handled_as_before() {
    let rows = [
        ("SLOWBUSY MODELFAILS", "transient", "API Error: 500", ("wait_and_retry", "scheduled")),
        ("SLOWBUSY SIGNEDOUT", "auth", "API Error: 401", ("none", "skipped")),
    ];
    for (title, class, says, answer) in rows {
        let e = setup().await;
        autofix(&e, "on", 25).await;
        let (ann, mid, tid) = run_titled(&e, title, failing_check()).await;
        let (f, a) = fails_after_a_busy_step(&e, &ann, &mid, &tid, json!({"action": "scroll"})).await;
        assert_eq!(f["class"], class, "{title}: {f}");
        assert!(f["summary"].as_str().unwrap().starts_with(says), "{title}: {f}");
        assert!(!f.to_string().contains("busy"), "{title}: nothing about the browser: {f}");
        assert_eq!((a.strategy.as_str(), a.status.as_str()), answer, "{title}: {a:?}");
        assert_eq!(prompts(&tid).len(), 1, "{title}: one run so far");
    }
}

// A task that ends on a busy browser step that may reach outside waits for the person, with
// AutoFix off too

/// Runs `mid` once with Ann's turn ending on the busy browser step `args`; waits for the failure
/// that records on `tid` and for the runner to be done. Returns the task as it then stands.
async fn ends_on_a_busy_step(e: &Env, ann: &str, mid: &str, tid: &str, args: Value) -> Value {
    let before = failures(e, tid).await.len();
    let started = person(e, "POST", &format!("/api/missions/{mid}/run"), Some(json!({"max_tasks": 1}))).await;
    assert_eq!(started["started"][0]["task_id"], tid, "{started}");
    let mut noted: Vec<String> = Vec::new();
    for _ in 0..1600 {
        for t in e.state.turns.active_turns().into_iter().filter(|t| t.kwant_id == ann && t.state == "running") {
            if !noted.contains(&t.turn_id) {
                kwnt::server::busy_retry::note(&t.turn_id, "browser_act", &args, true);
                noted.push(t.turn_id);
            }
        }
        if failures(e, tid).await.len() > before {
            runner_idle(&e.state, mid).await;
            assert!(!noted.is_empty(), "the busy step landed in Ann's turn");
            return task(e, tid).await;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("{tid} never failed: {}", task(e, tid).await);
}

/// A click that may send something.
fn a_send() -> Value {
    json!({"action": "click", "name": "Send"})
}

/// The board looks for work, as on every scheduler tick, and what it started is done.
async fn board_looks_for_work(e: &Env, mid: &str) {
    runner::tick(&e.state).await;
    runner_idle(&e.state, mid).await;
}

/// The board's own lines about `tid` in the mission's chat.
async fn board_lines(e: &Env, tid: &str) -> Vec<String> {
    let msgs = e.state.db.list_messages(&e.general, 100).await.unwrap();
    let about = |meta: &str| serde_json::from_str::<Value>(meta).is_ok_and(|v| v["kind"] == "mission" && v["task_id"] == tid);
    msgs.into_iter().filter(|m| m.meta.as_deref().is_some_and(about)).map(|m| m.text).collect()
}

/// With AutoFix off, a task titled `title` whose turn ends on a busy step that may have sent
/// something: it stops in `failed`, says what to check on the board and in the chat, and the
/// board doesn't start it again.
async fn off_a_busy_send_waits_for_the_person(title: &str) {
    let e = setup().await;
    autofix(&e, "off", 25).await;
    let (ann, mid, tid) = run_titled(&e, title, failing_check()).await;
    let t = ends_on_a_busy_step(&e, &ann, &mid, &tid, a_send()).await;
    assert_eq!((&t["state"], &t["attempts"]), (&json!("failed"), &json!(1)), "{title}: {t}");
    assert!(t["last_failure"]["summary"].as_str().unwrap().contains("Check whether it went through"), "{title}: {t}");
    let fix: Vec<&Value> = t["needs_you"].as_array().unwrap().iter().filter(|i| i["kind"] == "fix_needed").collect();
    assert_eq!(fix.len(), 1, "{title}: {t}");
    let says = kwnt::server::missions::autofix::BUSY_OUTWARD_FIX;
    assert_eq!(fix[0]["text"], says, "{title}: {t}");
    assert_eq!(board_lines(&e, &tid).await, [format!("Failed: \"{title}\". {says}")], "{title}: one line in the chat");

    for _ in 0..2 {
        board_looks_for_work(&e, &mid).await;
    }
    assert_eq!(prompts(&tid).len(), 1, "{title}: it isn't run again by itself");
    assert_eq!(task(&e, &tid).await["state"], "failed", "{title}");
    assert_eq!(failures(&e, &tid).await.len(), 1, "{title}: one failure");
    assert!(attempts(&e, &tid).await.is_empty(), "{title}: off plans nothing");
}

#[tokio::test]
async fn with_autofix_off_a_task_that_ends_on_a_busy_send_waits_for_the_person() {
    off_a_busy_send_waits_for_the_person("SLOWBUSY").await;
}

#[tokio::test]
async fn with_autofix_off_a_task_whose_model_fails_after_a_busy_send_waits_for_the_person() {
    off_a_busy_send_waits_for_the_person("SLOWBUSY MODELFAILS").await;
}

#[tokio::test]
async fn with_autofix_off_retry_runs_a_task_that_ended_on_a_busy_send_exactly_once() {
    let e = setup().await;
    autofix(&e, "off", 25).await;
    let (ann, mid, tid) = run_titled(&e, "SLOWBUSY", failing_check()).await;
    let t = ends_on_a_busy_step(&e, &ann, &mid, &tid, a_send()).await;
    assert_eq!(t["state"], "failed", "{t}");

    let retry = format!("/api/tasks/{tid}/retry");
    let t = person(&e, "POST", &retry, None).await;
    assert_eq!((&t["state"], &t["attempts"]), (&json!("ready"), &json!(0)), "{t}");
    let (status, v) = send(&e.app, "POST", &retry, None, None).await;
    assert_eq!(status, StatusCode::CONFLICT, "a second press does nothing: {v}");
    // It ends on the same step again, so whatever ran after that would show as a third run
    let t = ends_on_a_busy_step(&e, &ann, &mid, &tid, a_send()).await;
    assert_eq!((&t["state"], &t["attempts"]), (&json!("failed"), &json!(1)), "{t}");
    board_looks_for_work(&e, &mid).await;
    assert_eq!(prompts(&tid).len(), 2, "the first run and the person's retry");
}

#[tokio::test]
async fn with_autofix_off_the_rest_of_the_mission_goes_on_while_a_busy_send_waits() {
    let e = setup().await;
    autofix(&e, "off", 25).await;
    let ann = cli_bot(&e).await;
    let passes = json!([{"kind": "command", "spec": {"command": "echo fine"}}]);
    let body = json!({"title": "Ship it", "goal": "a release", "lead_kwant_id": ann, "budget_tokens": 900_000, "channel_id": e.general, "tasks": [
        {"key": "a", "title": "SLOWBUSY", "owner": ann, "priority": 3, "budget_tokens": 50_000, "checks": failing_check()},
        {"key": "b", "title": "On its own", "owner": ann, "priority": 1, "budget_tokens": 50_000, "checks": passes},
        {"key": "c", "title": "Builds on it", "owner": ann, "depends_on": ["a"], "budget_tokens": 50_000, "checks": passes}]});
    let mid = id(&person(&e, "POST", "/api/missions", Some(body)).await);
    let detail = person(&e, "GET", &format!("/api/missions/{mid}"), None).await;
    let named = |title: &str| id(detail["tasks"].as_array().unwrap().iter().find(|t| t["title"] == title).unwrap());
    let (a, b, c) = (named("SLOWBUSY"), named("On its own"), named("Builds on it"));
    let row = e.state.db.get_mission(&mid).await.unwrap().unwrap();
    std::fs::create_dir_all(&row.workspace_path).unwrap();

    let t = ends_on_a_busy_step(&e, &ann, &mid, &a, a_send()).await;
    assert_eq!(t["state"], "failed", "{t}");
    board_looks_for_work(&e, &mid).await;
    assert_eq!(prompts(&b).len(), 1, "the board goes on with the next ready task");
    board_looks_for_work(&e, &mid).await;
    assert_eq!(prompts(&a).len(), 1, "it isn't run again by itself");
    assert_eq!(task(&e, &a).await["state"], "failed");
    assert_eq!(task(&e, &c).await["state"], "backlog", "what builds on it waits");
    assert!(prompts(&c).is_empty());
    assert_eq!(e.state.db.get_mission(&mid).await.unwrap().unwrap().status, "active", "the mission waits, it doesn't end");
}

// Guards, green before the change too: with AutoFix off everything else goes back to `ready` or,
// at the last attempt, ends `blocked`, as ever

#[tokio::test]
async fn with_autofix_off_an_ordinary_error_or_a_harmless_busy_step_goes_back_to_ready() {
    // The model's own error; the same after a step that reaches nothing; a browser that stayed
    // busy through kwnt's own two retries of such a step
    let rows = [("MODELFAILS", None, 1, "API Error: 500"), ("SLOWBUSY MODELFAILS", Some("scroll"), 1, "API Error: 500"), ("SLOWBUSY", Some("scroll"), 3, "stayed busy after 2 automatic retries")];
    for (title, step, runs, says) in rows {
        let e = setup().await;
        autofix(&e, "off", 25).await;
        kwnt::server::busy_retry::quick_cooldown_in(&e.general, Duration::from_millis(300));
        let (ann, mid, tid) = run_titled(&e, title, failing_check()).await;
        let t = match step {
            Some(action) => ends_on_a_busy_step(&e, &ann, &mid, &tid, json!({"action": action})).await,
            None => {
                person(&e, "POST", &format!("/api/missions/{mid}/run"), Some(json!({"max_tasks": 1}))).await;
                for _ in 0..600 {
                    if !failures(&e, &tid).await.is_empty() {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                task(&e, &tid).await
            }
        };
        assert_eq!((&t["state"], &t["attempts"]), (&json!("ready"), &json!(1)), "{title}: {t}");
        assert!(t["last_failure"]["summary"].as_str().unwrap().contains(says), "{title}: {t}");
        assert_eq!(prompts(&tid).len(), runs, "{title}");
        assert!(board_lines(&e, &tid).await.is_empty(), "{title}: no line while the board goes on");
    }
}

#[tokio::test]
async fn with_autofix_off_a_busy_send_at_the_last_attempt_still_ends_blocked() {
    let e = setup().await;
    autofix(&e, "off", 25).await;
    let (ann, mid, tid) = run_titled(&e, "SLOWBUSY", failing_check()).await;
    e.state.db.exec_raw_for_test(&format!("UPDATE tasks SET attempts = max_attempts - 1 WHERE id = '{tid}'")).await.unwrap();
    let t = ends_on_a_busy_step(&e, &ann, &mid, &tid, a_send()).await;
    assert_eq!(t["state"], "blocked", "{t}");
    assert_eq!(t["attempts"], t["max_attempts"], "{t}");
    assert!(t["blocked_reason"].as_str().unwrap().starts_with("the browser was busy at `browser_act`"), "{t}");
    board_looks_for_work(&e, &mid).await;
    assert_eq!(prompts(&tid).len(), 1);
}

#[tokio::test]
async fn with_autofix_on_or_suggesting_a_busy_send_parks_without_a_chat_line_as_before() {
    for mode in ["on", "suggest"] {
        let e = setup().await;
        autofix(&e, mode, 25).await;
        let (ann, mid, tid) = run_titled(&e, "SLOWBUSY", failing_check()).await;
        let t = ends_on_a_busy_step(&e, &ann, &mid, &tid, a_send()).await;
        assert_eq!((&t["state"], &t["attempts"]), (&json!("failed"), &json!(1)), "{mode}: {t}");
        let a = attempts(&e, &tid).await;
        assert_eq!(a.iter().map(|a| (a.strategy.as_str(), a.status.as_str())).collect::<Vec<_>>(), [("none", "skipped")], "{mode}: {a:?}");
        assert!(board_lines(&e, &tid).await.is_empty(), "{mode}");
        board_looks_for_work(&e, &mid).await;
        assert_eq!(prompts(&tid).len(), 1, "{mode}: it isn't run again by itself");
    }
}

// A guard, green before the change too: a turn the person stopped ends stopped, whatever its
// browser met; nothing is added about the send
#[tokio::test]
async fn a_task_turn_the_person_stopped_after_a_busy_send_is_only_stopped() {
    let e = setup().await;
    autofix(&e, "off", 25).await;
    let (ann, mid, tid) = run_titled(&e, "SLOWBUSY MODELFAILS", failing_check()).await;
    person(&e, "POST", &format!("/api/missions/{mid}/run"), Some(json!({"max_tasks": 1}))).await;
    let mut turn = None;
    for _ in 0..600 {
        turn = e.state.turns.active_turns().into_iter().find(|t| t.kwant_id == ann && t.state == "running");
        if turn.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let turn = turn.expect("Ann's runner turn started");
    kwnt::server::busy_retry::note(&turn.turn_id, "browser_act", &json!({"action": "click", "name": "Send"}), true);
    person(&e, "POST", "/api/chat/cancel", Some(json!({"turn_id": turn.turn_id}))).await;
    for _ in 0..200 {
        if !failures(&e, &tid).await.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    runner_idle(&e.state, &mid).await;
    let f = failures(&e, &tid).await;
    assert_eq!(f.len(), 1, "{f:?}");
    assert_eq!(f[0]["summary"], "stopped by the user", "{f:?}");
    assert!(!json!(f).to_string().contains("went through"), "{f:?}");
}

/// Runs `mid` once and waits until `ann`'s turn is working; returns the turn's id.
async fn running_turn(e: &Env, ann: &str, mid: &str) -> String {
    person(e, "POST", &format!("/api/missions/{mid}/run"), Some(json!({"max_tasks": 1}))).await;
    for _ in 0..600 {
        if let Some(t) = e.state.turns.active_turns().into_iter().find(|t| t.kwant_id == ann && t.state == "running") {
            return t.turn_id;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("Ann's runner turn never started");
}

/// Waits until the CLI got `n` prompts for `tid`: its turn is really at work.
async fn prompted(tid: &str, n: usize) {
    for _ in 0..600 {
        if prompts(tid).len() >= n {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("{tid} was never run {n} times: {}", prompts(tid).len());
}

/// stopped-task-stays-stopped: with AutoFix in `mode`, the person stops a running task (Stop's
/// `body`, from the turn's id). It isn't run again, says it was stopped, asks and tells nothing;
/// Retry then runs it again.
async fn a_task_you_stop_stays_stopped(mode: &str, body: fn(&str) -> Value) {
    let e = setup().await;
    autofix(&e, mode, 25).await;
    let (ann, mid, tid) = run_titled(&e, "SLOWBUSY", failing_check()).await;
    let (watch, notes) = finished_notes(&e.state, &ann);
    let turn = running_turn(&e, &ann, &mid).await;
    prompted(&tid, 1).await;
    person(&e, "POST", "/api/chat/cancel", Some(body(&turn))).await;
    runner_idle(&e.state, &mid).await;

    // The next ticks, and time for a retry of its own, start nothing
    for _ in 0..12 {
        runner::tick(&e.state).await;
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert_eq!(prompts(&tid).len(), 1, "{mode}: it isn't run again: {:?}", attempts(&e, &tid).await);
    let t = task(&e, &tid).await;
    assert_eq!(t["state"], "failed", "{mode}: {t}");
    let f = failures(&e, &tid).await;
    assert_eq!(f.len(), 1, "{mode}: {f:?}");
    assert_eq!((f[0]["class"].as_str(), f[0]["summary"].as_str()), (Some("stopped"), Some("stopped by the user")), "{mode}: {f:?}");
    assert!(attempts(&e, &tid).await.is_empty(), "{mode}: AutoFix plans and suggests nothing: {:?}", attempts(&e, &tid).await);
    let ins = person(&e, "GET", "/api/missions/insights", None).await;
    assert_eq!(ins["failures_by_class_7d"]["stopped"], 1, "{mode}: {ins}");

    // The person did it, so nothing asks them and nothing tells them
    let waiting = person(&e, "GET", "/api/waiting", None).await;
    assert!(!waiting.to_string().contains(&tid), "{mode}: nothing waits for them: {waiting}");
    assert!(notes.lock().unwrap().is_empty(), "{mode}: no notification: {:?}", notes.lock().unwrap());
    let lines = e.state.db.list_messages(&e.general, 50).await.unwrap();
    assert!(lines.iter().all(|m| !m.text.starts_with("Failed: ")), "{mode}: no line about it: {lines:?}");
    watch.abort();

    // Retry: the person starts it again
    let t = person(&e, "POST", &format!("/api/tasks/{tid}/retry"), None).await;
    assert_eq!(t["attempts"], 0, "{mode}: all its attempts again: {t}");
    if t["state"] == "ready" {
        runner::tick(&e.state).await;
    }
    prompted(&tid, 2).await;
}

/// As [`run_titled`], but the mission lives in a thread of its lead, not in #general; returns the
/// bot's, the mission's, the task's and the thread's ids.
async fn titled_in_a_thread(e: &Env, title: &str) -> (String, String, String, String) {
    let ann = cli_bot(e).await;
    let thread = id(&person(e, "POST", &format!("/api/kwants/{ann}/threads"), Some(json!({"title": "The release"}))).await);
    let body = json!({"title": "Ship it", "goal": "a release", "lead_kwant_id": ann, "budget_tokens": 900_000,
                      "thread_id": thread, "tasks": [{"title": title, "owner": ann, "budget_tokens": 50_000, "checks": failing_check()}]});
    let mid = id(&person(e, "POST", "/api/missions", Some(body)).await);
    let tid = id(&person(e, "GET", &format!("/api/missions/{mid}"), None).await["tasks"][0]);
    let row = e.state.db.get_mission(&mid).await.unwrap().unwrap();
    std::fs::create_dir_all(&row.workspace_path).unwrap();
    (ann, mid, tid, thread)
}

/// stop-in-a-thread-is-yours: Stop in the thread a goal's step runs in is the person's, as in the
/// main chat. The task ends as stopped, isn't run again, and nothing asks or tells them.
#[tokio::test]
async fn a_task_you_stop_in_its_thread_stays_stopped() {
    let e = setup().await;
    autofix(&e, "on", 25).await;
    let (ann, mid, tid, thread) = titled_in_a_thread(&e, "SLOWBUSY").await;
    let (watch, notes) = finished_notes(&e.state, &ann);
    running_turn(&e, &ann, &mid).await;
    prompted(&tid, 1).await;
    let stopped = person(&e, "POST", &format!("/api/threads/{thread}/cancel"), None).await;
    assert_eq!(stopped["cancelled"], 1, "the step's turn is the thread's: {stopped}");
    runner_idle(&e.state, &mid).await;
    for _ in 0..12 {
        runner::tick(&e.state).await;
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert_eq!(prompts(&tid).len(), 1, "it isn't run again: {:?}", attempts(&e, &tid).await);
    let t = task(&e, &tid).await;
    assert_eq!(t["state"], "failed", "{t}");
    let f = failures(&e, &tid).await;
    assert_eq!(f.len(), 1, "{f:?}");
    assert_eq!((f[0]["class"].as_str(), f[0]["summary"].as_str()), (Some("stopped"), Some("stopped by the user")), "{f:?}");
    assert!(attempts(&e, &tid).await.is_empty(), "AutoFix plans nothing: {:?}", attempts(&e, &tid).await);
    let waiting = person(&e, "GET", "/api/waiting", None).await;
    assert!(!waiting.to_string().contains(&tid), "nothing waits for them: {waiting}");
    assert!(notes.lock().unwrap().is_empty(), "no notification: {:?}", notes.lock().unwrap());
    watch.abort();
}

// A guard, green before the change too: a bot can reach the thread's Stop with its turn token. That
// isn't the person's Stop, so AutoFix still runs the task again
#[tokio::test]
async fn a_task_a_bot_stops_in_its_thread_is_still_run_again() {
    let e = setup().await;
    autofix(&e, "on", 25).await;
    let (ann, mid, tid, thread) = titled_in_a_thread(&e, "SLOWBUSY").await;
    let token = turn(&e, &e.bot, "t-other").await;
    running_turn(&e, &ann, &mid).await;
    prompted(&tid, 1).await;
    let (status, v) = send(&e.app, "POST", &format!("/api/threads/{thread}/cancel"), Some(&token), None).await;
    assert_eq!((status, v["cancelled"].as_i64()), (StatusCode::OK, Some(1)), "{v}");
    prompted(&tid, 2).await;
    let f = failures(&e, &tid).await;
    assert_ne!(f[0]["class"], "stopped", "{f:?}");
}

/// chat-stop-by-a-bot-isnt-yours: a bot reaches the main chat's Stop with its turn token (Stop's
/// `body`, from the turn's id). The step's turn ends, but that isn't the person's Stop, so AutoFix
/// still runs the task again.
async fn a_task_a_bot_stops_is_still_run_again(body: fn(&str) -> Value) {
    let e = setup().await;
    autofix(&e, "on", 25).await;
    let (ann, mid, tid) = run_titled(&e, "SLOWBUSY", failing_check()).await;
    let token = turn(&e, &e.bot, "t-other").await;
    let step = running_turn(&e, &ann, &mid).await;
    prompted(&tid, 1).await;
    let (status, v) = send(&e.app, "POST", "/api/chat/cancel", Some(&token), Some(body(&step))).await;
    assert_eq!((status, v["cancelled"].as_i64()), (StatusCode::OK, Some(1)), "{v}");
    prompted(&tid, 2).await;
    let f = failures(&e, &tid).await;
    assert_ne!(f[0]["class"], "stopped", "{f:?}");
}

#[tokio::test]
async fn a_task_a_bot_stops_in_the_main_chat_is_still_run_again() {
    a_task_a_bot_stops_is_still_run_again(|turn| json!({"turn_id": turn})).await;
}

#[tokio::test]
async fn a_task_a_bot_stops_with_stop_all_is_still_run_again() {
    a_task_a_bot_stops_is_still_run_again(|_| json!({})).await;
}

// A guard, green before the change too: with the API token it's the person's Stop, here for the
// channel the step runs in
#[tokio::test]
async fn a_task_you_stop_with_your_api_token_stays_stopped() {
    let e = setup().await;
    autofix(&e, "on", 25).await;
    let (ann, mid, tid) = run_titled(&e, "SLOWBUSY", failing_check()).await;
    let token = e.state.api_token.reveal().to_string();
    running_turn(&e, &ann, &mid).await;
    prompted(&tid, 1).await;
    let (status, v) = send(&e.app, "POST", "/api/chat/cancel", Some(&token), Some(json!({"channel_id": e.general}))).await;
    assert_eq!((status, v["cancelled"].as_i64()), (StatusCode::OK, Some(1)), "{v}");
    runner_idle(&e.state, &mid).await;
    for _ in 0..12 {
        runner::tick(&e.state).await;
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert_eq!(prompts(&tid).len(), 1, "it isn't run again: {:?}", attempts(&e, &tid).await);
    let f = failures(&e, &tid).await;
    assert_eq!(f.len(), 1, "{f:?}");
    assert_eq!(f[0]["class"], "stopped", "{f:?}");
    assert!(attempts(&e, &tid).await.is_empty(), "AutoFix plans nothing: {:?}", attempts(&e, &tid).await);
}

// A guard, green before the change too: a step in a thread that ends without handing in is run again
#[tokio::test]
async fn a_stalled_task_in_a_thread_is_still_continued() {
    let e = setup().await;
    autofix(&e, "on", 25).await;
    let (_, mid, tid, _) = titled_in_a_thread(&e, "SLOWBUSY").await;
    let (f, a) = first_failure(&e, &mid, &tid).await;
    assert_eq!(f["class"], "stalled", "{f}");
    assert!(a.strategy.starts_with("retry_"), "{a:?}");
    prompted(&tid, 2).await;
}

#[tokio::test]
async fn a_task_you_stop_stays_stopped_with_autofix_on() {
    a_task_you_stop_stays_stopped("on", |turn| json!({"turn_id": turn})).await;
}

// "Stop all" (no turn named) is the person's Stop too
#[tokio::test]
async fn a_task_you_stop_stays_stopped_with_autofix_off() {
    a_task_you_stop_stays_stopped("off", |_| json!({})).await;
}

#[tokio::test]
async fn a_task_you_stop_stays_stopped_with_autofix_suggesting() {
    a_task_you_stop_stays_stopped("suggest", |turn| json!({"turn_id": turn})).await;
}

// A guard, green before the change too: only the person's Stop counts, never the words. A model
// error that says them is an unknown error and gets its one retry
#[tokio::test]
async fn a_model_error_that_says_stopped_still_gets_its_one_retry() {
    let e = setup().await;
    autofix(&e, "on", 25).await;
    let (_, mid, tid) = run_titled(&e, "SAYSSTOPPED", failing_check()).await;
    let (f, a) = first_failure(&e, &mid, &tid).await;
    assert_eq!(f["class"], "unknown", "{f}");
    assert_eq!(a.strategy, "retry_same", "{a:?}");
    prompted(&tid, 2).await;
    for _ in 0..200 {
        if failures(&e, &tid).await.len() == 2 && attempts(&e, &tid).await.len() == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let a = attempts(&e, &tid).await;
    assert_eq!(a.len(), 2, "{a:?}");
    assert_eq!((a[1].strategy.as_str(), a[1].status.as_str()), ("none", "skipped"), "one retry only: {a:?}");
    assert_eq!(prompts(&tid).len(), 2);
}

// A guard, green before the change too: a turn kwnt's own sweep ends isn't one the person stopped
#[tokio::test]
async fn a_lost_task_turn_is_still_run_again() {
    let e = setup().await;
    autofix(&e, "on", 25).await;
    let (ann, mid, tid) = run_titled(&e, "SLOWBUSY", failing_check()).await;
    let turn = running_turn(&e, &ann, &mid).await;
    prompted(&tid, 1).await;
    assert_eq!(e.state.turns.cancel_lost(&turn), 1);
    prompted(&tid, 2).await;
    let f = failures(&e, &tid).await;
    assert_eq!(f[0]["class"], "unknown", "{f:?}");
    assert_eq!(attempts(&e, &tid).await[0].strategy, "retry_same");
}

// quick-stop-after-the-silence-check: the person's Stop right after the sweep's is theirs
#[tokio::test]
async fn a_lost_task_turn_you_stop_too_stays_stopped() {
    let e = setup().await;
    autofix(&e, "on", 25).await;
    let (ann, mid, tid) = run_titled(&e, "SLOWBUSY", failing_check()).await;
    let turn = running_turn(&e, &ann, &mid).await;
    prompted(&tid, 1).await;
    // Nothing runs between the two, so the turn meets both
    assert_eq!((e.state.turns.cancel_lost(&turn), e.state.turns.stop(&turn)), (1, 1));
    runner_idle(&e.state, &mid).await;

    // The next ticks, and time for a retry of its own, start nothing
    for _ in 0..12 {
        runner::tick(&e.state).await;
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert_eq!(prompts(&tid).len(), 1, "it isn't run again: {:?}", attempts(&e, &tid).await);
    let t = task(&e, &tid).await;
    assert_eq!(t["state"], "failed", "{t}");
    let f = failures(&e, &tid).await;
    assert_eq!(f.len(), 1, "{f:?}");
    assert_eq!((f[0]["class"].as_str(), f[0]["summary"].as_str()), (Some("stopped"), Some("stopped by the user")), "{f:?}");
    assert!(attempts(&e, &tid).await.is_empty(), "AutoFix plans nothing: {:?}", attempts(&e, &tid).await);
}

// A guard, green before the change too: a bot that ends without handing the task in is run again
#[tokio::test]
async fn a_stalled_task_is_still_continued() {
    let e = setup().await;
    autofix(&e, "on", 25).await;
    let (_, mid, tid) = run_titled(&e, "SLOWBUSY", failing_check()).await;
    let (f, a) = first_failure(&e, &mid, &tid).await;
    assert_eq!(f["class"], "stalled", "{f}");
    assert!(a.strategy.starts_with("retry_"), "{a:?}");
    prompted(&tid, 2).await;
}

// A guard, green before the change too: what was handed in before Stop stays handed in
#[tokio::test]
async fn a_task_handed_in_before_stop_stays_handed_in() {
    let e = setup().await;
    autofix(&e, "on", 25).await;
    let (ann, mid, tid) = run_titled(&e, "LINGERS", json!([])).await;
    let turn = running_turn(&e, &ann, &mid).await;
    wait_state(&e, &tid, "review").await;
    let stopped = person(&e, "POST", "/api/chat/cancel", Some(json!({"turn_id": turn}))).await;
    assert_eq!(stopped["cancelled"], 1, "its turn was still working: {stopped}");
    runner_idle(&e.state, &mid).await;
    runner::tick(&e.state).await;
    let t = task(&e, &tid).await;
    assert_eq!(t["state"], "review", "{t}");
    assert!(failures(&e, &tid).await.is_empty(), "no failure for a handed-in task");
    assert_eq!(prompts(&tid).len(), 1, "it ran once");
}

// A guard, green before the change too: the work was handed in, so its one notification still
// goes out when the model fails on the turn's last words
#[tokio::test]
async fn a_task_handed_in_before_the_model_error_still_notifies_once() {
    let passing = json!([{"kind": "command", "spec": {"command": "echo fine"}}]);
    for (checks, state) in [(passing, "verified"), (json!([]), "review")] {
        let e = setup().await;
        autofix(&e, "on", 25).await;
        let (ann, mid, tid) = run_titled(&e, "HANDSIN then MODELFAILS", checks).await;
        let (watch, notes) = finished_notes(&e.state, &ann);
        person(&e, "POST", &format!("/api/missions/{mid}/run"), Some(json!({"max_tasks": 1}))).await;
        wait_state(&e, &tid, state).await;
        runner_idle(&e.state, &mid).await;
        for _ in 0..40 {
            if !notes.lock().unwrap().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        // A second one would show up here
        tokio::time::sleep(Duration::from_millis(300)).await;
        let got = notes.lock().unwrap().clone();
        assert_eq!(got.len(), 1, "{state}: one notification for the handed-in task: {got:?}");
        assert!(failures(&e, &tid).await.is_empty(), "{state}: a handed-in task has no failure");
        assert_eq!(prompts(&tid).len(), 1, "{state}: it ran once");
        watch.abort();
    }
}

// 0.9.6: nobody watches a runner turn, so one that ends on a busy browser step (by code) is
// retried by kwnt with the hand-offs' bounds: the retry is said in the mission's chat, and the
// task stays the bot's, `working`, with no failure recorded while the retry waits
#[tokio::test]
async fn a_mission_task_turn_that_ends_on_a_busy_browser_step_is_retried_and_the_task_stays_working() {
    let e = setup().await;
    autofix(&e, "on", 25).await;
    let ann = cli_bot(&e).await;
    let body = json!({"title": "Ship it", "goal": "a release", "lead_kwant_id": ann, "budget_tokens": 900_000,
                      "channel_id": e.general, "tasks": [{"title": "SLOWBUSY", "owner": ann, "budget_tokens": 50_000,
                      "checks": failing_check()}]});
    let mid = id(&person(&e, "POST", "/api/missions", Some(body)).await);
    let tid = id(&person(&e, "GET", &format!("/api/missions/{mid}"), None).await["tasks"][0]);
    let row = e.state.db.get_mission(&mid).await.unwrap().unwrap();
    std::fs::create_dir_all(&row.workspace_path).unwrap();
    person(&e, "POST", &format!("/api/missions/{mid}/run"), Some(json!({"max_tasks": 1}))).await;

    // Ann's runner turn is working: its last browser step is refused, the browser busy
    let mut turn = None;
    for _ in 0..200 {
        turn = e.state.turns.active_turns().into_iter().find(|t| t.kwant_id == ann && t.state == "running");
        if turn.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let turn = turn.expect("Ann's runner turn started");
    kwnt::server::busy_retry::note(&turn.turn_id, "browser_act", &json!({"action": "scroll"}), true);

    // When the turn ends, kwnt says the retry in the mission's chat, then waits its cooldown
    let mut said = None;
    for _ in 0..300 {
        let msgs = e.state.db.list_messages(&e.general, 50).await.unwrap();
        said = msgs.into_iter().find(|m| m.meta.as_deref().is_some_and(|x| x.contains("browser_busy_retry")));
        if said.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let said = said.expect("the retry is said in the mission's chat");
    let meta: Value = serde_json::from_str(said.meta.as_deref().unwrap()).unwrap();
    assert_eq!(meta["attempt"], 1, "{meta}");
    assert!(said.text.contains("`browser_act`") && said.text.contains("retry 1 of 2"), "{}", said.text);
    assert_eq!(said.sender_role, "system");

    // ...while the task is still Ann's to work on: not failed, no failure recorded, no AutoFix run
    let t = task(&e, &tid).await;
    assert_eq!(t["state"], "working", "{t}");
    assert_eq!(t["owner_kwant_id"], ann.as_str(), "{t}");
    assert!(failures(&e, &tid).await.is_empty(), "no failure while the retry waits");
    assert!(attempts(&e, &tid).await.is_empty(), "no AutoFix attempt while the retry waits");
    assert_eq!(prompts(&tid).len(), 1, "the retry waits its cooldown first");
    assert!(runner::is_running(&e.state, &mid), "the runner holds the task through the cooldown");
}

// 0.9.7 busy-retry-transient: a task whose browser stays busy through both of kwnt's own retries
// ends `failed` once, with a plain fix line: AutoFix doesn't run it again (its retries already
// waited), and the person gets one notification. The cooldowns are cut to 300 ms for this chat
#[tokio::test]
async fn a_mission_task_whose_browser_stays_busy_ends_once_with_a_fix_line_and_no_autofix_rerun() {
    let e = setup().await;
    autofix(&e, "on", 25).await;
    kwnt::server::busy_retry::quick_cooldown_in(&e.general, Duration::from_millis(300));
    let ann = cli_bot(&e).await;
    let (watch, notes) = finished_notes(&e.state, &ann);
    let body = json!({"title": "Ship it", "goal": "a release", "lead_kwant_id": ann, "budget_tokens": 900_000,
                      "channel_id": e.general, "tasks": [{"title": "SLOWBUSY", "owner": ann, "budget_tokens": 50_000,
                      "checks": failing_check()}]});
    let mid = id(&person(&e, "POST", "/api/missions", Some(body)).await);
    let tid = id(&person(&e, "GET", &format!("/api/missions/{mid}"), None).await["tasks"][0]);
    let row = e.state.db.get_mission(&mid).await.unwrap().unwrap();
    std::fs::create_dir_all(&row.workspace_path).unwrap();
    person(&e, "POST", &format!("/api/missions/{mid}/run"), Some(json!({"max_tasks": 1}))).await;

    // Every runner turn of Ann's ends on a busy browser step: the turn, then 2 retries
    let mut busy: Vec<String> = Vec::new();
    for _ in 0..1600 {
        for t in e.state.turns.active_turns().into_iter().filter(|t| t.kwant_id == ann && t.state == "running") {
            if !busy.contains(&t.turn_id) {
                kwnt::server::busy_retry::note(&t.turn_id, "browser_act", &json!({"action": "scroll"}), true);
                busy.push(t.turn_id);
            }
        }
        if task(&e, &tid).await["state"] == "failed" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    runner_idle(&e.state, &mid).await;
    assert_eq!(busy.len(), 3, "the turn and 2 retries, never a third");
    assert_eq!(prompts(&tid).len(), 3);

    // It ended once: failed, a temporary error, with the plain fix line, and no AutoFix rerun
    let t = task(&e, &tid).await;
    assert_eq!(t["state"], "failed", "{t}");
    assert_eq!(t["last_failure"]["class"], "transient", "{t}");
    assert!(t["last_failure"]["summary"].as_str().unwrap().contains("stayed busy after 2 automatic retries"), "{t}");
    let fix: Vec<&Value> = t["needs_you"].as_array().unwrap().iter().filter(|i| i["kind"] == "fix_needed").collect();
    assert_eq!(fix.len(), 1, "{t}");
    assert_eq!(fix[0]["text"], kwnt::server::missions::autofix::BUSY_FIX, "{t}");
    let a = attempts(&e, &tid).await;
    assert_eq!(a.len(), 1, "{a:?}");
    assert_eq!((a[0].strategy.as_str(), a[0].status.as_str()), ("none", "skipped"), "{a:?}");
    assert!(a[0].reason.starts_with("not_retryable: The browser stayed busy."), "{a:?}");
    assert_eq!(failures(&e, &tid).await.len(), 1, "one failure, recorded once the retries ran out");
    kwnt::server::missions::autofix::run_due(&e.state).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(prompts(&tid).len(), 3, "AutoFix runs nothing more");
    assert_eq!(task(&e, &tid).await["state"], "failed");

    // One notification for the task's outcome, none per retry
    for _ in 0..40 {
        if !notes.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    let got = notes.lock().unwrap().clone();
    assert_eq!(got.len(), 1, "one notification for the outcome: {got:?}");
    watch.abort();

    // The person's Retry still runs it again, as the fix line says
    let (status, v) = send(&e.app, "POST", &format!("/api/tasks/{tid}/autofix"), None, None).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["strategy"], "retry_same", "{v}");
}

// 3
#[tokio::test]
async fn off_records_only_and_suggest_waits_for_the_person() {
    let e = setup().await;
    // off (saved by the person; on is the default): Phase A behaviour, the failure is only recorded
    autofix(&e, "off", 25).await;
    let off = person_task(&e, failing_check()).await;
    hand_in(&e, &off).await;
    let t = wait_state(&e, &off, "ready").await;
    assert_eq!(t["attempts"], 1, "{t}");
    let fs = failures(&e, &off).await;
    assert_eq!(fs.len(), 1, "{fs:?}");
    assert_eq!(fs[0]["class"], "check_failed");
    assert!(attempts(&e, &off).await.is_empty(), "off plans nothing");
    assert_eq!(t["last_failure"]["class"], "check_failed", "{t}");
    // suggest: one suggested attempt and a Needs-you item; nothing runs until the person asks
    autofix(&e, "suggest", 25).await;
    let sug = person_task(&e, failing_check()).await;
    hand_in(&e, &sug).await;
    wait_state(&e, &sug, "failed").await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    kwnt::server::missions::autofix::run_due(&e.state).await;
    let t = task(&e, &sug).await;
    assert_eq!(t["state"], "failed", "nothing runs on its own: {t}");
    let a = attempts(&e, &sug).await;
    assert_eq!(a.len(), 1, "{a:?}");
    assert_eq!((a[0].strategy.as_str(), a[0].status.as_str()), ("retry_with_diagnostics", "suggested"));
    assert_eq!(t["autofix"]["status"], "suggested", "{t}");
    assert!(kinds(&t["needs_you"]).contains(&"autofix_suggested".to_string()), "{t}");
    let r = person(&e, "POST", &format!("/api/tasks/{sug}/autofix"), None).await;
    assert_eq!(r["status"], "running", "{r}");
    let t = task(&e, &sug).await;
    assert_eq!(t["state"], "ready", "{t}");
    assert!(!kinds(&t["needs_you"]).contains(&"autofix_suggested".to_string()), "{t}");
    // The bot's next claim is the attempt's: the claim note says so
    claim(&e, &sug).await;
    let note = kwnt::server::missions::autofix::retry_note(&e.state, &e.state.db.get_task(&sug).await.unwrap().unwrap()).await.unwrap();
    assert!(note.contains("expected 42 got 41") && note.contains("KWANT_IDEMPOTENCY_KEY="), "{note}");
}

// 4
#[tokio::test]
async fn a_retry_over_the_recovery_budget_is_skipped_and_only_autofix_turns_count_as_recovery() {
    let e = setup().await;
    autofix(&e, "on", 25).await;
    // A budget of 100: 25 for recovery, and each turn spends 20
    let (mid, tid) = cli_mission(&e, 100).await;
    person(&e, "POST", &format!("/api/missions/{mid}/run"), Some(json!({"max_tasks": 1}))).await;
    for _ in 0..600 {
        let a = attempts(&e, &tid).await;
        if a.len() == 2 && a[1].status == "skipped" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    runner_idle(&e.state, &mid).await;
    let t = task(&e, &tid).await;
    // The first turn was a plain run: none of it is recovery; the AutoFix retry's turn is
    assert_eq!(t["spent_tokens"], 2 * PER_TURN, "{t}");
    assert_eq!(t["recovery_spent_tokens"], PER_TURN, "{t}");
    assert_eq!(t["recovery_budget_tokens"], 25, "{t}");
    let a = attempts(&e, &tid).await;
    assert_eq!(a.len(), 2, "{a:?}");
    assert_eq!((a[0].status.as_str(), a[0].tokens_spent), ("failed", PER_TURN), "{a:?}");
    assert_eq!(a[1].status, "skipped", "{a:?}");
    assert!(a[1].reason.starts_with("over_recovery_budget"), "{a:?}");
    assert_eq!(t["state"], "failed", "{t}");
    assert_eq!(t["attempts"], 2, "an attempt is left, but no recovery budget: {t}");
    // The person is told, not just shown a failed task
    let fix: Vec<&Value> = t["needs_you"].as_array().unwrap().iter().filter(|i| i["kind"] == "fix_needed").collect();
    assert_eq!(fix.len(), 1, "{t}");
    assert_eq!(fix[0]["text"], kwnt::server::missions::autofix::RECOVERY_BUDGET_FIX, "{t}");
    // At 10% the person can't push one through either
    autofix(&e, "on", 10).await;
    let (status, v) = send(&e.app, "POST", &format!("/api/tasks/{tid}/autofix"), None, None).await;
    assert_eq!(status, StatusCode::CONFLICT, "{v}");
    assert_eq!(v["code"], "over_recovery_budget", "{v}");
    assert_eq!(task(&e, &tid).await["state"], "failed");
}

// 5
#[tokio::test]
async fn transient_failures_back_off_1_5_25_minutes_and_survive_a_restart() {
    let e = setup().await;
    autofix(&e, "on", 25).await;
    let tid = person_task(&e, json!([])).await;
    e.state.db.exec_raw_for_test(&format!("UPDATE tasks SET max_attempts = 5 WHERE id = '{tid}'")).await.unwrap();
    let mut waits = Vec::new();
    for n in 0..3 {
        let started = Utc::now();
        claim(&e, &tid).await;
        runner::after_turn(&e.state, &tid, Some("API Error: 429 rate_limit_error: This request would exceed your rate limit"), started).await;
        assert_eq!(task(&e, &tid).await["state"], "failed");
        let fs = failures(&e, &tid).await;
        let f = fs.last().unwrap();
        assert_eq!(f["class"], "transient", "{fs:?}");
        let a = &f["autofix"];
        assert_eq!((a["strategy"].as_str(), a["status"].as_str()), (Some("wait_and_retry"), Some("scheduled")), "{a}");
        waits.push((at(&a["not_before"]) - at(&f["created_at"])).num_minutes());
        let aid = a["id"].as_str().unwrap().to_string();
        if n == 0 {
            // A restart: a new pool on the same database. The attempt is still there, once
            let db2 = Database::init(e.tmp.path()).await.unwrap();
            let state2 = state_on(&e.tmp, 9, db2);
            let row = state2.db.get_task(&tid).await.unwrap().unwrap();
            let again = state2.db.attempts_of(&tid).await.unwrap();
            assert_eq!(again.len(), 1, "{again:?}");
            let same_key = NewAttempt {
                task: &row,
                failure_id: &again[0].failure_id,
                strategy: "wait_and_retry",
                idempotency_key: again[0].idempotency_key.clone(),
                status: "scheduled",
                not_before: None,
                reason: "again".into(),
            };
            assert!(state2.db.insert_attempt(&same_key).await.unwrap().is_none(), "the same key plans nothing twice");
            let other = NewAttempt { idempotency_key: "another".into(), ..same_key };
            assert!(state2.db.insert_attempt(&other).await.is_err(), "one live attempt per task");
            // Not due yet: the tick leaves it; once due, the reloaded app runs it
            kwnt::server::missions::autofix::run_due(&state2).await;
            assert_eq!(state2.db.get_attempt(&aid).await.unwrap().unwrap().status, "scheduled");
            state2.db.exec_raw_for_test(&format!("UPDATE autofix_attempts SET not_before = '2026-01-01T00:00:00Z' WHERE id = '{aid}'")).await.unwrap();
            kwnt::server::missions::autofix::run_due(&state2).await;
            assert_eq!(state2.db.get_attempt(&aid).await.unwrap().unwrap().status, "running");
        } else {
            // The person asks now: no waiting
            let r = person(&e, "POST", &format!("/api/tasks/{tid}/autofix"), None).await;
            assert_eq!((r["id"].as_str(), r["status"].as_str()), (Some(aid.as_str()), Some("running")), "{r}");
        }
        assert_eq!(task(&e, &tid).await["state"], "ready");
    }
    assert_eq!(waits, [1, 5, 25]);
}

/// What a turn says when its claude couldn't be started (`drivers::cli::start_failure`).
const COULDNT_START: &str = "kwant couldn't start Claude on this computer. Check that it's installed, then try again. If it still doesn't start, the reason is in kwant's log.";

// failed-start-waits-before-retry: it waits 1, then 5 minutes, and the board has what it shows
// meanwhile (why, and when it tries again); the last attempt ends it and the owner's chat says so
#[tokio::test]
async fn a_failed_start_waits_1_then_5_minutes_and_the_last_attempt_tells_the_person() {
    let e = setup().await;
    autofix(&e, "on", 25).await;
    let tid = person_task(&e, json!([])).await;
    let mut waits = Vec::new();
    for _ in 0..2 {
        let started = Utc::now();
        claim(&e, &tid).await;
        runner::after_turn(&e.state, &tid, Some(COULDNT_START), started).await;
        let t = task(&e, &tid).await;
        assert_eq!((t["state"].as_str(), t["last_failure"]["class"].as_str()), (Some("failed"), Some("transient")), "{t}");
        assert_eq!(t["last_failure"]["summary"], COULDNT_START, "{t}");
        let a = &t["autofix"];
        assert_eq!((a["strategy"].as_str(), a["status"].as_str()), (Some("wait_and_retry"), Some("scheduled")), "{a}");
        waits.push((at(&a["not_before"]) - at(&t["last_failure"]["created_at"])).num_minutes());
        // Not due yet: the tick leaves it
        kwnt::server::missions::autofix::run_due(&e.state).await;
        assert_eq!(task(&e, &tid).await["state"], "failed");
        // The wait is over
        let aid = a["id"].as_str().unwrap();
        e.state.db.exec_raw_for_test(&format!("UPDATE autofix_attempts SET not_before = '2026-01-01T00:00:00Z' WHERE id = '{aid}'")).await.unwrap();
        kwnt::server::missions::autofix::run_due(&e.state).await;
        assert_eq!(task(&e, &tid).await["state"], "ready");
    }
    assert_eq!(waits, [1, 5]);

    let started = Utc::now();
    claim(&e, &tid).await;
    runner::after_turn(&e.state, &tid, Some(COULDNT_START), started).await;
    let t = task(&e, &tid).await;
    assert_eq!((t["state"].as_str(), t["attempts"].as_i64()), (Some("blocked"), Some(3)), "{t}");
    assert_eq!(t["last_failure"]["summary"], COULDNT_START, "{t}");
    let a = attempts(&e, &tid).await;
    assert_eq!(a.len(), 3, "{a:?}");
    assert_eq!(a[2].status, "skipped", "no fourth try: {a:?}");
    let lines: Vec<_> = e.state.db.list_messages(&e.bot.id, 50).await.unwrap().into_iter().filter(|m| m.text.starts_with("Blocked: \"Fix it\"")).collect();
    assert_eq!(lines.len(), 1, "told once: {lines:?}");
}

// ...and a routine's failed start, which arrives with text in front, waits the same way
#[tokio::test]
async fn a_routine_run_that_couldnt_start_waits_before_its_retry() {
    let e = setup().await;
    autofix(&e, "on", 25).await;
    let new = NewRoutine {
        kwant_id: e.bot.id.clone(),
        channel_id: Some(e.general.clone()),
        name: "Morning digest".into(),
        instructions: "Post the digest".into(),
        schedule: json!({"type": "interval", "every_minutes": 60}).to_string(),
        ..Default::default()
    };
    let routine = e.state.db.create_routine(&new).await.unwrap();
    let run = e.state.db.start_routine_run(&routine.id, "schedule", "running", None).await.unwrap();
    listener::on_routine_run(&e.state, &routine.id, &run.id, "running").await;
    let failed = e.state.db.task_by_source("routine", &run.id).await.unwrap().unwrap();
    let error = format!("the bot's turn failed: {COULDNT_START}");
    e.state.db.finish_routine_run(&run.id, "error", Some(&error), None).await.unwrap();
    listener::on_routine_run(&e.state, &routine.id, &run.id, "error").await;
    let t = task(&e, &failed.id).await;
    assert_eq!(t["last_failure"]["class"], "transient", "{t}");
    let a = &t["autofix"];
    assert_eq!((a["strategy"].as_str(), a["status"].as_str()), (Some("wait_and_retry"), Some("scheduled")), "{a}");
    assert_eq!((at(&a["not_before"]) - at(&t["last_failure"]["created_at"])).num_minutes(), 1, "{a}");
}

// 6
#[tokio::test]
async fn auth_budget_and_denied_are_never_retried_and_ask_the_person() {
    let e = setup().await;
    autofix(&e, "on", 25).await;
    // auth
    let auth = person_task(&e, json!([])).await;
    let started = Utc::now();
    claim(&e, &auth).await;
    runner::after_turn(&e.state, &auth, Some("Not logged in · Please run /login"), started).await;
    // a usage limit: a retry before it resets only burns an attempt
    let quota = person_task(&e, json!([])).await;
    let started = Utc::now();
    claim(&e, &quota).await;
    runner::after_turn(&e.state, &quota, Some("Claude AI usage limit reached|1792162800"), started).await;
    // denied
    let denied = person_task(&e, json!([])).await;
    let started = Utc::now();
    let (turn_id, _) = claim(&e, &denied).await;
    e.state
        .db
        .log_tool_call(&turn_id, &e.bot.id, &denied, "mcp__gmail__send", "external", "send to bob@example.com", "denied", None, None)
        .await
        .unwrap();
    runner::after_turn(&e.state, &denied, None, started).await;
    for (tid, class) in [(&auth, "auth"), (&quota, "quota"), (&denied, "denied")] {
        let t = task(&e, tid).await;
        assert_eq!(t["state"], "failed", "{t}");
        assert_eq!(t["last_failure"]["class"], class, "{t}");
        let a = attempts(&e, tid).await;
        assert_eq!(a.len(), 1, "{a:?}");
        assert_eq!((a[0].strategy.as_str(), a[0].status.as_str()), ("none", "skipped"), "{a:?}");
        assert!(kinds(&t["needs_you"]).contains(&"fix_needed".to_string()), "{t}");
        if class == "quota" {
            let texts = t["needs_you"].to_string();
            assert!(texts.contains("Usage limit reached: wait for it to reset or switch account"), "{t}");
        }
        let (status, v) = send(&e.app, "POST", &format!("/api/tasks/{tid}/autofix"), None, None).await;
        assert_eq!((status, v["code"].as_str()), (StatusCode::CONFLICT, Some("not_retryable")), "{v}");
    }
    // budget: over its budget, the task is blocked, and AutoFix never moves a blocked task
    let body = json!({"title": "Small", "owner_kwant_id": e.bot.id, "budget_tokens": 100});
    let budget = id(&person(&e, "POST", "/api/tasks", Some(body)).await);
    let started_ms = Utc::now().timestamp_millis() - 1000;
    let (turn_id, _) = claim(&e, &budget).await;
    kwnt::server::missions::spend(&e.state, &e.bot.id, &e.general, Some(&turn_id), started_ms, 150, 0).await;
    let t = task(&e, &budget).await;
    assert_eq!(t["state"], "blocked", "{t}");
    assert_eq!(t["last_failure"]["class"], "budget", "{t}");
    assert!(kinds(&t["needs_you"]).contains(&"fix_needed".to_string()), "{t}");
    assert!(attempts(&e, &budget).await.iter().all(|a| a.status == "skipped"));
    // 0.9.5: kwant stopped it, so the owner's chat says so once: what, why, what carries it on
    let lines: Vec<_> = e.state.db.list_messages(&e.bot.id, 50).await.unwrap().into_iter().filter(|m| m.text.starts_with("Blocked: \"Small\"")).collect();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].text.ends_with("Move it back to the backlog on the board to carry on."), "{}", lines[0].text);
    let (status, v) = send(&e.app, "POST", &format!("/api/tasks/{budget}/autofix"), None, None).await;
    assert_eq!((status, v["code"].as_str()), (StatusCode::CONFLICT, Some("not_retryable")), "{v}");
    kwnt::server::missions::autofix::run_due(&e.state).await;
    assert_eq!(task(&e, &budget).await["state"], "blocked");
}

// stopped-line-says-why: a task that stops after its last attempt says in its chat what went wrong

/// The chat lines saying that the task `title` stopped.
async fn blocked_lines(e: &Env, chat: &str, title: &str) -> Vec<String> {
    let start = format!("Blocked: \"{title}\"");
    e.state.db.list_messages(chat, 50).await.unwrap().into_iter().map(|m| m.text).filter(|t| t.starts_with(&start)).collect()
}

/// The last attempt of a task ends with `err`, after `denied` (a call's summary) was denied in it.
/// Returns why the one line in the owner's chat says it stopped.
async fn why_it_stopped(err: Option<&str>, denied: Option<&str>) -> String {
    let e = setup().await;
    autofix(&e, "off", 25).await;
    let tid = person_task(&e, json!([])).await;
    e.state.db.exec_raw_for_test(&format!("UPDATE tasks SET max_attempts = 1 WHERE id = '{tid}'")).await.unwrap();
    let started = Utc::now();
    let (turn_id, _) = claim(&e, &tid).await;
    if let Some(summary) = denied {
        e.state.db.log_tool_call(&turn_id, &e.bot.id, &tid, "mcp__gmail__send", "external", summary, "denied", None, None).await.unwrap();
    }
    runner::after_turn(&e.state, &tid, err, started).await;
    let t = task(&e, &tid).await;
    assert_eq!(t["state"], "blocked", "{t}");
    let lines = blocked_lines(&e, &e.bot.id, "Fix it").await;
    assert_eq!(lines.len(), 1, "{lines:?}");
    let why = lines[0].strip_prefix("Blocked: \"Fix it\" stopped (").and_then(|l| l.strip_suffix("). Move it back to the backlog on the board to carry on."));
    why.unwrap_or_else(|| panic!("{}", lines[0])).to_string()
}

const NO_REVIEW: &str = "no review after its last attempt";

#[tokio::test]
async fn a_stopped_task_says_its_program_could_not_be_started() {
    let err = "kwant couldn't start Claude on this computer. Check that it's installed, then try again. If it still doesn't start, the reason is in kwant's log.";
    // The whole of it, without a second full stop at the end
    assert_eq!(why_it_stopped(Some(err), None).await, err.trim_end_matches('.'));
}

#[tokio::test]
async fn a_stopped_task_says_the_first_line_of_its_error() {
    let err = "\n  API Error: 500 Internal server error.\n    at send (client.js:10)\nTry again later";
    assert_eq!(why_it_stopped(Some(err), None).await, "API Error: 500 Internal server error");
}

#[tokio::test]
async fn a_stopped_task_masks_a_key_in_its_error_and_keeps_it_short() {
    let why = why_it_stopped(Some("The server refused the key sk-made-up-for-this-test-0001 twice"), None).await;
    assert_eq!(why, "The server refused the key [redacted] twice");
    // Masked before it is cut: a key across the cut leaves no part of itself
    let long = format!("{}sk-made-up-for-this-test-0002 was refused", "word ".repeat(30));
    let why = why_it_stopped(Some(&long), None).await;
    assert!(!why.contains("sk-") && why.ends_with('…'), "{why}");
    assert_eq!(why.chars().count(), 160, "{why}");
}

#[tokio::test]
async fn a_stopped_task_says_which_action_was_denied() {
    assert_eq!(why_it_stopped(None, Some("send to bob@example.com")).await, "denied: mcp__gmail__send: send to bob@example.com");
    // On one line, whatever the call held
    assert_eq!(why_it_stopped(None, Some("send text=Hello\n\nBob.")).await, "denied: mcp__gmail__send: send text=Hello Bob");
}

#[tokio::test]
async fn a_stopped_task_names_the_denied_tool_once() {
    let summary = kwnt::server::missions::checkpoints::summary;
    let send = summary("mcp__gmail__send", &json!({"to": "bob@example.com"}));
    assert_eq!(why_it_stopped(None, Some(&send)).await, "denied: mcp__gmail__send: to=bob@example.com");
    let bare = summary("mcp__gmail__send", &json!({}));
    assert_eq!(why_it_stopped(None, Some(&bare)).await, "denied: mcp__gmail__send");
}

#[tokio::test]
async fn a_stopped_task_says_the_cause_under_its_first_line() {
    let err = "Grok finished without an answer. Its last output:\n\n  connection to the model was lost\nat run (main.rs:1)";
    assert_eq!(why_it_stopped(Some(err), None).await, "Grok finished without an answer. Its last output: connection to the model was lost");
    // Nothing under it: the line as it is
    assert_eq!(why_it_stopped(Some("Its last output:\n \n"), None).await, "Its last output:");
}

#[tokio::test]
async fn a_stopped_task_says_its_error_on_one_clean_line() {
    let err = "\u{200b}\n\u{1b}[31mBuild\u{1b}[0m\tfailed\rin\u{2028}step   tw\u{200b}o\u{7}\nmore";
    assert_eq!(why_it_stopped(Some(err), None).await, "Build failed in step two");
    let err = "Could not open https://example.com/in/Zq8VwK3mT9pL2rX7nB4c/go twice";
    assert_eq!(why_it_stopped(Some(err), None).await, "Could not open https://example.com/in/[redacted]/go twice");
}

// The whole way: a mission's runner turn whose model fails, and the line in the mission's chat
#[tokio::test]
async fn a_mission_task_whose_model_fails_on_its_last_attempt_says_so_in_the_chat() {
    let e = setup().await;
    autofix(&e, "off", 25).await;
    let (_, mid, tid) = run_titled(&e, "MODELFAILS", json!([])).await;
    e.state.db.exec_raw_for_test(&format!("UPDATE tasks SET max_attempts = 1 WHERE id = '{tid}'")).await.unwrap();
    person(&e, "POST", &format!("/api/missions/{mid}/run"), Some(json!({"max_tasks": 1}))).await;
    wait_state(&e, &tid, "blocked").await;
    runner_idle(&e.state, &mid).await;
    let lines = blocked_lines(&e, &e.general, "MODELFAILS").await;
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("API Error: 500 Internal server error"), "{}", lines[0]);
}

// Guards, green before the change too: nothing more to say after a stall, and a usage limit or a
// turn that was cut off (which the person didn't stop) keeps the old words
#[tokio::test]
async fn a_task_that_stalled_on_its_last_attempt_says_what_it_said_before() {
    assert_eq!(why_it_stopped(None, None).await, NO_REVIEW);
}

#[tokio::test]
async fn a_task_a_usage_limit_or_a_cut_off_turn_stopped_says_what_it_said_before() {
    assert_eq!(why_it_stopped(Some("Claude AI usage limit reached|1792162800"), None).await, NO_REVIEW);
    assert_eq!(why_it_stopped(Some("stopped by the user"), None).await, NO_REVIEW);
}

// 7
#[tokio::test]
async fn a_failed_routine_run_is_retried_as_a_new_linked_run() {
    let e = setup().await;
    autofix(&e, "on", 25).await;
    let routine = e
        .state
        .db
        .create_routine(&NewRoutine {
            kwant_id: e.bot.id.clone(),
            channel_id: Some(e.general.clone()),
            name: "Morning digest".into(),
            instructions: "Post the digest".into(),
            schedule: json!({"type": "interval", "every_minutes": 60}).to_string(),
            enabled: false,
            next_run_at: None,
            thread_id: None,
            context_message_id: None,
            ..Default::default()
        })
        .await
        .unwrap();
    let run = e.state.db.start_routine_run(&routine.id, "schedule", "running", None).await.unwrap();
    listener::on_routine_run(&e.state, &routine.id, &run.id, "running").await;
    let failed = e.state.db.task_by_source("routine", &run.id).await.unwrap().unwrap();
    e.state.db.finish_routine_run(&run.id, "error", Some("stream error: rate-limiting (HTTP 429)"), None).await.unwrap();
    listener::on_routine_run(&e.state, &routine.id, &run.id, "error").await;
    let t = task(&e, &failed.id).await;
    assert_eq!(t["state"], "failed", "{t}");
    assert_eq!(t["last_failure"]["class"], "transient", "{t}");
    let r = person(&e, "POST", &format!("/api/tasks/{}/autofix", failed.id), None).await;
    assert_eq!(r["status"], "running", "{r}");
    let new_id = r["retry_task_id"].as_str().expect("the retry is a new run's task").to_string();
    assert_ne!(new_id, failed.id);
    let new = e.state.db.get_task(&new_id).await.unwrap().unwrap();
    assert_eq!(new.forked_from.as_deref(), Some(failed.id.as_str()));
    assert_eq!(new.source_kind, "routine");
    assert_ne!(new.source_id, failed.source_id, "a new routine run");
    assert_eq!(new.attempts, 1, "the failed run used one attempt");
    assert_eq!(e.state.db.latest_claim_autofix(&new_id).await.unwrap().as_deref(), Some(r["id"].as_str().unwrap()), "its spend is recovery");
    assert_eq!(task(&e, &failed.id).await["state"], "failed", "the failed task stays failed");
}

// 8
#[tokio::test]
async fn workflow_changes_are_applied_once_and_only_by_the_person() {
    let e = setup().await;
    let tid = person_task(&e, json!([])).await;
    let (_, token) = claim(&e, &tid).await;
    let p = ok(&e, &token, "workflow_propose", json!({"target": "task_acceptance", "task_id": tid, "after": "works, with tests", "reason": "the acceptance is vague"})).await;
    let cid = id(&p);
    assert_eq!(p["status"], "proposed");
    // Not even SQL applies a change nobody approved
    let err = e.state.db.exec_raw_for_test(&format!("UPDATE workflow_changes SET status = 'applied' WHERE id = '{cid}'")).await.unwrap_err().to_string();
    assert!(err.contains("only the person decides") || err.contains("only after the person approves"), "{err}");
    let listed = person(&e, "GET", "/api/workflow-changes?status=proposed", None).await;
    assert_eq!(listed[0]["before"], json!({"acceptance": "works"}), "before is read by kwant: {listed}");
    let (status, _) = send(&e.app, "POST", &format!("/api/workflow-changes/{cid}/approve"), Some(&token), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = send(&e.app, "GET", "/api/workflow-changes", Some(&token), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let c = person(&e, "POST", &format!("/api/workflow-changes/{cid}/approve"), None).await;
    assert_eq!(c["status"], "applied", "{c}");
    assert_eq!(e.state.db.get_task(&tid).await.unwrap().unwrap().acceptance, "works, with tests");
    let (status, _) = send(&e.app, "POST", &format!("/api/workflow-changes/{cid}/approve"), None, None).await;
    assert_eq!(status, StatusCode::CONFLICT, "applied once");
    // The target changed after the proposal: stale, nothing written
    let p = ok(&e, &token, "workflow_propose", json!({"target": "max_attempts", "task_id": tid, "after": 5, "reason": "flaky"})).await;
    e.state.db.exec_raw_for_test(&format!("UPDATE tasks SET max_attempts = 4 WHERE id = '{tid}'")).await.unwrap();
    let c = person(&e, "POST", &format!("/api/workflow-changes/{}/approve", id(&p)), None).await;
    assert_eq!(c["status"], "stale", "{c}");
    assert_eq!(e.state.db.get_task(&tid).await.unwrap().unwrap().max_attempts, 4);
    // A rejected one is never applied
    let p = ok(&e, &token, "workflow_propose", json!({"target": "max_attempts", "task_id": tid, "after": 6, "reason": "flaky"})).await;
    let c = person(&e, "POST", &format!("/api/workflow-changes/{}/reject", id(&p)), None).await;
    assert_eq!(c["status"], "rejected", "{c}");
    assert_eq!(e.state.db.get_task(&tid).await.unwrap().unwrap().max_attempts, 4);
}

// 9
#[tokio::test]
async fn a_bad_check_spec_only_proposes_a_change() {
    let e = setup().await;
    autofix(&e, "on", 25).await;
    let spec = json!({"command": "nosuchcmd_kwant_autofix"});
    let tid = person_task(&e, json!([{"kind": "command", "spec": spec}])).await;
    hand_in(&e, &tid).await;
    let t = wait_state(&e, &tid, "failed").await;
    assert_eq!(t["last_failure"]["class"], "bad_spec", "{t}");
    let a = attempts(&e, &tid).await;
    assert_eq!(a.len(), 1, "{a:?}");
    assert_eq!((a[0].strategy.as_str(), a[0].status.as_str()), ("propose_change", "suggested"), "{a:?}");
    let changes = person(&e, "GET", "/api/workflow-changes?status=proposed", None).await;
    let changes = changes.as_array().unwrap();
    assert_eq!(changes.len(), 1, "{changes:?}");
    assert_eq!(changes[0]["target"], "check_spec");
    assert_eq!(changes[0]["task_id"], tid.as_str());
    assert_eq!(changes[0]["after"]["required"], false, "{changes:?}");
    // The board asks for one task's changes only
    let mine = person(&e, "GET", &format!("/api/workflow-changes?status=proposed&task_id={tid}"), None).await;
    assert_eq!(mine.as_array().unwrap().len(), 1, "{mine}");
    let other = person(&e, "GET", "/api/workflow-changes?task_id=no-such-task", None).await;
    assert_eq!(other.as_array().unwrap().len(), 0, "{other}");
    assert!(kinds(&t["needs_you"]).contains(&"workflow_change".to_string()), "{t}");
    // Unchanged until approved, and AutoFix doesn't rerun a check that can't run
    let checks = e.state.db.list_checks(&tid).await.unwrap();
    assert_eq!((checks[0].spec_value(), checks[0].required), (spec.clone(), true));
    let (status, v) = send(&e.app, "POST", &format!("/api/tasks/{tid}/autofix"), None, None).await;
    assert_eq!((status, v["code"].as_str()), (StatusCode::CONFLICT, Some("not_retryable")), "{v}");
    let c = person(&e, "POST", &format!("/api/workflow-changes/{}/approve", id(&changes[0])), None).await;
    assert_eq!(c["status"], "applied", "{c}");
    let checks = e.state.db.list_checks(&tid).await.unwrap();
    assert_eq!((checks[0].spec_value(), checks[0].required), (spec, false));
}

// 10
#[tokio::test]
async fn diagnostics_are_redacted_and_their_path_never_reaches_the_api() {
    let e = setup().await;
    // Suggest: the failure stays put for the person to look at
    autofix(&e, "suggest", 25).await;
    // The secrets are only in the output, never in the spec
    let cmd = "printf 'key sk-ant-%s%s\\n' api03abcdefghij 0123456789 >&2; printf 'GET https://bob:%s%s@example.com/x\\n' hunter2 secretpw >&2; exit 1";
    let tid = person_task(&e, json!([{"kind": "command", "spec": {"command": cmd}}])).await;
    hand_in(&e, &tid).await;
    wait_state(&e, &tid, "failed").await;
    let fs = failures(&e, &tid).await;
    assert_eq!(fs.len(), 1, "{fs:?}");
    let excerpt = fs[0]["excerpt"].as_str().unwrap();
    assert!(excerpt.contains("exit code 1"), "{excerpt}");
    for secret in ["api03abcdefghij0123456789", "hunter2secretpw"] {
        assert!(!excerpt.contains(secret), "{excerpt}");
    }
    // The full diagnostics are on disk only, redacted, 0600 in a 0700 folder
    let dir = e.state.config.data_dir.join("autofix").join(&tid);
    #[cfg(unix)]
    assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
    let files: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|f| f.unwrap().path()).collect();
    assert_eq!(files.len(), 1, "{files:?}");
    #[cfg(unix)]
    assert_eq!(std::fs::metadata(&files[0]).unwrap().permissions().mode() & 0o777, 0o600);
    let body = std::fs::read_to_string(&files[0]).unwrap();
    assert!(body.contains("exit code 1") && !body.contains("api03abcdefghij0123456789") && !body.contains("hunter2secretpw"), "{body}");
    // No API response carries the path
    let root = e.state.config.data_dir.join("autofix").to_string_lossy().into_owned();
    let mut seen = Vec::new();
    for uri in [format!("/api/tasks/{tid}"), format!("/api/tasks/{tid}/failures"), "/api/tasks".into(), "/api/missions/insights".into()] {
        let (_, v) = send(&e.app, "GET", &uri, None, None).await;
        seen.push(v.to_string());
    }
    let r = person(&e, "POST", &format!("/api/tasks/{tid}/autofix"), None).await;
    seen.push(r.to_string());
    for s in &seen {
        assert!(!s.contains("diagnostics_path") && !s.contains(&root), "{s}");
        assert!(!s.contains("hunter2secretpw"), "{s}");
    }
    let note = kwnt::server::missions::autofix::retry_note(&e.state, &e.state.db.get_task(&tid).await.unwrap().unwrap()).await.unwrap();
    assert!(!note.contains("api03abcdefghij0123456789") && !note.contains("hunter2secretpw"), "{note}");
}

// Eval 9 follow-ups

#[tokio::test]
async fn a_key_typed_into_a_check_spec_is_masked_wherever_the_spec_is_shown() {
    let e = setup().await;
    autofix(&e, "suggest", 25).await;
    let secret = "Zq8VwK3mT9pL2rX7nB4c";
    // The key is glued to quotes and a redirect, as people type it; the output never prints it
    let cmd = format!("test \"$(echo nope)\" = \"{secret}\">/dev/null; echo checked; exit 1");
    let tid = person_task(&e, json!([{"kind": "command", "spec": {"command": cmd}}])).await;
    hand_in(&e, &tid).await;
    wait_state(&e, &tid, "failed").await;
    // It still ran with the real value: the stored spec is untouched
    let checks = e.state.db.list_checks(&tid).await.unwrap();
    assert!(checks[0].spec_value()["command"].as_str().unwrap().contains(secret));
    let mut seen = Vec::new();
    for uri in [format!("/api/tasks/{tid}"), format!("/api/tasks/{tid}/failures"), "/api/tasks".into()] {
        let (status, v) = send(&e.app, "GET", &uri, None, None).await;
        if status == StatusCode::OK {
            seen.push((uri, v.to_string()));
        }
    }
    assert_eq!(seen.len(), 3, "{seen:?}");
    let t = person(&e, "GET", &format!("/api/tasks/{tid}"), None).await;
    assert!(t["checks"][0]["spec"]["command"].as_str().unwrap().contains("[redacted]"), "{t}");
    for (uri, body) in &seen {
        assert!(!body.contains(secret), "{uri}: {body}");
    }
    for ev in e.state.db.task_events(&tid, 500).await.unwrap() {
        assert!(!ev.detail.contains(secret), "{ev:?}");
    }
    let dir = e.state.config.data_dir.join("autofix").join(&tid);
    for f in std::fs::read_dir(&dir).unwrap() {
        let body = std::fs::read_to_string(f.unwrap().path()).unwrap();
        assert!(body.contains("checked") && !body.contains(secret), "{body}");
    }
    let note = kwnt::server::missions::autofix::retry_note(&e.state, &e.state.db.get_task(&tid).await.unwrap().unwrap()).await;
    assert!(note.is_none_or(|n| !n.contains(secret)));
    // A bot can't copy the masked spec back as a "change"
    let token = turn(&e, &e.bot, &format!("t-{}", uuid::Uuid::new_v4())).await;
    let args = json!({"target": "check_spec", "task_id": tid, "reason": "fix it",
                      "after": {"check_id": checks[0].id, "spec": t["checks"][0]["spec"].clone()}});
    let (status, v) = send(&e.app, "POST", "/api/mcp/self", Some(&token), Some(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "workflow_propose", "arguments": args}}))).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert!(v.to_string().contains("masked values"), "{v}");
}

#[tokio::test]
async fn running_a_held_task_twice_with_one_key_replays_the_first_200() {
    let e = setup().await;
    let tid = person_task(&e, json!([])).await;
    assert!(e.state.db.set_task_hold(&tid, true).await.unwrap());
    let run = |key: Option<&'static str>| {
        let mut req = Request::builder().method("POST").uri(format!("/api/tasks/{tid}/run")).header("content-type", "application/json");
        if let Some(k) = key {
            req = req.header("idempotency-key", k);
        }
        e.app.clone().oneshot(req.body(Body::from("{}")).unwrap())
    };
    let first = run(Some("run-1")).await.unwrap();
    assert_eq!(first.status(), StatusCode::OK);
    let first: Value = serde_json::from_slice(&to_bytes(first.into_body(), usize::MAX).await.unwrap()).unwrap();
    assert!(first["task"]["held_at"].is_null(), "{first}");
    let again = run(Some("run-1")).await.unwrap();
    assert_eq!(again.status(), StatusCode::OK);
    assert_eq!(again.headers().get("idempotent-replayed").map(|v| v.to_str().unwrap()), Some("true"));
    let again: Value = serde_json::from_slice(&to_bytes(again.into_body(), usize::MAX).await.unwrap()).unwrap();
    assert_eq!(again, first);
    // A new key (or none) on a task that isn't held is still a 409
    for key in [Some("run-2"), None] {
        let r = run(key).await.unwrap();
        assert_eq!(r.status(), StatusCode::CONFLICT, "{key:?}");
    }
    let released = e.state.db.task_events(&tid, 500).await.unwrap().iter().filter(|ev| ev.kind == "released").count();
    assert_eq!(released, 1);
}

#[tokio::test]
async fn insights_count_tasks_only_autofix_holds_as_needing_the_person() {
    let e = setup().await;
    autofix(&e, "on", 25).await;
    // A plain ready task waits on nobody
    let _ready = person_task(&e, json!([])).await;
    let insights = person(&e, "GET", "/api/missions/insights", None).await;
    assert_eq!(insights["needs_you_now"], 0, "{insights}");
    // A failed task held only by a fix_needed item sits in the board's Needs-you column, so it counts
    let auth = person_task(&e, json!([])).await;
    let started = Utc::now();
    claim(&e, &auth).await;
    runner::after_turn(&e.state, &auth, Some("Not logged in · Please run /login"), started).await;
    let t = task(&e, &auth).await;
    assert_eq!(t["state"], "failed", "{t}");
    assert_eq!(kinds(&t["needs_you"]), vec!["fix_needed".to_string()], "{t}");
    let insights = person(&e, "GET", "/api/missions/insights", None).await;
    assert_eq!(insights["needs_you_now"], 1, "{insights}");
    // Cancelled, it leaves the board and the count
    e.state.db.exec_raw_for_test(&format!("UPDATE tasks SET state = 'cancelled' WHERE id = '{auth}'")).await.unwrap();
    let insights = person(&e, "GET", "/api/missions/insights", None).await;
    assert_eq!(insights["needs_you_now"], 0, "{insights}");
}
