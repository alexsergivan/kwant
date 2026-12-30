//! late-answer-waits-for-the-limit: a teammate asked the person something, its hand-off ended, and
//! the turn after the person's late answer can't run yet: a usage limit, or the bot's monthly budget.
//! The hand-off is open again until its one retry, which has the answer, is over.

use crate::common::*;
use axum::http::StatusCode;
use kwnt::db::parked::ParkedTurn;
use kwnt::db::threads::{Delegation, NewDelegation};
use kwnt::server::{missions, parked};
use serde_json::json;
use std::time::Duration;

async fn row(env: &Env, id: &str) -> Delegation {
    env.state.db.get_delegation(id).await.unwrap().unwrap()
}

async fn quiet(env: &Env) {
    wait_for("every turn to end", || async { env.state.turns.active_turns().is_empty() }).await;
}

/// Bot A hands bot B a task that asks the person; the wait runs out, the hand-off ends as completed
/// and A hears so, once. Returns the hand-off, with nothing of it still running.
async fn asked(env: &Env, tag: &str, title: &str) -> Delegation {
    // No third bot looks at the result, so only this test's turns meet the limit
    let (s, v) = call(&env.app, "POST", "/api/settings", Some(json!({"auditor": "off"}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    env.state.questions.set_wait(Duration::from_millis(300));
    let question = format!("Which region for {tag}?");
    let ask = call_tool_marker(
        "ask_user",
        json!({"question": question, "choices": ["eu", "us"], "why_you": "irreversible", "checked": "Read the notes."}),
    );
    let task = format!("Pick a region. {ask} REPLYTAG:{tag}asked");
    let body = json!({"lead_kwant_id": env.a, "specialist_kwant_id": env.b, "kwant_id": env.a, "task": task, "title": title});
    let (s, d) = call(&env.app, "POST", "/api/delegations", Some(body)).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{d}");
    wait_for("the lead's turn", || async { heard(title) == 1 }).await;
    // Its review turn comes right after it
    tokio::time::sleep(Duration::from_secs(2)).await;
    quiet(env).await;
    let d = row(env, d["id"].as_str().unwrap()).await;
    assert_eq!(d.status, "completed");
    d
}

/// A task from the same chat, for bot B too, that starts once `after` has its result.
async fn waits_for(env: &Env, after: &str, task: &str, title: &str) -> String {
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

/// The person answers the question open in `d`'s thread. Returns `d` once the turn after it is over.
async fn answered(env: &Env, d: &Delegation, text: &str) -> Delegation {
    let (_, open) = call(&env.app, "GET", &format!("/api/questions?status=open&context_id={}", d.thread_id), None).await;
    let id = open[0]["id"].as_str().expect("an open question").to_string();
    let (s, v) = call(&env.app, "POST", &format!("/api/questions/{id}/answer"), Some(json!({"text": text}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["resumed"], "new_turn");
    wait_for("the turn after the answer to wait", || async { !waiting(env, d).await.is_empty() }).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    quiet(env).await;
    row(env, &d.id).await
}

/// The retries waiting in `d`'s thread.
async fn waiting(env: &Env, d: &Delegation) -> Vec<ParkedTurn> {
    let all = env.state.db.list_parked().await.unwrap();
    all.into_iter().filter(|p| p.status == "pending" && p.thread_id.as_deref() == Some(d.thread_id.as_str())).collect()
}

/// Waits until the limit is over, and runs what is due then. Returns how many it started.
async fn reset(env: &Env) -> usize {
    let at = env.state.db.list_parked().await.unwrap().iter().map(|p| p.retry_at).max().expect("something waited");
    tokio::time::sleep((at - chrono::Utc::now()).to_std().unwrap_or_default() + Duration::from_millis(1200)).await;
    run_due(env).await
}

async fn run_due(env: &Env) -> usize {
    parked::run_due(&env.state, chrono::Utc::now() + chrono::Duration::seconds(30)).await
}

/// Waits until the task has ended, started or not, and no turn runs.
async fn ended(env: &Env, id: &str) -> Delegation {
    wait_for("the task to end", || async { !row(env, id).await.is_open() }).await;
    // The lead's turn comes right after it
    tokio::time::sleep(Duration::from_secs(2)).await;
    quiet(env).await;
    row(env, id).await
}

/// How many turns the lead got with this hand-off's result.
fn heard(title: &str) -> usize {
    let results = invocations_with("Check each result against what the user asked");
    results.iter().filter(|p| p.contains(&format!("“{title}”\n"))).count()
}

/// The lines in the lead's chat that contain `text` and name this hand-off.
async fn lines(env: &Env, title: &str, text: &str) -> usize {
    messages(env, &env.a).await.iter().filter(|m| m.text.contains(text) && m.text.contains(&format!("“{title}”"))).count()
}

#[tokio::test]
async fn a_late_answer_at_a_usage_limit_keeps_its_hand_off_open() {
    let env = setup().await;
    let d = asked(&env, "lawopen", "Region open").await;
    let next = waits_for(&env, &d.id, "Write it up LAWOPENNEXT", "Open write-up").await;
    let now = answered(&env, &d, "eu QUOTAONCE:lawopen REPLYTAG:lawopen").await;
    assert_eq!(now.status, "running", "it waits for the reset, {:?}", now.error);
    assert!(now.retry_at.is_some() && now.ended_at.is_none() && now.error.is_none());
    assert_eq!(now.result_message_id, None, "the first result isn't the result of what comes");
    assert_eq!(waiting(&env, &d).await[0].delegation_id.as_deref(), Some(d.id.as_str()), "the retry is the hand-off's");
    assert_eq!(row(&env, &next).await.status, "queued", "what waits for it still waits");
    assert_eq!(lines(&env, "Region open", "hit a usage limit").await, 1, "the chat says so");
    assert_eq!(lines(&env, "Region open", "will retry this once").await, 1, "and when it goes on");
    assert_eq!(lines(&env, "Region open", "Couldn't finish").await, 0);
    // Not told, and not waiting to be told once the limit is over
    assert_eq!(heard("Region open"), 1);
    assert_eq!(env.state.db.list_parked().await.unwrap().len(), 1, "no turn of the lead waits");
}

#[tokio::test]
async fn a_late_answer_goes_on_once_with_the_answer_when_the_limit_resets() {
    let env = setup().await;
    let d = asked(&env, "lawgo", "Region go").await;
    let next = waits_for(&env, &d.id, "Write it up LAWGONEXT", "Go write-up").await;
    let now = answered(&env, &d, "eu QUOTAONCE:lawgo REPLYTAG:lawgo").await;
    assert_eq!(now.status, "running", "{:?}", now.error);
    assert_eq!(reset(&env).await, 1);
    let next = ended(&env, &next).await;
    let retries = invocations_with("kwnt is retrying your last turn");
    let retries: Vec<_> = retries.iter().filter(|p| p.contains("QUOTAONCE:lawgo")).collect();
    assert_eq!(retries.len(), 1, "one retry, with the person's answer");
    assert!(!retries[0].contains("[late answer]"), "{}", retries[0]);
    let done = row(&env, &d.id).await;
    assert_eq!(done.status, "completed", "{:?}", done.error);
    assert!(done.result_message_id.is_some() && done.result_message_id != d.result_message_id, "its own result");
    // Only the task's own turn: the turns that review its result quote its text too
    let runs = invocations_with("Task: Go write-up\n\nWrite it up LAWGONEXT");
    assert_eq!(runs.len(), 1, "what waited starts once");
    assert!(runs[0].contains("answer lawgo"), "with the new result: {}", runs[0]);
    assert_eq!(next.status, "completed", "{:?}", next.error);
    assert_eq!(heard("Region go"), 2, "the lead hears it once more, with what waited");
    assert_eq!(heard("Go write-up"), 1);
    assert_eq!(run_due(&env).await, 0, "and never again");
}

#[tokio::test]
async fn a_late_answer_that_waits_survives_a_restart() {
    let env = setup().await;
    let d = asked(&env, "lawboot", "Region boot").await;
    let next = waits_for(&env, &d.id, "Write it up LAWBOOTNEXT", "Boot write-up").await;
    let now = answered(&env, &d, "eu QUOTAONCE:lawboot REPLYTAG:lawboot").await;
    assert_eq!(now.status, "running", "{:?}", now.error);
    // What kwnt does with open hand-offs when it starts
    let (again, cut) = env.state.db.restart_open_delegations().await.unwrap();
    assert!(!again.iter().chain(&cut).any(|r| r.id == d.id), "left to its retry");
    assert_eq!(row(&env, &next).await.status, "queued", "what waits for it doesn't start early");
    assert_eq!(reset(&env).await, 1);
    let next = ended(&env, &next).await;
    assert_eq!(row(&env, &d.id).await.status, "completed");
    assert_eq!(next.status, "completed", "{:?}", next.error);
    let runs = invocations_with("QUOTAONCE:lawboot").into_iter().filter(|p| p.contains("kwnt is retrying your last turn")).count();
    assert_eq!(runs, 1, "it runs once, with the answer");
}

#[tokio::test]
async fn a_late_answer_whose_retry_fails_starts_nobody() {
    let env = setup().await;
    let d = asked(&env, "lawfail", "Region fail").await;
    let next = waits_for(&env, &d.id, "Write it up LAWFAILNEXT", "Fail write-up").await;
    // Another chat uses the account up, so the turn after the answer waits before it starts
    send_direct(&env, &env.a, "hello QUOTAONCE:lawfailout QUOTARESET:12 REPLYTAG:lawfailout", json!({})).await;
    wait_reply(&env, &env.a, "I'll answer then").await;
    let now = answered(&env, &d, "eu ERRRESULT:lawfail").await;
    assert_eq!(now.status, "running", "{:?}", now.error);
    assert_eq!(reset(&env).await, 2, "the other chat's turn and this one");
    let next = ended(&env, &next).await;
    let done = row(&env, &d.id).await;
    assert_eq!(done.status, "failed");
    assert!(done.error.as_deref().unwrap_or_default().contains("API Error: 400"), "{:?}", done.error);
    assert_eq!(next.status, "failed");
    assert!(next.error.as_deref().unwrap_or_default().starts_with("not started: it waited for"), "{:?}", next.error);
    assert_eq!(heard("Region fail"), 2, "the lead hears it in one turn");
    assert_eq!(heard("Fail write-up"), 1, "with what didn't start");
}

#[tokio::test]
async fn a_late_answer_that_hits_the_limit_twice_fails() {
    let env = setup().await;
    let d = asked(&env, "lawtwice", "Region twice over").await;
    let next = waits_for(&env, &d.id, "Write it up LAWTWICENEXT", "Twice write-up").await;
    let now = answered(&env, &d, "eu QUOTAALWAYS lawtwice").await;
    assert_eq!(now.status, "running", "{:?}", now.error);
    assert_eq!(reset(&env).await, 1);
    let next = ended(&env, &next).await;
    assert_eq!(row(&env, &d.id).await.status, "failed");
    assert_eq!(next.status, "failed", "what waited doesn't wait for ever");
    assert!(waiting(&env, &d).await.is_empty(), "it never waits twice");
}

#[tokio::test]
async fn a_late_answer_stopped_while_it_waits_never_runs() {
    let env = setup().await;
    let d = asked(&env, "lawstop", "Region halt").await;
    let next = waits_for(&env, &d.id, "Write it up LAWSTOPNEXT", "Halt write-up").await;
    let now = answered(&env, &d, "eu QUOTAONCE:lawstop REPLYTAG:lawstop").await;
    assert_eq!(now.status, "running", "{:?}", now.error);
    let (s, v) = call(&env.app, "POST", &format!("/api/delegations/{}/cancel", d.id), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(waiting(&env, &d).await.is_empty(), "nothing waits any more");
    assert_eq!(reset(&env).await, 0, "nothing runs when the limit resets");
    let next = ended(&env, &next).await;
    assert_eq!(row(&env, &d.id).await.status, "cancelled");
    assert_eq!(next.status, "cancelled", "{:?}", next.error);
    assert_eq!(invocations_with("LAWSTOPNEXT").len(), 0, "it never started");
    assert_eq!(heard("Region halt"), 1, "the lead isn't resumed");
}

/// The bot is paused at its monthly budget when the answer comes.
#[tokio::test]
async fn a_late_answer_waits_for_the_bots_budget_too() {
    let env = setup().await;
    let d = asked(&env, "lawbudget", "Region budget").await;
    let next = waits_for(&env, &d.id, "Write it up LAWBUDGETNEXT", "Budget write-up").await;
    let day = chrono::Utc::now().format("%Y-%m-%d").to_string();
    env.state.db.add_bot_spend(&day, &env.b, 1000, 0.0, true).await.unwrap();
    env.state.db.set_bot_budget(&env.b, 100, 0.0).await.unwrap();
    let now = answered(&env, &d, "eu REPLYTAG:lawbudget").await;
    assert_eq!(now.status, "running", "{:?}", now.error);
    assert_eq!(lines(&env, "Region budget", "is paused at its monthly budget").await, 1);
    assert_eq!(row(&env, &next).await.status, "queued");
    assert_eq!(heard("Region budget"), 1, "the lead isn't told yet");
    let (s, v) = call(&env.app, "POST", &format!("/api/kwants/{}/budget/continue", env.b), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(run_due(&env).await, 1);
    let next = ended(&env, &next).await;
    assert_eq!(next.status, "completed", "{:?}", next.error);
    let held = invocations_with("kwnt held this while you were paused").into_iter().filter(|p| p.contains("eu REPLYTAG:lawbudget")).count();
    assert_eq!(held, 1, "it goes on once, with the answer");
    assert_eq!(heard("Region budget"), 2);
}

#[tokio::test]
async fn a_late_answer_that_waits_keeps_its_card_at_work() {
    let env = setup().await;
    let (s, v) = call(&env.app, "POST", "/api/settings", Some(json!({"mission_board": true}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    missions::listener::spawn(env.state.clone(), tokio_util::sync::CancellationToken::new());
    let d = asked(&env, "lawcard", "Region card").await;
    let card = || async { env.state.db.task_by_source("delegation", &d.id).await.unwrap().map(|t| t.state).unwrap_or_default() };
    missions::listener::reconcile(&env.state).await;
    assert_eq!(card().await, "needs_you", "it waits for the person's answer");
    let now = answered(&env, &d, "eu QUOTAONCE:lawcard REPLYTAG:lawcard").await;
    assert_eq!(now.status, "running", "{:?}", now.error);
    missions::listener::reconcile(&env.state).await;
    assert_eq!(card().await, "working");
    assert_eq!(reset(&env).await, 1);
    wait_for("the card in review", || async { card().await == "review" }).await;
    assert_eq!(row(&env, &d.id).await.status, "completed");
}

// Guard, green before the change too

#[tokio::test]
async fn an_ordinary_hand_off_at_a_usage_limit_still_waits_and_runs_once() {
    let env = setup().await;
    let task = "Pick a region QUOTAONCE:lawplain REPLYTAG:lawplain";
    let body = json!({"lead_kwant_id": env.a, "specialist_kwant_id": env.b, "kwant_id": env.a, "task": task, "title": "Region plain"});
    let (s, v) = call(&env.app, "POST", "/api/delegations", Some(body)).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{v}");
    let d = row(&env, v["id"].as_str().unwrap()).await;
    let next = waits_for(&env, &d.id, "Write it up LAWPLAINNEXT", "Plain write-up").await;
    wait_for("the hand-off to wait", || async { lines(&env, "Region plain", "hit a usage limit").await == 1 }).await;
    quiet(&env).await;
    assert_eq!(row(&env, &d.id).await.status, "running");
    assert_eq!(row(&env, &next).await.status, "queued");
    assert_eq!(reset(&env).await, 1);
    let next = ended(&env, &next).await;
    assert_eq!(row(&env, &d.id).await.status, "completed");
    assert_eq!(next.status, "completed", "{:?}", next.error);
    assert_eq!(invocations_with("Task: Plain write-up\n\nWrite it up LAWPLAINNEXT").len(), 1, "what waited starts once");
    assert_eq!(heard("Region plain"), 1, "the lead hears it once");
}
