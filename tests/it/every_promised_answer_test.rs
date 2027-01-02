//! every-promised-answer-is-kept: while every AI account was out, each message and one-time check was
//! told "I'll answer then", and only the first one of a chat was kept. Now the chat's one waiting turn
//! holds them all, and a message that isn't kept isn't promised an answer.

use crate::common::*;
use chrono::{Duration, Utc};
use kwnt::db::models::Message;
use kwnt::db::parked::{NewParkedTurn, ParkedTurn};
use kwnt::drivers::engines::EngineId;
use kwnt::profiles::{FailClass, ProviderFailure};
use kwnt::server::{parked, scheduler};
use serde_json::json;

const PROMISE: &str = "I'll answer then.";

/// What bot A said in its own chat, once there are `n` lines of its.
async fn said(env: &Env, n: usize) -> Vec<String> {
    let lines = |all: Vec<Message>| all.into_iter().filter(|m| m.sender_role == "kwant").map(|m| m.text).collect::<Vec<_>>();
    wait_for("the bot's line", || async { lines(messages(env, &env.a).await).len() >= n }).await;
    wait_for("the turn to end", || async { env.state.turns.active_turns().is_empty() }).await;
    let lines = lines(messages(env, &env.a).await);
    assert_eq!(lines.len(), n, "{lines:?}");
    lines
}

/// The one row that waits.
async fn waiting(env: &Env) -> ParkedTurn {
    let mut rows = env.state.db.list_parked().await.unwrap();
    assert_eq!(rows.len(), 1, "{rows:?}");
    rows.remove(0)
}

/// The only account runs out for 5 hours, in the chat of bot `bot`.
async fn all_out(env: &Env, bot: &str) {
    send_direct(env, bot, "Hello QUOTAONCE:epaout QUOTARESET:18000", json!({})).await;
    wait_reply(env, bot, "Every model is out until").await;
    wait_for("the turn to end", || async { env.state.turns.active_turns().is_empty() }).await;
}

/// The account works again.
async fn all_back(env: &Env) {
    let past = Some(Utc::now() - Duration::minutes(1));
    for id in env.state.db.list_profile_states().await.unwrap().into_keys() {
        env.state.db.record_profile_failure(&id, "quota", past).await.unwrap();
    }
    env.state.engines.record_failure(EngineId::Claude, &ProviderFailure { class: FailClass::Quota, retry_at: past, detail: String::new() });
}

/// A one-time routine of bot A comes due and runs.
async fn one_time_check(env: &Env, name: &str, instructions: &str) {
    let at = (Utc::now() + Duration::hours(1)).to_rfc3339();
    let body = json!({"kwant_id": env.a, "name": name, "instructions": instructions, "schedule": {"type": "once", "at": at}});
    let (s, r) = call(&env.app, "POST", "/api/routines", Some(body)).await;
    assert!(s.is_success(), "{r}");
    let id = r["id"].as_str().unwrap();
    env.state.db.set_routine_schedule_state(id, Some(Utc::now() - Duration::seconds(5)), true, None).await.unwrap();
    assert_eq!(scheduler::tick(&env.state, Utc::now()).await, 1);
    wait_for("the run to end", || async { env.state.db.list_routine_runs(id, 10).await.unwrap().iter().all(|r| r.ended_at.is_some()) }).await;
}

#[tokio::test]
async fn two_checks_and_a_message_get_one_retry_with_all_three() {
    let env = setup().await;
    one_time_check(&env, "First game", "Look at the harbour game QUOTAONCE:epathree QUOTARESET:18000").await;
    one_time_check(&env, "Second game", "Look at the lantern game").await;
    send_direct(&env, &env.a, "And the weather? REPLYTAG:epathree", json!({})).await;
    for line in said(&env, 3).await {
        assert!(line.contains(PROMISE), "{line}");
    }
    let row = waiting(&env).await;
    let at = |text: &str| row.prompt.find(text).unwrap_or_else(|| panic!("{text} isn't kept: {}", row.prompt));
    assert!(at("harbour game") < at("lantern game") && at("lantern game") < at("And the weather?"), "{}", row.prompt);

    all_back(&env).await;
    assert_eq!(parked::run_due(&env.state, row.retry_at + Duration::seconds(1)).await, 1, "one retry");
    wait_reply(&env, &env.a, "answer epathree").await;
    let runs = invocations_with("[kwnt is retrying your last turn");
    let run: Vec<_> = runs.iter().filter(|p| p.contains("REPLYTAG:epathree")).collect();
    assert_eq!(run.len(), 1);
    assert!(run[0].contains("Answer every one of them") && run[0].contains(&row.prompt), "{}", run[0]);
    assert_eq!(parked::run_due(&env.state, row.retry_at + Duration::days(1)).await, 0, "and never again");
}

#[tokio::test]
async fn the_same_message_sent_again_is_kept_once() {
    let env = setup().await;
    all_out(&env, &env.b).await;
    for text in ["Water the plants", "Call the bank", "Water the plants"] {
        send_direct(&env, &env.a, text, json!({})).await;
        wait_for("the turn to end", || async { env.state.turns.active_turns().is_empty() }).await;
    }
    for line in said(&env, 3).await {
        assert!(line.contains(PROMISE), "{line}");
    }
    let rows = env.state.db.list_parked().await.unwrap();
    assert_eq!(rows.len(), 2, "bot B's chat has its own: {rows:?}");
    let row = rows.iter().find(|p| p.kwant_id == env.a).unwrap();
    assert_eq!((row.prompt.matches("Water the plants").count(), row.prompt.matches("Call the bank").count()), (1, 1), "{}", row.prompt);
}

#[tokio::test]
async fn two_webhook_calls_keep_both_texts() {
    let env = setup().await;
    let at = (Utc::now() + Duration::hours(12)).format("%H:%M").to_string();
    let instructions = "Note the order QUOTAONCE:epahook QUOTARESET:302400";
    let body = json!({"kwant_id": env.a, "name": "Orders", "instructions": instructions, "schedule": {"type": "daily", "time": at, "tz": "UTC"}});
    let (s, r) = call(&env.app, "POST", "/api/routines", Some(body)).await;
    assert!(s.is_success(), "{r}");
    let id = r["id"].as_str().unwrap();
    let (s, hook) = call(&env.app, "POST", &format!("/api/routines/{id}/webhook"), None).await;
    assert!(s.is_success(), "{hook}");
    let secret = [("x-kwant-secret", hook["secret"].as_str().unwrap())];
    for (n, order) in ["4711 paid", "4712 paid"].into_iter().enumerate() {
        let (s, v) = call_with(&env.app, "POST", &format!("/api/hooks/routines/{id}"), Some(json!({"order": order})), &secret).await;
        assert_eq!(s.as_u16(), 202, "{v}");
        assert!(said(&env, n + 1).await[n].contains(PROMISE));
        wait_for("the run to end", || async { env.state.db.list_routine_runs(id, 10).await.unwrap().iter().all(|r| r.ended_at.is_some()) }).await;
    }
    let row = waiting(&env).await;
    assert!(row.prompt.contains("4711 paid") && row.prompt.contains("4712 paid"), "{}", row.prompt);
}

/// A hand-off's retry runs its task, never a message, so the chat isn't told that one is kept there.
#[tokio::test]
async fn a_message_beside_a_waiting_hand_off_is_promised_nothing() {
    let env = setup().await;
    all_out(&env, &env.b).await;
    let handed = NewParkedTurn {
        kwant_id: env.a.clone(),
        channel_id: None,
        direct_kwant_id: Some(env.a.clone()),
        thread_id: None,
        delegation_id: Some("d1".into()),
        depth: 1,
        prompt: "the task".into(),
        retry_at: Utc::now() + Duration::hours(5),
        reason: "usage_limit",
    };
    let row = env.state.db.park_turn(&handed).await.unwrap().expect("parked");
    send_direct(&env, &env.a, "And the weather?", json!({})).await;
    let line = said(&env, 1).await.remove(0);
    assert!(line.starts_with("Every model is out until ") && !line.contains(PROMISE), "{line}");
    let rows = env.state.db.list_parked().await.unwrap();
    assert_eq!(rows.iter().filter(|p| p.kwant_id == env.a).collect::<Vec<_>>(), [&row], "the hand-off's row is as it was");
}

#[tokio::test]
async fn a_message_that_couldnt_be_saved_is_promised_nothing() {
    let env = setup().await;
    all_out(&env, &env.a).await;
    let refuse = "CREATE TRIGGER refuse BEFORE UPDATE ON parked_turns BEGIN SELECT RAISE(ABORT, 'no room'); END";
    env.state.db.exec_raw_for_test(refuse).await.unwrap();
    send_direct(&env, &env.a, "And the weather?", json!({})).await;
    let lines = said(&env, 2).await;
    assert!(lines[0].contains(PROMISE) && lines[1].starts_with("Every model is out until ") && !lines[1].contains(PROMISE), "{lines:?}");
    assert!(!waiting(&env).await.prompt.contains("weather"));
}
