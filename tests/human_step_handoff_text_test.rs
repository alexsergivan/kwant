//! human-step-no-ask-no-prompt-leak: a team lead's step closes in a channel where nothing else
//! was asked, and the turn it starts hands work on with an @mention. The teammate's task is
//! titled and worded from a plain, true line, never from the bot's own resume prompt ("[The person
//! did the browser step you asked for earlier] … Look at the browser page again"; for a CAPTCHA
//! nobody solved, "[Nobody solved the CAPTCHA in time, so the step was closed] … Don't wait for it").
//! Its own file so it merges either way with #1940, which adds to tests/human_step_test.rs.

mod common;

use axum::http::StatusCode;
use base64::Engine as _;
use common::*;
use kwnt::server::continuity::{SelfScope, TurnOrigin};
use kwnt::server::mcp_runtime;
use serde_json::{json, Value};
use std::time::Duration;

/// Waits until `ctx` has an open step, and returns it.
async fn open_step(env: &Env, ctx: &str) -> Value {
    for _ in 0..300 {
        let (s, list) = call(&env.app, "GET", &format!("/api/human-steps?status=open&context_id={ctx}"), None).await;
        assert_eq!(s, StatusCode::OK);
        if let Some(step) = list.as_array().and_then(|l| l.first()) {
            return step.clone();
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("no open human step in {ctx}");
}

/// A turn of bot `a` in team channel `channel` that nobody asked anything in (a routine's run,
/// say), as the CLI sees it: its token for kwnt's self tools.
async fn channel_turn_token(env: &Env, channel: &str, turn_id: &str) -> String {
    let bot = env.state.db.get_kwant(&env.a).await.unwrap().unwrap();
    let scope = SelfScope {
        kwant_id: bot.id.clone(),
        kwant_name: bot.name.clone(),
        origin: Some(TurnOrigin { channel_id: Some(channel.into()), ..Default::default() }),
        cancel: Some(tokio_util::sync::CancellationToken::new()),
        turn_id: Some(turn_id.into()),
        sandbox_target: Some(bot.id.clone()),
        ..Default::default()
    };
    mcp_runtime::prepare_turn_with_self(&env.state, &bot, Some(turn_id.into()), None, Some(scope)).await.unwrap().1
}

#[tokio::test]
async fn a_hand_off_after_a_step_in_a_chat_nobody_asked_in_never_carries_the_resume_prompt() {
    let env = setup().await;
    env.state.human_steps.set_wait(Duration::from_millis(300));
    let (s, v) = call(&env.app, "POST", "/api/teams", Some(json!({"name": "pods", "lead_kwant_id": env.a, "member_kwants": [env.a, env.b]}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (_, channels) = call(&env.app, "GET", "/api/channels", None).await;
    let channel = channels.as_array().unwrap().iter().find(|c| c["name"] == "team-pods").unwrap()["id"].as_str().unwrap().to_string();
    let a_name = env.state.db.get_kwant(&env.a).await.unwrap().unwrap().name;
    let b_name = env.state.db.get_kwant(&env.b).await.unwrap().unwrap().name;

    // The resumed turn's prompt quotes the step's reason, so the reason says what that turn replies.
    // The @mention stands on a line of its own, so `handoff_title` has nothing to name the task
    // after and the title comes from what was asked in the chat (`first_line(user_prompt)`, where
    // the resume prompt leaked); "@B, please …" on one line would title it "Please …" instead.
    let after_done = format!("Signed in, thanks.\n\n@{b_name}\nPlease upload and publish NO_ASK_HANDOFF_E10 now.");
    let reason = format!(
        "Please sign in to RSS.com. REPLYTEXT:{}",
        base64::engine::general_purpose::STANDARD.encode(after_done.as_bytes())
    );
    let token = channel_turn_token(&env, &channel, "turn-no-ask").await;
    let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "request_human_step", "arguments": {"kind": "other", "reason": reason}}});
    let (code, v) = call_with(&env.app, "POST", "/api/mcp/self", Some(body), &[("authorization", format!("Bearer {token}").as_str())]).await;
    assert_eq!(code, StatusCode::OK, "{v}");
    let step = open_step(&env, &channel).await;
    let id = step["id"].as_str().unwrap();
    assert_eq!(step["kwant_id"], env.a.as_str(), "{step}");
    let asked: Vec<String> = messages(&env, &channel).await.into_iter().filter(|m| m.sender_role == "user").map(|m| m.text).collect();
    assert!(asked.is_empty(), "nothing was asked in the channel: {asked:?}");

    let (code, v) = call(&env.app, "POST", &format!("/api/human-steps/{id}/done"), None).await;
    assert_eq!(code, StatusCode::OK, "{v}");
    assert_eq!(v["resumed"], "new_turn");
    wait_reply(&env, &channel, "NO_ASK_HANDOFF_E10").await;
    let handed = || async {
        env.state.db.list_delegations(Some(&env.a), None, 50).await.unwrap().into_iter().find(|d| d.specialist_kwant_id == env.b)
    };
    wait_for("the hand-off to the teammate named after the Done", || async { handed().await.is_some() }).await;
    let d = handed().await.unwrap();

    for (what, text) in [("title", &d.title), ("task", &d.task)] {
        assert!(!text.trim().is_empty(), "the {what} is never empty");
        for leak in ["[The person did the browser step", "Look at the browser page again", "Step: Please sign in", "REPLYTEXT"] {
            assert!(!text.contains(leak), "the {what} carries the bot's resume prompt ({leak}): {text}");
        }
    }
    assert!(!d.title.starts_with('['), "{}", d.title);
    assert!(d.title.contains(&a_name), "the title says whose step it was: {}", d.title);
    assert!(d.task.contains("NO_ASK_HANDOFF_E10"), "the teammate still gets the lead's ask: {}", d.task);
}
