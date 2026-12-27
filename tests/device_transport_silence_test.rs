//! mac-link S1b: a Mac that freezes in the middle of a step loses that step after 45 seconds, and
//! only that step. Its own binary, because the test clock is process-wide.

#[path = "common/mac_bots.rs"]
mod mac_bots;

use kwnt::{
    clock,
    device_link::proto::{MacFrame, SILENT_AFTER},
};
use mac_bots::env;
use serde_json::json;
use std::sync::Arc;

#[tokio::test]
async fn a_frozen_step_is_lost_and_one_the_mac_still_works_on_isnt() {
    let env = env().await;
    let (_mac, mut work, _) = env.mac_with_echo(&["sleep", "peek"]).await;
    let turn = env.turn(&env.bot("Ada", "off").await).await;
    let echo = Arc::new(turn.direct("echo").await);
    let begin = |tool: &'static str| {
        let echo = echo.clone();
        tokio::spawn(async move {
            match echo.call_tool(tool, json!({})).await {
                Ok(done) => done.text,
                Err(e) => e.to_string(),
            }
        })
    };
    let (frozen, busy) = (begin("sleep"), begin("peek"));
    let busy_step = work.step("peek").await.id;
    let frozen_step = work.step("sleep").await.id;

    // The Mac answers other things meanwhile, and says it still works on one of the two
    let most_of_it = SILENT_AFTER.as_secs() as i64 - 15;
    clock::set_test_offset(most_of_it);
    work.send(MacFrame::Working { id: busy_step.clone() });
    assert_eq!(echo.call_tool("echo", json!({ "text": "here" })).await.unwrap().text, "here");

    clock::set_test_offset(most_of_it + 20);
    assert_eq!(frozen.await.unwrap(), "The connection to Studio Mac was lost during this step. It may or may not have finished. Check before trying again.");
    assert!(!busy.is_finished());
    assert_eq!(env.state.device_links.connected(), 1, "the Mac itself is there");

    // An answer that comes after all changes nothing
    work.answer(&frozen_step, "too late");
    work.answer(&busy_step, "rested");
    assert_eq!(busy.await.unwrap(), "rested");
    clock::set_test_offset(0);
}
