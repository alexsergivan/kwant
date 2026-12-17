//! limit-5-hour-wording: a replay of Oleks's kwant on Dec 16. At 18:56 Claude Code answered every
//! turn with "You've hit your 5-hour limit · resets 9pm (UTC)"; kwnt didn't know that wording, so
//! StudioLead posted it as its reply four times, two hand-offs failed with "0 attempts" and nothing
//! was parked for the 21:00 reset. Now a team-chat turn and a hand-off that get that line wait for
//! the reset like any other usage limit, and the line is never saved as the bot's reply.

use crate::common::*;
use axum::http::StatusCode;
use chrono::{DateTime, Duration, Timelike, Utc};
use serde_json::json;

/// A reset hour 3 h ahead (so the wait is hours, not seconds), and the instant the fake's
/// "resets <h>pm (UTC)" means: the next time UTC reads <h>:00.
fn reset_hour() -> (u32, DateTime<Utc>) {
    let now = Utc::now();
    let h = (now + Duration::hours(3)).hour();
    let mut at = now.date_naive().and_hms_opt(h, 0, 0).unwrap().and_utc();
    if at <= now {
        at += Duration::days(1);
    }
    (h, at)
}

/// The bot never posted the limit line as its reply.
fn no_limit_line_reply(msgs: &[kwnt::db::models::Message]) {
    for m in msgs.iter().filter(|m| m.sender_role == "kwant") {
        assert!(!m.text.contains("hit your 5-hour limit"), "saved as a reply: {}", m.text);
        assert!(!kwnt::profiles::classify::is_limit_line(&m.text), "saved as a reply: {}", m.text);
    }
}

async fn utc_clock(env: &Env) {
    env.state.db.set_setting(kwnt::server::bot_actions::TIMEZONE_SETTING, "UTC").await.unwrap();
}

#[tokio::test]
async fn a_team_turn_that_hits_the_5_hour_limit_waits_for_the_reset() {
    let env = setup().await;
    utc_clock(&env).await;
    let (s, v) = call(&env.app, "POST", "/api/teams", Some(json!({"name": "song-studio", "lead_kwant_id": env.a, "member_kwants": [env.a, env.b]}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (_, channels) = call(&env.app, "GET", "/api/channels", None).await;
    let channel = channels.as_array().unwrap().iter().find(|c| c["name"] == "team-song-studio").unwrap()["id"].as_str().unwrap().to_string();

    // Named, so it is A's turn whichever member the router would pick
    let (h, at) = reset_hour();
    let a_name = env.state.db.get_kwant(&env.a).await.unwrap().unwrap().name;
    let prompt = format!("@{a_name} build step 2 LIMIT5H:t5:{h} REPLYTAG:t5done");
    let (s, v) = call(&env.app, "POST", "/api/chat/send", Some(json!({"channel_id": channel, "prompt": prompt, "sender_id": "user"}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");

    let notice = wait_reply(&env, &channel, "I'll answer then").await;
    let clock = format!("{h:02}:00");
    assert!(notice.text.contains("Every model is out until") && notice.text.contains(&clock), "{}", notice.text);

    // Parked until the provider's reset, not the 60-minute fallback
    let rows = env.state.db.list_parked().await.unwrap();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].status, "pending");
    assert_eq!(rows[0].kwant_id, env.a);
    assert_eq!(rows[0].channel_id.as_deref(), Some(channel.as_str()));
    assert_eq!(rows[0].retry_at, at);
    assert!(rows[0].prompt.contains("REPLYTAG:t5done"));

    no_limit_line_reply(&messages(&env, &channel).await);
    assert_eq!(invocations_with("LIMIT5H:t5").len(), 1, "one call, no retry before the reset");
}

#[tokio::test]
async fn a_hand_off_that_hits_the_5_hour_limit_waits_for_the_reset() {
    let env = setup().await;
    utc_clock(&env).await;
    let (h, at) = reset_hour();
    let (s, d) = call(
        &env.app,
        "POST",
        "/api/delegations",
        Some(json!({
            "lead_kwant_id": env.a, "specialist_kwant_id": env.b, "kwant_id": env.a,
            "task": format!("Do Task 8 LIMIT5H:h5:{h} REPLYTAG:h5done"), "title": "Task 8", "continue_lead": false,
        })),
    )
    .await;
    assert_eq!(s.as_u16(), 202, "{d}");
    let id = d["id"].as_str().unwrap().to_string();

    wait_for("the lead chat to hear about the limit", || async {
        messages(&env, &env.a).await.iter().any(|m| m.text.contains("hit a usage limit") && m.text.contains("will retry"))
    })
    .await;
    let lead = messages(&env, &env.a).await;
    let notice = lead.iter().find(|m| m.text.contains("hit a usage limit")).unwrap();
    assert!(notice.text.contains("“Task 8”"), "{}", notice.text);
    assert!(notice.text.contains(&format!("⏳ kwnt will retry this once at {h:02}:00 UTC")) || notice.text.contains(&format!("tomorrow at {h:02}:00 UTC")), "{}", notice.text);

    // Still open and parked until the reset: not failed after "0 attempts"
    let live = env.state.db.get_delegation(&id).await.unwrap().unwrap();
    assert_eq!(live.status, "running", "it waits for the reset");
    let rows = env.state.db.list_parked().await.unwrap();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].delegation_id.as_deref(), Some(id.as_str()));
    assert_eq!(rows[0].kwant_id, env.b);
    assert_eq!(rows[0].retry_at, at);

    // The card's "waits for the usage limit · back <h>:00" comes from retry_at on the record
    let (s, rec) = call(&env.app, "GET", &format!("/api/delegations/{id}"), None).await;
    assert_eq!(s.as_u16(), 200);
    let got = DateTime::parse_from_rfc3339(rec["retry_at"].as_str().expect("retry_at on the record")).unwrap();
    assert_eq!(got.with_timezone(&Utc), at);

    // Neither the hand-off's thread nor the lead's chat has the limit line as a reply
    no_limit_line_reply(&messages(&env, &live.thread_id).await);
    no_limit_line_reply(&lead);
    assert_eq!(invocations_with("LIMIT5H:h5").len(), 1, "one call, no retry before the reset");
}
