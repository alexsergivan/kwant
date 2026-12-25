//! stuck-work-says-check-first: a bot's work goes silent until kwant's own silence check stops it.
//! Nobody chose that, so a hand-off fails, and when its last browser step met a busy browser and may
//! have sent something, whoever hears of it is told to check that step first. What a person stops
//! ends as before.

use crate::chat_busy_send_test::{ended_in, not_run_again, CHECK};
use crate::common::*;
use crate::late_answer_fails_test::{answer, asked, ended, lead_turns, quiet, row, running, runs_of, waits_for, NOT_STARTED};
use crate::unwatched_busy_send_test::{busy_step, says_to_check_first};
use axum::http::StatusCode;
use kwnt::server::{
    lost_turns::{self, Lost},
    parked,
};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::time::Duration;

pub(crate) const STUCK: &str = "it got stuck, so the work was stopped";
pub(crate) const STOPPED: &str = "stopped by the user";

pub(crate) fn send() -> Value {
    json!({"action": "click", "name": "Send"})
}

pub(crate) fn harmless() -> Value {
    json!({"action": "scroll"})
}

/// Bot A hands `task` to bot B and hears how it ended. Returns the hand-off's id.
async fn hand_off(env: &Env, task: &str, title: &str) -> String {
    let body = json!({"lead_kwant_id": env.a, "specialist_kwant_id": env.b, "kwant_id": env.a, "task": task, "title": title});
    let (s, d) = call(&env.app, "POST", "/api/delegations", Some(body)).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{d}");
    d["id"].as_str().unwrap().to_string()
}

/// Waits until the engine works on the turn with `marker`, so what comes next cuts it off mid-reply.
pub(crate) async fn at_work(env: &Env, turn: &str, marker: &str) {
    wait_for("the engine to be asked", || async { !invocations_with(marker).is_empty() }).await;
    assert!(env.state.db.running_turn(turn).await.unwrap().is_some(), "the turn has its record");
}

/// The silence check, two hours on, stops `turn`. `seen` is what it remembers between two looks.
pub(crate) async fn silence_check(env: &Env, turn: &str, seen: &mut HashSet<String>) {
    let later = chrono::Utc::now() + chrono::Duration::hours(2);
    let stopped = lost_turns::sweep(&env.state, seen, later, Duration::from_secs(360)).await;
    assert_eq!(stopped, [(turn.to_string(), Lost::Silent)]);
}

/// The person presses Stop in the hand-off's thread.
async fn stop(env: &Env, id: &str) {
    let thread = row(env, id).await.thread_id;
    let (s, v) = call(&env.app, "POST", "/api/chat/cancel", Some(json!({"thread_id": thread}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
}

/// How many messages of the lead's chat contain `text`.
async fn said(env: &Env, text: &str) -> usize {
    messages(env, &env.a).await.iter().filter(|m| m.text.contains(text)).count()
}

/// It ran once, and nothing is kept to run it again later.
async fn ran_once(env: &Env, marker: &str) {
    assert_eq!(parked::run_due(&env.state, chrono::Utc::now() + chrono::Duration::days(1)).await, 0);
    assert_eq!(runs_of(marker).len(), 1, "it ran once");
}

#[tokio::test]
async fn a_stuck_hand_off_after_a_busy_send_fails_and_says_to_check_it() {
    let env = setup().await;
    let id = hand_off(&env, "Post it SWCSEND HANGONCE:swcsend:20000 REPLYTAG:swcsend", "Stuck send").await;
    let next = waits_for(&env, &id, "Write it up SWCSENDNEXT", "Stuck send write-up").await;
    let turn = busy_step(&env, &env.b, &send()).await;
    at_work(&env, &turn, "SWCSEND").await;
    silence_check(&env, &turn, &mut HashSet::new()).await;
    let next = ended(&env, &next).await;
    let d = row(&env, &id).await;
    let error = d.error.unwrap_or_default();
    assert_eq!(d.status, "failed", "{error}");
    says_to_check_first(&error, STUCK);
    assert!(error.contains("`browser_act`") && !error.contains(STOPPED), "{error}");
    ran_once(&env, "SWCSEND ").await;
    assert_eq!(said(&env, CHECK).await, 1, "the lead's chat says it once");
    let lead = lead_turns("Stuck send");
    assert_eq!(lead.len(), 1, "the lead hears it in one turn: {lead:#?}");
    assert!(lead[0].contains(CHECK), "{}", lead[0]);
    assert_eq!(next.status, "failed", "{:?}", next.error);
    assert!(next.error.as_deref().unwrap_or_default().starts_with(NOT_STARTED), "{:?}", next.error);
    assert_eq!(runs_of("SWCSENDNEXT").len(), 0, "what waited for it doesn't start");
}

#[tokio::test]
async fn a_stuck_hand_off_fails_and_says_it_got_stuck() {
    let env = setup().await;
    let id = hand_off(&env, "Read it SWCPLAIN HANGONCE:swcplain:20000 REPLYTAG:swcplain", "Stuck plain").await;
    let turn = running(&env).await;
    at_work(&env, &turn, "SWCPLAIN").await;
    silence_check(&env, &turn, &mut HashSet::new()).await;
    let d = ended(&env, &id).await;
    assert_eq!((d.status.as_str(), d.error.as_deref()), ("failed", Some(STUCK)));
    ran_once(&env, "SWCPLAIN").await;
    let lead = lead_turns("Stuck plain");
    assert_eq!(lead.len(), 1, "the lead hears it in one turn: {lead:#?}");
    assert!(lead[0].contains(STUCK), "{}", lead[0]);
}

#[tokio::test]
async fn a_stuck_hand_off_after_a_harmless_busy_step_fails_and_does_not_retry_it() {
    let env = setup().await;
    let id = hand_off(&env, "Read it SWCREAD HANGONCE:swcread:20000 REPLYTAG:swcread", "Stuck read").await;
    let turn = busy_step(&env, &env.b, &harmless()).await;
    at_work(&env, &turn, "SWCREAD").await;
    silence_check(&env, &turn, &mut HashSet::new()).await;
    let d = ended(&env, &id).await;
    assert_eq!((d.status.as_str(), d.error.as_deref()), ("failed", Some(STUCK)));
    ran_once(&env, "SWCREAD").await;
    let thread = messages(&env, &d.thread_id).await;
    assert!(!thread.iter().any(|m| m.meta.as_deref().is_some_and(|x| x.contains("browser_busy"))), "{thread:#?}");
    assert_eq!(lead_turns("Stuck read").len(), 1, "the lead hears it in one turn");
}

/// The silence check comes just as the reply ends on a busy step: its retry waits, then never runs.
#[tokio::test]
async fn a_hand_off_stopped_as_stuck_while_its_busy_step_waits_fails_too() {
    let env = setup().await;
    let id = hand_off(&env, "Read it SWCWAIT HANGONCE:swcwait:2500 REPLYTAG:swcwait", "Stuck wait").await;
    busy_step(&env, &env.b, &harmless()).await;
    let thread = row(&env, &id).await.thread_id;
    wait_for("the retry to be set", || async {
        messages(&env, &thread).await.iter().any(|m| m.meta.as_deref().is_some_and(|x| x.contains("browser_busy_retry")))
    })
    .await;
    assert_eq!(env.state.turns.cancel_lost(&id), 1);
    let d = ended(&env, &id).await;
    assert_eq!((d.status.as_str(), d.error.as_deref()), ("failed", Some(STUCK)));
    ran_once(&env, "SWCWAIT").await;
}

#[tokio::test]
async fn a_stuck_late_answer_after_a_busy_send_says_to_check_it() {
    let env = setup().await;
    let d = asked(&env, "swclate", "Stuck late").await;
    let next = waits_for(&env, &d.id, "Write it up SWCLATENEXT", "Stuck late write-up").await;
    answer(&env, &d, "eu SWCLATEANSWER HANGONCE:swclate:20000 REPLYTAG:swclate").await;
    let turn = busy_step(&env, &env.b, &send()).await;
    at_work(&env, &turn, "SWCLATEANSWER").await;
    silence_check(&env, &turn, &mut HashSet::new()).await;
    let next = ended(&env, &next).await;
    let now = row(&env, &d.id).await;
    let error = now.error.unwrap_or_default();
    assert_eq!(now.status, "failed", "{error}");
    says_to_check_first(&error, STUCK);
    let lead = lead_turns("Stuck late");
    assert_eq!(lead.len(), 1, "the lead hears it in one turn: {lead:#?}");
    assert!(lead[0].contains(CHECK) && lead[0].contains(NOT_STARTED), "{}", lead[0]);
    assert_eq!(next.status, "failed", "{:?}", next.error);
    assert_eq!(runs_of("SWCLATENEXT").len(), 0, "what waited for it doesn't start");
}

/// The silence check looks twice, as it does when a reply takes a while to wind down.
#[tokio::test]
async fn a_stuck_reply_after_a_busy_send_asks_once_to_check_it() {
    let env = setup().await;
    let rx = env.state.event_sender.subscribe();
    send_direct(&env, &env.a, "Post it SWCCHAT HANGONCE:swcchat:20000 REPLYTAG:swcchat", json!({})).await;
    let turn = busy_step(&env, &env.a, &send()).await;
    at_work(&env, &turn, "SWCCHAT").await;
    let mut seen = HashSet::new();
    silence_check(&env, &turn, &mut seen).await;
    lost_turns::sweep(&env.state, &mut seen, chrono::Utc::now(), Duration::from_secs(360)).await;
    wait_for("its work to wind down", || async { !env.state.turns.has_job(&turn) }).await;
    let end = ended_in(&env, rx, &env.a).await;
    assert_eq!(end.asks.len(), 1, "one item: {:?}", end.asks);
    assert!(end.asks[0].contains(CHECK), "{}", end.asks[0]);
    let lines = |kind: &str| end.chat.iter().filter(|m| m.meta.as_deref().is_some_and(|x| x.contains(kind))).count();
    assert_eq!(lines("\"turn_lost\""), 1, "the line of the silence check stays: {:#?}", end.chat);
    assert_eq!(lines("browser_busy_stopped"), 1, "{:#?}", end.chat);
    assert_eq!(lines("stopped_by_person") + lines("\"turn_failed\""), 0, "{:#?}", end.chat);
    not_run_again(&env, &end, "SWCCHAT").await;
}

/// Both stop a late answer's turn: the person's Stop wins, as it does for any other hand-off.
#[tokio::test]
async fn a_stuck_late_answer_the_person_stops_too_is_stopped() {
    let env = setup().await;
    let d = asked(&env, "swcboth", "Stuck both").await;
    answer(&env, &d, "eu SWCBOTHANSWER HANGONCE:swcboth:20000 REPLYTAG:swcboth").await;
    let turn = busy_step(&env, &env.b, &send()).await;
    at_work(&env, &turn, "SWCBOTHANSWER").await;
    // Nothing runs between the two, so the turn meets both
    assert_eq!((env.state.turns.cancel_lost(&turn), env.state.turns.cancel(Some(&turn))), (1, 1));
    tokio::time::sleep(Duration::from_secs(3)).await;
    quiet(&env).await;
    assert_eq!(row(&env, &d.id).await.status, "cancelled");
    assert_eq!(said(&env, CHECK).await, 0);
    assert_eq!(lead_turns("Stuck both").len(), 0, "the lead isn't resumed");
}

// Guards, green before the change too (a reply in the person's own chat: `chat_busy_send_test`)

/// It ended as the person's choice: nothing to check, and the lead isn't resumed.
async fn ended_as_stopped(env: &Env, id: &str, title: &str) {
    let d = ended(env, id).await;
    assert_eq!((d.status.as_str(), d.error.as_deref()), ("cancelled", Some(STOPPED)));
    assert_eq!((said(env, CHECK).await, said(env, STUCK).await), (0, 0));
    assert_eq!(lead_turns(title).len(), 0, "the lead isn't resumed");
}

#[tokio::test]
async fn a_hand_off_the_person_stops_after_a_busy_send_ends_as_stopped() {
    let env = setup().await;
    let id = hand_off(&env, "Post it SWCSTOP HANGONCE:swcstop:20000 REPLYTAG:swcstop", "Stopped send").await;
    let turn = busy_step(&env, &env.b, &send()).await;
    at_work(&env, &turn, "SWCSTOP").await;
    stop(&env, &id).await;
    ended_as_stopped(&env, &id, "Stopped send").await;
}

#[tokio::test]
async fn a_hand_off_the_person_stops_ends_as_stopped() {
    let env = setup().await;
    let id = hand_off(&env, "Read it SWCENDPLAIN HANGONCE:swcendplain:20000 REPLYTAG:swcendplain", "Stopped plain").await;
    let turn = running(&env).await;
    at_work(&env, &turn, "SWCENDPLAIN").await;
    stop(&env, &id).await;
    ended_as_stopped(&env, &id, "Stopped plain").await;
}

/// Both stop it, in either order: the person's Stop wins.
#[tokio::test]
async fn a_stuck_hand_off_the_person_stops_too_ends_as_stopped() {
    let env = setup().await;
    for (tag, title, person_first) in [("swcafter", "Stopped after", false), ("swcbefore", "Stopped before", true)] {
        let id = hand_off(&env, &format!("Post it {tag}task HANGONCE:{tag}:20000 REPLYTAG:{tag}"), title).await;
        let turn = busy_step(&env, &env.b, &send()).await;
        at_work(&env, &turn, &format!("{tag}task")).await;
        if person_first {
            stop(&env, &id).await;
            env.state.turns.cancel_lost(&turn);
        } else {
            // Nothing runs between the two, so the turn meets both
            env.state.turns.cancel_lost(&turn);
            env.state.turns.cancel(Some(&turn));
        }
        ended_as_stopped(&env, &id, title).await;
    }
}

#[tokio::test]
async fn a_late_answer_the_person_stops_after_a_busy_send_ends_as_stopped() {
    let env = setup().await;
    let d = asked(&env, "swclatestop", "Stopped late").await;
    answer(&env, &d, "eu SWCLATESTOPANSWER HANGONCE:swclatestop:20000 REPLYTAG:swclatestop").await;
    let turn = busy_step(&env, &env.b, &send()).await;
    at_work(&env, &turn, "SWCLATESTOPANSWER").await;
    stop(&env, &d.id).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    quiet(&env).await;
    assert_eq!(row(&env, &d.id).await.status, "cancelled");
    assert_eq!(said(&env, CHECK).await, 0);
    assert_eq!(lead_turns("Stopped late").len(), 0, "the lead isn't resumed");
}
