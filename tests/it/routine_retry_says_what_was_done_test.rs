//! routine-retry-knows-what-went-out: AutoFix runs a failed routine again, and the new run's bot
//! reads which attempt it is, why the last one failed and which external calls the earlier runs
//! made, to check before repeating them. Only its turn's message says so, never the chat.

use crate::common::*;
use crate::stuck_routine_says_went_silent_test::{running, runs, with_autofix};
use crate::stuck_work_says_check_first_test::{at_work, silence_check};
use axum::http::StatusCode;
use chrono::Utc;
use kwnt::db::autofix::{NewAttempt, NewFailure};
use kwnt::db::missions::{NewTask, Task};
use kwnt::db::spaces::SpaceId;
use kwnt::server::{missions::autofix, scheduler};
use serde_json::json;
use std::collections::HashSet;

/// How the note starts.
const NOTE: &str = "[AutoFix] This is attempt";
const HAPPENED: &str = "These external calls already happened in earlier attempts; check before repeating them";

/// A made-up external call the bot got a yes for: the tool and what kwnt noted of it.
type Call<'a> = (&'a str, &'a str);

/// Bot A's routine (in `channel`, else in its direct chat), started now. Returns its id.
async fn start(env: &Env, instructions: &str, channel: Option<&str>) -> String {
    let body = json!({"kwant_id": env.a, "name": "Digest", "instructions": instructions, "channel_id": channel,
        "schedule": {"type": "daily", "time": "09:00", "tz": "Europe/Kyiv"}});
    let (s, r) = call(&env.app, "POST", "/api/routines", Some(body)).await;
    assert!(s.is_success(), "{r}");
    let id = r["id"].as_str().unwrap().to_string();
    run_now(env, &id).await;
    id
}

async fn run_now(env: &Env, id: &str) {
    let (s, run) = call(&env.app, "POST", &format!("/api/routines/{id}/run"), None).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{run}");
}

/// The instructions of a run that says nothing until something stops it.
fn hangs(marker: &str) -> String {
    format!("Post it {marker} HANGONCE:{}:20000", marker.to_lowercase())
}

/// The turn of the routine's newest run, at work on `marker`, and that run's task (a retry's is
/// linked to the failed one by then).
async fn at_work_on(env: &Env, routine: &str, marker: &str) -> (String, Task) {
    wait_for("the run's turn", || async { !invocations_with(marker).is_empty() }).await;
    let turn = running(env).await;
    at_work(env, &turn, marker).await;
    let run = env.state.db.list_routine_runs(routine, 1).await.unwrap().remove(0);
    let task = || async { env.state.db.task_by_source("routine", &run.id).await.unwrap() };
    let retry = run.trigger == scheduler::RETRY;
    wait_for("the run's task", || async { task().await.is_some_and(|t| !retry || t.forked_from.is_some()) }).await;
    (turn, task().await.unwrap())
}

/// While the run works on `marker`, its bot makes `calls`; the routine's next run is asked `next`.
async fn makes(env: &Env, routine: &str, marker: &str, calls: &[Call<'_>], next: &str) -> String {
    let (turn, task) = at_work_on(env, routine, marker).await;
    for (tool, summary) in calls {
        env.state.db.log_tool_call(&turn, &env.a, &task.id, tool, "external", summary, "approved", None, None).await.unwrap();
    }
    let (s, r) = call(&env.app, "PATCH", &format!("/api/routines/{routine}"), Some(json!({"instructions": next}))).await;
    assert!(s.is_success(), "{r}");
    turn
}

/// [`makes`], and then the run goes silent and fails.
async fn fails(env: &Env, routine: &str, marker: &str, calls: &[Call<'_>], next: &str) {
    let turn = makes(env, routine, marker, calls, next).await;
    silence_check(env, &turn, &mut HashSet::new()).await;
}

/// What bot A's one turn on `marker` was sent. That turn is then stopped, with AutoFix off so
/// nothing runs after it.
async fn sent(env: &Env, routine: &str, marker: &str) -> String {
    let (turn, _) = at_work_on(env, routine, marker).await;
    env.state.db.set_setting(autofix::SETTING, "off").await.unwrap();
    env.state.turns.stop(&turn);
    let mut all = invocations_with(marker);
    assert_eq!(all.len(), 1, "one turn: {all:#?}");
    all.remove(0)
}

/// No message of the chat has the note.
async fn chat_has_no_note(env: &Env, chat: &str) {
    let chat = messages(env, chat).await;
    assert!(!chat.iter().any(|m| m.text.contains("[AutoFix]") || m.text.contains(HAPPENED)), "{chat:#?}");
}

#[tokio::test]
async fn a_routine_retry_names_the_call_the_dead_run_made() {
    let env = with_autofix().await;
    let first = format!("Post it RRWDONE HANGONCE:rrwdone:8000 {}", late_error_marker(""));
    let id = start(&env, &first, None).await;
    let next = hangs("RRWDNEXT");
    makes(&env, &id, "RRWDONE", &[("mcp__gmail__send", "the weekly report to Ann")], &next).await;
    let sent = sent(&env, &id, "RRWDNEXT").await;
    assert!(sent.contains(&format!("{NOTE} 2 of 3")), "{sent}");
    assert!(sent.contains("The last attempt failed: the bot's turn failed"), "{sent}");
    assert!(sent.contains(&format!("{HAPPENED}:\n- mcp__gmail__send: the weekly report to Ann")), "{sent}");
    assert!(!sent.contains("KWANT_IDEMPOTENCY_KEY"), "{sent}");
    // The chat and the history say what they said before
    let asked: Vec<String> = messages(&env, &env.a).await.into_iter().filter(|m| m.sender_role == "user").map(|m| m.text).collect();
    assert_eq!(asked, [first, next]);
    chat_has_no_note(&env, &env.a).await;
    let history = serde_json::to_string(&env.state.db.list_routine_runs(&id, 50).await.unwrap()).unwrap();
    assert!(!history.contains("[AutoFix]") && !history.contains("weekly report"), "{history}");
}

#[tokio::test]
async fn a_third_attempt_names_the_calls_of_both_earlier_runs_in_order() {
    let env = with_autofix().await;
    let id = start(&env, &hangs("RRWONE"), None).await;
    fails(&env, &id, "RRWONE", &[("mcp__gmail__send", "the report to Ann")], &hangs("RRWTWO")).await;
    fails(&env, &id, "RRWTWO", &[("mcp__slack__post", "the report in #news")], &hangs("RRWTHREE")).await;
    let sent = sent(&env, &id, "RRWTHREE").await;
    assert!(sent.contains(&format!("{NOTE} 3 of 3")), "{sent}");
    let both = "- mcp__gmail__send: the report to Ann\n- mcp__slack__post: the report in #news";
    assert!(sent.contains(&format!("{HAPPENED}:\n{both}")), "{sent}");
}

#[tokio::test]
async fn a_secret_in_an_earlier_call_is_masked_for_the_retry() {
    let env = with_autofix().await;
    let id = start(&env, &hangs("RRWSECRET"), None).await;
    fails(&env, &id, "RRWSECRET", &[("Bash", "login --password hunter2secretpw --go")], &hangs("RRWMASKED")).await;
    let sent = sent(&env, &id, "RRWMASKED").await;
    assert!(sent.contains("- Bash: login --password [redacted] --go"), "{sent}");
    assert!(!sent.contains("hunter2secretpw"), "{sent}");
}

#[tokio::test]
async fn a_routine_retry_names_the_last_twenty_calls() {
    let env = with_autofix().await;
    let id = start(&env, &hangs("RRWMANY"), None).await;
    let notes: Vec<String> = (1..=22).map(|n| format!("row {n:02}")).collect();
    let calls: Vec<Call> = notes.iter().map(|n| ("mcp__sheet__add", n.as_str())).collect();
    fails(&env, &id, "RRWMANY", &calls, &hangs("RRWTWENTY")).await;
    let sent = sent(&env, &id, "RRWTWENTY").await;
    let lines: Vec<&str> = sent.lines().filter(|l| l.starts_with("- mcp__sheet__add")).collect();
    let last: Vec<String> = notes[2..].iter().map(|n| format!("- mcp__sheet__add: {n}")).collect();
    assert_eq!(lines, last, "{sent}");
}

#[tokio::test]
async fn a_routine_retry_says_when_no_calls_are_recorded() {
    let env = with_autofix().await;
    let id = start(&env, &hangs("RRWNONE"), None).await;
    fails(&env, &id, "RRWNONE", &[], &hangs("RRWNOTHING")).await;
    let sent = sent(&env, &id, "RRWNOTHING").await;
    assert!(sent.contains(&format!("{NOTE} 2 of 3")), "{sent}");
    assert!(sent.contains("No external calls are recorded for this task yet."), "{sent}");
}

/// Bot A's routine fails in `chat`, and its retry's reply mentions bot B. Returns what B was sent:
/// the turn whose message has `handed`, the words that hand-off starts with.
async fn hands_on(env: &Env, chat: &str, tag: &str, handed: &str) -> String {
    use base64::Engine;
    let mate = env.state.db.get_kwant(&env.b).await.unwrap().unwrap().name;
    let reply = base64::engine::general_purpose::STANDARD.encode(format!("@{mate} please check the totals."));
    let (first, next) = (format!("{tag}FIRST"), format!("{tag}NEXT"));
    let id = start(env, &hangs(&first), Some(chat)).await;
    fails(env, &id, &first, &[("mcp__gmail__send", "the report to Ann")], &format!("Ask for a check {next} REPLYTEXT:{reply}")).await;
    let to_mate = || invocations_with(&next).into_iter().find(|p| p.contains(handed));
    wait_for("the teammate's turn", || async { to_mate().is_some() }).await;
    let noted = invocations_with(&next).into_iter().filter(|p| p.contains(NOTE)).count();
    assert_eq!(noted, 1, "only the retry's own turn has the note: {:#?}", invocations_with(&next));
    chat_has_no_note(env, chat).await;
    to_mate().unwrap()
}

/// A hand-off's text shows in the chat, so it has the routine's instructions and not the note: in a
/// team's chat, where it is a task of its own, and in any other, where the teammate answers next.
#[tokio::test]
async fn a_teammate_the_retry_hands_on_to_does_not_get_the_note() {
    let env = with_autofix().await;
    let (s, v) = call(&env.app, "POST", "/api/teams", Some(json!({"name": "totals", "lead_kwant_id": env.a, "member_kwants": [env.a, env.b]}))).await;
    assert!(s.is_success(), "{v}");
    let team = env.state.db.team_channel(&SpaceId::default_space(), "totals").await.unwrap().expect("the team's chat");
    let sent = hands_on(&env, &team, "RRWTEAM", "The user asked in the team channel:").await;
    assert!(!sent.contains("[AutoFix]") && !sent.contains(HAPPENED), "{sent}");
    let tasks = env.state.db.list_delegations(Some(&env.a), None, 10).await.unwrap();
    assert!(!tasks.is_empty(), "the team's hand-off is a task");
    assert!(tasks.iter().all(|d| d.task.contains("RRWTEAMNEXT") && !d.task.contains("[AutoFix]")), "{tasks:#?}");

    let env = with_autofix().await;
    let (s, desk) = call(&env.app, "POST", "/api/channels", Some(json!({"name": "desk", "lead_kwant_id": env.a, "member_kwants": [env.b]}))).await;
    assert!(s.is_success(), "{desk}");
    let sent = hands_on(&env, desk["id"].as_str().unwrap(), "RRWDESK", "handed this conversation to you").await;
    assert!(!sent.contains("[AutoFix]") && !sent.contains(HAPPENED), "{sent}");
}

// Guards, green before the change too

/// Only AutoFix's own run has the note: not a first run, nor one the person, the clock or a
/// webhook starts after a run that failed.
#[tokio::test]
async fn a_run_autofix_did_not_start_has_no_note() {
    let env = with_autofix().await;
    env.state.db.set_setting(autofix::SETTING, "off").await.unwrap();
    let id = start(&env, &hangs("RRWFIRST"), None).await;
    fails(&env, &id, "RRWFIRST", &[("mcp__gmail__send", "the report to Ann")], "Post it RRWPLAIN REPLYTAG:rrwplain").await;
    runs(&env, &id, 1).await;
    run_now(&env, &id).await;
    runs(&env, &id, 2).await;
    let past = Utc::now() - chrono::Duration::minutes(1);
    env.state.db.set_routine_schedule_state(&id, Some(past), true, None).await.unwrap();
    assert_eq!(scheduler::tick(&env.state, Utc::now()).await, 1);
    runs(&env, &id, 3).await;
    let (s, hook) = call(&env.app, "POST", &format!("/api/routines/{id}/webhook"), None).await;
    assert!(s.is_success(), "{hook}");
    let secret = [("x-kwant-secret", hook["secret"].as_str().unwrap())];
    let (s, v) = call_with(&env.app, "POST", &format!("/api/hooks/routines/{id}"), Some(json!({"order": 7})), &secret).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{v}");
    let runs = runs(&env, &id, 4).await;
    let how: Vec<&str> = runs.iter().map(|r| r.trigger.as_str()).collect();
    assert_eq!(how, ["manual", "manual", "schedule", "webhook"], "{runs:?}");
    let mut sent = invocations_with("RRWPLAIN");
    assert_eq!(sent.len(), 3, "{sent:#?}");
    sent.extend(invocations_with("RRWFIRST"));
    assert!(!sent.iter().any(|p| p.contains("[AutoFix]") || p.contains(HAPPENED)), "{sent:#?}");
}

/// The note of a task that is retried in place, to the letter.
#[tokio::test]
async fn a_missions_retry_note_reads_as_before() {
    let env = setup().await;
    let db = &env.state.db;
    let new = NewTask {
        title: "Send the report".into(),
        state: "ready".into(),
        owner_kwant_id: Some(env.a.clone()),
        max_attempts: 3,
        source_kind: "person".into(),
        created_by: "person".into(),
        ..Default::default()
    };
    let task = db.create_task(&SpaceId::default_space(), &new).await.unwrap();
    let failure = NewFailure {
        task: &task,
        source: "turn",
        class: "unknown",
        summary: "it broke".into(),
        excerpt: Some("exit code 3".into()),
        diagnostics_path: None,
        checkpoint_id: None,
    };
    let failure = db.insert_failure(&failure).await.unwrap();
    let attempt = NewAttempt {
        task: &task,
        failure_id: &failure.id,
        strategy: "retry_same",
        idempotency_key: "key-1".into(),
        status: "running",
        not_before: None,
        reason: "run it again".into(),
    };
    db.insert_attempt(&attempt).await.unwrap().unwrap();
    let head = "\n\n[AutoFix] This is attempt 1 of 3 (strategy retry_same). The last attempt failed: it broke.\n\
                The error (secrets masked):\nexit code 3\nKWANT_IDEMPOTENCY_KEY=key-1\n";
    let note = autofix::retry_note(&env.state, &task).await.unwrap();
    assert_eq!(note, format!("{head}No external calls are recorded for this task yet."));
    for (tool, summary, decision) in [("mcp__gmail__send", "the report to Ann", "approved"), ("Bash", "rm it", "denied"), ("Bash", "post --token t0k", "approved")] {
        db.log_tool_call("turn-1", &env.a, &task.id, tool, "external", summary, decision, None, None).await.unwrap();
    }
    let note = autofix::retry_note(&env.state, &task).await.unwrap();
    let calls = "These external calls already happened in earlier attempts; check before repeating them, and pass the key where the \
                 service accepts one:\n- mcp__gmail__send: the report to Ann\n- Bash: post --token [redacted]";
    assert_eq!(note, format!("{head}{calls}"));
}
