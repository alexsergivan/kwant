//! routine-retry-once: when a routine's model dies, AutoFix runs it again (twice), and the person
//! hears about it once. The retries are recorded as "retry", never as a "Run now" press they didn't
//! make; only the attempt AutoFix won't retry sends `routine_failed` (saying it was retried); and the
//! board's "Failed: … Retry it on the board" chat line isn't posted for a routine's task.
//! A fake claude CLI dies on the marker word; its own test binary: it changes PATH.

#[path = "common/exe.rs"]
mod exe;

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use chrono::Utc;
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{spaces::SpaceId, Database},
    drivers::events::RuntimeEvent,
    router::LayaRouter,
    server::{continuity::SelfScope, create_router, missions, scheduler, AppState},
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

/// `DIES` waits a moment (so AutoFix has linked the retry before it ends), then exits with no
/// output: a model that died. `STAYS` works until it is stopped, so it can't die before a Stop gets
/// to it; only the first run does ([`running_turn`] clears the file below), a later one dies.
/// Anything else is a plain answer. The first two leave their process id in the file the prompt
/// names in `STARTED[…]` (see [`Env::routine`]), renamed into place so it is never half written.
const FAKE_CLAUDE: &str = r#"#!/bin/sh
case "$1" in
  auth) echo '{"loggedIn":true}'; exit 0 ;;
esac
for a; do last="$a"; done
file=$(printf '%s\n' "$last" | sed -n 's/.*STARTED\[\([^]]*\)].*/\1/p' | head -n 1)
started() { echo $$ > "$file.new" && mv "$file.new" "$file"; }
case "$last" in
  *STAYS*) [ -e "$file" ] || { started; exec sleep 300; }; sleep 1; exit 3 ;;
  *DIES*) started; sleep 1; exit 3 ;;
  *) printf '%s\n' '{"type":"result","is_error":false,"num_turns":1,"result":"answer"}' ;;
esac
"#;

fn fake_cli() {
    static DONE: OnceLock<PathBuf> = OnceLock::new();
    DONE.get_or_init(|| {
        let bin = tempfile::tempdir().unwrap().keep().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        exe::write_executable(bin.join("claude"), FAKE_CLAUDE);
        std::env::set_var("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()));
        bin
    });
}

async fn call(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    call_as(app, None, method, uri, body).await
}

/// [`call`] with `token` as its bearer.
async fn call_as(app: &Router, token: Option<&str>, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri).header("content-type", "application/json");
    if let Some(token) = token {
        req = req.header("authorization", format!("Bearer {token}"));
    }
    let body = body.map(|v| Body::from(v.to_string())).unwrap_or_else(Body::empty);
    let resp = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let s = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (s, serde_json::from_slice(&bytes).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into())))
}

async fn ok(app: &Router, method: &str, uri: &str, body: Option<Value>) -> Value {
    let (s, v) = call(app, method, uri, body).await;
    assert!(s.is_success(), "{method} {uri}: {s} {v}");
    v
}

struct Env {
    app: Router,
    state: AppState,
    rx: tokio::sync::broadcast::Receiver<RuntimeEvent>,
    stop: CancellationToken,
    kwant_id: String,
    tmp: tempfile::TempDir,
}

impl Drop for Env {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

/// One bot (Researcher) on the fake claude; the board's listener runs, as `serve` starts it, and
/// AutoFix is on (a fresh install's default).
async fn setup() -> Env {
    fake_cli();
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    db.set_setting("keep_going_turns", "0").await.unwrap();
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
    let seeded = state.db.list_kwants(&SpaceId::default_space()).await.unwrap();
    for k in seeded.iter().filter(|k| k.name != "Assistant") {
        ok(&app, "DELETE", &format!("/api/kwants/{}", k.id), None).await;
    }
    let bot = json!({"name": "Researcher", "title": "Researcher the tester", "persona_prompt": "Test persona",
        "avatar_sprite": "s", "driver_type": "cli", "preferred_model": "claude"});
    let made = ok(&app, "POST", "/api/kwants", Some(bot)).await;
    for k in seeded.iter().filter(|k| k.name == "Assistant") {
        ok(&app, "DELETE", &format!("/api/kwants/{}", k.id), None).await;
    }
    let kwant_id = made["id"].as_str().unwrap().to_string();
    assert_eq!(missions::autofix::mode(&state).await, "on");
    let rx = state.event_sender.subscribe();
    let stop = CancellationToken::new();
    missions::listener::spawn(state.clone(), stop.clone());
    Env { app, state, rx, stop, kwant_id, tmp }
}

/// What the person was told while a routine ran: its notices and its chat lines.
#[derive(Debug, Default)]
struct Told {
    notices: Vec<(String, String, String)>,
    lines: Vec<String>,
}

impl Env {
    /// Where the fake claude says it started. In this test's own folder: the tests of this file
    /// share the fake claude and can run at the same time, and another test's must not count.
    fn cli_started(&self) -> PathBuf {
        self.tmp.path().join("cli-started")
    }

    async fn routine(&self, instructions: &str) -> String {
        let instructions = format!("{instructions} STARTED[{}]", self.cli_started().display());
        let r = ok(
            &self.app,
            "POST",
            "/api/routines",
            Some(json!({"kwant_id": self.kwant_id, "name": "Digest", "instructions": instructions,
                "schedule": {"type": "daily", "time": "09:00", "tz": "Europe/Kyiv"}})),
        )
        .await;
        r["id"].as_str().unwrap().to_string()
    }

    /// The routine's runs, oldest first.
    async fn runs(&self, routine: &str) -> Vec<kwnt::db::continuity::RoutineRun> {
        let mut runs = self.state.db.list_routine_runs(routine, 50).await.unwrap();
        runs.reverse();
        runs
    }

    /// Everything said until `n` runs of `routine` have ended and nothing more happened for 3 s
    /// (a 4th run would start well inside that: a retry follows its failure at once).
    async fn told_until_runs_end(&mut self, routine: &str, n: usize) -> Told {
        let mut told = Told::default();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(120);
        let mut quiet_since = tokio::time::Instant::now();
        while tokio::time::Instant::now() < deadline {
            match tokio::time::timeout(Duration::from_millis(200), self.rx.recv()).await {
                Ok(Ok(event)) => {
                    match event.unscoped().clone() {
                        RuntimeEvent::Notify { kind, title, body, .. } => told.notices.push((kind, title, body)),
                        RuntimeEvent::MessageAdded { message } if message["sender_role"] == "kwant" => {
                            told.lines.push(message["text"].as_str().unwrap_or_default().to_string());
                        }
                        _ => {}
                    }
                    quiet_since = tokio::time::Instant::now();
                }
                Ok(Err(_)) => {}
                Err(_) => {
                    let runs = self.runs(routine).await;
                    let ended = runs.len() >= n && runs.iter().all(|r| r.status != "running");
                    if ended && quiet_since.elapsed() >= Duration::from_secs(3) {
                        return told;
                    }
                }
            }
        }
        panic!("the routine's runs didn't end: {:?}; told {told:?}", self.runs(routine).await);
    }
}

/// Mira's routine-for-a-week pass, section 1: the model dies at the routine's scheduled time.
/// AutoFix runs it again twice; the person gets one notice, on the last attempt, that says so.
#[tokio::test]
async fn a_routine_whose_model_dies_is_retried_twice_and_told_once() {
    let mut env = setup().await;
    let id = env.routine("DIES summarise yesterday.").await;
    // Its scheduled time comes
    let past = Utc::now() - chrono::Duration::minutes(1);
    env.state.db.set_routine_schedule_state(&id, Some(past), true, None).await.unwrap();
    assert_eq!(scheduler::tick(&env.state, Utc::now()).await, 1);
    let told = env.told_until_runs_end(&id, 3).await;

    let runs = env.runs(&id).await;
    let triggers: Vec<&str> = runs.iter().map(|r| r.trigger.as_str()).collect();
    assert_eq!(triggers, ["schedule", "retry", "retry"], "AutoFix's runs aren't a Run now press: {runs:?}");
    assert!(runs.iter().all(|r| matches!(r.status.as_str(), "error" | "incomplete")), "{runs:?}");

    let failed: Vec<_> = told.notices.iter().filter(|(k, ..)| k == "routine_failed").collect();
    assert_eq!(failed.len(), 1, "one failure, one notice: {told:?}");
    let (_, title, body) = failed[0];
    assert_eq!(title, "Routine \"Digest\" failed");
    assert!(body.starts_with("The routine \"Digest\" did not finish"), "{body}");
    assert!(body.ends_with("It was retried twice."), "{body}");

    let board: Vec<_> = told.lines.iter().filter(|l| l.contains("Retry it on the board")).collect();
    assert!(board.is_empty(), "no board line in the chat for a routine: {board:?}");
}

/// A Run now press is still recorded as one ("manual"), and with AutoFix off nothing retries it:
/// the one failure sends its notice with no "retried".
#[tokio::test]
async fn a_run_now_press_is_still_manual_and_with_autofix_off_it_is_told_at_once() {
    let mut env = setup().await;
    env.state.db.set_setting(missions::autofix::SETTING, "off").await.unwrap();
    let id = env.routine("DIES summarise yesterday.").await;
    let (s, run) = call(&env.app, "POST", &format!("/api/routines/{id}/run"), None).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{run}");
    assert_eq!(run["trigger"], "manual");
    let told = env.told_until_runs_end(&id, 1).await;

    let runs = env.runs(&id).await;
    assert_eq!(runs.len(), 1, "AutoFix is off: {runs:?}");
    assert_eq!(runs[0].trigger, "manual");
    let failed: Vec<_> = told.notices.iter().filter(|(k, ..)| k == "routine_failed").collect();
    assert_eq!(failed.len(), 1, "{told:?}");
    assert!(!failed[0].2.contains("retried"), "{}", failed[0].2);
    assert!(told.lines.iter().all(|l| !l.contains("Retry it on the board")), "{told:?}");
}

/// Notes that the running turn's last browser step, `args`, met a busy browser. Waits for the
/// bot's turn to start first.
async fn ends_on_a_busy_step(env: &Env, args: Value) {
    for _ in 0..800 {
        if let Some(t) = env.state.turns.active_turns().into_iter().find(|t| t.kwant_id == env.kwant_id && t.state == "running") {
            kwnt::server::busy_retry::note(&t.turn_id, "browser_act", &args, true);
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the routine's turn never started");
}

/// failed-runs-remember-a-busy-send: the model dies after a busy step that may have sent
/// something, so AutoFix doesn't run the routine again: one run, one notice, and it says to check.
#[tokio::test]
async fn a_routine_whose_model_dies_after_a_busy_send_is_not_run_again() {
    let mut env = setup().await;
    let id = env.routine("DIES post the digest.").await;
    let (s, run) = call(&env.app, "POST", &format!("/api/routines/{id}/run"), None).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{run}");
    ends_on_a_busy_step(&env, json!({"action": "click", "name": "Send"})).await;
    let told = env.told_until_runs_end(&id, 1).await;

    let runs = env.runs(&id).await;
    assert_eq!(runs.len(), 1, "it isn't run again by itself: {runs:?}");
    let error = runs[0].error.clone().unwrap_or_default();
    let (check, why) = (error.find("Check whether it went through"), error.find("its model stopped without an answer"));
    assert!(check.is_some() && check < why, "what to check, then the model's reason: {error}");
    let failed: Vec<_> = told.notices.iter().filter(|(k, ..)| k == "routine_failed").collect();
    assert_eq!(failed.len(), 1, "one notice: {told:?}");
    let body = &failed[0].2;
    assert!(body.contains("Check whether it went through before you run it again.") && !body.contains("retried"), "{body}");
}

/// A guard, green before the change too: after a busy step that can't reach outside, a dead model
/// is retried twice, as ever.
#[tokio::test]
async fn a_routine_whose_model_dies_after_a_harmless_busy_step_is_still_retried_twice() {
    let mut env = setup().await;
    let id = env.routine("DIES read the digest.").await;
    let (s, run) = call(&env.app, "POST", &format!("/api/routines/{id}/run"), None).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{run}");
    ends_on_a_busy_step(&env, json!({"action": "scroll"})).await;
    env.told_until_runs_end(&id, 3).await;
    let runs = env.runs(&id).await;
    assert_eq!(runs.len(), 3, "{runs:?}");
    assert!(runs.iter().all(|r| !r.error.clone().unwrap_or_default().contains("busy")), "{runs:?}");
}

/// Runs the routine (Run now) and waits until its turn is working and its claude has started;
/// returns the turn's id. "running" alone is too early for a Stop: one that lands before the claude
/// starts ends the turn at once, rightly without a word about a step it can't have made yet.
async fn running_turn(env: &Env, id: &str) -> String {
    // One an earlier run left says nothing about this one
    let _ = std::fs::remove_file(env.cli_started());
    let (s, run) = call(&env.app, "POST", &format!("/api/routines/{id}/run"), None).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{run}");
    let mut turn = None;
    for _ in 0..800 {
        turn = env.state.turns.active_turns().into_iter().find(|t| t.kwant_id == env.kwant_id && t.state == "running");
        if turn.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let turn = turn.expect("the routine's turn never started").turn_id;
    for _ in 0..800 {
        if env.cli_started().exists() {
            return turn;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the routine's claude never started");
}

/// The claude [`running_turn`] saw start is gone: the Stop ended it, nothing is left behind.
async fn the_cli_is_gone(env: &Env) {
    let pid = std::fs::read_to_string(env.cli_started()).unwrap();
    for _ in 0..800 {
        let alive = std::process::Command::new("kill").args(["-0", pid.trim()]).stderr(std::process::Stdio::null()).status().unwrap();
        if !alive.success() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("claude ({}) is still running after the Stop", pid.trim());
}

/// stopped-task-stays-stopped: with AutoFix on or off, a routine run the person stopped (Stop's
/// `body`, from the bot's and the turn's ids) isn't run again by itself, and nothing tells or asks
/// them about it. The routine stays on.
async fn a_routine_you_stop_stays_stopped(mode: &str, body: fn(&str, &str) -> Value) {
    let mut env = setup().await;
    env.state.db.set_setting(missions::autofix::SETTING, mode).await.unwrap();
    let id = env.routine("STAYS summarise yesterday.").await;
    let turn = running_turn(&env, &id).await;
    let stopped = ok(&env.app, "POST", "/api/chat/cancel", Some(body(&env.kwant_id, &turn))).await;
    assert_eq!(stopped["cancelled"], 1, "{stopped}");
    the_cli_is_gone(&env).await;
    let told = env.told_until_runs_end(&id, 1).await;

    let runs = env.runs(&id).await;
    assert_eq!(runs.len(), 1, "{mode}: it isn't run again by itself: {runs:?}");
    assert_eq!(runs[0].error.as_deref(), Some("stopped by the user"), "{mode}: History says why: {runs:?}");
    assert!(told.notices.iter().all(|(k, ..)| k != "routine_failed"), "{mode}: no notice: {told:?}");
    let away = ok(&env.app, "GET", "/api/away", None).await;
    assert_eq!(away["failed"], json!([]), "{mode}: nothing needs them: {away}");
    let routine = env.state.db.get_routine(&id).await.unwrap().unwrap();
    assert!(routine.enabled, "{mode}: its next scheduled run still comes");
}

#[tokio::test]
async fn a_routine_you_stop_stays_stopped_with_autofix_on() {
    a_routine_you_stop_stays_stopped("on", |_, turn| json!({"turn_id": turn})).await;
}

#[tokio::test]
async fn a_routine_you_stop_by_its_bot_stays_stopped() {
    a_routine_you_stop_stays_stopped("on", |bot, _| json!({"kwant_id": bot})).await;
}

#[tokio::test]
async fn a_routine_you_stop_with_stop_all_stays_stopped() {
    a_routine_you_stop_stays_stopped("on", |_, _| json!({})).await;
}

/// A bot presses the Stop at `uri` with its turn token; it ends one turn.
async fn a_bot_stops(env: &Env, uri: &str, body: Option<Value>) {
    let bot = SelfScope { kwant_id: env.kwant_id.clone(), kwant_name: "Researcher".into(), ..Default::default() };
    env.state.self_tools.lock().await.insert("a-bots-turn".into(), bot);
    let (s, v) = call_as(&env.app, Some("a-bots-turn"), "POST", uri, body).await;
    assert_eq!((s, v["cancelled"].as_i64()), (StatusCode::OK, Some(1)), "{v}");
}

/// chat-stop-by-a-bot-isnt-yours: a bot reaches the main chat's Stop with its turn token. The run
/// ends, but that isn't the person's Stop, so the routine is still retried.
#[tokio::test]
async fn a_routine_a_bot_stops_in_the_main_chat_is_still_retried() {
    let mut env = setup().await;
    let id = env.routine("DIES summarise yesterday.").await;
    let turn = running_turn(&env, &id).await;
    a_bot_stops(&env, "/api/chat/cancel", Some(json!({"turn_id": turn}))).await;
    env.told_until_runs_end(&id, 2).await;
    let runs = env.runs(&id).await;
    assert!(runs.len() >= 2 && runs[1].trigger == "retry", "{runs:?}");
}

#[tokio::test]
async fn a_routine_you_stop_stays_stopped_with_autofix_off() {
    a_routine_you_stop_stays_stopped("off", |_, turn| json!({"turn_id": turn})).await;
}

/// A guard, green before the change too: a run kwnt's own sweep ends is retried as ever.
#[tokio::test]
async fn a_lost_routine_run_is_still_retried() {
    let mut env = setup().await;
    let id = env.routine("STAYS summarise yesterday.").await;
    let turn = running_turn(&env, &id).await;
    assert_eq!(env.state.turns.cancel_lost(&turn), 1);
    env.told_until_runs_end(&id, 2).await;
    let runs = env.runs(&id).await;
    assert!(runs.len() >= 2 && runs[1].trigger == "retry", "{runs:?}");
}

/// The routine posts in a thread of its bot from now on; returns the thread's id.
async fn in_a_thread(env: &Env, routine: &str) -> String {
    let thread = ok(&env.app, "POST", &format!("/api/kwants/{}/threads", env.kwant_id), Some(json!({"title": "Digests"}))).await;
    let thread = thread["id"].as_str().unwrap().to_string();
    let r = ok(&env.app, "PATCH", &format!("/api/routines/{routine}"), Some(json!({"thread_id": thread}))).await;
    assert_eq!(r["thread_id"], thread.as_str(), "{r}");
    thread
}

/// stop-in-a-thread-is-yours: Stop in the thread a routine posts in is the person's, as in the main
/// chat. One run, ended as stopped, not run again by itself, no notice, and one line in the thread.
#[tokio::test]
async fn a_routine_you_stop_in_its_thread_stays_stopped() {
    let mut env = setup().await;
    let id = env.routine("STAYS summarise yesterday.").await;
    let thread = in_a_thread(&env, &id).await;
    running_turn(&env, &id).await;
    let stopped = ok(&env.app, "POST", &format!("/api/threads/{thread}/cancel"), None).await;
    assert_eq!(stopped["cancelled"], 1, "the run's turn is the thread's: {stopped}");
    the_cli_is_gone(&env).await;
    let told = env.told_until_runs_end(&id, 1).await;

    let runs = env.runs(&id).await;
    assert_eq!(runs.len(), 1, "it isn't run again by itself: {runs:?}");
    assert_eq!(runs[0].error.as_deref(), Some("stopped by the user"), "History says why: {runs:?}");
    assert!(told.notices.iter().all(|(k, ..)| k != "routine_failed"), "no notice: {told:?}");
    let away = ok(&env.app, "GET", "/api/away", None).await;
    assert_eq!(away["failed"], json!([]), "nothing needs them: {away}");
    let lines = env.state.db.list_messages(&thread, 50).await.unwrap();
    let said = lines.iter().filter(|m| m.text == "Stopped. You stopped this reply.").count();
    assert_eq!(said, 1, "one line in the thread, as after Stop in the main chat: {lines:?}");
    let routine = env.state.db.get_routine(&id).await.unwrap().unwrap();
    assert!(routine.enabled, "its next scheduled run still comes");
}

/// A guard, green before the change too: a run in a thread that fails by itself is retried as ever.
#[tokio::test]
async fn a_routine_that_fails_in_its_thread_is_still_retried() {
    let mut env = setup().await;
    let id = env.routine("DIES summarise yesterday.").await;
    in_a_thread(&env, &id).await;
    running_turn(&env, &id).await;
    let told = env.told_until_runs_end(&id, 3).await;
    let runs = env.runs(&id).await;
    let triggers: Vec<&str> = runs.iter().map(|r| r.trigger.as_str()).collect();
    assert_eq!(triggers, ["manual", "retry", "retry"], "{runs:?}");
    let failed = told.notices.iter().filter(|(k, ..)| k == "routine_failed").count();
    assert_eq!(failed, 1, "told once, at the end: {told:?}");
}

/// Stops the routine's run right after its last browser step, `args`, met a busy browser (with
/// `answered`, the browser then answered it); `stop` presses Stop, given the turn's id. Checks what
/// holds for every stopped run, and returns the run's error.
async fn stopped_after_a_step<F, Fut>(env: &mut Env, id: &str, args: Value, answered: bool, stop: F) -> String
where
    F: FnOnce(Router, String) -> Fut,
    Fut: std::future::Future<Output = Value>,
{
    let turn = running_turn(env, id).await;
    kwnt::server::busy_retry::note(&turn, "browser_act", &args, true);
    if answered {
        kwnt::server::busy_retry::note(&turn, "browser_act", &args, false);
    }
    let stopped = stop(env.app.clone(), turn.clone()).await;
    assert!(stopped["cancelled"].as_u64() >= Some(1), "{stopped}");
    the_cli_is_gone(env).await;
    let told = env.told_until_runs_end(id, 1).await;

    let runs = env.runs(id).await;
    assert_eq!(runs.len(), 1, "it isn't run again by itself: {runs:?}");
    assert_eq!(runs[0].status, "error", "{runs:?}");
    assert!(told.notices.iter().all(|(k, ..)| k != "routine_failed"), "no notice: {told:?}");
    let away = ok(&env.app, "GET", "/api/away", None).await;
    assert_eq!(away["failed"], json!([]), "nothing needs them: {away}");
    assert_eq!(kwnt::server::busy_retry::take(&turn), None, "no step stays noted for the ended turn");
    runs[0].error.clone().unwrap_or_default()
}

async fn stop_the_turn(app: Router, turn: String) -> Value {
    ok(&app, "POST", "/api/chat/cancel", Some(json!({"turn_id": turn}))).await
}

fn says_to_check_the_send(error: &str) {
    assert_eq!(kwnt::server::busy_retry::gave_up(error), Some(kwnt::server::busy_retry::Exit::Outward), "{error}");
    assert!(error.contains("Check whether it went through before running it again"), "{error}");
    assert_eq!(kwnt::server::busy_retry::outward_reason(error), Some("stopped by the user"), "{error}");
}

/// stopped-routine-says-check-first: the person stops a run right after a step that may have sent
/// something. The run says to check it, as a failed one does, and still asks and tells nothing.
#[tokio::test]
async fn a_routine_you_stop_after_a_busy_send_says_to_check_it() {
    let mut env = setup().await;
    let id = env.routine("STAYS post the digest.").await;
    let error = stopped_after_a_step(&mut env, &id, json!({"action": "click", "name": "Send"}), false, stop_the_turn).await;
    says_to_check_the_send(&error);
}

/// The same with the Stop of the thread the routine posts in.
#[tokio::test]
async fn a_routine_you_stop_in_its_thread_after_a_busy_send_says_to_check_it() {
    let mut env = setup().await;
    let id = env.routine("STAYS post the digest.").await;
    let thread = in_a_thread(&env, &id).await;
    let stop = |app: Router, _| async move { ok(&app, "POST", &format!("/api/threads/{thread}/cancel"), None).await };
    let error = stopped_after_a_step(&mut env, &id, json!({"action": "click", "name": "Send"}), false, stop).await;
    says_to_check_the_send(&error);
}

/// The same with Stop everything.
#[tokio::test]
async fn a_routine_stopped_with_everything_after_a_busy_send_says_to_check_it() {
    let mut env = setup().await;
    let id = env.routine("STAYS post the digest.").await;
    let stop = |app: Router, _| async move { ok(&app, "POST", "/api/chat/cancel", None).await };
    let error = stopped_after_a_step(&mut env, &id, json!({"action": "click", "name": "Send"}), false, stop).await;
    says_to_check_the_send(&error);
}

/// A guard, green before the change too: after a step that sends nothing there is nothing to check.
#[tokio::test]
async fn a_routine_you_stop_after_a_harmless_busy_step_says_only_that() {
    let mut env = setup().await;
    let id = env.routine("STAYS read the digest.").await;
    let error = stopped_after_a_step(&mut env, &id, json!({"action": "scroll"}), false, stop_the_turn).await;
    assert_eq!(error, "stopped by the user");
}

/// A guard, green before the change too: the browser answered the send before the Stop.
#[tokio::test]
async fn a_routine_you_stop_after_an_answered_send_says_only_that() {
    let mut env = setup().await;
    let id = env.routine("STAYS post the digest.").await;
    let error = stopped_after_a_step(&mut env, &id, json!({"action": "click", "name": "Send"}), true, stop_the_turn).await;
    assert_eq!(error, "stopped by the user");
}

/// chat-stop-by-a-bot-isnt-yours: a bot stops the run right after a step that may have sent
/// something. That isn't the person's Stop, but the step is for them to check: one run, and one
/// notice that says to check first and doesn't say the person stopped it.
async fn isnt_run_again_after_a_bots_stop(env: &mut Env, id: &str, thread: Option<&str>) {
    let turn = running_turn(env, id).await;
    kwnt::server::busy_retry::note(&turn, "browser_act", &json!({"action": "click", "name": "Send"}), true);
    match thread {
        Some(t) => a_bot_stops(env, &format!("/api/threads/{t}/cancel"), None).await,
        None => a_bot_stops(env, "/api/chat/cancel", Some(json!({"turn_id": turn}))).await,
    }
    let told = env.told_until_runs_end(id, 1).await;

    let runs = env.runs(id).await;
    assert_eq!(runs.len(), 1, "it isn't run again by itself: {runs:?}");
    assert_eq!(runs[0].status, "error", "{runs:?}");
    let error = runs[0].error.clone().unwrap_or_default();
    assert_eq!(kwnt::server::busy_retry::gave_up(&error), Some(kwnt::server::busy_retry::Exit::Outward), "{error}");
    assert!(error.contains("Check whether it went through before running it again"), "{error}");
    assert_eq!(kwnt::server::busy_retry::outward_reason(&error), Some("the run was stopped"), "{error}");
    let failed: Vec<_> = told.notices.iter().filter(|(k, ..)| k == "routine_failed").collect();
    assert_eq!(failed.len(), 1, "one notice: {told:?}");
    let body = &failed[0].2;
    assert!(body.contains("Check whether it went through before you run it again."), "{body}");
    assert!(!body.contains("retried") && !body.contains("by the user"), "{body}");
    assert_eq!(kwnt::server::busy_retry::take(&turn), None, "no step stays noted for the ended turn");
}

#[tokio::test]
async fn a_routine_a_bot_stops_after_a_busy_send_is_not_run_again() {
    let mut env = setup().await;
    let id = env.routine("DIES post the digest.").await;
    isnt_run_again_after_a_bots_stop(&mut env, &id, None).await;
}

/// The same with the Stop of the thread the routine posts in.
#[tokio::test]
async fn a_routine_a_bot_stops_in_its_thread_after_a_busy_send_is_not_run_again() {
    let mut env = setup().await;
    let id = env.routine("DIES post the digest.").await;
    let thread = in_a_thread(&env, &id).await;
    isnt_run_again_after_a_bots_stop(&mut env, &id, Some(&thread)).await;
}

/// The other side of it: after a step that sends nothing, a run a bot stops is still tried again.
#[tokio::test]
async fn a_routine_a_bot_stops_after_a_harmless_busy_step_is_still_retried() {
    let mut env = setup().await;
    let id = env.routine("DIES read the digest.").await;
    let turn = running_turn(&env, &id).await;
    kwnt::server::busy_retry::note(&turn, "browser_act", &json!({"action": "scroll"}), true);
    a_bot_stops(&env, "/api/chat/cancel", Some(json!({"turn_id": turn}))).await;
    env.told_until_runs_end(&id, 2).await;
    let runs = env.runs(&id).await;
    assert!(runs.len() >= 2 && runs[1].trigger == "retry", "{runs:?}");
    assert!(runs.iter().all(|r| !r.error.clone().unwrap_or_default().contains("busy")), "{runs:?}");
}

/// With AutoFix off a bot's Stop is told at once, and the notice doesn't say the person did it.
#[tokio::test]
async fn a_bots_stop_isnt_told_as_yours() {
    let mut env = setup().await;
    env.state.db.set_setting(missions::autofix::SETTING, "off").await.unwrap();
    let id = env.routine("DIES summarise yesterday.").await;
    let turn = running_turn(&env, &id).await;
    a_bot_stops(&env, "/api/chat/cancel", Some(json!({"turn_id": turn}))).await;
    let told = env.told_until_runs_end(&id, 1).await;
    let runs = env.runs(&id).await;
    assert_eq!(runs.len(), 1, "AutoFix is off: {runs:?}");
    assert_eq!(runs[0].error.as_deref(), Some("the run was stopped"), "{runs:?}");
    let failed: Vec<_> = told.notices.iter().filter(|(k, ..)| k == "routine_failed").collect();
    assert_eq!(failed.len(), 1, "{told:?}");
    assert!(failed[0].2.contains("did not finish: the run was stopped."), "{}", failed[0].2);
}
