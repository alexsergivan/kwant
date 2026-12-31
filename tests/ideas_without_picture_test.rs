//! a-dinner-idea-is-no-picture: a message that asks for an idea nobody looks at ("the weather and a
//! dinner idea") is answered in one turn, with no word about mockups and no "No picture was
//! attached" under the reply. Ideas for a page still ask for a mockup of each, once.

mod common;

use common::*;
use std::time::Duration;

/// `NO_PICTURE_LINE` (src/server/picture_claims.rs).
const NO_PICTURE: &str = "No picture was attached to this reply.";

/// What each turn about the message tagged `tag` was told: the arguments of the CLI runs of `env`'s
/// server (they name its data folder) that quote it.
fn told(env: &Env, tag: &str) -> Vec<String> {
    let data = env.tmp.path().display().to_string();
    let files = std::fs::read_dir(prompts_dir()).unwrap().filter_map(|e| std::fs::read_to_string(e.ok()?.path()).ok());
    files.filter(|args| args.contains(&data) && args.contains(tag)).collect()
}

/// Sends `text` to the bot and waits until its `replies` replies are saved and it has nothing left
/// to run: a continuation would start on the same turn's slot, before the bot is idle.
async fn answered(env: &Env, text: &str, replies: usize) -> Vec<kwnt::db::models::Message> {
    let bot = env.a.clone();
    send_direct(env, &bot, text, serde_json::json!({})).await;
    let said = || async {
        let all = messages(env, &bot).await;
        all.into_iter().filter(|m| m.sender_role == "kwant").collect::<Vec<_>>()
    };
    wait_for("the replies", || async { said().await.len() >= replies }).await;
    wait_for("the bot to finish", || async { env.state.turns.active_turns().iter().all(|t| t.kwant_id != bot) }).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    said().await
}

#[tokio::test]
async fn a_dinner_idea_is_answered_in_one_turn_without_a_picture() {
    let env = setup().await;
    let replies = answered(&env, "Every morning at 7, can you post the weather and a dinner idea here? REPLYTAG:zqdinner", 1).await;
    assert_eq!(replies.len(), 1, "{replies:#?}");
    assert!(replies[0].text.contains("answer zqdinner") && !replies[0].text.contains(NO_PICTURE), "{}", replies[0].text);
    let told = told(&env, "zqdinner");
    assert_eq!(told.len(), 1, "one turn, nothing continued");
    assert!(!told[0].contains("[What to deliver]") && !told[0].contains("a mockup of each"), "{}", told[0]);
}

#[tokio::test]
async fn ideas_for_a_page_still_ask_for_mockups_once() {
    let env = setup().await;
    let replies = answered(&env, "Any ideas for the landing page? REPLYTAG:zqpage", 2).await;
    assert_eq!(replies.len(), 2, "{replies:#?}");
    assert!(!replies[0].text.contains(NO_PICTURE) && replies[1].text.contains(NO_PICTURE), "{replies:#?}");
    let told = told(&env, "zqpage");
    assert_eq!(told.len(), 2, "the turn and its one continuation");
    assert!(told.iter().all(|t| t.contains("a mockup of each")), "{told:#?}");
}
