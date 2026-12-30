//! kwant starts a failed task of the board again by itself only when its run just read, or changed
//! files in the task's own folder. After any other step it runs once and waits for the person, whatever
//! AutoFix is set to and however the run ended.

use crate::common::*;
use crate::lost_browser_answer_test::token_of_running;
use crate::restart_browser_step_test::browser_tool;
use crate::routine_runs_again_when_safe_test::{script, start_in, step};
use crate::task_after_a_send_test::{board, fixes, turns_of, Board};
use crate::unwatched_busy_send_test::{busy_step, harmless};
use axum::http::StatusCode;
use kwnt::server::busy_retry;
use kwnt::server::missions::{listener, runner};
use kwnt::server::routes;
use kwnt::server::run_again::CHECK_FIRST;
use kwnt::server::turns::ActiveTurn;
use serde_json::{json, Value};
use std::time::Duration;

const OVERLOADED: &str = "API Error: 529 Overloaded";

/// How a run ends: an overloaded model, an error nobody knows, or a reply with nothing handed in.
fn endings() -> [(&'static str, String); 3] {
    [("529", late_error_marker(OVERLOADED)), ("unknown", late_error_marker("the parrot left")), ("stall", "REPLYTAG:brsend".into())]
}

/// Runs a new task whose turn takes `steps` and then ends by `ending`, until its first turn is over.
async fn ran(b: &Board, tag: &str, steps: &[Value], ending: &str) -> String {
    let (task, _) = b.starts(&format!("{} HANGONCE:{tag}:1500 {ending}", stream_lines_marker(steps))).await;
    wait_for("the run to end", || async { !b.env.state.db.failures_of(&task).await.unwrap().is_empty() }).await;
    task
}

/// The person is told to check first, `task` stays in `state`, and it ran once.
async fn waits(b: &Board, task: &str, state: &str, what: &str) {
    wait_for("the runner to be done", || async { !runner::is_running(&b.env.state, &b.mission.id) }).await;
    assert_eq!(b.state(task).await, state, "{what}");
    let shown = b.shown(task).await;
    let asked: Vec<&Value> = fixes(&shown).into_iter().map(|i| &i["text"]).collect();
    assert_eq!(asked, [CHECK_FIRST], "{what}: {shown}");
    let planned = b.env.state.db.attempts_of(task).await.unwrap();
    assert!(planned.iter().all(|a| a.status == "skipped"), "{what}: no retry: {planned:?}");
    runner::tick(&b.env.state).await;
    assert_eq!((b.state(task).await.as_str(), turns_of(task)), (state, 1), "{what}: it ran once");
}

/// A script's step, noted with the task's latest run as a turn that is still going notes it.
async fn acts(b: &Board, task: &str) {
    let note = format!("UPDATE agent_claims SET acted = 't Bash' WHERE task_id = '{task}'");
    // A kwant without the column has nowhere to note it
    let _ = b.env.state.db.exec_raw_for_test(&note).await;
}

#[tokio::test]
async fn a_board_task_that_ran_a_script_runs_once_however_it_failed() {
    for (how, ending) in endings() {
        for mode in ["off", "on"] {
            let (b, what) = (board(mode).await, format!("{how}, AutoFix {mode}"));
            let tag = format!("brs{how}{mode}");
            let task = ran(&b, &tag, &script(&tag), &ending).await;
            waits(&b, &task, "failed", &what).await;
            let failure = b.last_failure(&task).await;
            assert!(how != "529" || failure.summary.contains("529"), "{what}: it says why: {failure:?}");
        }
    }
}

#[tokio::test]
async fn a_board_task_that_wrote_outside_its_folder_runs_once() {
    let b = board("on").await;
    let elsewhere = b.env.tmp.path().join("elsewhere.md");
    let steps = step("brsout", "Write", json!({"file_path": elsewhere, "content": "x"}), None);
    let task = ran(&b, "brsout", &steps, &late_error_marker(OVERLOADED)).await;
    waits(&b, &task, "failed", "a file outside").await;
}

#[tokio::test]
async fn a_board_task_that_ran_a_script_on_its_last_attempt_says_what_to_check() {
    let b = board("on").await;
    let (task, _) = b.starts(&format!("{} HANGONCE:brslast:2500 {}", stream_lines_marker(&script("brslast")), late_error_marker(OVERLOADED))).await;
    assert_eq!(b.env.state.db.exec_raw_for_test(&format!("UPDATE tasks SET max_attempts = 1 WHERE id = '{task}'")).await.unwrap(), 1);
    wait_for("the run to end", || async { !b.env.state.db.failures_of(&task).await.unwrap().is_empty() }).await;
    waits(&b, &task, "blocked", "the last attempt").await;
    let reason = b.shown(&task).await["blocked_reason"].as_str().unwrap_or_default().to_string();
    assert!(reason.starts_with(CHECK_FIRST) && reason.contains("529"), "{reason}");
}

/// kwant restarts in the middle of the run: nothing continues it, and its lease runs out.
#[tokio::test]
async fn a_board_task_a_restart_cut_off_after_a_script_waits_for_the_person() {
    for mode in ["off", "on"] {
        let b = board(mode).await;
        let steps = stream_lines_marker(&script(&format!("brsrestart{mode}")));
        let (task, turn) = b.starts(&format!("{steps} HANGONCE:brsrestart{mode}:60000")).await;
        let seen = || async { b.env.state.db.running_turn(&turn.id).await.unwrap().and_then(|t| t.steps).is_some_and(|s| s.contains("report.sh")) };
        wait_for("the script's step", seen).await;
        // Its note follows that at once
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(routes::interrupt_running_turns(&b.env.state).await, 1);
        assert_eq!(b.lapses(&task).await, 1);
        assert_eq!(b.state(&task).await, "failed", "AutoFix {mode}");
        let shown = b.shown(&task).await;
        assert_eq!(fixes(&shown).len(), 1, "AutoFix {mode}: {shown}");
        assert_eq!(fixes(&shown)[0]["text"], CHECK_FIRST, "AutoFix {mode}: {shown}");
        let planned = b.env.state.db.attempts_of(&task).await.unwrap();
        assert!(planned.iter().all(|a| a.status == "skipped"), "AutoFix {mode}: no retry: {planned:?}");
    }
}

#[tokio::test]
async fn a_board_task_its_bot_let_go_after_a_script_waits_for_the_person() {
    let b = board("off").await;
    let task = b.task(0).await;
    let turn = b.run(&task, false).await;
    acts(&b, &task).await;
    let (text, failed) = b.update(&turn, json!({"task_id": task, "status": "ready", "reason": "someone else can try"})).await;
    assert!(!failed && text.contains(CHECK_FIRST), "the bot hears it: {text}");
    assert_eq!(b.state(&task).await, "failed");
}

#[tokio::test]
async fn a_watcher_doesnt_restart_a_board_task_its_bot_blocked_after_a_script() {
    let b = board("off").await;
    let task = b.task(0).await;
    let turn = b.run(&task, false).await;
    acts(&b, &task).await;
    b.update(&turn, json!({"task_id": task, "status": "blocked", "reason": "the page hangs"})).await;
    let (applied, why) = b.watcher_restarts(&task).await;
    assert!(!applied && why.contains("check it first"), "{why}");
    assert_eq!(b.state(&task).await, "blocked");
    assert!(fixes(&b.shown(&task).await).is_empty(), "nothing failed, so the bot's own reason is what it says");
}

/// The lease ran out while the turn was still going, and only then the turn ran its script.
#[tokio::test]
async fn a_script_after_the_lease_ran_out_still_stops_the_next_run() {
    let b = board("off").await;
    let task = b.task(0).await;
    b.run(&task, false).await;
    assert_eq!(b.lapses(&task).await, 1);
    assert_eq!(b.state(&task).await, "ready");
    acts(&b, &task).await;
    runner::tick(&b.env.state).await;
    assert_eq!((b.state(&task).await.as_str(), turns_of(&task)), ("blocked", 0), "the board doesn't start it");
    assert_eq!(fixes(&b.shown(&task).await)[0]["text"], CHECK_FIRST);

    // With AutoFix on, its retry waits for that turn to end
    let b = board("on").await;
    let task = b.task(0).await;
    let turn = format!("t-{}", uuid::Uuid::new_v4());
    b.run(&task, false).await;
    b.env.state.turns.set_turn(ActiveTurn {
        turn_id: turn.clone(),
        kwant_id: b.env.a.clone(),
        context_id: b.channel.clone(),
        thread_id: None,
        state: "running".into(),
        since: chrono::Utc::now(),
        purpose: Some(runner::PURPOSE.into()),
        audit: None,
    });
    assert_eq!(b.lapses(&task).await, 1);
    assert_eq!(b.env.state.db.attempts_of(&task).await.unwrap()[0].status, "scheduled");
    acts(&b, &task).await;
    b.env.state.turns.end_turn(&turn);
    wait_for("the retry to be decided", || async { b.env.state.db.attempts_of(&task).await.unwrap()[0].status != "scheduled" }).await;
    assert_eq!(b.env.state.db.attempts_of(&task).await.unwrap()[0].status, "skipped");
    assert_eq!(b.state(&task).await, "failed");
}

#[tokio::test]
async fn the_persons_retry_asks_first_and_then_settles_what_the_run_did() {
    let b = board("off").await;
    let task = b.task(0).await;
    b.run(&task, false).await;
    acts(&b, &task).await;
    b.lapses(&task).await;
    let (status, v) = call(&b.env.app, "POST", &format!("/api/tasks/{task}/retry?ask_first=1"), None).await;
    assert_eq!((status, v["code"].as_str()), (StatusCode::CONFLICT, Some("check_first")), "{v}");
    assert_eq!(b.state(&task).await, "failed", "asking moves nothing");
    b.person("POST", &format!("/api/tasks/{task}/retry"), None).await;
    let shown = b.shown(&task).await;
    assert_eq!(shown["state"], "ready");
    assert!(fixes(&shown).is_empty(), "{shown}");
    // The next run only read: it goes back to the board as before
    b.run(&task, false).await;
    assert_eq!(b.lapses(&task).await, 1);
    assert_eq!(b.state(&task).await, "ready");
}

/// In the turn of a hand-off or a routine bot A takes a task of the board, runs a script and then
/// meets an overloaded model. That turn isn't the board's, so only the task's lease ends the run.
async fn takes_a_task_along(how: &str) {
    let b = board("off").await;
    let (env, tag) = (&b.env, format!("brstake{how}"));
    // The board follows hand-offs and routines on the event bus, as the scheduler starts it in kwnt
    listener::spawn(env.state.clone(), tokio_util::sync::CancellationToken::new());
    let prompt = format!("Do the board's task HANGONCE:{tag}:10000 {} {}", late_lines_marker(&script(&tag)), late_error_marker(OVERLOADED));
    if how == "routine" {
        start_in(env, &prompt, None).await;
    } else {
        let body = json!({"lead_kwant_id": env.b, "specialist_kwant_id": env.a, "kwant_id": env.b, "task": prompt, "title": "The news", "continue_lead": false});
        let (status, v) = call(&env.app, "POST", "/api/delegations", Some(body)).await;
        assert_eq!(status, StatusCode::ACCEPTED, "{v}");
    }
    let token = token_of_running(env, &env.a).await;
    let held = || async { env.state.db.claims_of(&env.a).await.unwrap().iter().any(|c| c.system) };
    wait_for("kwant's own claim for the turn", held).await;
    let task = b.task(0).await;
    let (text, failed) = browser_tool(env.app.clone(), token, "task_claim", json!({"task_id": task})).await;
    assert!(!failed, "{text}");
    wait_for("the turn to end", || async { env.state.turns.active_turns().is_empty() }).await;
    assert_eq!(b.state(&task).await, "working", "{how}: its lease still runs");
    assert_eq!(b.lapses(&task).await, 1);
    assert_eq!(b.state(&task).await, "failed", "{how}");
    let shown = b.shown(&task).await;
    let asked: Vec<&Value> = fixes(&shown).into_iter().map(|i| &i["text"]).collect();
    assert_eq!(asked, [CHECK_FIRST], "{how}: {shown}");
    runner::tick(&env.state).await;
    assert_eq!((b.state(&task).await.as_str(), turns_of(&task)), ("failed", 0), "{how}: the board doesn't start it");
}

#[tokio::test]
async fn a_board_task_taken_in_a_hand_off_that_ran_a_script_waits_for_the_person() {
    takes_a_task_along("handoff").await;
}

#[tokio::test]
async fn a_board_task_taken_in_a_routine_that_ran_a_script_waits_for_the_person() {
    takes_a_task_along("routine").await;
}

/// The next try finds the report where this one left it.
#[tokio::test]
async fn a_board_task_that_wrote_its_report_and_then_met_a_busy_browser_is_tried_again() {
    let b = board("off").await;
    busy_retry::quick_cooldown_in(&b.channel, Duration::from_millis(300));
    let report = std::path::Path::new(&b.mission.workspace_path).join("report.md");
    let write = step("brsbusy1", "Write", json!({"file_path": report, "content": "x"}), None);
    let look = step("brsbusy2", "mcp__kwnt_tools__browser_act", harmless(), Some("the browser is busy"));
    let (task, _) = b.starts(&format!("{} HANGONCE:brsbusy:2500 REPLYTAG:brsbusy", stream_lines_marker(&[write, look].concat()))).await;
    busy_step(&b.env, &b.env.a, &harmless()).await;
    wait_for("the run to end", || async { !runner::is_running(&b.env.state, &b.mission.id) }).await;
    assert_eq!(turns_of(&task), 2, "the turn, then one retry that got through");
}

// Guards: these hold before and after

#[tokio::test]
async fn a_board_task_that_read_or_wrote_in_its_folder_is_still_tried_again() {
    for kind in ["read", "write"] {
        let b = board("on").await;
        let report = std::path::Path::new(&b.mission.workspace_path).join("report.md");
        let steps = |tag: &str| match kind {
            "read" => step(tag, "Bash", json!({"command": "ls && git status 2>/dev/null"}), None),
            // Longer than what a step shows of its input
            _ => step(tag, "Write", json!({"file_path": report, "content": "x".repeat(5_000)}), None),
        };
        let task = ran(&b, &format!("brg{kind}"), &steps(&format!("brg{kind}")), &late_error_marker(OVERLOADED)).await;
        let retry = || async { b.env.state.db.attempts_of(&task).await.unwrap().last().map(|a| (a.status.clone(), a.strategy.clone())) };
        wait_for("AutoFix to decide", || async { retry().await.is_some() }).await;
        assert_eq!(retry().await, Some(("scheduled".into(), "wait_and_retry".into())), "{kind}, then a 529");
        assert!(fixes(&b.shown(&task).await).is_empty(), "{kind}");

        let tag = format!("brh{kind}");
        let b2 = board("on").await;
        let task = ran(&b2, &tag, &step(&tag, "WebSearch", json!({"query": "news"}), None), "REPLYTAG:brhend").await;
        wait_for("it to run again", || async { turns_of(&task) == 2 }).await;
    }
}

/// The project's everyday commands, in the folder the bot works in.
#[tokio::test]
async fn a_board_task_that_tested_and_committed_is_still_tried_again() {
    let b = board("on").await;
    // With no folder of its own the mission works in its bot's
    let set = format!("UPDATE missions SET workspace_path = '' WHERE id = '{}'", b.mission.id);
    assert_eq!(b.env.state.db.exec_raw_for_test(&set).await.unwrap(), 1);
    let steps = step("brgwork", "Bash", json!({"command": "cargo test 2>&1 | tail -5 && git add -A && git commit -m done"}), None);
    let task = ran(&b, "brgwork", &steps, &late_error_marker(OVERLOADED)).await;
    let status = || async { b.env.state.db.attempts_of(&task).await.unwrap().last().map(|a| a.status.clone()) };
    wait_for("AutoFix to decide", || async { status().await.is_some() }).await;
    assert_eq!(status().await.as_deref(), Some("scheduled"));
    assert!(fixes(&b.shown(&task).await).is_empty());
}

/// A check that fails sends a handed-in task back as before, whatever its run did.
#[tokio::test]
async fn a_hand_in_a_check_fails_after_a_script_is_still_retried() {
    use kwnt::db::missions::NewCheck;
    let b = board("off").await;
    let task = b.task(0).await;
    let turn = b.run(&task, false).await;
    acts(&b, &task).await;
    b.update(&turn, json!({"task_id": task, "status": "review"})).await;
    let check = NewCheck { task_id: task.clone(), kind: "command".into(), spec: json!({"command": "exit 1"}), required: true, approved: true, requested_by: "person".into(), approved_by: None };
    let check = b.env.state.db.add_check(&check).await.unwrap();
    b.env.state.db.finish_check(&check.id, "failed", Some("no news on the page"), "kwant", None).await.unwrap();
    kwnt::server::missions::evaluate(&b.env.state, &task).await;
    assert_eq!(b.state(&task).await, "ready");
}

/// The person decides for themselves: a retry they ask AutoFix for runs.
#[tokio::test]
async fn a_retry_the_person_asks_autofix_for_runs_after_a_script() {
    let b = board("suggest").await;
    let task = b.task(0).await;
    b.run(&task, false).await;
    acts(&b, &task).await;
    b.lapses(&task).await;
    b.person("POST", &format!("/api/tasks/{task}/autofix"), None).await;
    assert_ne!(b.state(&task).await, "failed");
}
