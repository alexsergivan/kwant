//! AutoFix starts a failed routine again only when every step of the run just read something. After
//! any other step, or with a card still open, it runs once, and the person hears once what to do.

use crate::common::*;
use crate::stuck_routine_says_went_silent_test::{running, runs, told, with_autofix};
use crate::stuck_work_says_check_first_test::STOPPED;
use axum::http::StatusCode;
use kwnt::db::continuity::RoutineRun;
use kwnt::db::spaces::SpaceId;
use kwnt::server::missions::listener;
use kwnt::server::run_again::{check_first, CHECK_FIRST};
use kwnt::server::spend_stop;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;

const DIED: &str = "its model stopped without an answer";

/// Claude's lines for one step, and how it ended.
pub(crate) fn step(id: &str, tool: &str, input: Value, failed: Option<&str>) -> [Value; 2] {
    [
        json!({"type": "assistant", "message": {"id": format!("msg_{id}"), "content": [{"type": "tool_use", "id": id, "name": tool, "input": input}]}}),
        json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": id, "is_error": failed.is_some(), "content": failed.unwrap_or("done")}]}}),
    ]
}

/// A step that isn't known to only read.
pub(crate) fn script(id: &str) -> [Value; 2] {
    step(id, "Bash", json!({"command": "./report.sh"}), None)
}

/// A search, a look at the bot's folder and a lookup of a connected app.
fn reads(tag: &str) -> Vec<Value> {
    [
        step(&format!("{tag}1"), "WebSearch", json!({"query": "news"}), None),
        step(&format!("{tag}2"), "Bash", json!({"command": "ls && git status 2>/dev/null"}), None),
        step(&format!("{tag}3"), "mcp__mail__list_messages", json!({}), None),
    ]
    .concat()
}

/// Bot A's routine, started now, in `channel` or in its direct chat. Returns its id.
pub(crate) async fn start_in(env: &Env, instructions: &str, channel: Option<&str>) -> String {
    let body = json!({"kwant_id": env.a, "name": "Digest", "instructions": instructions, "channel_id": channel,
        "schedule": {"type": "daily", "time": "09:00", "tz": "Europe/Kyiv"}});
    let (s, r) = call(&env.app, "POST", "/api/routines", Some(body)).await;
    assert!(s.is_success(), "{r}");
    let id = r["id"].as_str().unwrap().to_string();
    let (s, run) = call(&env.app, "POST", &format!("/api/routines/{id}/run"), None).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{run}");
    id
}

async fn start(env: &Env, instructions: &str) -> String {
    start_in(env, instructions, None).await
}

pub(crate) fn statuses(runs: &[RoutineRun]) -> Vec<&str> {
    runs.iter().map(|r| r.status.as_str()).collect()
}

/// The routine's rows in Needs you, by `GET /api/away`.
async fn needs_you(env: &Env, run: &str) -> Vec<Value> {
    let (s, away) = call(&env.app, "GET", "/api/away?since=2000-01-01T00:00:00Z", None).await;
    assert!(s.is_success(), "{away}");
    away["failed"].as_array().into_iter().flatten().filter(|i| i["id"] == run).cloned().collect()
}

#[tokio::test]
async fn a_run_whose_model_died_after_a_script_ran_says_what_to_check() {
    let env = with_autofix().await;
    let rx = env.state.event_sender.subscribe();
    let steps = stream_lines_marker(&script("rasdied"));
    let id = start(&env, &format!("Write the digest RASDIED {steps} {}", late_error_marker(""))).await;
    let runs = runs(&env, &id, 1).await;
    assert_eq!(statuses(&runs), ["error"], "{runs:?}");
    let error = runs[0].error.clone().unwrap_or_default();
    assert!(error.starts_with(CHECK_FIRST) && error.ends_with(&format!("{DIED}.")), "{error}");
    let told = told(rx);
    assert_eq!(told.len(), 1, "one notice: {told:?}");
    assert!(told[0].starts_with(CHECK_FIRST) && told[0].ends_with(&format!("{DIED}.")), "{}", told[0]);
    let rows = needs_you(&env, &runs[0].id).await;
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert!(rows[0]["summary"].as_str().unwrap_or_default().starts_with(CHECK_FIRST), "{rows:?}");
}

/// A guard, green before the change too.
#[tokio::test]
async fn a_run_whose_model_died_after_reading_is_run_again_twice() {
    let env = with_autofix().await;
    let rx = env.state.event_sender.subscribe();
    let steps = stream_lines_marker(&reads("rasread"));
    let id = start(&env, &format!("Write the digest RASREAD {steps} {}", late_error_marker(""))).await;
    let runs = runs(&env, &id, 3).await;
    assert_eq!(statuses(&runs), ["error"; 3], "{runs:?}");
    assert!(runs.iter().all(|r| r.error.as_deref().is_some_and(|e| !e.contains(CHECK_FIRST))), "{runs:?}");
    let told = told(rx);
    assert_eq!(told.len(), 1, "one notice: {told:?}");
    assert!(told[0].ends_with("It was retried twice."), "{}", told[0]);
}

/// The run keeps its own error: the bot's reply, which Needs you shows, says how far it came.
#[tokio::test]
async fn a_run_left_incomplete_by_a_script_says_what_to_check() {
    let env = with_autofix().await;
    let rx = env.state.event_sender.subscribe();
    let failed = "exit 7: the report wasn't there";
    let steps = stream_lines_marker(&step("rasinc", "Bash", json!({"command": "./report.sh"}), Some(failed)));
    let id = start(&env, &format!("Write the digest RASINC {steps} REPLYTAG:rasinc")).await;
    let runs = runs(&env, &id, 1).await;
    assert_eq!(statuses(&runs), ["incomplete"], "{runs:?}");
    assert_eq!(runs[0].error.as_deref(), Some(failed));
    let told = told(rx);
    assert_eq!(told, [format!("{}.", check_first(Some(failed)))]);
}

/// A guard, green before the change too.
#[tokio::test]
async fn a_run_left_incomplete_by_a_page_that_failed_is_run_again() {
    let env = with_autofix().await;
    let steps = stream_lines_marker(&step("raspage", "WebFetch", json!({"url": "https://example.com/"}), Some("the page didn't load")));
    let id = start(&env, &format!("Write the digest RASPAGE {steps} REPLYTAG:raspage")).await;
    let runs = runs(&env, &id, 2).await;
    assert_eq!(statuses(&runs), ["incomplete", "ok"], "{runs:?}");
}

#[tokio::test]
async fn a_run_that_handed_work_on_in_its_reply_is_not_started_again() {
    use base64::Engine;
    let env = with_autofix().await;
    let (s, desk) = call(&env.app, "POST", "/api/channels", Some(json!({"name": "desk", "lead_kwant_id": env.a, "member_kwants": [env.b]}))).await;
    assert!(s.is_success(), "{desk}");
    let mate = env.state.db.get_kwant(&env.b).await.unwrap().unwrap().name;
    let reply = base64::engine::general_purpose::STANDARD.encode(format!("@{mate} please check the totals."));
    let steps = stream_lines_marker(&step("rashand", "WebFetch", json!({"url": "https://example.com/"}), Some("the page didn't load")));
    let id = start_in(&env, &format!("Ask for a check RASHAND {steps} REPLYTEXT:{reply}"), desk["id"].as_str()).await;
    let runs = runs(&env, &id, 1).await;
    assert_eq!(statuses(&runs), ["incomplete"], "{runs:?}");
}

/// The bot asks for a yes nobody gives in time, then its model dies: the card still waits, and so
/// does the run.
#[tokio::test]
async fn a_run_that_ended_with_a_card_open_waits_for_the_person() {
    let env = with_autofix().await;
    env.state.db.set_space_approvals(&SpaceId::default_space(), "ask").await.unwrap();
    env.state.approval_wait_ms.store(400, Ordering::Relaxed);
    let ask = call_tool_marker("bash", json!({"command": "touch RASCARD_MARK", "description": "make the file"}));
    let id = start(&env, &format!("Write the digest RASCARD {ask} ASKFIRST ASKAS:Bash {}", end_error_marker(""))).await;
    let runs = runs(&env, &id, 1).await;
    assert_eq!(statuses(&runs), ["needs_you"], "{runs:?}");
    assert_eq!(runs[0].error.as_deref(), Some(kwnt::server::scheduler::NEEDS_YOU_ERROR));
    let open = env.state.db.list_approvals(&SpaceId::default_space(), Some("waiting"), Some(&env.a)).await.unwrap();
    assert_eq!(open.len(), 1, "one card, still open");
}

/// kwant went away in the middle of a run.
#[tokio::test]
async fn a_run_cut_off_by_a_restart_goes_by_the_same_rule() {
    let env = with_autofix().await;
    for (marker, acted) in [("RASCUTREAD", false), ("RASCUTDID", true)] {
        let body = json!({"kwant_id": env.a, "name": marker, "instructions": format!("Write it {marker} REPLYTAG:{}", marker.to_lowercase()),
            "schedule": {"type": "daily", "time": "09:00", "tz": "Europe/Kyiv"}});
        let (s, r) = call(&env.app, "POST", "/api/routines", Some(body)).await;
        assert!(s.is_success(), "{r}");
        let id = r["id"].as_str().unwrap();
        let run = env.state.db.start_routine_run(id, "schedule", "running", None).await.unwrap();
        listener::on_routine_run(&env.state, id, &run.id, "running").await;
        if acted {
            env.state.db.note_run_acted(&run.id, "turn-1 Bash").await.unwrap();
        }
        assert_eq!(env.state.db.fail_interrupted_runs().await.unwrap(), 1);
        listener::reconcile(&env.state).await;
        let runs = runs(&env, id, if acted { 1 } else { 2 }).await;
        let error = runs[0].error.clone().unwrap_or_default();
        if acted {
            assert_eq!((statuses(&runs), error), (vec!["error"], check_first(Some("kwant stopped during the run"))));
        } else {
            assert_eq!((statuses(&runs), error.as_str()), (vec!["error", "ok"], "kwant stopped during the run"));
        }
    }
}

// A turn that ends in an engine's error is a failed run

const OVERLOADED: &str = "API Error: 529 Overloaded. This is a server-side issue, usually temporary — try again in a moment.";
/// An error kwant doesn't know, so AutoFix doesn't wait before it runs the routine again.
const EARLY: &str = "API Error: the model stopped early";

/// The bot's failed lines in its direct chat.
async fn failed_lines(env: &Env) -> Vec<String> {
    let all = messages(env, &env.a).await;
    all.into_iter().filter(|m| m.meta.as_deref().is_some_and(|x| x.contains("\"turn_failed\""))).map(|m| m.text).collect()
}

#[tokio::test]
async fn an_overloaded_model_fails_the_run_and_the_next_one_is_planned() {
    let env = with_autofix().await;
    let rx = env.state.event_sender.subscribe();
    let id = start(&env, &format!("Write the digest RASBUSY {}", late_error_marker(OVERLOADED))).await;
    let runs = runs(&env, &id, 1).await;
    assert_eq!(statuses(&runs), ["error"], "{runs:?}");
    assert_eq!(runs[0].error, Some(format!("the bot's turn failed: {OVERLOADED}")));
    let task = env.state.db.task_by_source("routine", &runs[0].id).await.unwrap().expect("the run's task");
    let next = env.state.db.attempts_of(&task.id).await.unwrap();
    let next: Vec<_> = next.iter().map(|a| (a.strategy.as_str(), a.status.as_str())).collect();
    assert_eq!(next, [("wait_and_retry", "scheduled")], "it runs again in a minute");
    let told = told(rx);
    assert!(told.is_empty(), "no notice while it will run again: {told:?}");
    let lines = failed_lines(&env).await;
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains(OVERLOADED), "{lines:?}");
}

#[tokio::test]
async fn an_engines_error_after_reading_is_run_again_and_can_end_well() {
    let env = with_autofix().await;
    let first = format!("Write the digest RASEARLY {} HANGONCE:rasearly:2000 {}", stream_lines_marker(&reads("rasearly")), late_error_once_marker(EARLY));
    let id = start(&env, &first).await;
    wait_for("the first run's turn", || async { !invocations_with("RASEARLY").is_empty() }).await;
    let next = json!({"instructions": "Write the digest RASWELL REPLYTAG:raswell"});
    let (s, r) = call(&env.app, "PATCH", &format!("/api/routines/{id}"), Some(next)).await;
    assert!(s.is_success(), "{r}");
    let runs = runs(&env, &id, 2).await;
    assert_eq!(statuses(&runs), ["error", "ok"], "{runs:?}");
    assert_eq!(runs[1].trigger, "retry");
    // The run that worked isn't told to build on the error
    let sent = invocations_with("RASWELL");
    assert_eq!(sent.len(), 1, "{sent:#?}");
    assert!(!sent[0].contains("This routine last ran"), "{}", sent[0]);
}

#[tokio::test]
async fn an_engines_error_after_a_script_ran_says_what_to_check() {
    let env = with_autofix().await;
    let rx = env.state.event_sender.subscribe();
    let steps = stream_lines_marker(&script("raserr"));
    let id = start(&env, &format!("Write the digest RASERR {steps} {}", late_error_marker(OVERLOADED))).await;
    let runs = runs(&env, &id, 1).await;
    assert_eq!(statuses(&runs), ["error"], "{runs:?}");
    assert_eq!(runs[0].error, Some(check_first(Some(&format!("the bot's turn failed: {OVERLOADED}")))));
    let task = env.state.db.task_by_source("routine", &runs[0].id).await.unwrap().expect("the run's task");
    let next = env.state.db.attempts_of(&task.id).await.unwrap();
    assert!(next.iter().all(|a| a.status == "skipped"), "nothing is planned: {next:?}");
    let told = told(rx);
    assert_eq!(told.len(), 1, "one notice: {told:?}");
    assert!(told[0].starts_with(CHECK_FIRST) && told[0].contains("529 Overloaded"), "{}", told[0]);
}

#[tokio::test]
async fn an_engines_error_with_a_card_open_waits_for_the_person() {
    let env = with_autofix().await;
    env.state.db.set_space_approvals(&SpaceId::default_space(), "ask").await.unwrap();
    env.state.approval_wait_ms.store(400, Ordering::Relaxed);
    let ask = call_tool_marker("bash", json!({"command": "touch RASASK_MARK", "description": "make the file"}));
    let id = start(&env, &format!("Write the digest RASASK {ask} ASKFIRST ASKAS:Bash {}", end_error_marker(EARLY))).await;
    let runs = runs(&env, &id, 1).await;
    assert_eq!(statuses(&runs), ["needs_you"], "{runs:?}");
    let lines = failed_lines(&env).await;
    assert_eq!(lines.len(), 1, "the chat says why it stopped: {lines:?}");
}

/// The first half ran out of model calls; its one continuation ends in an error.
#[tokio::test]
async fn a_continuation_that_ends_in_an_error_fails_the_run() {
    let env = with_autofix().await;
    env.state.db.set_setting(kwnt::server::missions::autofix::SETTING, "off").await.unwrap();
    let id = start(&env, "Write the digest RASCONT CAPFAILS:rascont").await;
    let runs = runs(&env, &id, 1).await;
    assert_eq!(statuses(&runs), ["error"], "{runs:?}");
    assert_eq!(runs[0].error, Some(format!("the bot's turn failed: {EARLY}")));
    let all = messages(&env, &env.a).await;
    assert!(all.iter().any(|m| m.text.contains("partial rascont")), "the first half stays in the chat: {all:#?}");
}

// The one continuation after the model-call limit, ended by something else than an engine's error

/// The start of kwant's prompt for that continuation.
const OUT_OF_CALLS: &str = "[kwnt: your last turn stopped at the limit of model calls";

/// How often the engine was asked to continue the turn with `marker`.
fn continued(marker: &str) -> usize {
    invocations_with(marker).iter().filter(|p| p.contains(OUT_OF_CALLS)).count()
}

/// The first half, as it stands in bot A's chat.
async fn first_half_stays(env: &Env, tag: &str) {
    let all = messages(env, &env.a).await;
    assert!(all.iter().any(|m| m.text.contains(&format!("partial {tag}"))), "the first half stays in the chat: {all:#?}");
}

/// The engine returned no error of its own, it just died: the run has only half its work all the same.
#[tokio::test]
async fn a_continuation_whose_model_died_fails_the_run() {
    let env = with_autofix().await;
    env.state.db.set_setting(kwnt::server::missions::autofix::SETTING, "off").await.unwrap();
    let id = start(&env, "Write the digest RASHALF CAPDIES:rashalf").await;
    let runs = runs(&env, &id, 1).await;
    assert_eq!(statuses(&runs), ["error"], "{runs:?}");
    assert!(runs[0].error.as_deref().is_some_and(|e| e.contains(DIED)), "{runs:?}");
    assert_eq!(continued("RASHALF"), 1);
    first_half_stays(&env, "rashalf").await;
}

/// Today's spending stop comes down while the first half is written: the continuation never runs,
/// and that is no failure of the run.
#[tokio::test]
async fn a_continuation_held_by_the_spending_stop_does_not_fail_the_run() {
    let env = with_autofix().await;
    let rx = env.state.event_sender.subscribe();
    let id = start(&env, "Write the digest RASHELD SLEEPONCE:rasheld:2500 CAPPED:rasheld").await;
    wait_for("the engine to be asked", || async { !invocations_with("RASHELD").is_empty() }).await;
    env.state.db.set_setting(spend_stop::SETTING_TOKENS, "1000").await.unwrap();
    spend_stop::book(&env.state, 1000, None).await;
    assert!(spend_stop::status(&env.state).await.stopped);
    let runs = runs(&env, &id, 1).await;
    assert_eq!(statuses(&runs), ["ok"], "{runs:?}");
    assert!(runs[0].error.is_none(), "{runs:?}");
    assert_eq!(continued("RASHELD"), 0, "the stop held it");
    first_half_stays(&env, "rasheld").await;
    assert!(told(rx).is_empty(), "no notice that it failed");
}

/// The person's Stop ends the run as their choice: no notice, nothing in Needs you, no second run.
#[tokio::test]
async fn a_continuation_the_person_stops_ends_the_run_as_stopped() {
    let env = with_autofix().await;
    let rx = env.state.event_sender.subscribe();
    let id = start(&env, "Write the digest RASSTOP CAPHANGS:rasstop").await;
    wait_for("the continuation", || async { continued("RASSTOP") == 1 }).await;
    let turn = running(&env).await;
    let (s, v) = call(&env.app, "POST", "/api/chat/cancel", Some(json!({"turn_id": turn}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let runs = runs(&env, &id, 1).await;
    assert_eq!(statuses(&runs), ["error"], "{runs:?}");
    assert_eq!(runs[0].error.as_deref(), Some(STOPPED));
    first_half_stays(&env, "rasstop").await;
    assert!(told(rx).is_empty(), "no notice that it failed");
    assert!(needs_you(&env, &runs[0].id).await.is_empty());
}

#[tokio::test]
async fn with_autofix_off_an_engines_error_is_told_once_and_needs_you() {
    let env = with_autofix().await;
    env.state.db.set_setting(kwnt::server::missions::autofix::SETTING, "off").await.unwrap();
    let rx = env.state.event_sender.subscribe();
    let id = start(&env, &format!("Write the digest RASOFF {}", late_error_marker(OVERLOADED))).await;
    let runs = runs(&env, &id, 1).await;
    assert_eq!(statuses(&runs), ["error"], "{runs:?}");
    let told = told(rx);
    assert_eq!(told.len(), 1, "one notice: {told:?}");
    assert!(told[0].contains("529 Overloaded") && !told[0].contains("retried"), "{}", told[0]);
    assert_eq!(needs_you(&env, &runs[0].id).await.len(), 1);
}

/// A guard, green before the change too.
#[tokio::test]
async fn a_run_that_ran_a_script_and_answered_is_ok() {
    let env = with_autofix().await;
    let steps = stream_lines_marker(&script("rasok"));
    let id = start(&env, &format!("Write the digest RASOK {steps} REPLYTAG:rasok")).await;
    let runs = runs(&env, &id, 1).await;
    assert_eq!(statuses(&runs), ["ok"], "{runs:?}");
    assert!(runs[0].error.is_none(), "{runs:?}");
}
