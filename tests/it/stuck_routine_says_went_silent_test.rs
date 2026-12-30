//! stuck-routine-says-went-silent: a routine run goes silent until kwant's own silence check stops
//! it. Nobody chose that, so the run says it got stuck, and when its last browser step met a busy
//! browser and may have sent something, it names that step and AutoFix doesn't run it again. A run
//! the person stops says they stopped it, after what to check when it may have sent something.

use crate::common::*;
use crate::stuck_work_says_check_first_test::{at_work, harmless, send, silence_check, STOPPED, STUCK};
use crate::unwatched_busy_send_test::{busy_step, ran_once, says_to_check_first, CHECK};
use axum::http::StatusCode;
use kwnt::db::continuity::RoutineRun;
use kwnt::drivers::events::RuntimeEvent;
use kwnt::server::missions::{autofix, listener};
use serde_json::json;
use std::collections::HashSet;
use std::time::Duration;
use tokio::sync::broadcast::{error::TryRecvError, Receiver};
use tokio_util::sync::CancellationToken;

/// The board's listener runs, as `serve` starts it, so a failed run reaches AutoFix, which is on.
pub(crate) async fn with_autofix() -> Env {
    let env = setup().await;
    env.state.db.set_setting("auditor", "off").await.unwrap();
    assert_eq!(autofix::mode(&env.state).await, "on");
    listener::spawn(env.state.clone(), CancellationToken::new());
    env
}

/// Bot A's routine, started now. Its first run hangs; one after it answers at once. Returns its id.
async fn run_routine(env: &Env, marker: &str) -> String {
    let tag = marker.to_lowercase();
    let body = json!({"kwant_id": env.a, "name": "Digest",
        "instructions": format!("Post it {marker} HANGONCE:{tag}:20000 REPLYTAG:{tag}"),
        "schedule": {"type": "daily", "time": "09:00", "tz": "Europe/Kyiv"}});
    let (s, r) = call(&env.app, "POST", "/api/routines", Some(body)).await;
    assert!(s.is_success(), "{r}");
    let id = r["id"].as_str().unwrap().to_string();
    let (s, run) = call(&env.app, "POST", &format!("/api/routines/{id}/run"), None).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{run}");
    id
}

/// The id of bot A's running turn, once there is one.
pub(crate) async fn running(env: &Env) -> String {
    let turn = || env.state.turns.active_turns().into_iter().find(|t| t.kwant_id == env.a && t.state == "running");
    wait_for("the routine's turn", || async { turn().is_some() }).await;
    turn().expect("a running turn").turn_id
}

/// The routine's runs, oldest first, once `n` have ended and no other started for a while.
pub(crate) async fn runs(env: &Env, routine: &str, n: usize) -> Vec<RoutineRun> {
    let all = || async { env.state.db.list_routine_runs(routine, 50).await.unwrap() };
    let done = || async {
        let runs = all().await;
        runs.len() >= n && runs.iter().all(|r| r.status != "running") && env.state.turns.active_turns().is_empty()
    };
    wait_for("the runs to end", done).await;
    // A retry follows its failure at once
    tokio::time::sleep(Duration::from_secs(3)).await;
    wait_for("the runs to end", done).await;
    let mut runs = all().await;
    runs.reverse();
    runs
}

/// The text of each notification that a routine failed.
pub(crate) fn told(mut rx: Receiver<RuntimeEvent>) -> Vec<String> {
    let mut told = Vec::new();
    loop {
        match rx.try_recv() {
            Ok(event) => match event.unscoped().clone() {
                RuntimeEvent::Notify { kind, body, .. } if kind == "routine_failed" => told.push(body),
                _ => {}
            },
            Err(TryRecvError::Lagged(_)) => {}
            Err(_) => return told,
        }
    }
}

#[tokio::test]
async fn a_stuck_routine_after_a_busy_send_says_to_check_it_and_is_not_run_again() {
    let env = with_autofix().await;
    let rx = env.state.event_sender.subscribe();
    let id = run_routine(&env, "SRSSEND").await;
    let turn = busy_step(&env, &env.a, &send()).await;
    at_work(&env, &turn, "SRSSEND").await;
    silence_check(&env, &turn, &mut HashSet::new()).await;
    let runs = runs(&env, &id, 1).await;
    assert_eq!(runs.len(), 1, "AutoFix starts nothing: {runs:?}");
    let error = runs[0].error.clone().unwrap_or_default();
    assert_eq!(runs[0].status, "error", "{error}");
    says_to_check_first(&error, STUCK);
    assert!(error.contains("`browser_act`") && !error.contains(STOPPED), "{error}");
    ran_once(&env, "SRSSEND").await;
    let told = told(rx);
    assert_eq!(told.len(), 1, "one notice: {told:?}");
    assert!(told[0].contains("may have sent, posted or paid") && !told[0].contains("retried"), "{}", told[0]);
}

#[tokio::test]
async fn a_stuck_routine_says_it_got_stuck() {
    let env = setup().await;
    let rx = env.state.event_sender.subscribe();
    let id = run_routine(&env, "SRSPLAIN").await;
    let turn = running(&env).await;
    at_work(&env, &turn, "SRSPLAIN").await;
    silence_check(&env, &turn, &mut HashSet::new()).await;
    let runs = runs(&env, &id, 1).await;
    let error = format!("the bot's turn failed: {STUCK}");
    assert_eq!((runs[0].status.as_str(), runs[0].error.as_deref()), ("error", Some(error.as_str())));
    let told = told(rx);
    assert_eq!(told.len(), 1, "one notice: {told:?}");
    assert!(told[0].contains(STUCK) && !told[0].contains(STOPPED), "{}", told[0]);
}

/// A step that can't reach outside leaves nothing to check.
#[tokio::test]
async fn a_stuck_routine_after_a_harmless_busy_step_says_it_got_stuck() {
    let env = setup().await;
    let id = run_routine(&env, "SRSREAD").await;
    let turn = busy_step(&env, &env.a, &harmless()).await;
    at_work(&env, &turn, "SRSREAD").await;
    silence_check(&env, &turn, &mut HashSet::new()).await;
    let runs = runs(&env, &id, 1).await;
    let error = format!("the bot's turn failed: {STUCK}");
    assert_eq!((runs[0].status.as_str(), runs[0].error.as_deref()), ("error", Some(error.as_str())));
    ran_once(&env, "SRSREAD").await;
}

// Guards, green before the change too

/// Nothing is left open, so AutoFix runs it again, as after any other failure.
#[tokio::test]
async fn a_stuck_routine_with_nothing_to_check_is_still_run_again() {
    let env = with_autofix().await;
    let id = run_routine(&env, "SRSAGAIN").await;
    let turn = running(&env).await;
    at_work(&env, &turn, "SRSAGAIN").await;
    silence_check(&env, &turn, &mut HashSet::new()).await;
    let runs = runs(&env, &id, 2).await;
    let how: Vec<_> = runs.iter().map(|r| (r.trigger.as_str(), r.status.as_str())).collect();
    assert_eq!(how, [("manual", "error"), ("retry", "ok")], "{runs:?}");
}

/// The person presses Stop on the running turn.
async fn stop(env: &Env, turn: &str) {
    let (s, v) = call(&env.app, "POST", "/api/chat/cancel", Some(json!({"turn_id": turn}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
}

/// What the person's Stop found open in the run's browser.
#[derive(Clone, Copy, PartialEq)]
enum Open {
    Nothing,
    /// A send the busy browser may have made
    Send,
}

/// It ended as the person's choice. Only a send left open is there to check, and only the run says
/// so, never the chat.
async fn ended_as_stopped(env: &Env, routine: &str, open: Open) {
    let runs = runs(env, routine, 1).await;
    let error = runs[0].error.as_deref().unwrap_or_default();
    assert_eq!(runs[0].status, "error", "{error}");
    if open == Open::Send {
        says_to_check_first(error, STOPPED);
        assert!(error.contains("`browser_act`") && error.ends_with(&format!(": {STOPPED}")), "{error}");
        assert!(!error.contains(STUCK), "the person's Stop is the reason: {error}");
    } else {
        assert_eq!(error, STOPPED);
    }
    let chat = messages(env, &env.a).await;
    assert!(!chat.iter().any(|m| m.text.contains(CHECK)), "{chat:#?}");
}

#[tokio::test]
async fn a_routine_the_person_stops_after_a_busy_send_ends_as_stopped() {
    let env = setup().await;
    let id = run_routine(&env, "SRSSTOP").await;
    let turn = busy_step(&env, &env.a, &send()).await;
    at_work(&env, &turn, "SRSSTOP").await;
    stop(&env, &turn).await;
    ended_as_stopped(&env, &id, Open::Send).await;
}

#[tokio::test]
async fn a_routine_the_person_stops_ends_as_stopped() {
    let env = setup().await;
    let id = run_routine(&env, "SRSENDPLAIN").await;
    let turn = running(&env).await;
    at_work(&env, &turn, "SRSENDPLAIN").await;
    stop(&env, &turn).await;
    ended_as_stopped(&env, &id, Open::Nothing).await;
}

/// Both stop it: the person's Stop wins.
#[tokio::test]
async fn a_stuck_routine_the_person_stops_too_ends_as_stopped() {
    let env = setup().await;
    let id = run_routine(&env, "SRSBOTH").await;
    let turn = busy_step(&env, &env.a, &send()).await;
    at_work(&env, &turn, "SRSBOTH").await;
    // Nothing runs between the two, so the turn meets both
    assert_eq!((env.state.turns.cancel_lost(&turn), env.state.turns.stop(&turn)), (1, 1));
    ended_as_stopped(&env, &id, Open::Send).await;
}

// quick-stop-after-the-silence-check: the person's Stop right after the silence check is theirs

/// With AutoFix on: the silence check stops `turn` and the person presses Stop right after. The
/// routine's one run ends as stopped, nothing runs it again, and nothing tells or asks them.
async fn stays_stopped(env: &Env, rx: Receiver<RuntimeEvent>, routine: &str, turn: &str, marker: &str, open: Open) {
    at_work(env, turn, marker).await;
    // Nothing runs between the two, so the turn meets both
    assert_eq!((env.state.turns.cancel_lost(turn), env.state.turns.stop(turn)), (1, 1));
    let all = runs(env, routine, 1).await;
    assert_eq!(all.len(), 1, "AutoFix starts nothing: {all:?}");
    ended_as_stopped(env, routine, open).await;
    ran_once(env, marker).await;
    let told = told(rx);
    assert!(told.is_empty(), "no notice: {told:?}");
    let (s, away) = call(&env.app, "GET", "/api/away", None).await;
    assert_eq!((s, &away["failed"]), (StatusCode::OK, &json!([])), "nothing needs them: {away}");
    // The silence check leaves its own line in the chat, so there is no second one
    let chat = messages(env, &env.a).await;
    assert!(!chat.iter().any(|m| m.meta.as_deref().is_some_and(|x| x.contains("stopped_by_person"))), "{chat:#?}");
}

#[tokio::test]
async fn a_stuck_routine_stopped_right_after_a_busy_send_is_not_run_again() {
    let env = with_autofix().await;
    let rx = env.state.event_sender.subscribe();
    let id = run_routine(&env, "SRSQUICKSEND").await;
    let turn = busy_step(&env, &env.a, &send()).await;
    stays_stopped(&env, rx, &id, &turn, "SRSQUICKSEND", Open::Send).await;
}

#[tokio::test]
async fn a_stuck_routine_stopped_right_after_with_nothing_open_is_not_run_again() {
    let env = with_autofix().await;
    let rx = env.state.event_sender.subscribe();
    let id = run_routine(&env, "SRSQUICKPLAIN").await;
    let turn = running(&env).await;
    stays_stopped(&env, rx, &id, &turn, "SRSQUICKPLAIN", Open::Nothing).await;
}
