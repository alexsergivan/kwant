//! Red proof for browser-outage-self-heals (item 2, bot-facing text): today, a bot browser tool
//! with no browser available is told "Start Docker and restart the browser" - asking the bot to
//! fix kwant's own host, which is how the Dec 7 incident's bad behavior happened (a bot asking
//! Oleks to restart Docker). The fix (branch kit-browser-outage-self-heals) replaces this with
//! text that says kwant is bringing its own browser back and the bot should retry or end its
//! turn. This test is never meant to merge.
use kwnt::tools::ToolRunner;
use serde_json::json;

#[tokio::test]
async fn bot_facing_text_still_asks_the_bot_to_fix_the_host() {
    let tmp = tempfile::tempdir().unwrap();
    let runner = ToolRunner::new(tmp.path().to_path_buf());

    let err = runner.execute("browser_navigate", &json!({ "url": "https://example.com" })).await.unwrap_err();
    let lower = err.to_string().to_lowercase();
    assert!(!lower.contains("docker"), "today's bot-facing text still blames Docker: {err}");
}
