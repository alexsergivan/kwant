//! a-retry-at-the-limit-waits-once-more: a retry that met the usage limit again lost every message it
//! had, though each was told "I'll answer then". Now it waits once more, as it waited before, and then
//! it is over.

use crate::common::*;
use chrono::{Duration, Utc};
use kwnt::db::models::Message;
use kwnt::db::parked::{ParkedTurn, ANOTHER, SECOND_WAIT};
use kwnt::drivers::engines::EngineId;
use kwnt::profiles::{FailClass, ProviderFailure};
use kwnt::server::parked;
use kwnt::server::profile_turn::{all_out_line, clock_text};
use serde_json::json;

const OUT: &str = "Every model is out until ";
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

/// The person writes `text`, and every account is out: the bot's `n`th line promises an answer.
async fn sent(env: &Env, text: &str, n: usize) {
    send_direct(env, &env.a, text, json!({})).await;
    let line = said(env, n).await.remove(n - 1);
    assert!(line.starts_with(OUT) && line.contains(PROMISE), "{line}");
}

/// The rows that wait.
async fn waiting(env: &Env) -> Vec<ParkedTurn> {
    env.state.db.list_parked().await.unwrap().into_iter().filter(|p| p.status == "pending").collect()
}

/// The one row that waits.
async fn row(env: &Env) -> ParkedTurn {
    let mut rows = waiting(env).await;
    assert_eq!(rows.len(), 1, "{rows:?}");
    rows.remove(0)
}

/// The time of `row` comes. The accounts are out still, unless the test brought them back.
async fn its_time_comes(env: &Env, row: &ParkedTurn) {
    assert_eq!(parked::run_due(&env.state, row.retry_at + Duration::seconds(1)).await, 1);
}

/// The account works again.
async fn all_back(env: &Env) {
    let past = Some(Utc::now() - Duration::minutes(1));
    for id in env.state.db.list_profile_states().await.unwrap().into_keys() {
        env.state.db.record_profile_failure(&id, "quota", past).await.unwrap();
    }
    env.state.engines.record_failure(EngineId::Claude, &ProviderFailure { class: FailClass::Quota, retry_at: past, detail: String::new() });
}

fn together(messages: &[&str]) -> String {
    messages.join(&format!("\n\n{ANOTHER}\n\n"))
}

#[tokio::test]
async fn a_second_limit_keeps_every_message_and_a_third_ends_it() {
    let env = setup().await;
    let (plants, bank) = ("Water the plants QUOTAONCE:rwokeep QUOTARESET:18000", "Call the bank");
    sent(&env, plants, 1).await;
    sent(&env, bank, 2).await;
    let first = row(&env).await;
    assert_eq!((first.prompt.as_str(), first.marks), (together(&[plants, bank]).as_str(), 0));

    its_time_comes(&env, &first).await;
    let line = said(&env, 3).await.remove(2);
    assert!(line.starts_with(OUT) && line.contains(PROMISE), "{line}");
    let second = row(&env).await;
    assert_eq!(second.prompt, first.prompt, "each once, in order, without the retry's note");
    assert_eq!((second.marks, second.created_at), (SECOND_WAIT, first.created_at), "it waits since the first time");

    its_time_comes(&env, &second).await;
    let line = said(&env, 4).await.remove(3);
    assert!(line.starts_with(OUT) && !line.contains(PROMISE), "{line}");
    assert!(waiting(&env).await.is_empty(), "it is over");
    assert_eq!(parked::run_due(&env.state, second.retry_at + Duration::days(1)).await, 0);
}

#[tokio::test]
async fn the_run_after_the_second_wait_answers_every_message() {
    let env = setup().await;
    sent(&env, "Water the plants QUOTAONCE:rwothrough QUOTARESET:18000", 1).await;
    sent(&env, "Call the bank REPLYTAG:rwothrough", 2).await;
    let first = row(&env).await;
    its_time_comes(&env, &first).await;
    said(&env, 3).await;
    let second = row(&env).await;

    all_back(&env).await;
    its_time_comes(&env, &second).await;
    wait_reply(&env, &env.a, "answer rwothrough").await;
    said(&env, 4).await;
    let runs = invocations_with("REPLYTAG:rwothrough");
    assert_eq!(runs.len(), 1, "the runs before met a limit that was known");
    assert!(runs[0].contains(&parked::retry_prompt(&first.prompt)), "{}", runs[0]);
    assert_eq!(runs[0].matches("[kwnt is retrying your last turn").count(), 1, "{}", runs[0]);
    assert!(waiting(&env).await.is_empty());
}

/// Somebody asks again, so all that waits there gets another go.
#[tokio::test]
async fn a_new_message_gives_the_row_another_go() {
    let env = setup().await;
    let (plants, weather) = ("Water the plants QUOTAONCE:rwonew QUOTARESET:18000", "And the weather?");
    sent(&env, plants, 1).await;
    its_time_comes(&env, &row(&env).await).await;
    said(&env, 2).await;
    sent(&env, weather, 3).await;
    let both = row(&env).await;
    assert_eq!((both.prompt.as_str(), both.marks), (together(&[plants, weather]).as_str(), 0));

    its_time_comes(&env, &both).await;
    assert!(said(&env, 4).await[3].contains(PROMISE));
    let again = row(&env).await;
    assert_eq!((again.prompt, again.marks), (both.prompt, SECOND_WAIT));
    its_time_comes(&env, &row(&env).await).await;
    assert!(!said(&env, 5).await[4].contains(PROMISE));
    assert!(waiting(&env).await.is_empty());
}

/// One account is back in an hour, or so kwant assumes, and the other in three days. The first wait is for
/// the first of them, the second for the one that named its time, as no try follows.
#[tokio::test]
async fn the_second_wait_lasts_until_an_account_is_back() {
    let env = setup().await;
    let mut ids = Vec::new();
    for (name, priority) in [("Work", 1), ("Personal", 2)] {
        let body = json!({"engine": "claude", "name": name, "kind": "cli_home", "is_default": priority == 1, "priority": priority});
        let (s, v) = call(&env.app, "POST", "/api/profiles", Some(body)).await;
        assert!(s.is_success(), "{v}");
        ids.push(v["id"].as_str().unwrap().to_string());
    }
    let (s, v) = call(&env.app, "PATCH", "/api/profiles/prf_system_claude", Some(json!({"enabled": false}))).await;
    assert!(s.is_success(), "{v}");
    let last = Utc::now() + Duration::days(3);
    env.state.db.record_profile_failure(&ids[1], "quota", Some(last)).await.unwrap();
    let near = |at: chrono::DateTime<Utc>, hours: i64| (at - Utc::now() - Duration::hours(hours)).num_minutes().abs() < 5;
    let plants = "Water the plants QUOTAONCE:rwolast QUOTARESET:3600";
    sent(&env, plants, 1).await;
    let first = row(&env).await;
    assert!(near(first.retry_at, 1), "{first:?}");

    its_time_comes(&env, &first).await;
    let line = said(&env, 2).await.remove(1);
    let second = row(&env).await;
    assert!(near(second.retry_at, 72) && second.marks == SECOND_WAIT, "{second:?}");
    assert!(line.starts_with(&all_out_line(&clock_text(&env.state, last).await)), "the time of this wait: {line}");

    // A new message is told the first account's time, and the row runs then
    sent(&env, "And the weather?", 3).await;
    let both = row(&env).await;
    assert!(near(both.retry_at, 1) && both.marks == 0, "{both:?}");
    its_time_comes(&env, &both).await;
    said(&env, 4).await;
    let again = row(&env).await;
    assert!(near(again.retry_at, 72) && again.prompt == together(&[plants, "And the weather?"]), "{again:?}");
    its_time_comes(&env, &again).await;
    assert!(!said(&env, 5).await[4].contains(PROMISE));
    assert!(waiting(&env).await.is_empty(), "there is no third");
}

/// A message is under way as the retry starts: it meets the limit first and opens a row of its own.
#[tokio::test]
async fn a_message_that_got_its_own_row_stands_after_the_retrys() {
    let env = setup().await;
    let plants = "Water the plants QUOTAONCE:rwoold QUOTARESET:18000";
    sent(&env, plants, 1).await;
    let first = row(&env).await;
    all_back(&env).await;
    let go = env.state.config.data_dir.join("rwo-go");
    let weather = format!("And the weather? HOLDFILE:{} QUOTAONCE:rwoyoung QUOTARESET:18000", go.display());
    send_direct(&env, &env.a, &weather, json!({})).await;
    wait_for("the message's run", || async { !invocations_with("QUOTAONCE:rwoyoung").is_empty() }).await;
    its_time_comes(&env, &first).await;
    wait_for("the retry to stand in line", || async { env.state.turns.active_turns().iter().any(|t| t.state == "queued") }).await;
    std::fs::write(&go, "").unwrap();

    for line in said(&env, 3).await {
        assert!(line.starts_with(OUT) && line.contains(PROMISE), "{line}");
    }
    let both = row(&env).await;
    assert_eq!(both.prompt, together(&[plants, &weather]), "the older one first");
    assert_eq!((both.marks, both.created_at), (0, first.created_at));
}

/// A hand-off has one retry, as before: its lead hears that it failed.
#[tokio::test]
async fn a_hand_offs_retry_doesnt_wait_again() {
    let env = setup().await;
    let task = "Look at the harbour QUOTAONCE:rwohanded QUOTARESET:18000";
    let body = json!({"lead_kwant_id": env.a, "specialist_kwant_id": env.b, "kwant_id": env.a, "task": task, "title": "Harbour", "continue_lead": false});
    let (s, d) = call(&env.app, "POST", "/api/delegations", Some(body)).await;
    assert_eq!(s.as_u16(), 202, "{d}");
    let id = d["id"].as_str().unwrap();
    wait_for("the hand-off to wait", || async { !waiting(&env).await.is_empty() }).await;
    wait_for("the turn to end", || async { env.state.turns.active_turns().is_empty() }).await;
    let first = row(&env).await;
    assert_eq!(first.delegation_id.as_deref(), Some(id));
    its_time_comes(&env, &first).await;
    wait_for("the hand-off to end", || async { env.state.db.get_delegation(id).await.unwrap().unwrap().status == "failed" }).await;
    assert!(waiting(&env).await.is_empty());
}
