//! unwatched-runs-check-a-busy-send-first: work nobody watches (a hand-off, a routine) whose last
//! browser step met a busy browser and may have sent something, and whose model then hits its usage
//! limit or goes silent. The engine said nothing about the step; only the browser knows. The work
//! isn't run again by itself (not at the reset, on another account or started over): it fails once,
//! and says to check the step first, then why it stopped. After any other step it goes on as before.

use crate::common::*;
use crate::lost_browser_answer_test::{scroll_while_a_person_has_the_browser, token_of_running};
use crate::restart_browser_step_test::{env_with, FakeBrowser};
use axum::http::StatusCode;
use kwnt::db::parked::ParkedTurn;
use kwnt::server::{busy_retry, parked, routes};
use serde_json::{json, Value};
use std::time::Duration;

pub(crate) const CHECK: &str = "Check whether it went through";
pub(crate) const LIMIT: &str = "is out of usage";

fn send() -> Value {
    json!({"action": "click", "name": "Send"})
}

pub(crate) fn harmless() -> Value {
    json!({"action": "scroll"})
}

/// The provider's usage limit, back in an hour, on every call.
pub(crate) fn limit() -> String {
    late_error_marker(&format!("Claude AI usage limit reached|{}", chrono::Utc::now().timestamp() + 3600))
}

/// While `bot`'s turn runs, its last browser step meets a busy browser (noted as a browser tool
/// call notes it). Returns the turn's id.
pub(crate) async fn busy_step(env: &Env, bot: &str, step: &Value) -> String {
    for _ in 0..600 {
        let turns = env.state.turns.active_turns();
        if let Some(t) = turns.iter().find(|t| t.kwant_id == bot && t.state == "running") {
            busy_retry::note(&t.turn_id, "browser_act", step, true);
            return t.turn_id.clone();
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("no running turn");
}

/// Bot A hands `task` to bot B and isn't resumed after it. Returns the hand-off's id.
pub(crate) async fn hand_off(env: &Env, task: &str) -> String {
    let body = json!({"lead_kwant_id": env.a, "specialist_kwant_id": env.b, "kwant_id": env.a,
        "task": task, "title": "The post", "continue_lead": false});
    let (s, d) = call(&env.app, "POST", "/api/delegations", Some(body)).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{d}");
    d["id"].as_str().unwrap().to_string()
}

async fn parked_rows(env: &Env) -> Vec<ParkedTurn> {
    env.state.db.list_parked().await.unwrap()
}

/// The hand-off's status and error, once it has failed or waits for a reset, and no turn runs.
pub(crate) async fn settled(env: &Env, id: &str) -> (String, String) {
    wait_for("the hand-off to fail or wait", || async {
        let d = env.state.db.get_delegation(id).await.unwrap().unwrap();
        let settled = !d.is_open() || !parked_rows(env).await.is_empty();
        settled && env.state.turns.active_turns().is_empty()
    })
    .await;
    let d = env.state.db.get_delegation(id).await.unwrap().unwrap();
    (d.status, d.error.unwrap_or_default())
}

/// Ran once, and nothing is kept to run it again later.
pub(crate) async fn ran_once(env: &Env, tag: &str) {
    let parked = parked_rows(env).await;
    assert!(parked.is_empty(), "nothing waits to run it again: {parked:?}");
    assert_eq!(parked::run_due(&env.state, chrono::Utc::now() + chrono::Duration::days(1)).await, 0);
    assert_eq!(invocations_with(tag).len(), 1, "it ran once");
}

/// What to check comes first, then why it stopped.
pub(crate) fn says_to_check_first(error: &str, why: &str) {
    let (check, reason) = (error.find(CHECK), error.find(why));
    assert!(check.is_some() && check < reason, "what to check, then the reason: {error}");
}

/// Two accounts, Work first; the computer's own is off.
async fn two_accounts(env: &Env) {
    for body in [
        json!({"engine": "claude", "name": "Work", "kind": "cli_home", "is_default": true, "priority": 1}),
        json!({"engine": "claude", "name": "Personal", "kind": "cli_home", "priority": 2}),
    ] {
        let (s, v) = call(&env.app, "POST", "/api/profiles", Some(body)).await;
        assert!(s.is_success(), "{v}");
    }
    let (s, v) = call(&env.app, "PATCH", "/api/profiles/prf_system_claude", Some(json!({"enabled": false}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
}

/// The first account hits its limit after a silent while; any other account answers at once.
fn first_account_out(tag: &str) -> String {
    format!("SLEEPONCE:{tag}:2500 QUOTAONCE:{tag} QUOTARESET:3600 REPLYTAG:{tag}")
}

#[tokio::test]
async fn a_hand_off_at_its_limit_after_a_busy_send_fails_once_and_does_not_wait_for_the_reset() {
    let env = setup().await;
    let id = hand_off(&env, &format!("Post it UBSLIMIT HANGONCE:ubslimit:2500 {}", limit())).await;
    busy_step(&env, &env.b, &send()).await;
    let (status, error) = settled(&env, &id).await;
    ran_once(&env, "UBSLIMIT").await;
    assert_eq!(status, "failed", "{error}");
    says_to_check_first(&error, LIMIT);
    let told = || async { messages(&env, &env.a).await.iter().filter(|m| m.text.contains(CHECK)).count() };
    wait_for("the lead's chat to hear it", || async { told().await > 0 }).await;
    assert_eq!(told().await, 1, "once");
}

#[tokio::test]
async fn a_hand_off_at_its_limit_after_a_busy_send_does_not_move_to_another_account() {
    let env = setup().await;
    two_accounts(&env).await;
    let id = hand_off(&env, &format!("Post it UBSMOVE {}", first_account_out("ubsmove"))).await;
    busy_step(&env, &env.b, &send()).await;
    let (status, error) = settled(&env, &id).await;
    ran_once(&env, "UBSMOVE").await;
    assert_eq!(status, "failed", "{error}");
    says_to_check_first(&error, LIMIT);
}

#[tokio::test]
async fn a_hand_off_that_goes_silent_after_a_busy_send_is_not_started_over() {
    let env = setup().await;
    env.state.db.set_setting(routes::STALL_SETTING, "2").await.unwrap();
    let id = hand_off(&env, "Post it UBSSILENT HANGONCE:ubssilent:20000 REPLYTAG:ubssilent").await;
    busy_step(&env, &env.b, &send()).await;
    let (status, error) = settled(&env, &id).await;
    ran_once(&env, "UBSSILENT").await;
    assert_eq!(status, "failed", "{error}");
    says_to_check_first(&error, "sent nothing for 2 s");
}

#[tokio::test]
async fn a_routine_at_its_limit_after_a_busy_send_fails_once_and_does_not_wait_for_the_reset() {
    let env = setup().await;
    let body = json!({"kwant_id": env.a, "name": "Digest",
        "instructions": format!("Post it UBSROUTINE HANGONCE:ubsroutine:2500 {}", limit()),
        "schedule": {"type": "daily", "time": "09:00", "tz": "Europe/Kyiv"}});
    let (s, r) = call(&env.app, "POST", "/api/routines", Some(body)).await;
    assert!(s.is_success(), "{r}");
    let id = r["id"].as_str().unwrap().to_string();
    let (s, run) = call(&env.app, "POST", &format!("/api/routines/{id}/run"), None).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{run}");
    busy_step(&env, &env.a, &send()).await;
    let runs = || async { env.state.db.list_routine_runs(&id, 50).await.unwrap() };
    wait_for("the run to end", || async {
        runs().await.iter().all(|r| r.status != "running") && env.state.turns.active_turns().is_empty()
    })
    .await;
    ran_once(&env, "UBSROUTINE").await;
    let runs = runs().await;
    assert_eq!(runs.len(), 1, "{runs:?}");
    says_to_check_first(runs[0].error.as_deref().unwrap_or_default(), LIMIT);
}

/// The busy step was harmless and the turn didn't end on it: its result is the hand-off's.
#[tokio::test]
async fn a_hand_off_whose_step_was_refused_after_a_harmless_busy_one_is_not_run_again() {
    let env = env_with(&FakeBrowser::default()).await;
    let id = hand_off(&env, "Read it UBSREFUSED HANGONCE:ubsrefused:12000 REPLYTAG:ubsrefused").await;
    busy_step(&env, &env.b, &harmless()).await;
    let token = token_of_running(&env, &env.b).await;
    scroll_while_a_person_has_the_browser(&env, &env.b, token).await;
    let thread = env.state.db.get_delegation(&id).await.unwrap().unwrap().thread_id;
    let retries = || async {
        let notes = messages(&env, &thread).await;
        notes.iter().filter(|m| m.meta.as_deref().is_some_and(|x| x.contains("browser_busy_retry"))).count()
    };
    wait_for("the hand-off to end, or to say it runs again", || async {
        !env.state.db.get_delegation(&id).await.unwrap().unwrap().is_open() || retries().await > 0
    })
    .await;
    assert_eq!(retries().await, 0, "it isn't set to run again");
    let (status, error) = settled(&env, &id).await;
    ran_once(&env, "UBSREFUSED").await;
    assert_eq!(status, "completed", "{error}");
}

// Guards, green before the change too

#[tokio::test]
async fn a_hand_off_at_its_limit_after_a_harmless_busy_step_still_moves_to_another_account() {
    let env = setup().await;
    two_accounts(&env).await;
    let id = hand_off(&env, &format!("Read it UBSREAD {}", first_account_out("ubsread"))).await;
    busy_step(&env, &env.b, &harmless()).await;
    wait_for("the other account to be asked", || async { invocations_with("UBSREAD").len() == 2 }).await;
    assert!(parked_rows(&env).await.is_empty());
    let d = env.state.db.get_delegation(&id).await.unwrap().unwrap();
    assert_ne!(d.status, "failed", "{:?}", d.error);
}

/// It waits, still open, and hasn't failed: one of the two, never both.
async fn waits_for_the_reset(env: &Env, id: &str, tag: &str) {
    let (status, error) = settled(env, id).await;
    assert_eq!(status, "running", "still open: {error}");
    let parked = parked_rows(env).await;
    assert_eq!(parked.len(), 1, "{parked:?}");
    assert_eq!(parked[0].delegation_id.as_deref(), Some(id));
    assert_eq!(invocations_with(tag).len(), 1);
}

#[tokio::test]
async fn a_hand_off_at_its_limit_after_a_harmless_busy_step_still_waits_for_the_reset() {
    let env = setup().await;
    let id = hand_off(&env, &format!("Read it UBSWAIT HANGONCE:ubswait:2500 {}", limit())).await;
    busy_step(&env, &env.b, &harmless()).await;
    waits_for_the_reset(&env, &id, "UBSWAIT").await;
}

/// The browser was busy at the send, then answered it: nothing is left to check.
#[tokio::test]
async fn a_hand_off_at_its_limit_after_an_answered_send_still_waits_for_the_reset() {
    let env = setup().await;
    let id = hand_off(&env, &format!("Post it UBSDONE HANGONCE:ubsdone:2500 {}", limit())).await;
    let turn = busy_step(&env, &env.b, &send()).await;
    busy_retry::note(&turn, "browser_act", &send(), false);
    waits_for_the_reset(&env, &id, "UBSDONE").await;
}
