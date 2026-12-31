//! short-claude-limit-isnt-out-of-usage: asked too often for a moment, Claude Code says "Server is
//! temporarily limiting requests (not your usage limit)". kwnt found "usage limit" in it, took the
//! account as out of usage for an hour, and with one account every bot waited. Now the turn ends
//! with Claude's sentence, as any other error of its does, and the account stays in use.

use crate::common::*;
use serde_json::json;

const SHORT_LIMIT: &str =
    "API Error: Server is temporarily limiting requests (not your usage limit) · This request would exceed your rate limit.";

/// No account is marked and no turn waits for a reset.
async fn nothing_waits(env: &Env) {
    for s in env.state.db.list_profile_states().await.unwrap().into_values() {
        assert!(s.limited_until.is_none() && s.last_error.as_deref() != Some("quota"), "{}: {:?}", s.profile_id, s.last_error);
    }
    let parked = env.state.db.list_parked().await.unwrap();
    assert!(parked.is_empty(), "{parked:?}");
}

#[tokio::test]
async fn a_short_rate_limit_keeps_no_bot_waiting() {
    let env = setup().await;
    send_direct(&env, &env.a, &format!("SHORTLIMIT_first {}", late_error_marker(SHORT_LIMIT)), json!({})).await;
    let reply = wait_reply(&env, &env.a, "").await;
    assert_eq!(reply.text, SHORT_LIMIT);
    nothing_waits(&env).await;

    // Another bot on the same account answers at once
    send_direct(&env, &env.b, "REPLYTAG:shortlimit_b", json!({})).await;
    let reply = wait_reply(&env, &env.b, "").await;
    assert_eq!(reply.text, "answer shortlimit_b");
}

#[tokio::test]
async fn a_short_rate_limit_after_a_tool_runs_nothing_again() {
    let env = setup().await;
    let steps = stream_lines_marker(&[
        json!({"type": "assistant", "message": {"id": "msg_sl", "content": [{"type": "tool_use", "id": "toolu_sl", "name": "Bash", "input": {"command": "./send.sh"}}]}}),
        json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "toolu_sl", "content": "sent"}]}}),
    ]);
    send_direct(&env, &env.a, &format!("SHORTLIMIT_midway {steps} {}", late_error_marker(SHORT_LIMIT)), json!({})).await;
    let reply = wait_reply(&env, &env.a, "").await;
    assert_eq!(reply.text, SHORT_LIMIT);
    nothing_waits(&env).await;
    assert_eq!(invocations_with("SHORTLIMIT_midway").len(), 1, "one call for one message");
}
