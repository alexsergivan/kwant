//! lost-runs-remember-a-maybe-sent-step: a bot's run of a board task met a busy browser at a step
//! that may have reached outside, and then ended some other way than failing on it (its lease ran
//! out, kwnt restarted, the bot let it go or blocked it, a check failed, its budget ran out). The
//! task remembers the step and waits for the person's check instead of running again by itself.
//! After any other step it goes on as before.

use crate::common::*;
use crate::restart_browser_step_test::{env_with, send, FakeBrowser};
use axum::http::StatusCode;
use kwnt::db::continuity::RunningTurn;
use kwnt::db::mission_watch::NewWatchCheck;
use kwnt::db::missions::{Mission, NewCheck, NewMission, NewTask, Task};
use kwnt::db::models::{Kwant, NewKwant};
use kwnt::db::questions::QuestionPlace;
use kwnt::db::spaces::SpaceId;
use kwnt::db::{waiting::STOPPED, Database};
use kwnt::server::continuity::{SelfScope, TurnOrigin};
use kwnt::server::missions::autofix::BUSY_OUTWARD_FIX;
use kwnt::server::missions::{self, listener, runner, watch};
use kwnt::server::{mcp_runtime, routes, turns::ActiveTurn};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;

const CHECK: &str = "Check whether it went through";

/// A mission in #general whose tasks bot A does, with its browser at `browser`.
pub(crate) struct Board {
    pub(crate) env: Env,
    browser: FakeBrowser,
    pub(crate) mission: Mission,
    pub(crate) channel: String,
}

/// One turn of bot A.
pub(crate) struct Turn {
    pub(crate) id: String,
    token: String,
    started_ms: i64,
}

fn scroll() -> Value {
    json!({"action": "scroll"})
}

pub(crate) async fn board(autofix: &str) -> Board {
    let browser = FakeBrowser::default();
    let env = env_with(&browser).await;
    let (status, v) = call(&env.app, "POST", "/api/settings", Some(json!({"mission_board": true, "autofix": autofix}))).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let space = SpaceId::default_space();
    let channel = env.state.db.list_channels(&space).await.unwrap().into_iter().find(|c| c.name == "general").unwrap().id;
    let new = NewMission {
        title: "Tell the customers".into(),
        goal: "Every customer has the news".into(),
        status: "active".into(),
        lead_kwant_id: env.b.clone(),
        channel_id: Some(channel.clone()),
        workspace_path: env.tmp.path().join("m").to_string_lossy().into(),
        created_by: "person".into(),
        ..Default::default()
    };
    let mission = env.state.db.create_mission(&space, &new).await.unwrap();
    Board { env, browser, mission, channel }
}

impl Board {
    /// A ready task of bot A, with a token budget (0: none).
    pub(crate) async fn task(&self, budget_tokens: i64) -> String {
        let new = NewTask {
            mission_id: Some(self.mission.id.clone()),
            title: "Send the news".into(),
            acceptance: "The news is out".into(),
            state: "ready".into(),
            owner_kwant_id: Some(self.env.a.clone()),
            max_attempts: 3,
            budget_tokens,
            source_kind: "mission".into(),
            created_by: "person".into(),
            ..Default::default()
        };
        self.env.state.db.create_task(&SpaceId::default_space(), &new).await.unwrap().id
    }

    async fn now(&self, task: &str) -> Task {
        self.env.state.db.get_task(task).await.unwrap().unwrap()
    }

    pub(crate) async fn state(&self, task: &str) -> String {
        self.now(task).await.state
    }

    /// The task as the board shows it.
    pub(crate) async fn shown(&self, task: &str) -> Value {
        let (status, v) = call(&self.env.app, "GET", &format!("/api/tasks/{task}"), None).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        v["task"].clone()
    }

    pub(crate) async fn person(&self, method: &str, uri: &str, body: Option<Value>) -> Value {
        let (status, v) = call(&self.env.app, method, uri, body).await;
        assert!(status.is_success(), "{method} {uri}: {status} {v}");
        v
    }

    /// Claims `task` as the runner does (`system`: as a hand-off does) and starts bot A's turn on
    /// it, as kwnt records a turn nobody watches.
    pub(crate) async fn run(&self, task: &str, system: bool) -> Turn {
        let env = &self.env;
        env.state.db.claim_task(task, &env.a, None, Some(&self.channel), 60_000, system, "kwant").await.unwrap().unwrap();
        let (id, started) = (format!("t-{}", uuid::Uuid::new_v4()), chrono::Utc::now());
        let running = RunningTurn {
            turn_id: id.clone(),
            kwant_id: env.a.clone(),
            kwant_name: "Clio".into(),
            channel_id: Some(self.channel.clone()),
            started_at: started,
            asks: Some(false),
            prompt: Some("send the news".into()),
            resumed: Some(false),
            ..Default::default()
        };
        env.state.db.add_running_turn(&running).await.unwrap();
        let bot = env.state.db.get_kwant(&env.a).await.unwrap().unwrap();
        let scope = SelfScope {
            kwant_id: env.a.clone(),
            kwant_name: "Clio".into(),
            origin: Some(TurnOrigin { channel_id: Some(self.channel.clone()), ..Default::default() }),
            turn_id: Some(id.clone()),
            sandbox_target: Some(env.a.clone()),
            ..Default::default()
        };
        let token = mcp_runtime::prepare_turn_with_self(&env.state, &bot, Some(id.clone()), None, Some(scope)).await.unwrap().1;
        Turn { id, token, started_ms: started.timestamp_millis() }
    }

    /// Bot A's browser step `args`, met by a busy browser or an answering one.
    pub(crate) async fn step(&self, turn: &Turn, args: Value, busy: bool) {
        self.browser.busy.store(busy, Ordering::SeqCst);
        kwnt::server::step_pass::give(&turn.id, &args);
        let (text, failed) = self.tool(&turn.token, "browser_act", args).await;
        assert_eq!(failed, busy, "{text}");
    }

    /// A run of `task` in which the browser was busy at "Send".
    async fn sends(&self, task: &str) -> Turn {
        let turn = self.run(task, false).await;
        self.step(&turn, send(), true).await;
        turn
    }

    /// Bot A's `task_update`.
    pub(crate) async fn update(&self, turn: &Turn, args: Value) -> (String, bool) {
        self.tool(&turn.token, "task_update", args).await
    }

    async fn tool(&self, token: &str, name: &str, args: Value) -> (String, bool) {
        let rpc = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args}});
        let (status, v) = call_with(&self.env.app, "POST", "/api/mcp/self", Some(rpc), &[("authorization", &format!("Bearer {token}"))]).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        (v["result"]["content"][0]["text"].as_str().unwrap_or_default().to_string(), v["result"]["isError"] == true)
    }

    /// The lease of `task` runs out and the board looks at its leases; how many tasks it moved.
    pub(crate) async fn lapses(&self, task: &str) -> usize {
        self.env.state.db.expire_claim_now(task).await.unwrap();
        missions::sweep_leases(&self.env.state).await
    }

    /// The person is asked to check first, and nothing starts `task` again: no retry is planned,
    /// and it stays where it is when the board looks for work.
    async fn waits_for_the_check(&self, task: &str) {
        let before = self.state(task).await;
        let shown = self.shown(task).await;
        let fix: Vec<&Value> = shown["needs_you"].as_array().unwrap().iter().filter(|i| i["kind"] == "fix_needed").collect();
        assert_eq!(fix.len(), 1, "{shown}");
        assert_eq!(fix[0]["text"], BUSY_OUTWARD_FIX, "{shown}");
        let planned = self.env.state.db.attempts_of(task).await.unwrap();
        assert!(planned.iter().all(|a| a.status == "skipped"), "no retry: {planned:?}");
        runner::tick(&self.env.state).await;
        assert_eq!(self.state(task).await, before, "the board leaves it alone");
    }

    pub(crate) async fn last_failure(&self, task: &str) -> kwnt::db::autofix::Failure {
        self.env.state.db.failures_of(task).await.unwrap().pop().expect("a failure is recorded")
    }

    async fn bot(&self, name: &str) -> Kwant {
        let new = NewKwant {
            name: name.into(),
            title: "QA".into(),
            persona_prompt: String::new(),
            soul: String::new(),
            avatar_sprite: "s".into(),
            driver_type: "cli".into(),
            preferred_model: "claude".into(),
        };
        self.env.state.db.create_kwant(&SpaceId::default_space(), &new).await.unwrap()
    }

    /// The mission's watching bot reports `task` as not done and restarts it: whether that was
    /// done, and why not.
    pub(crate) async fn watcher_restarts(&self, task: &str) -> (bool, String) {
        let (state, rigel) = (&self.env.state, self.bot("Rigel").await);
        self.person("PUT", &format!("/api/missions/{}/watch", self.mission.id), Some(json!({"kwant_id": rigel.id}))).await;
        let new = NewWatchCheck { mission_id: &self.mission.id, kwant_id: &rigel.id, trigger: "manual", status: "checking", fingerprint: "fp", reason: None, stopped_at: Some(chrono::Utc::now()) };
        let check = state.db.insert_watch_check(&new).await.unwrap();
        watch::open_report(&rigel.id, &check.id, vec![task.to_string()]);
        let turn_id = format!("t-{}", uuid::Uuid::new_v4());
        state.turns.set_turn(ActiveTurn {
            turn_id: turn_id.clone(),
            kwant_id: rigel.id.clone(),
            context_id: rigel.id.clone(),
            thread_id: None,
            state: "running".into(),
            since: chrono::Utc::now(),
            purpose: Some(watch::PURPOSE.into()),
            audit: None,
        });
        let origin = TurnOrigin { channel_id: Some(self.channel.clone()), ..Default::default() };
        let scope = SelfScope { kwant_id: rigel.id.clone(), kwant_name: rigel.name.clone(), origin: Some(origin), turn_id: Some(turn_id.clone()), ..Default::default() };
        let token = mcp_runtime::prepare_turn_with_self(state, &rigel, Some(turn_id), None, Some(scope)).await.unwrap().1;
        let report = json!({
            "check_id": check.id,
            "claims": [{"task_id": task, "checked": "It isn't done.", "verdict": "doesnt_hold"}],
            "actions": [{"kind": "restart", "task_id": task, "reason": "the news isn't out"}],
        });
        let (text, failed) = self.tool(&token, watch::TOOL, report).await;
        assert!(!failed, "{text}");
        assert!(watch::settle(state, &check, watch::take_report(&rigel.id), None, 10).await);
        let v = self.person("GET", &format!("/api/missions/{}/watch/checks", self.mission.id), None).await;
        let checks = v["checks"].as_array().unwrap();
        let action = checks.iter().find(|c| c["id"] == check.id.as_str()).unwrap_or_else(|| panic!("{v}"))["actions"][0].clone();
        (action["applied"] == true, action["why"].as_str().unwrap_or_default().to_string())
    }
}

#[tokio::test]
async fn a_run_whose_lease_ran_out_after_a_send_waits_for_the_person() {
    for autofix in ["off", "suggest", "on"] {
        let b = board(autofix).await;
        let t = b.task(0).await;
        b.sends(&t).await;
        assert_eq!(b.lapses(&t).await, 1);
        let now = b.now(&t).await;
        assert_eq!((now.state.as_str(), now.attempts), ("failed", 1), "AutoFix {autofix}");
        assert!(b.last_failure(&t).await.summary.contains(CHECK), "AutoFix {autofix}");
        b.waits_for_the_check(&t).await;
    }
}

/// The restart itself says nothing new in the chat: nobody waited there for this turn.
#[tokio::test]
async fn a_run_a_restart_cut_off_after_a_send_waits_for_the_person() {
    for autofix in ["off", "on"] {
        let b = board(autofix).await;
        let t = b.task(0).await;
        b.sends(&t).await;
        assert_eq!(routes::interrupt_running_turns(&b.env.state).await, 1);
        assert!(b.env.state.db.list_parked().await.unwrap().is_empty(), "the turn isn't continued");
        let asks = b.env.state.db.list_waiting(None).await.unwrap();
        assert!(asks.iter().all(|i| i.kind.as_deref() != Some(STOPPED)), "nobody is asked in the chat: {asks:?}");
        assert_eq!(b.lapses(&t).await, 1);
        assert_eq!(b.state(&t).await, "failed", "AutoFix {autofix}");
        assert!(b.last_failure(&t).await.summary.contains(CHECK), "AutoFix {autofix}");
        b.waits_for_the_check(&t).await;
    }
}

#[tokio::test]
async fn a_run_that_waited_on_a_card_after_a_send_waits_for_the_person() {
    for autofix in ["off", "on"] {
        let b = board(autofix).await;
        let state = &b.env.state;
        let t = b.task(0).await;
        let turn = b.sends(&t).await;
        let place = QuestionPlace { kwant_id: b.env.a.clone(), channel_id: Some(b.channel.clone()), direct_kwant_id: None, thread_id: None, turn_id: Some(turn.id) };
        let question = state.db.create_question(&place, "Which list?", &[]).await.unwrap();
        listener::refresh_needs_you(state).await;
        runner::after_turn(state, &t, None, chrono::Utc::now()).await;
        assert_eq!(b.state(&t).await, "needs_you", "the card is what it waits for");

        assert!(state.db.close_question(&question.id, "answered", Some("The short one")).await.unwrap());
        listener::refresh_needs_you(state).await;
        assert_eq!(b.state(&t).await, "working", "the person answered");
        assert_eq!(b.lapses(&t).await, 1);
        assert_eq!(b.state(&t).await, "failed", "AutoFix {autofix}");
        b.waits_for_the_check(&t).await;
    }
}

/// The turn ends on its own words, or on an error that doesn't name the step.
#[tokio::test]
async fn a_turn_that_ended_another_way_after_a_send_waits_for_the_person() {
    for (autofix, error) in [("off", None), ("off", Some("Not logged in")), ("on", None), ("on", Some("the connection was reset"))] {
        let b = board(autofix).await;
        let t = b.task(0).await;
        b.sends(&t).await;
        runner::after_turn(&b.env.state, &t, error, chrono::Utc::now()).await;
        assert_eq!(b.state(&t).await, "failed", "AutoFix {autofix}, {error:?}");
        let failure = b.last_failure(&t).await;
        let said = failure.excerpt.unwrap_or_default();
        let (check, why) = (said.find(CHECK), said.find(error.unwrap_or("ended without a review")));
        assert!(check.is_some() && check < why, "what to check, then the reason: {said}");
        b.waits_for_the_check(&t).await;
    }
}

#[tokio::test]
async fn a_task_its_bot_let_go_after_a_send_waits_for_the_person() {
    for autofix in ["off", "suggest", "on"] {
        let b = board(autofix).await;
        let t = b.task(0).await;
        let turn = b.sends(&t).await;
        let (text, failed) = b.update(&turn, json!({"task_id": t, "status": "ready", "reason": "someone else can try"})).await;
        assert!(!failed, "{text}");
        let now = b.now(&t).await;
        assert_eq!((now.state.as_str(), now.attempts), ("failed", 0), "AutoFix {autofix}: {text}");
        assert!(text.contains(BUSY_OUTWARD_FIX), "the bot hears it too: {text}");
        assert!(b.last_failure(&t).await.excerpt.unwrap_or_default().contains("someone else can try"));
        b.waits_for_the_check(&t).await;
    }
}

#[tokio::test]
async fn a_watcher_doesnt_restart_a_task_its_bot_blocked_after_a_send() {
    let b = board("off").await;
    let t = b.task(0).await;
    let turn = b.sends(&t).await;
    let (text, failed) = b.update(&turn, json!({"task_id": t, "status": "blocked", "reason": "the page hangs"})).await;
    assert!(!failed, "{text}");
    assert_eq!(b.state(&t).await, "blocked");
    let (applied, why) = b.watcher_restarts(&t).await;
    assert!(!applied, "sent back after a step that may have gone out");
    assert!(why.contains("check it first"), "{why}");
    assert_eq!(b.state(&t).await, "blocked");
    b.waits_for_the_check(&t).await;
}

/// The hand-in goes on as before; only kwnt's own send-back looks at the step.
#[tokio::test]
async fn a_hand_in_a_check_fails_after_a_send_waits_for_the_person() {
    for autofix in ["off", "on"] {
        let b = board(autofix).await;
        let state = &b.env.state;
        let t = b.task(0).await;
        let turn = b.sends(&t).await;
        let (text, failed) = b.update(&turn, json!({"task_id": t, "status": "review"})).await;
        assert!(!failed, "{text}");
        assert_eq!(b.state(&t).await, "review", "{text}");
        let check = NewCheck { task_id: t.clone(), kind: "command".into(), spec: json!({"command": "exit 1"}), required: true, approved: true, requested_by: "person".into(), approved_by: None };
        let check = state.db.add_check(&check).await.unwrap();
        state.db.finish_check(&check.id, "failed", Some("no news on the page"), "kwant", None).await.unwrap();
        missions::evaluate(state, &t).await;
        assert_eq!(b.state(&t).await, "failed", "AutoFix {autofix}");
        assert!(b.last_failure(&t).await.excerpt.unwrap_or_default().contains("no news on the page"));
        b.waits_for_the_check(&t).await;
    }
}

#[tokio::test]
async fn a_run_over_its_budget_after_a_send_says_to_check_first() {
    let b = board("off").await;
    let t = b.task(100).await;
    let turn = b.sends(&t).await;
    missions::spend(&b.env.state, &b.env.a, &b.channel, Some(&turn.id), turn.started_ms, 500, 0).await;
    assert_eq!(b.state(&t).await, "blocked");
    let failure = b.last_failure(&t).await;
    assert_eq!(failure.class, "budget");
    assert!(failure.summary.contains(CHECK), "{}", failure.summary);
    assert!(failure.excerpt.unwrap_or_default().contains("over budget: 500 of 100 tokens"));
    b.waits_for_the_check(&t).await;
}

#[tokio::test]
async fn the_persons_retry_settles_the_step_and_a_later_failure_is_retried_as_before() {
    for autofix in ["off", "on"] {
        let b = board(autofix).await;
        let t = b.task(0).await;
        b.sends(&t).await;
        b.lapses(&t).await;
        assert_eq!(b.state(&t).await, "failed", "AutoFix {autofix}");
        assert!(b.last_failure(&t).await.summary.contains(CHECK), "AutoFix {autofix}");

        b.person("POST", &format!("/api/tasks/{t}/retry"), None).await;
        assert_eq!(b.state(&t).await, "ready", "AutoFix {autofix}: the person's Retry");
        b.run(&t, false).await;
        assert_eq!(b.lapses(&t).await, 1);
        if autofix == "off" {
            assert_eq!(b.state(&t).await, "ready", "back to the board");
        } else {
            let planned = b.env.state.db.attempts_of(&t).await.unwrap();
            assert!(planned.last().is_some_and(|a| a.status != "skipped"), "a retry is planned: {planned:?}");
        }
    }
}

/// While what the run left can't be read, the task isn't moved; once it can, it goes on.
#[tokio::test]
async fn a_run_whose_step_cant_be_read_stays_where_it_is() {
    let b = board("off").await;
    let db = &b.env.state.db;
    let t = b.task(0).await;
    let turn = b.run(&t, false).await;
    // No text: reading it is an error (a kwnt without the column has nothing to spoil)
    let _ = db.exec_raw_for_test(&format!("UPDATE agent_claims SET browser_step = X'FF' WHERE task_id = '{t}'")).await;
    let (text, failed) = b.update(&turn, json!({"task_id": t, "status": "ready"})).await;
    assert!(failed, "{text}");
    assert_eq!(b.state(&t).await, "working");
    runner::after_turn(&b.env.state, &t, None, chrono::Utc::now()).await;
    assert_eq!(b.state(&t).await, "working");
    assert_eq!(b.lapses(&t).await, 0);
    assert_eq!(b.state(&t).await, "working");

    db.exec_raw_for_test("UPDATE agent_claims SET browser_step = NULL").await.unwrap();
    assert_eq!(b.lapses(&t).await, 1);
    assert_eq!(b.state(&t).await, "ready");
}

/// A database an older kwnt wrote gets the new column when it opens.
#[tokio::test]
async fn a_database_from_an_older_kwnt_gets_the_steps_column() {
    let env = setup().await;
    env.state.db.exec_raw_for_test("ALTER TABLE agent_claims DROP COLUMN browser_step").await.unwrap();
    let db = Database::init(&env.state.config.data_dir).await.unwrap();
    db.exec_raw_for_test("UPDATE agent_claims SET browser_step = NULL").await.unwrap();
}

// Guards: these hold before and after

#[tokio::test]
async fn a_run_that_only_read_and_lost_its_lease_goes_back_to_the_board() {
    let b = board("off").await;
    let t = b.task(0).await;
    let turn = b.run(&t, false).await;
    b.step(&turn, scroll(), true).await;
    assert_eq!(b.lapses(&t).await, 1);
    assert_eq!(b.state(&t).await, "ready");
}

#[tokio::test]
async fn a_send_the_browser_answered_leaves_nothing_behind() {
    let b = board("off").await;
    let t = b.task(0).await;
    let turn = b.run(&t, false).await;
    b.step(&turn, send(), false).await;
    assert_eq!(b.lapses(&t).await, 1);
    assert_eq!(b.state(&t).await, "ready");
}

/// As in a chat: only the turn's last browser step counts.
#[tokio::test]
async fn a_later_step_the_browser_answered_settles_the_send() {
    let b = board("off").await;
    let t = b.task(0).await;
    let turn = b.sends(&t).await;
    b.step(&turn, scroll(), false).await;
    assert_eq!(b.lapses(&t).await, 1);
    assert_eq!(b.state(&t).await, "ready");
}

#[tokio::test]
async fn a_hand_in_after_a_send_isnt_held_up() {
    let b = board("off").await;
    let t = b.task(0).await;
    let turn = b.sends(&t).await;
    let (text, failed) = b.update(&turn, json!({"task_id": t, "status": "review"})).await;
    assert!(!failed, "{text}");
    let shown = b.shown(&t).await;
    assert_eq!(shown["state"], "review", "{shown}");
    assert!(shown["needs_you"].as_array().unwrap().iter().all(|i| i["kind"] != "fix_needed"), "{shown}");
    // The person's own send-back is their decision
    b.person("POST", &format!("/api/tasks/{t}/reject"), Some(json!({"reason": "Send it to the short list"}))).await;
    assert_eq!(b.state(&t).await, "ready");
}

/// A hand-off or a routine run hears about the step its own way.
#[tokio::test]
async fn a_claim_kwnt_holds_for_a_hand_off_reads_as_before() {
    let b = board("off").await;
    let t = b.task(0).await;
    let turn = b.run(&t, true).await;
    b.step(&turn, send(), true).await;
    assert_eq!(b.lapses(&t).await, 1);
    assert_eq!(b.state(&t).await, "ready");
}

/// Only the latest run counts: after the person unblocked the task, a run without such a step is
/// the watching bot's to send back again.
#[tokio::test]
async fn a_watcher_restarts_a_task_a_newer_run_blocked_another_way() {
    let b = board("off").await;
    let t = b.task(0).await;
    let blocked = json!({"task_id": t, "status": "blocked", "reason": "the page hangs"});
    let turn = b.sends(&t).await;
    b.update(&turn, blocked.clone()).await;
    b.person("POST", &format!("/api/tasks/{t}/unblock"), None).await;
    assert_eq!(b.state(&t).await, "ready");
    let turn = b.run(&t, false).await;
    let (text, failed) = b.update(&turn, blocked).await;
    assert!(!failed, "{text}");
    let (applied, why) = b.watcher_restarts(&t).await;
    assert!(applied, "{why}");
    assert_eq!(b.state(&t).await, "ready");
}

// The person's Stop (stopped-task-stays-stopped) while the run's browser step is open

/// How many real turns the board has started for `task`.
pub(crate) fn turns_of(task: &str) -> usize {
    invocations_with(&format!("You hold task {task}")).len()
}

/// The `fix_needed` items the board shows on `task`.
pub(crate) fn fixes(shown: &Value) -> Vec<&Value> {
    shown["needs_you"].as_array().unwrap().iter().filter(|i| i["kind"] == "fix_needed").collect()
}

impl Board {
    /// The board starts a new task of bot A in a real turn; `markers` in its title tell the
    /// stand-in CLI what to do. Returns the task and the turn once the CLI is at work.
    pub(crate) async fn starts(&self, markers: &str) -> (String, Turn) {
        let (env, space) = (&self.env, SpaceId::default_space());
        std::fs::create_dir_all(&self.mission.workspace_path).unwrap();
        env.state.db.set_space_approvals(&space, "off").await.unwrap();
        let task = self.task(0).await;
        let title = format!("UPDATE tasks SET title = 'Send the news {markers}' WHERE id = '{task}'");
        assert_eq!(env.state.db.exec_raw_for_test(&title).await.unwrap(), 1);
        runner::tick(&env.state).await;
        wait_for("the CLI to work on the task", || async { turns_of(&task) == 1 }).await;
        let active = env.state.turns.active_turns().into_iter().find(|t| t.kwant_id == env.a && t.state == "running").expect("bot A's turn runs");
        // The turn's own tools, called from here
        let bot = env.state.db.get_kwant(&env.a).await.unwrap().unwrap();
        let scope = SelfScope {
            kwant_id: env.a.clone(),
            kwant_name: bot.name.clone(),
            origin: Some(TurnOrigin { channel_id: Some(self.channel.clone()), ..Default::default() }),
            turn_id: Some(active.turn_id.clone()),
            sandbox_target: Some(env.a.clone()),
            ..Default::default()
        };
        let token = mcp_runtime::prepare_turn_with_self(&env.state, &bot, Some(active.turn_id.clone()), None, Some(scope)).await.unwrap().1;
        (task, Turn { id: active.turn_id, token, started_ms: active.since.timestamp_millis() })
    }

    /// The person presses Stop on `turn`. `task` ends stopped, as any stopped task does: nothing
    /// is planned or sent, and the board starts nothing in its next `ticks`, 250 ms apart.
    async fn is_stopped(&self, task: &str, turn: &Turn, ticks: usize) {
        let state = &self.env.state;
        let mut events = state.event_sender.subscribe();
        let notifier = kwnt::server::continuity::spawn_notifier(state.clone());
        self.person("POST", "/api/chat/cancel", Some(json!({"turn_id": turn.id}))).await;
        wait_for("the run to end", || async { !runner::is_running(state, &self.mission.id) }).await;
        let mut notified = Vec::new();
        for _ in 0..ticks {
            runner::tick(state).await;
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            while let Ok(event) = events.try_recv() {
                if let kwnt::drivers::events::RuntimeEvent::Notify { kind, body, .. } = event.unscoped() {
                    notified.push(format!("{kind}: {body}"));
                }
            }
        }
        notifier.abort();
        assert_eq!(self.state(task).await, "failed");
        assert_eq!(turns_of(task), 1, "it isn't run again");
        let failures = self.person("GET", &format!("/api/tasks/{task}/failures"), None).await;
        assert_eq!(failures.as_array().unwrap().len(), 1, "{failures}");
        assert_eq!((&failures[0]["class"], &failures[0]["summary"]), (&json!("stopped"), &json!("stopped by the user")), "{failures}");
        let planned = state.db.attempts_of(task).await.unwrap();
        assert!(planned.is_empty(), "no retry is planned or suggested: {planned:?}");
        assert!(notified.is_empty(), "no notification: {notified:?}");
        let lines = state.db.list_messages(&self.channel, 50).await.unwrap();
        assert!(lines.iter().all(|m| !m.text.starts_with("Failed: ")), "no line in the chat: {lines:?}");
    }
}

/// The person knows that they stopped it, not whether the step went out: that is the one thing
/// the task asks. The browser was busy at "Send", or hadn't answered it yet.
#[tokio::test]
async fn a_task_the_person_stopped_after_a_send_says_to_check_it() {
    for (autofix, unanswered) in [("off", false), ("on", false), ("on", true)] {
        let case = format!("AutoFix {autofix}, unanswered {unanswered}");
        let b = board(autofix).await;
        let (t, turn) = if unanswered {
            b.browser.holds_the_click.store(true, Ordering::SeqCst);
            let started = b.starts(&call_tool_marker("browser_act", send())).await;
            wait_for("the click to reach the browser", || async { b.browser.clicked.load(Ordering::SeqCst) }).await;
            started
        } else {
            let started = b.starts(&format!("HANGONCE:stopsend{autofix}:60000")).await;
            b.step(&started.1, send(), true).await;
            started
        };
        // Unanswered: longer than kwnt waits for the browser's answer (15 s)
        b.is_stopped(&t, &turn, if unanswered { 64 } else { 4 }).await;
        let shown = b.shown(&t).await;
        let asked: Vec<&Value> = fixes(&shown).into_iter().map(|i| &i["text"]).collect();
        assert_eq!(asked, [BUSY_OUTWARD_FIX], "{case}: {shown}");
        let (applied, why) = b.watcher_restarts(&t).await;
        assert!(!applied && why.contains("it's finished"), "{case}: only the person starts it again: {why}");
        assert_eq!(b.state(&t).await, "failed", "{case}");

        // Retry: they checked
        b.person("POST", &format!("/api/tasks/{t}/retry"), None).await;
        let shown = b.shown(&t).await;
        assert_eq!(shown["state"], "ready", "{case}: {shown}");
        assert!(fixes(&shown).is_empty(), "{case}: {shown}");
        runner::tick(&b.env.state).await;
        wait_for("the task to run again", || async { turns_of(&t) == 2 }).await;
    }
}

/// A guard, green before the change too: after a step that stays on the page, a Stop asks nothing.
#[tokio::test]
async fn a_task_the_person_stopped_after_a_scroll_asks_nothing() {
    for autofix in ["off", "on"] {
        let b = board(autofix).await;
        let (t, turn) = b.starts(&format!("HANGONCE:stopscroll{autofix}:60000")).await;
        b.step(&turn, scroll(), true).await;
        b.is_stopped(&t, &turn, 4).await;
        let shown = b.shown(&t).await;
        assert!(fixes(&shown).is_empty(), "AutoFix {autofix}: {shown}");
    }
}

// task-retry-asks-first: the person's own Retry and Unblock of such a task show what to check
// first, when the app says it can ask (`?ask_first=1`).

const ASKED: &str = "The last step of “Send the news” may already have gone through. See if it did before you run the task again.";
const ASKED_UNREAD: &str = "Look at the last step of “Send the news”. It may already have gone through. kwant couldn't check that itself just now.";

impl Board {
    /// The person's `action` ("retry", "retry?ask_first=1", "unblock") on `task`.
    async fn presses(&self, task: &str, action: &str) -> (StatusCode, Value) {
        call(&self.env.app, "POST", &format!("/api/tasks/{task}/{action}"), None).await
    }

    /// `action` with `ask_first` gets `question` and moves nothing.
    async fn asks(&self, task: &str, action: &str, question: &str) {
        let before = self.now(task).await;
        let (status, v) = self.presses(task, &format!("{action}?ask_first=1")).await;
        assert_eq!(status, StatusCode::CONFLICT, "{action}: {v}");
        assert_eq!((v["code"].as_str(), v["question"].as_str()), (Some("check_first"), Some(question)), "{action}: {v}");
        assert_eq!(v["error"], format!("Check this first: {question}"), "{action}");
        let now = self.now(task).await;
        assert_eq!((now.state, now.attempts, now.updated_at), (before.state, before.attempts, before.updated_at), "{action}: the task stays as it was");
    }

    /// A task that failed after a send, or that its bot blocked after one.
    async fn after_a_send(&self, ended: &str) -> String {
        let t = self.task(0).await;
        let turn = self.sends(&t).await;
        if ended == "failed" {
            self.lapses(&t).await;
        } else {
            self.blocks(&t, &turn).await;
        }
        assert_eq!(self.state(&t).await, ended);
        t
    }

    async fn blocks(&self, task: &str, turn: &Turn) {
        let (text, failed) = self.update(turn, json!({"task_id": task, "status": "blocked", "reason": "the page hangs"})).await;
        assert!(!failed, "{text}");
    }

    /// A task that failed on its check on its last attempt, with nothing sent.
    async fn fails_its_check(&self) -> String {
        let state = &self.env.state;
        let t = self.task(0).await;
        state.db.exec_raw_for_test(&format!("UPDATE tasks SET attempts = max_attempts - 1 WHERE id = '{t}'")).await.unwrap();
        let turn = self.run(&t, false).await;
        self.update(&turn, json!({"task_id": t, "status": "review"})).await;
        let check = NewCheck { task_id: t.clone(), kind: "command".into(), spec: json!({"command": "exit 1"}), required: true, approved: true, requested_by: "person".into(), approved_by: None };
        let check = state.db.add_check(&check).await.unwrap();
        state.db.finish_check(&check.id, "failed", Some("no news on the page"), "kwant", None).await.unwrap();
        missions::evaluate(state, &t).await;
        assert_eq!(self.state(&t).await, "failed");
        t
    }
}

#[tokio::test]
async fn retry_and_unblock_ask_first_after_a_send_and_the_second_press_goes_through() {
    for (ended, action) in [("failed", "retry"), ("blocked", "unblock"), ("blocked", "retry")] {
        let b = board("off").await;
        let t = b.after_a_send(ended).await;
        b.asks(&t, action, ASKED).await;
        // Not now, and pressed again later: asked again
        b.asks(&t, action, ASKED).await;
        b.waits_for_the_check(&t).await;
        let (status, v) = b.presses(&t, action).await;
        assert_eq!(status, StatusCode::OK, "{ended}, {action}: {v}");
        assert_eq!((v["state"].as_str(), b.state(&t).await.as_str()), (Some("ready"), "ready"), "{ended}, {action}: {v}");
        // Settled: nothing is left to ask about, only a state to refuse
        let (status, v) = b.presses(&t, &format!("{action}?ask_first=1")).await;
        assert_eq!((status, v["code"].as_str()), (StatusCode::CONFLICT, Some("conflict")), "{ended}, {action}: {v}");
    }
}

/// An app that can't ask gets no question.
#[tokio::test]
async fn without_ask_first_retry_and_unblock_go_through_at_once() {
    for (ended, action) in [("failed", "retry"), ("failed", "retry?ask_first=0"), ("blocked", "unblock")] {
        let b = board("off").await;
        let t = b.after_a_send(ended).await;
        let (status, v) = b.presses(&t, action).await;
        assert_eq!((status, v["state"].as_str()), (StatusCode::OK, Some("ready")), "{action}: {v}");
    }
}

/// A guard, green before the change too.
#[tokio::test]
async fn a_task_that_sent_nothing_is_never_asked_about() {
    let b = board("off").await;
    let failed = b.fails_its_check().await;
    let (status, v) = b.presses(&failed, "retry?ask_first=1").await;
    assert_eq!((status, v["state"].as_str()), (StatusCode::OK, Some("ready")), "{v}");

    let blocked = b.task(0).await;
    let turn = b.run(&blocked, false).await;
    b.blocks(&blocked, &turn).await;
    for action in ["retry", "retry?ask_first=1"] {
        let (status, v) = b.presses(&blocked, action).await;
        assert_eq!((status, v["code"].as_str()), (StatusCode::CONFLICT, Some("conflict")), "Retry is not for a task that is just blocked: {v}");
        assert_eq!(b.state(&blocked).await, "blocked");
    }
    let (status, v) = b.presses(&blocked, "unblock?ask_first=1").await;
    assert_eq!((status, v["state"].as_str()), (StatusCode::OK, Some("ready")), "{v}");
}

#[tokio::test]
async fn retry_and_unblock_ask_too_while_the_last_step_cant_be_read() {
    let b = board("off").await;
    let db = &b.env.state.db;
    let failed = b.fails_its_check().await;
    let blocked = b.task(0).await;
    let turn = b.run(&blocked, false).await;
    b.blocks(&blocked, &turn).await;
    // No text: reading it is an error
    db.exec_raw_for_test("UPDATE agent_claims SET browser_step = X'FF'").await.unwrap();
    b.asks(&failed, "retry", ASKED_UNREAD).await;
    b.asks(&blocked, "unblock", ASKED_UNREAD).await;
    // They looked: it goes on, still unread
    let (status, v) = b.presses(&failed, "retry").await;
    assert_eq!((status, v["state"].as_str()), (StatusCode::OK, Some("ready")), "{v}");
    let (status, v) = b.presses(&blocked, "unblock").await;
    assert_eq!((status, v["state"].as_str()), (StatusCode::OK, Some("ready")), "{v}");
}

/// The question isn't the key's answer: the same key asks, then goes through, once.
#[tokio::test]
async fn the_same_idempotency_key_asks_first_and_then_goes_through() {
    let b = board("off").await;
    let t = b.after_a_send("failed").await;
    let press = |query: &'static str| {
        let (app, uri) = (b.env.app.clone(), format!("/api/tasks/{t}/retry{query}"));
        async move { call_with(&app, "POST", &uri, None, &[("idempotency-key", "retry-once")]).await }
    };
    for _ in 0..2 {
        let (status, v) = press("?ask_first=1").await;
        assert_eq!((status, v["code"].as_str()), (StatusCode::CONFLICT, Some("check_first")), "{v}");
        assert_eq!(b.state(&t).await, "failed");
    }
    let (status, v) = press("").await;
    assert_eq!((status, v["state"].as_str()), (StatusCode::OK, Some("ready")), "{v}");
    let (status, again) = press("").await;
    assert_eq!((status, &again), (StatusCode::OK, &v), "the stored answer");
}
