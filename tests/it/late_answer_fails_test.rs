//! failed-late-answer-starts-nobody: a teammate asked the person something, its hand-off ended, and
//! the turn after the person's late answer fails or is stopped. What waits for that teammate's result
//! doesn't start, and the lead hears both in one turn.

use crate::chat_busy_send_test::CHECK;
use crate::common::*;
use crate::unwatched_busy_send_test::busy_step;
use axum::http::StatusCode;
use kwnt::db::threads::{Delegation, NewDelegation};
use kwnt::server::missions;
use serde_json::json;
use std::time::Duration;

fn asks(question: &str) -> String {
    let ask = json!({"question": question, "choices": ["eu", "us"], "why_you": "irreversible", "checked": "Read the notes."});
    call_tool_marker("ask_user", ask)
}

pub(crate) async fn row(env: &Env, id: &str) -> Delegation {
    env.state.db.get_delegation(id).await.unwrap().unwrap()
}

pub(crate) async fn quiet(env: &Env) {
    wait_for("every turn to end", || async { env.state.turns.active_turns().is_empty() }).await;
}

/// Bot A hands bot B a task that asks the person; the wait runs out, the hand-off ends as completed
/// and A hears so. Returns the hand-off, with nothing of it still running.
pub(crate) async fn asked(env: &Env, tag: &str, title: &str) -> Delegation {
    // No third bot looks at the result, so only this test's turns run
    env.state.db.set_setting("auditor", "off").await.unwrap();
    env.state.questions.set_wait(Duration::from_millis(300));
    let task = format!("Pick a region. {} REPLYTAG:{tag}asked", asks(&format!("Which region for {tag}?")));
    let body = json!({"lead_kwant_id": env.a, "specialist_kwant_id": env.b, "kwant_id": env.a, "task": task, "title": title});
    let (s, d) = call(&env.app, "POST", "/api/delegations", Some(body)).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{d}");
    let told = format!("finished the task you delegated (“{title}”)");
    wait_for("the lead's turn", || async { !invocations_with(&told).is_empty() }).await;
    // Its review turn comes right after it, and between the two no turn is listed: the hand-off's
    // job covers both
    let id = d["id"].as_str().unwrap();
    wait_for("the lead's review to end", || async { !env.state.turns.has_job(id) }).await;
    quiet(env).await;
    let d = row(env, id).await;
    assert_eq!(d.status, "completed");
    d
}

/// A task from the same chat, for bot B too, that starts once `after` has its result.
pub(crate) async fn waits_for(env: &Env, after: &str, task: &str, title: &str) -> String {
    let new = NewDelegation {
        lead_kwant_id: env.a.clone(),
        specialist_kwant_id: env.b.clone(),
        origin_channel_id: None,
        origin_kwant_id: Some(env.a.clone()),
        origin_thread_id: None,
        team_id: None,
        task: task.into(),
        title: title.into(),
        continue_lead: true,
        depth: 1,
        follow_up_at: None,
    };
    let (_, d) = env.state.db.create_delegation(&new).await.unwrap();
    env.state.db.set_delegation_after(&d.id, after).await.unwrap();
    d.id
}

/// The person answers the question open in `d`'s thread, and `d` carries on after it.
pub(crate) async fn answer(env: &Env, d: &Delegation, text: &str) {
    let (_, open) = call(&env.app, "GET", &format!("/api/questions?status=open&context_id={}", d.thread_id), None).await;
    let id = open[0]["id"].as_str().expect("an open question").to_string();
    let (s, v) = call(&env.app, "POST", &format!("/api/questions/{id}/answer"), Some(json!({"text": text}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["resumed"], "new_turn");
}

/// Waits until the task has started and ended, or ended without starting, and no turn runs.
pub(crate) async fn ended(env: &Env, id: &str) -> Delegation {
    wait_for("the waiting task to end", || async { !row(env, id).await.is_open() }).await;
    // The lead's turn comes right after it
    tokio::time::sleep(Duration::from_secs(2)).await;
    quiet(env).await;
    row(env, id).await
}

/// The lead's turns that name this hand-off, after the first one with its question.
pub(crate) fn lead_turns(title: &str) -> Vec<String> {
    let results = invocations_with("Check each result against what the user asked");
    let later = |p: &String| p.contains("got the person's reply") || !p.contains("finished the task you delegated");
    results.into_iter().filter(|p| p.contains(&format!("“{title}”\n")) && later(p)).collect()
}

/// The id of bot B's running turn, once there is one.
pub(crate) async fn running(env: &Env) -> String {
    let turn = || env.state.turns.active_turns().into_iter().find(|t| t.kwant_id == env.b && t.state == "running");
    wait_for("the turn after the answer", || async { turn().is_some() }).await;
    turn().expect("a running turn").turn_id
}

/// The teammate's own runs of the task with `marker` in its brief. Not every call with the marker:
/// once the task has a result, the lead's review and the Swarm Auditor's challenge quote its brief.
pub(crate) fn runs_of(marker: &str) -> Vec<String> {
    invocations_with(marker).into_iter().filter(|p| p.contains("delegated this task to you")).collect()
}

pub(crate) const NOT_STARTED: &str = "not started: it waited for";

#[tokio::test]
async fn a_late_answer_that_ends_on_a_busy_send_starts_nobody() {
    let env = setup().await;
    let d = asked(&env, "lafsend", "Region send").await;
    let next = waits_for(&env, &d.id, "Write it up LAFSENDNEXT", "Send write-up").await;
    answer(&env, &d, "eu HANGONCE:lafsend:2500 REPLYTAG:lafsend").await;
    busy_step(&env, &env.b, &json!({"action": "click", "name": "Send"})).await;
    let next = ended(&env, &next).await;
    assert_eq!(runs_of("LAFSENDNEXT").len(), 0, "the waiting task doesn't start");
    assert_eq!(next.status, "failed");
    assert!(next.error.as_deref().unwrap_or_default().starts_with(NOT_STARTED), "{:?}", next.error);
    let lead = lead_turns("Region send");
    assert_eq!(lead.len(), 1, "the lead hears it in one turn: {lead:#?}");
    assert!(lead[0].contains(CHECK), "what to check: {}", lead[0]);
    assert!(lead[0].contains("“Send write-up”\n") && lead[0].contains(NOT_STARTED), "and what didn't start: {}", lead[0]);
}

#[tokio::test]
async fn a_late_answer_that_fails_ends_a_chain_of_two_in_one_lead_turn() {
    let env = setup().await;
    let d = asked(&env, "lafchain", "Region chain").await;
    let second = waits_for(&env, &d.id, "Write it up LAFCHAINNEXT", "Chain write-up").await;
    let third = waits_for(&env, &second, "Publish it LAFCHAINNEXT", "Chain publish").await;
    answer(&env, &d, "eu HANGONCE:lafchain:2500 REPLYTAG:lafchain").await;
    busy_step(&env, &env.b, &json!({"action": "click", "name": "Send"})).await;
    let third = ended(&env, &third).await;
    assert_eq!(runs_of("LAFCHAINNEXT").len(), 0, "neither starts");
    assert_eq!((row(&env, &second).await.status.as_str(), third.status.as_str()), ("failed", "failed"));
    let lead = lead_turns("Region chain");
    assert_eq!(lead.len(), 1, "the lead hears it in one turn: {lead:#?}");
    assert!(lead[0].contains("“Chain write-up”\n") && lead[0].contains("“Chain publish”\n"), "{}", lead[0]);
}

#[tokio::test]
async fn a_late_answer_that_ends_in_a_provider_error_starts_nobody() {
    let env = setup().await;
    let d = asked(&env, "laferr", "Region error").await;
    let next = waits_for(&env, &d.id, "Write it up LAFERRNEXT", "Error write-up").await;
    answer(&env, &d, "eu ERRRESULT:laferr").await;
    let next = ended(&env, &next).await;
    assert_eq!(runs_of("LAFERRNEXT").len(), 0, "the waiting task doesn't start");
    assert_eq!(next.status, "failed");
    let lead = lead_turns("Region error");
    assert_eq!(lead.len(), 1, "the lead hears it in one turn: {lead:#?}");
    assert!(lead[0].contains("API Error: 400") && lead[0].contains(NOT_STARTED), "{}", lead[0]);
}

#[tokio::test]
async fn a_late_answer_that_fails_is_saved_and_isnt_reviewed_as_a_result() {
    let env = setup().await;
    let (s, v) = call(&env.app, "POST", "/api/settings", Some(json!({"mission_board": true, "auditor": "off"}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    missions::listener::spawn(env.state.clone(), tokio_util::sync::CancellationToken::new());
    let before = asked(&env, "lafrow", "Region row").await;
    let card = || async { env.state.db.task_by_source("delegation", &before.id).await.unwrap().map(|t| t.state).unwrap_or_default() };
    missions::listener::reconcile(&env.state).await;
    assert_eq!(card().await, "needs_you", "it waits for the person's answer");
    answer(&env, &before, "eu ERRRESULT:lafrow").await;
    wait_for("the lead's turn after it", || async { !lead_turns("Region row").is_empty() }).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    quiet(&env).await;
    let now = row(&env, &before.id).await;
    assert_eq!(now.status, "failed");
    assert!(now.error.as_deref().unwrap_or_default().contains("API Error: 400"), "{:?}", now.error);
    assert_eq!(now.ended_at, before.ended_at, "its first end stays");
    assert_eq!(card().await, "failed", "its card says so");
    let reviews = || invocations_with("Review each one now").iter().filter(|p| p.contains("Region row")).count();
    let asked_before = reviews();
    missions::listener::sweep_unreviewed(&env.state, Duration::ZERO).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    quiet(&env).await;
    assert_eq!(reviews(), asked_before, "the lead isn't asked to review it");
}

#[tokio::test]
async fn a_stopped_late_answer_ends_what_waited_without_a_lead_turn() {
    let env = setup().await;
    let d = asked(&env, "lafstop", "Region stop").await;
    let next = waits_for(&env, &d.id, "Write it up LAFSTOPNEXT", "Stop write-up").await;
    answer(&env, &d, "eu HANGONCE:lafstop:8000 REPLYTAG:lafstop").await;
    running(&env).await;
    let (s, v) = call(&env.app, "POST", "/api/chat/cancel", Some(json!({"thread_id": d.thread_id}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    tokio::time::sleep(Duration::from_secs(3)).await;
    quiet(&env).await;
    let next = row(&env, &next).await;
    assert_eq!(next.status, "cancelled", "it doesn't wait for ever");
    assert!(next.error.as_deref().unwrap_or_default().contains("task was stopped"), "{:?}", next.error);
    assert_eq!(row(&env, &d.id).await.status, "cancelled");
    assert_eq!(runs_of("LAFSTOPNEXT").len(), 0, "nor does it start");
    assert_eq!(lead_turns("Region stop").len(), 0, "the lead isn't resumed");
}

/// kwant stopped the turn because it went silent, not the person: that is a failure.
#[tokio::test]
async fn a_late_answer_that_went_silent_is_a_failure_and_starts_nobody() {
    let env = setup().await;
    let d = asked(&env, "lafsilent", "Region silent").await;
    let next = waits_for(&env, &d.id, "Write it up LAFSILENTNEXT", "Silent write-up").await;
    answer(&env, &d, "eu HANGONCE:lafsilent:8000 REPLYTAG:lafsilent").await;
    let turn = running(&env).await;
    assert!(env.state.turns.cancel_lost(&turn) > 0);
    tokio::time::sleep(Duration::from_secs(3)).await;
    quiet(&env).await;
    let next = row(&env, &next).await;
    assert_eq!(next.status, "failed", "it doesn't wait for ever");
    assert_eq!(row(&env, &d.id).await.status, "failed");
    assert_eq!(runs_of("LAFSILENTNEXT").len(), 0, "nor does it start");
    let lead = lead_turns("Region silent");
    assert_eq!(lead.len(), 1, "the lead hears it in one turn: {lead:#?}");
    assert!(lead[0].contains("it got stuck") && lead[0].contains(NOT_STARTED), "{}", lead[0]);
}

// Guards, green before the change too

#[tokio::test]
async fn a_late_answer_that_works_still_starts_what_waited_with_its_result() {
    let env = setup().await;
    let d = asked(&env, "lafgood", "Region good").await;
    let next = waits_for(&env, &d.id, "Write it up LAFGOODNEXT", "Good write-up").await;
    answer(&env, &d, "eu REPLYTAG:lafgood").await;
    let next = ended(&env, &next).await;
    assert_eq!(next.status, "completed", "{:?}", next.error);
    let runs = runs_of("LAFGOODNEXT");
    assert_eq!(runs.len(), 1, "it starts once: {runs:#?}");
    assert!(runs[0].contains("answer lafgood"), "with the result: {}", runs[0]);
    assert_eq!(row(&env, &d.id).await.status, "completed");
}

#[tokio::test]
async fn a_late_answer_that_asks_again_keeps_the_task_waiting() {
    let env = setup().await;
    let d = asked(&env, "lafagain", "Region again").await;
    let next = waits_for(&env, &d.id, "Write it up LAFAGAINNEXT", "Again write-up").await;
    answer(&env, &d, &format!("eu {} REPLYTAG:lafagain", asks("Which zone for lafagain?"))).await;
    wait_for("the lead's turn after it", || async { !lead_turns("Region again").is_empty() }).await;
    quiet(&env).await;
    assert_eq!(row(&env, &next).await.status, "queued", "it still waits");
    assert_eq!(runs_of("LAFAGAINNEXT").len(), 0);
}

/// The first answer's turn asks once more and ends on a busy Send; the turn after the second answer
/// works, so its result is the hand-off's.
#[tokio::test]
async fn a_second_late_answer_that_works_gives_the_lead_its_result() {
    let env = setup().await;
    let d = asked(&env, "laftwice", "Region twice").await;
    answer(&env, &d, &format!("eu HANGONCE:laftwice:2500 {} REPLYTAG:laftwice", asks("Which zone for laftwice?"))).await;
    busy_step(&env, &env.b, &json!({"action": "click", "name": "Send"})).await;
    wait_for("the lead's turn after it", || async { lead_turns("Region twice").len() == 1 }).await;
    quiet(&env).await;
    answer(&env, &d, "eu-1 REPLYTAG:laftwicegood").await;
    wait_for("the lead's second turn", || async { lead_turns("Region twice").len() == 2 }).await;
    quiet(&env).await;
    assert_eq!(row(&env, &d.id).await.status, "completed");
    assert!(lead_turns("Region twice").iter().any(|p| p.contains("answer laftwicegood")), "the result reaches the lead");
}
