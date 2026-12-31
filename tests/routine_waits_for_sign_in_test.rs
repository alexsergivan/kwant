//! missed-routine-runs-after-sign-in: a routine that comes due while the only sign-in is lost waits
//! and says so once, then runs once when an account works again. The real scheduler loop, a fake
//! claude and codex on PATH, no real login. Its own test binary: it changes PATH, HOME and the
//! process env.
//!
//! waiting-routine-says-waiting: meanwhile the routine says what it waits for, and its notice names it.

#[path = "common/exe.rs"]
mod exe;

use axum::{
    body::{to_bytes, Body},
    http::Request,
    Router,
};
use chrono::{DateTime, Duration as Span, Utc};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{
        models::{NewLlmProfile, ProfileKey},
        spaces::SpaceId,
        Database,
    },
    drivers::{
        engines::{EngineId, DISABLED_SETTING},
        RuntimeEvent,
    },
    profiles::classify::{FailClass, ProviderFailure},
    router::LayaRouter,
    server::{create_router, engine_routes, scheduler, AppState},
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;
use tokio::sync::{broadcast, Mutex, MutexGuard};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

/// `$FAKE_DIR/login` says whether someone is signed in: `good`, `out`, or `unreadable` (the check gives
/// no clear answer). `$FAKE_DIR/calls` gets a line `check` for each sign-in check, and one with the
/// engine's name for each turn that ran.
const FAKE_CLAUDE: &str = r#"#!/bin/sh
# An account's claude gets kwnt's provider overrides first, as `claude --settings <json> auth …`
if [ "$1" = --settings ]; then shift 2; fi
login=$(cat "$FAKE_DIR/login")
case "$1" in
  --version) echo "2.1.358 (Claude Code)"; exit 0 ;;
  auth)
    echo check >> "$FAKE_DIR/calls"
    if [ "$login" = out ]; then echo '{"loggedIn":false}'; exit 1; fi
    if [ "$login" = unreadable ]; then echo 'Error: could not read the settings file'; exit 1; fi
    echo '{"loggedIn":true,"authMethod":"claude.ai"}'; exit 0 ;;
esac
if [ "$login" = out ]; then
  echo '{"type":"result","subtype":"success","is_error":true,"num_turns":1,"result":"Not logged in · Please run /login","usage":{"input_tokens":0,"output_tokens":0}}'
  exit 1
fi
echo claude >> "$FAKE_DIR/calls"
echo '{"type":"result","is_error":false,"num_turns":1,"result":"the report","usage":{"input_tokens":3,"output_tokens":4}}'
"#;

const FAKE_CODEX: &str = r#"#!/bin/sh
case "$1 $2" in
  "--version "*) echo "codex-cli 0.162.1"; exit 0 ;;
  "login status") echo "Logged in using ChatGPT"; exit 0 ;;
  "debug models") echo '{"models":[{"slug":"gpt-6.1-sol","display_name":"GPT-6.1 Sol","description":"Latest workhorse model","visibility":"list","priority":1}]}'; exit 0 ;;
  "mcp list") echo '[]'; exit 0 ;;
esac
out=""
prev=""
for a in "$@"; do
  if [ "$prev" = "-o" ]; then out="$a"; fi
  prev="$a"
done
[ -n "$out" ] && echo "the report from codex" > "$out"
echo codex >> "$FAKE_DIR/calls"
exit 0
"#;

/// The notice of a routine that waits, and its History row.
const WAITS: &str = "Claude is signed out, so this routine is waiting. It will run when you sign in again.";
const WAITED: &str = "Claude was signed out, so this run waited for you to sign in again.";
const LATE: &str = "Ran late: it was waiting for an account that works.";

struct Env {
    app: Router,
    state: AppState,
    ann: String,
    fake: PathBuf,
    /// The running scheduler loop.
    scheduler: (CancellationToken, JoinHandle<()>),
    notices: broadcast::Receiver<RuntimeEvent>,
    tmp: tempfile::TempDir,
    _one_at_a_time: MutexGuard<'static, ()>,
}

/// kwant on `dir`, as a start of the app opens it, with its scheduler running.
async fn kwant_on(dir: &Path) -> (AppState, Router, (CancellationToken, JoinHandle<()>)) {
    let db = Database::init(dir).await.unwrap();
    let config = Config {
        data_dir: dir.to_path_buf(),
        laya_url: "http://127.0.0.1:9".into(),
        browser_cdp_url: Some("http://127.0.0.1:9".into()),
        ..Config::default()
    };
    let state = AppState::new(
        config.clone(),
        db,
        ToolRunner::new(dir.join("workspace")),
        PermissionBroker::new(),
        LayaRouter::new(config.laya_url.clone()),
    );
    let app = create_router(state.clone());
    let stop = CancellationToken::new();
    let running = scheduler::spawn(state.clone(), stop.clone());
    (state, app, (stop, running))
}

/// Ann on Claude, signed out, with only the engines `on` turned on. `lost`: Claude worked before.
///
/// The scheduler's start is over when this returns. A routine that comes due before that counts as one
/// missed while kwant was off: it says so in its History, or is skipped.
async fn setup(on: &[EngineId], lost: bool) -> Env {
    static ONE: Mutex<()> = Mutex::const_new(());
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    let one_at_a_time = ONE.lock().await;
    let fake = DIR.get_or_init(|| {
        let dir = tempfile::tempdir().unwrap().keep();
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        for (name, script) in [("claude", FAKE_CLAUDE), ("codex", FAKE_CODEX)] {
            exe::write_executable(bin.join(name), script);
        }
        std::env::set_var("PATH", format!("{}:/usr/bin:/bin", bin.display()));
        std::env::set_var("HOME", &dir);
        std::env::set_var("FAKE_DIR", &dir);
        for var in [
            "ANTHROPIC_API_KEY", "OPENAI_API_KEY", "XAI_API_KEY", "MISTRAL_API_KEY", "OLLAMA_MODEL", "CLAUDE_CONFIG_DIR",
            "CLAUDE_CODE_OAUTH_TOKEN",
        ] {
            std::env::remove_var(var);
        }
        std::env::set_var("OLLAMA_URL", "http://127.0.0.1:9");
        // No turn on an API key ever leaves this computer
        std::env::set_var("HTTPS_PROXY", "http://127.0.0.1:9");
        dir
    });
    std::fs::write(fake.join("login"), "out").unwrap();
    std::fs::write(fake.join("calls"), "").unwrap();

    let tmp = tempfile::tempdir().unwrap();
    let (state, app, scheduler) = kwant_on(tmp.path()).await;
    let off: Vec<&str> = EngineId::ALL.into_iter().filter(|e| !on.contains(e)).map(EngineId::as_str).collect();
    state.db.set_setting(DISABLED_SETTING, &json!(off).to_string()).await.unwrap();
    engine_routes::load_disabled(&state).await;
    ok(&app, "POST", "/api/engines/recheck", None).await;
    for (id, priority) in [("prf_system_claude", 10), ("prf_system_codex", 20)] {
        ok(&app, "PATCH", &format!("/api/profiles/{id}"), Some(json!({"priority": priority}))).await;
    }
    if lost {
        state.db.record_profile_failure("prf_system_claude", "auth", None).await.unwrap();
    }
    let bot = json!({"name": "Ann", "title": "Ann the tester", "persona_prompt": "Test persona", "avatar_sprite": "s",
        "driver_type": "cli", "preferred_model": "claude"});
    let ann = id(&ok(&app, "POST", "/api/kwants", Some(bot)).await);
    let notices = state.event_sender.subscribe();
    let env = Env { app, state, ann, fake: fake.clone(), scheduler, notices, tmp, _one_at_a_time: one_at_a_time };
    env.pass().await;
    env
}

async fn ok(app: &Router, method: &str, uri: &str, body: Option<Value>) -> Value {
    let req = Request::builder().method(method).uri(uri).header("content-type", "application/json");
    let body = body.map(|v| Body::from(v.to_string())).unwrap_or_else(Body::empty);
    let resp = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let s = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    let v = serde_json::from_slice(&bytes).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into()));
    assert!(s.is_success(), "{method} {uri}: {s} {v}");
    v
}

/// The notification in `event` as the app gets it, if it is one.
fn notice(event: &RuntimeEvent) -> Option<Value> {
    let event = event.unscoped();
    matches!(event, RuntimeEvent::Notify { .. }).then(|| serde_json::to_value(event).unwrap()["data"].clone())
}

fn id(v: &Value) -> String {
    v["id"].as_str().expect("an id").to_string()
}

async fn wait_for<F: Future<Output = bool>>(what: &str, mut done: impl FnMut() -> F) {
    let end = tokio::time::Instant::now() + Duration::from_secs(60);
    while !done().await {
        assert!(tokio::time::Instant::now() < end, "waited 60 s for {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Every day, twelve hours from now, so no real slot comes up during a test.
fn daily() -> Value {
    json!({"type": "daily", "time": (Utc::now() + Span::hours(12)).format("%H:%M").to_string(), "tz": "UTC"})
}

fn once(at: DateTime<Utc>) -> Value {
    json!({"type": "once", "at": at.to_rfc3339()})
}

impl Env {
    async fn routine(&self, name: &str, schedule: Value, channel: Option<&str>) -> String {
        let body = json!({"kwant_id": self.ann, "name": name, "instructions": "Write the report.", "schedule": schedule,
            "channel_id": channel});
        id(&ok(&self.app, "POST", "/api/routines", Some(body)).await)
    }

    /// One whole scheduler pass that started after this call. Its end must be later than its start: with both in the same
    /// millisecond, that end can be the pass before's, while this one has only begun.
    async fn pass(&self) {
        let asked = Utc::now();
        let time = |t: Option<String>| t.and_then(|t| DateTime::parse_from_rfc3339(&t).ok());
        wait_for("a scheduler pass", || async {
            let s = self.state.scheduler_heartbeat.status_at(Utc::now().timestamp_millis());
            match (time(s.pass_started_at), time(s.last_tick_at)) {
                (Some(started), Some(ended)) if started > asked && ended > started => true,
                _ => {
                    self.state.scheduler_wake.notify_one();
                    false
                }
            }
        })
        .await;
    }

    /// The routine's time comes, and the scheduler deals with it.
    async fn comes_due(&self, routine: &str) {
        self.state.db.set_routine_schedule_state(routine, Some(Utc::now() - Span::seconds(5)), true, None).await.unwrap();
        self.pass().await;
    }

    async fn sign_in(&self) {
        std::fs::write(self.fake.join("login"), "good").unwrap();
        ok(&self.app, "POST", "/api/engines/recheck", None).await;
        self.pass().await;
    }

    /// The routine's History, newest first, once nothing in it is running.
    async fn runs(&self, routine: &str) -> Vec<Value> {
        let uri = format!("/api/routines/{routine}/runs");
        let read = || async { ok(&self.app, "GET", &uri, None).await.as_array().unwrap().clone() };
        wait_for("the run to end", || async { read().await.iter().all(|r| r["status"] != "running") }).await;
        read().await
    }

    /// Asserts that `routine` waits: one skipped row that says why, and no turn.
    async fn assert_waits(&self, routine: &str) {
        let runs = self.runs(routine).await;
        assert_eq!(runs.len(), 1, "{runs:?}");
        assert_eq!((&runs[0]["status"], &runs[0]["error"]), (&json!("skipped"), &json!(WAITED)), "{runs:?}");
        assert_eq!(self.turns(), 0);
    }

    /// Asserts that `routine` ran exactly once after it waited, and that more passes start nothing.
    async fn assert_ran_late_once(&self, routine: &str) {
        for _ in 0..2 {
            let runs = self.runs(routine).await;
            assert_eq!(runs.len(), 2, "{runs:?}");
            assert_eq!((&runs[0]["status"], &runs[0]["note"], &runs[0]["trigger"]), (&json!("ok"), &json!(LATE), &json!("schedule")), "{runs:?}");
            assert_eq!(runs[1]["status"], "skipped", "{runs:?}");
            assert_eq!(self.turns(), 1);
            self.pass().await;
        }
    }

    /// Turns that ran on an engine.
    fn turns(&self) -> usize {
        self.calls().iter().filter(|c| *c != "check").count()
    }

    /// What the fakes were called for, oldest first: `check`, or the engine a turn ran on.
    fn calls(&self) -> Vec<String> {
        std::fs::read_to_string(self.fake.join("calls")).unwrap().lines().map(String::from).collect()
    }

    fn forget_calls(&self) {
        std::fs::write(self.fake.join("calls"), "").unwrap();
    }

    /// kwant's own check of this computer's Claude sign-in finds it so; no turn runs.
    async fn check_finds(&self, login: &str) {
        std::fs::write(self.fake.join("login"), login).unwrap();
        ok(&self.app, "POST", "/api/engines/recheck", None).await;
    }

    /// Asserts that `routine` started at its time and its one run ended as `status`.
    async fn assert_ran_at_once(&self, routine: &str, status: &str) {
        let runs = self.runs(routine).await;
        assert_eq!(runs.len(), 1, "{runs:?}");
        assert_eq!((&runs[0]["status"], &runs[0]["note"]), (&json!(status), &Value::Null), "{runs:?}");
    }

    /// What the routine says it waits for, in the list and on its own. `null`: it says nothing.
    async fn waiting_for(&self, routine: &str) -> Value {
        let list = ok(&self.app, "GET", "/api/routines", None).await;
        let listed = list.as_array().unwrap().iter().find(|r| r["id"] == routine).expect("the routine").clone();
        let one = ok(&self.app, "GET", &format!("/api/routines/{routine}"), None).await;
        assert_eq!(listed, one);
        assert_ne!(one.get("waiting_for"), Some(&Value::Null), "left out when it isn't waiting");
        one["waiting_for"].clone()
    }

    /// Notifications since the last call: kind, title and body.
    fn notices(&mut self) -> Vec<(String, String, String)> {
        let text = |v: &Value| v.as_str().unwrap().to_string();
        self.notice_events().iter().map(|n| (text(&n["kind"]), text(&n["title"]), text(&n["body"]))).collect()
    }

    /// The same as the app gets them.
    fn notice_events(&mut self) -> Vec<Value> {
        let mut out = Vec::new();
        loop {
            match self.notices.try_recv() {
                Ok(e) => out.extend(notice(&e)),
                Err(broadcast::error::TryRecvError::Lagged(n)) => panic!("missed {n} events"),
                Err(_) => return out,
            }
        }
    }

    /// kwant stops and starts again on the same data. Unlike [`setup`] this doesn't wait for the start to
    /// be over: with a routine that waits, the first pass checks the sign-in, and tests here need a routine
    /// to come due before that.
    async fn restart(self) -> Env {
        self.scheduler.0.cancel();
        self.scheduler.1.await.unwrap();
        let (state, app, scheduler) = kwant_on(self.tmp.path()).await;
        let notices = state.event_sender.subscribe();
        Env { app, state, scheduler, notices, ann: self.ann, fake: self.fake, tmp: self.tmp, _one_at_a_time: self._one_at_a_time }
    }
}

/// Two missed times while signed out: one History row, one notice and no failure. After the sign-in
/// it runs once.
#[tokio::test]
async fn a_routine_missed_while_signed_out_runs_once_after_the_sign_in() {
    let mut env = setup(&[EngineId::Claude], true).await;
    let report = env.routine("Report", daily(), None).await;
    env.comes_due(&report).await;
    env.assert_waits(&report).await;
    env.comes_due(&report).await;
    env.assert_waits(&report).await;
    assert_eq!(
        env.notices(),
        [("routine_failed".to_string(), "Routine \"Report\" is waiting".to_string(), WAITS.to_string())],
        "told once"
    );
    env.sign_in().await;
    env.assert_ran_late_once(&report).await;
}

/// The scheduler turns a one-time routine off when its time comes, so waiting must not depend on that.
#[tokio::test]
async fn a_one_time_routine_missed_while_signed_out_runs_once_after_the_sign_in() {
    let env = setup(&[EngineId::Claude], true).await;
    let report = env.routine("Report", once(Utc::now() + Span::hours(1)), None).await;
    env.comes_due(&report).await;
    env.assert_waits(&report).await;
    env.sign_in().await;
    env.assert_ran_late_once(&report).await;
}

/// What the person did while a routine waited wins: turned off, deleted, given another time, or its
/// channel archived, it never runs for the missed time.
#[tokio::test]
async fn a_waiting_routine_the_person_no_longer_wants_never_runs() {
    let env = setup(&[EngineId::Claude], true).await;
    let app = &env.app;
    let team = json!({"name": "sales", "description": "x", "lead_kwant_id": env.ann, "member_kwants": [env.ann]});
    let team = id(&ok(app, "POST", "/api/teams", Some(team)).await);
    let chats = ok(app, "GET", "/api/channels", None).await;
    let chat = id(chats.as_array().unwrap().iter().find(|c| c["name"] == "team-sales").expect("the team's chat"));

    let soon = Utc::now() + Span::hours(1);
    let off = env.routine("Off", daily(), None).await;
    let deleted = env.routine("Deleted", daily(), None).await;
    let moved = env.routine("Moved", once(soon), None).await;
    let archived = env.routine("Archived", once(soon), Some(&chat)).await;
    let all = [&off, &deleted, &moved, &archived];
    for r in all {
        env.comes_due(r).await;
        env.assert_waits(r).await;
    }
    ok(app, "PATCH", &format!("/api/routines/{off}"), Some(json!({"enabled": false}))).await;
    ok(app, "DELETE", &format!("/api/routines/{deleted}"), None).await;
    let later = json!({"enabled": true, "schedule": once(Utc::now() + Span::hours(5))});
    ok(app, "PATCH", &format!("/api/routines/{moved}"), Some(later)).await;
    ok(app, "DELETE", &format!("/api/teams/{team}"), None).await;

    env.sign_in().await;
    // Turned on again: it waits for its next time, not for the missed one
    ok(app, "PATCH", &format!("/api/routines/{off}"), Some(json!({"enabled": true}))).await;
    env.pass().await;
    for r in [&off, &moved, &archived] {
        assert_eq!(env.runs(r).await.len(), 1, "nothing new in its History");
    }
    assert!(env.state.db.list_routine_runs(&deleted, 10).await.unwrap().is_empty());
    assert_eq!(env.turns(), 0);
    let moved = env.state.db.get_routine(&moved).await.unwrap().unwrap();
    assert!(moved.enabled && moved.next_run_at.is_some_and(|t| t > Utc::now()), "it still runs at its new time");
}

/// Right after a start kwant has not checked any sign-in yet: that is no reason to start a routine
/// that waits, or to fail one that comes due then.
#[tokio::test]
async fn a_waiting_routine_still_waits_after_a_restart_and_runs_once() {
    let env = setup(&[EngineId::Claude], true).await;
    let report = env.routine("Report", daily(), None).await;
    let other = env.routine("Other", daily(), None).await;
    env.comes_due(&report).await;
    env.assert_waits(&report).await;

    let env = env.restart().await;
    env.pass().await;
    env.assert_waits(&report).await;
    let env = env.restart().await;
    env.comes_due(&other).await;
    env.assert_waits(&other).await;
    ok(&env.app, "DELETE", &format!("/api/routines/{other}"), None).await;

    env.sign_in().await;
    env.assert_ran_late_once(&report).await;
}

/// kwant's own check finds the sign-in gone before any turn was refused: the routine waits too.
#[tokio::test]
async fn a_routine_waits_when_only_the_check_found_the_sign_in_gone() {
    let env = setup(&[EngineId::Claude], false).await;
    env.check_finds("good").await;
    env.check_finds("out").await;
    let report = env.routine("Report", daily(), None).await;
    env.comes_due(&report).await;
    env.assert_waits(&report).await;
    env.sign_in().await;
    env.assert_ran_late_once(&report).await;
}

/// The same when kwant restarted since: what it stored shows that the sign-in worked.
#[tokio::test]
async fn a_routine_waits_when_the_sign_in_was_gone_after_a_restart() {
    let env = setup(&[EngineId::Claude], false).await;
    let usage = kwnt::profiles::usage::AccountUsage::new(Default::default(), "turn", Utc::now());
    env.state.db.record_profile_usage("prf_system_claude", &usage).await.unwrap();
    let report = env.routine("Report", daily(), None).await;
    let env = env.restart().await;
    env.comes_due(&report).await;
    env.assert_waits(&report).await;
    env.sign_in().await;
    env.assert_ran_late_once(&report).await;
}

/// Right after a start, routines due together share one sign-in check, and each one waits.
#[tokio::test]
async fn routines_due_together_after_a_restart_share_one_check() {
    let env = setup(&[EngineId::Claude], false).await;
    let usage = kwnt::profiles::usage::AccountUsage::new(Default::default(), "turn", Utc::now());
    env.state.db.record_profile_usage("prf_system_claude", &usage).await.unwrap();
    let mut routines = Vec::new();
    for name in ["One", "Two", "Three"] {
        routines.push(env.routine(name, daily(), None).await);
    }
    let env = env.restart().await;
    env.forget_calls();
    for r in &routines {
        env.state.db.set_routine_schedule_state(r, Some(Utc::now() - Span::seconds(5)), true, None).await.unwrap();
    }
    env.pass().await;
    for r in &routines {
        env.assert_waits(r).await;
    }
    assert_eq!(env.calls(), ["check"]);
}

/// Guard: while one account is known to work, a routine starts without waiting for the check of
/// another one that has no answer yet.
#[tokio::test]
async fn with_an_account_known_to_work_a_routine_waits_for_no_check() {
    let env = setup(&[EngineId::Claude], false).await;
    env.sign_in().await;
    let work = json!({"engine": "claude", "name": "Work", "kind": "cli_home", "priority": 30});
    let work = id(&ok(&env.app, "POST", "/api/profiles", Some(work)).await);
    let report = env.routine("Report", daily(), None).await;
    env.state.profiles.invalidate(&work);
    env.forget_calls();
    env.comes_due(&report).await;
    env.assert_ran_at_once(&report, "ok").await;
    assert_eq!(env.calls().first().map(String::as_str), Some("claude"), "the turn came before any check");
}

/// Guard: only the check found Claude signed out, and another account works: the routine runs there.
#[tokio::test]
async fn a_sign_in_the_check_found_gone_holds_nothing_while_another_account_works() {
    let env = setup(&[EngineId::Claude, EngineId::Codex], false).await;
    env.check_finds("good").await;
    env.check_finds("out").await;
    let report = env.routine("Report", daily(), None).await;
    env.comes_due(&report).await;
    env.assert_ran_at_once(&report, "ok").await;
    assert_eq!(env.turns(), 1);
}

/// Guard: ...and an API key is such an account. Its turn fails here, as nothing can be reached.
#[tokio::test]
async fn a_sign_in_the_check_found_gone_holds_nothing_while_there_is_an_api_key() {
    let env = setup(&[EngineId::Claude, EngineId::AnthropicApi], false).await;
    env.check_finds("good").await;
    env.check_finds("out").await;
    let key = NewLlmProfile {
        engine: "claude".into(),
        name: "Key".into(),
        kind: "api_key".into(),
        home_dir: None,
        priority: 30,
        enabled: true,
        is_default: false,
    };
    let key = env.state.db.create_profile(&SpaceId::default_space(), &key).await.unwrap();
    env.state.db.set_profile_key(&key.id, &ProfileKey("sk-ant-made-up".into())).await.unwrap();
    let report = env.routine("Report", daily(), None).await;
    env.comes_due(&report).await;
    let runs = env.state.db.list_routine_runs(&report, 10).await.unwrap();
    assert_eq!(runs.len(), 1);
    assert_ne!(runs[0].status, "skipped", "it started");
}

/// Guard: a check that fails without saying "signed out" is no lost sign-in, though the account
/// worked before: nothing waits, the run fails as before.
#[tokio::test]
async fn a_check_without_a_clear_answer_holds_nothing() {
    let env = setup(&[EngineId::Claude], false).await;
    env.check_finds("good").await;
    env.check_finds("unreadable").await;
    let report = env.routine("Report", daily(), None).await;
    env.comes_due(&report).await;
    env.assert_ran_at_once(&report, "error").await;
    env.sign_in().await;
    assert_eq!(env.runs(&report).await.len(), 1, "nothing waited");
}

/// Guard: with another account that works, the routine runs there at its time.
#[tokio::test]
async fn with_a_second_working_account_nothing_waits() {
    let env = setup(&[EngineId::Claude, EngineId::Codex], true).await;
    let report = env.routine("Report", daily(), None).await;
    env.comes_due(&report).await;
    let runs = env.runs(&report).await;
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert_eq!((&runs[0]["status"], &runs[0]["note"]), (&json!("ok"), &Value::Null), "{runs:?}");
    assert_eq!(env.turns(), 1);
}

/// Guard: a space where no account ever worked isn't told to sign in again; its run fails as before.
#[tokio::test]
async fn with_no_account_ever_the_run_fails_as_before() {
    let env = setup(&[EngineId::Claude], false).await;
    let report = env.routine("Report", daily(), None).await;
    env.comes_due(&report).await;
    let runs = env.runs(&report).await;
    assert_eq!((runs.len(), &runs[0]["status"]), (1, &json!("error")), "{runs:?}");
    env.sign_in().await;
    assert_eq!(env.runs(&report).await.len(), 1, "nothing waited");
}

/// Guard: Run now is answered at once, as before; it never waits.
#[tokio::test]
async fn run_now_while_signed_out_does_not_wait() {
    let env = setup(&[EngineId::Claude], true).await;
    let report = env.routine("Report", daily(), None).await;
    ok(&env.app, "POST", &format!("/api/routines/{report}/run"), None).await;
    let runs = env.runs(&report).await;
    assert_eq!((runs.len(), &runs[0]["status"]), (1, &json!("error")), "{runs:?}");
    env.sign_in().await;
    assert_eq!(env.runs(&report).await.len(), 1, "nothing waited");
}

/// While it waits the routine says for what, and nothing before that or once its late run started.
#[tokio::test]
async fn a_waiting_routine_says_it_waits_for_a_sign_in_until_its_late_run() {
    let env = setup(&[EngineId::Claude], true).await;
    let report = env.routine("Report", daily(), None).await;
    let other = env.routine("Other", daily(), None).await;
    let at_one = env.routine("One time", once(Utc::now() + Span::hours(1)), None).await;
    assert_eq!(env.waiting_for(&report).await, Value::Null);
    for r in [&report, &at_one] {
        env.comes_due(r).await;
        assert_eq!(env.waiting_for(r).await, "sign_in");
    }
    assert_eq!(env.waiting_for(&other).await, Value::Null, "its time hasn't come");
    env.sign_in().await;
    for r in [&report, &at_one] {
        assert_eq!(env.runs(r).await.len(), 2, "the late run started");
        assert_eq!(env.waiting_for(r).await, Value::Null);
    }
}

/// The key on this computer was refused: the routine, its notice and its History say it is the key.
#[tokio::test]
async fn a_routine_whose_key_no_longer_works_waits_for_the_key() {
    let mut env = setup(&[EngineId::AnthropicApi], false).await;
    env.state.db.set_setting("anthropic_api_key", "made-up-key").await.unwrap();
    let refused = ProviderFailure { class: FailClass::Auth, retry_at: None, detail: String::new() };
    env.state.engines.record_failure(EngineId::AnthropicApi, &refused);
    env.state.db.record_profile_failure("prf_system_claude", "auth", None).await.unwrap();
    let report = env.routine("Report", daily(), None).await;
    env.comes_due(&report).await;
    assert_eq!(env.waiting_for(&report).await, "key");
    let runs = env.runs(&report).await;
    let waited = "The Claude key on this computer no longer worked, so this run waited for you to update it.";
    assert_eq!((runs.len(), &runs[0]["status"], &runs[0]["error"]), (1, &json!("skipped"), &json!(waited)), "{runs:?}");
    let told = env.notice_events();
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!((&told[0]["routine_id"], &told[0]["waiting_for"]), (&json!(report), &json!("key")), "{told:?}");
    let waits = "The Claude key on this computer no longer works, so this routine is waiting. It will run when you update the key.";
    assert_eq!(told[0]["body"], waits);
}

/// A repeating routine turned off, or a one-time routine given another time, isn't waiting any more,
/// though the scheduler, stopped here, still has to take it off its list.
#[tokio::test]
async fn a_routine_no_longer_wanted_says_nothing_before_the_scheduler_notices() {
    let mut env = setup(&[EngineId::Claude], true).await;
    let off = env.routine("Off", daily(), None).await;
    let moved = env.routine("Moved", once(Utc::now() + Span::hours(1)), None).await;
    let kept = env.routine("Kept", daily(), None).await;
    for r in [&off, &moved, &kept] {
        env.comes_due(r).await;
        assert_eq!(env.waiting_for(r).await, "sign_in");
    }
    env.scheduler.0.cancel();
    (&mut env.scheduler.1).await.unwrap();

    let later = json!({"enabled": true, "schedule": once(Utc::now() + Span::hours(5))});
    for (r, change) in [(&off, json!({"enabled": false})), (&moved, later)] {
        let answer = ok(&env.app, "PATCH", &format!("/api/routines/{r}"), Some(change)).await;
        assert_eq!(answer.get("waiting_for"), None, "{answer}");
        assert_eq!(env.waiting_for(r).await, Value::Null);
    }
    let renamed = ok(&env.app, "PATCH", &format!("/api/routines/{kept}"), Some(json!({"name": "Kept on"}))).await;
    assert_eq!(renamed["waiting_for"], "sign_in", "it still waits");
    assert_eq!(env.state.db.sign_in_held_routines().await.unwrap().len(), 3, "all are still on the list");
}

/// Held by a kwant that didn't keep what for: the routine says only that it waits, until its next
/// time tells, and it still runs once.
#[tokio::test]
async fn a_routine_held_before_the_update_does_not_guess_what_it_waits_for() {
    let env = setup(&[EngineId::Claude], true).await;
    let report = env.routine("Report", daily(), None).await;
    env.comes_due(&report).await;
    env.scheduler.0.cancel();
    // The table as an older kwant left it
    let file = format!("sqlite://{}", env.tmp.path().join("kwnt.db").display());
    let pool = sqlx::SqlitePool::connect(&file).await.unwrap();
    let _ = sqlx::query("ALTER TABLE sign_in_held_routines DROP COLUMN waits_for").execute(&pool).await;
    pool.close().await;

    let env = env.restart().await;
    env.pass().await;
    assert_eq!(env.waiting_for(&report).await, "unknown");
    env.comes_due(&report).await;
    assert_eq!(env.waiting_for(&report).await, "sign_in");
    env.assert_waits(&report).await;
    env.sign_in().await;
    env.assert_ran_late_once(&report).await;
}

/// The title is clipped at 120 characters and its spaces are flattened, so the notice names its
/// routine by id. 100 characters is the longest name.
#[tokio::test]
async fn a_waiting_notice_names_its_routine_by_id_whatever_its_name() {
    let mut env = setup(&[EngineId::Claude], true).await;
    let (long, spaced) = ("R".repeat(100), "My  report");
    for (name, title) in [(long.as_str(), format!("Routine \"{long}\" is waiti…")), (spaced, "Routine \"My report\" is waiting".into())] {
        let routine = env.routine(name, daily(), None).await;
        env.comes_due(&routine).await;
        let told = env.notice_events();
        assert_eq!(told.len(), 1, "{told:?}");
        assert_eq!(told[0]["title"], title);
        assert_eq!((&told[0]["routine_id"], &told[0]["waiting_for"]), (&json!(routine), &json!("sign_in")), "{told:?}");
    }
}

/// The notice of a run that failed names its routine too, and says nothing about waiting.
#[tokio::test]
async fn a_failed_notice_names_its_routine_by_id() {
    let mut env = setup(&[EngineId::Claude], true).await;
    let report = env.routine("Report", daily(), None).await;
    ok(&env.app, "POST", &format!("/api/routines/{report}/run"), None).await;
    let told = tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let event = env.notices.recv().await.unwrap();
            if let Some(n) = notice(&event).filter(|n| n["kind"] == "routine_failed") {
                return n;
            }
        }
    })
    .await
    .expect("a notice that it failed");
    assert_eq!(told["title"], "Routine \"Report\" failed");
    assert_eq!(told["routine_id"], json!(report), "{told}");
    assert_eq!(told.get("waiting_for"), None, "{told}");
}
