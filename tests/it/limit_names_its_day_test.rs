//! a-limit-names-its-day: a daily overview didn't come, and the chat said "Every model is out until
//! 15:00 CET; I'll answer then." It was 15:00 three days later. The line names the day, a long wait
//! says once what one can do, and a routine that runs again before the reset isn't kept for it.

use crate::common::*;
use chrono::{DateTime, Duration, Utc};
use kwnt::db::models::Message;
use kwnt::db::parked::ParkedTurn;
use kwnt::server::profile_turn::ADD_ACCOUNT_HINT;
use kwnt::server::scheduler;
use serde_json::json;

/// 3.5 days and 5 hours, in seconds.
const DAYS: i64 = 302_400;
const HOURS: i64 = 18_000;

/// The person's zone here. Tokyo has no summer time, so the expected line needs no zone data.
async fn in_tokyo() -> Env {
    let env = setup().await;
    env.state.db.set_setting("timezone", "Asia/Tokyo").await.unwrap();
    env
}

/// "Mon 4 Jan, 15:00 JST", or "15:00 JST" when `at` is today in Tokyo.
fn tokyo(at: DateTime<Utc>) -> String {
    let there = |t: DateTime<Utc>| t + Duration::hours(9);
    let day = if there(at).date_naive() > there(Utc::now()).date_naive() { "%a %-d %b, %H:%M JST" } else { "%H:%M JST" };
    there(at).format(day).to_string()
}

/// A prompt whose turn meets a usage limit that resets in `secs`.
fn limited(secs: i64) -> String {
    format!("Write the overview QUOTAALWAYS QUOTARESET:{secs}")
}

/// What the bots said in `chat`, once there are `n` lines of theirs.
async fn said(env: &Env, chat: &str, n: usize) -> Vec<String> {
    let lines = |all: Vec<Message>| all.into_iter().filter(|m| m.sender_role == "kwant").map(|m| m.text).collect::<Vec<_>>();
    wait_for("the bot's line", || async { lines(messages(env, chat).await).len() >= n }).await;
    wait_for("the turn to end", || async { env.state.turns.active_turns().is_empty() }).await;
    let lines = lines(messages(env, chat).await);
    assert_eq!(lines.len(), n, "{lines:?}");
    lines
}

async fn kept(env: &Env) -> Vec<ParkedTurn> {
    env.state.db.list_parked().await.unwrap()
}

/// When the one account here works again.
async fn reset(env: &Env) -> DateTime<Utc> {
    let states = env.state.db.list_profile_states().await.unwrap();
    states.values().filter_map(|s| s.limited_until).min().expect("the account is out")
}

/// A routine of `bot` in its direct chat comes due now and runs. `next` is when it runs again, for
/// one that repeats.
async fn routine_runs(env: &Env, bot: &str, secs: i64, next: Option<DateTime<Utc>>) -> String {
    let now = Utc::now();
    let schedule = match next {
        Some(next) => json!({"type": "daily", "time": next.format("%H:%M").to_string(), "tz": "UTC"}),
        None => json!({"type": "once", "at": (now + Duration::hours(1)).to_rfc3339()}),
    };
    let body = json!({"kwant_id": bot, "name": "Overview", "instructions": limited(secs), "schedule": schedule});
    let (s, r) = call(&env.app, "POST", "/api/routines", Some(body)).await;
    assert!(s.is_success(), "{r}");
    let id = r["id"].as_str().unwrap().to_string();
    due(env, &id).await;
    id
}

/// The routine's time has come.
async fn due(env: &Env, id: &str) {
    env.state.db.set_routine_schedule_state(id, Some(Utc::now() - Duration::seconds(5)), true, None).await.unwrap();
    assert_eq!(scheduler::tick(&env.state, Utc::now()).await, 1);
    wait_for("the run to end", || async {
        env.state.db.list_routine_runs(id, 10).await.unwrap().iter().all(|r| r.ended_at.is_some())
    })
    .await;
}

#[tokio::test]
async fn a_limit_of_days_names_the_day_and_says_once_what_to_do() {
    let env = in_tokyo().await;
    send_direct(&env, &env.a, &limited(DAYS), json!({})).await;
    let first = said(&env, &env.a, 1).await.remove(0);
    let line = format!("Every model is out until {}; I'll answer then.", tokyo(reset(&env).await));
    assert!(line.contains(", "), "the day: {line}");
    assert_eq!(first, format!("{line} {ADD_ACCOUNT_HINT}"));
    assert_eq!(kept(&env).await.len(), 1);

    // The next message in that chat: the short line. Another bot's chat hears it once too
    send_direct(&env, &env.a, "And the weather?", json!({})).await;
    assert_eq!(said(&env, &env.a, 2).await[1], line);
    send_direct(&env, &env.b, "Hello", json!({})).await;
    assert_eq!(said(&env, &env.b, 1).await[0], format!("{line} {ADD_ACCOUNT_HINT}"));
}

#[tokio::test]
async fn a_limit_of_hours_gets_no_advice() {
    let env = in_tokyo().await;
    send_direct(&env, &env.a, &limited(HOURS), json!({})).await;
    let line = said(&env, &env.a, 1).await.remove(0);
    assert!(line.starts_with("Every model is out until ") && line.ends_with("; I'll answer then."), "{line}");
}

#[tokio::test]
async fn a_daily_routine_isnt_kept_past_its_next_run() {
    let env = in_tokyo().await;
    let id = routine_runs(&env, &env.a, DAYS, Some(Utc::now() + Duration::hours(12))).await;
    let first = said(&env, &env.a, 1).await.remove(0);
    let line = format!("Every model is out until {}.", tokyo(reset(&env).await));
    assert_eq!(first, format!("{line} {ADD_ACCOUNT_HINT}"));
    assert!(kept(&env).await.is_empty(), "nothing is promised, so nothing is kept");

    // The next morning: the short line, and still nothing kept
    due(&env, &id).await;
    assert_eq!(said(&env, &env.a, 2).await[1], line);
    assert!(kept(&env).await.is_empty());

    // The person's own message in that chat is kept
    send_direct(&env, &env.a, "And the weather?", json!({})).await;
    assert!(said(&env, &env.a, 3).await[2].ends_with("; I'll answer then."));
    let rows = kept(&env).await;
    assert!(rows.len() == 1 && rows[0].prompt.contains("And the weather?"), "{rows:?}");
}

/// What the other app sent is in that run alone, so the routine's next run can't stand in for it.
#[tokio::test]
async fn a_webhook_call_to_a_daily_routine_is_kept_with_its_text() {
    let env = in_tokyo().await;
    let next = Utc::now() + Duration::hours(12);
    let schedule = json!({"type": "daily", "time": next.format("%H:%M").to_string(), "tz": "UTC"});
    let body = json!({"kwant_id": env.a, "name": "Orders", "instructions": limited(DAYS), "schedule": schedule});
    let (s, r) = call(&env.app, "POST", "/api/routines", Some(body)).await;
    assert!(s.is_success(), "{r}");
    let id = r["id"].as_str().unwrap();
    let (s, hook) = call(&env.app, "POST", &format!("/api/routines/{id}/webhook"), None).await;
    assert!(s.is_success(), "{hook}");
    let secret = [("x-kwant-secret", hook["secret"].as_str().unwrap())];
    let (s, v) = call_with(&env.app, "POST", &format!("/api/hooks/routines/{id}"), Some(json!({"order": "4711 paid"})), &secret).await;
    assert_eq!(s.as_u16(), 202, "{v}");
    assert!(said(&env, &env.a, 1).await[0].contains("; I'll answer then."));
    let rows = kept(&env).await;
    assert!(rows.len() == 1 && rows[0].prompt.contains("4711 paid"), "{rows:?}");
}

#[tokio::test]
async fn a_one_time_follow_up_is_kept() {
    let env = in_tokyo().await;
    routine_runs(&env, &env.a, DAYS, None).await;
    assert!(said(&env, &env.a, 1).await[0].contains("; I'll answer then."));
    assert_eq!(kept(&env).await.len(), 1);
}

#[tokio::test]
async fn a_daily_routine_whose_next_run_is_after_the_reset_is_kept() {
    let env = in_tokyo().await;
    routine_runs(&env, &env.a, HOURS, Some(Utc::now() + Duration::hours(12))).await;
    assert!(said(&env, &env.a, 1).await[0].ends_with("; I'll answer then."));
    assert_eq!(kept(&env).await.len(), 1);
}
