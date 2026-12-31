//! one-ask-one-reply (#1808, #1809, server part S1-S2 of UX tracker #1818).
//!
//! S1: the delivery check's Link continuation ("your reply has no link to it", `LINK_PROMPT`) only
//! runs for a turn that changed something (edited or wrote a file, committed, pushed). A question
//! answered without edits gets one reply, never a second one saying "There's no PR or branch to
//! link".
//! S2: a continuation's reply names the reply it continues in `meta.continues` (that reply's
//! message id, a string), so the chat can fold it under the first reply, and says why it ran in
//! `meta.continue_reason` (one plain sentence). The contract is in
//! autonomy/one-ask-one-reply/impl.md, "Contract for Iris".
//!
//! The bot's folder is a git repository (a `.git` folder), so "Can you fix …" and "Fix …" are firm
//! Change plans, and the fake claude's reply has no link.

mod common;

use common::*;
use serde_json::{json, Value};
use std::path::Path;
use std::time::Duration;

/// The start of kwant's continuation prompt for a Change with no link (`LINK_PROMPT`).
const CONTINUATION: &str = "your reply has no link to it";

/// The bot's folder made a git repository, so the person's "Fix ..." is a Change.
fn in_a_repo(env: &Env, kwant: &str) {
    let ws = kwnt::tools::bot_workspace(&env.tmp.path().join("data"), kwant);
    std::fs::create_dir_all(ws.join(".git")).unwrap();
}

/// The request a CLI run answers: its prompt's current request, without the chat history.
fn request_of(args: &str) -> &str {
    let prompt = args.rsplit_once("\n-p\n").map_or(args, |(_, p)| p);
    prompt.rsplit_once("### Current User Request:\n").map_or(prompt, |(_, r)| r)
}

/// The fake names each record `<pid>-<time_ns>`, written as the CLI starts.
fn started_at(path: &Path) -> Option<u128> {
    path.file_name()?.to_str()?.split_once('-')?.1.parse().ok()
}

/// The CLI runs of `env`'s server, oldest first: the request each answers.
fn runs(env: &Env) -> Vec<String> {
    let data = env.tmp.path().display().to_string();
    let mut out: Vec<(u128, String)> = std::fs::read_dir(prompts_dir())
        .unwrap()
        .filter_map(|e| {
            let path = e.ok()?.path();
            let started = started_at(&path)?;
            let args = std::fs::read_to_string(&path).ok()?;
            args.contains(&data).then(|| (started, request_of(&args).to_string()))
        })
        .collect();
    out.sort();
    out.into_iter().map(|(_, r)| r).collect()
}

fn continuations(env: &Env) -> usize {
    runs(env).iter().filter(|r| r.contains(CONTINUATION)).count()
}

fn meta_of(m: &kwnt::db::models::Message) -> Value {
    m.meta.as_deref().and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default()
}

fn bot_idle(env: &Env, kwant: &str) -> bool {
    env.state.turns.active_turns().iter().all(|t| t.kwant_id != kwant)
}

/// The bot's replies, oldest first, without the file cards it shared.
async fn replies_of(env: &Env, kwant: &str) -> Vec<kwnt::db::models::Message> {
    let msgs = messages(env, kwant).await;
    msgs.into_iter().filter(|m| m.sender_role == "kwant" && !m.meta.as_deref().is_some_and(|s| s.contains(r#""kind":"file""#))).collect()
}

/// A turn that edits one file: claude's `Edit` tool call and its result.
fn edits_a_file() -> String {
    stream_lines_marker(&[
        json!({"type": "assistant", "message": {"id": "msg_oaq", "content": [{"type": "tool_use", "id": "toolu_oaq", "name": "Edit", "input": {"file_path": "src/login.rs", "old_string": "30", "new_string": "60"}}]}}),
        json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "toolu_oaq", "is_error": false, "content": "ok"}]}}),
    ])
}

/// Waits for `n` replies and the bot to go idle, then a little longer for a continuation that
/// would start late.
async fn settle(env: &Env, kwant: &str, n: usize) -> Vec<kwnt::db::models::Message> {
    wait_for(&format!("{n} replies"), || async { replies_of(env, kwant).await.len() >= n }).await;
    wait_for("the bot to finish", || async { bot_idle(env, kwant) }).await;
    tokio::time::sleep(Duration::from_millis(800)).await;
    wait_for("the bot to finish", || async { bot_idle(env, kwant) }).await;
    replies_of(env, kwant).await
}

/// #1808 / #1809: a question asking for a fix, answered without touching a file, gets one reply.
/// Before S1 its firm Change plan had no link, so a second turn ran LINK_PROMPT and the bot
/// answered it with "There's no PR or branch to link…".
#[tokio::test]
async fn a_question_turn_with_no_edits_gets_no_link_continuation() {
    let env = setup().await;
    let a = env.a.clone();
    in_a_repo(&env, &a);

    send_direct(&env, &a, "Can you fix the login timeout? REPLYTAG:oaqask", json!({})).await;
    let replies = settle(&env, &a, 1).await;
    assert_eq!(replies.len(), 1, "one ask, one reply: {replies:#?}");
    assert_eq!(replies[0].text, "answer oaqask");
    assert_eq!(continuations(&env), 0, "no LINK_PROMPT turn: {:#?}", runs(&env));
    let delivery = &meta_of(&replies[0])["delivery"];
    assert_eq!(delivery["continues"], json!(false), "{delivery}");
    assert!(meta_of(&replies[0]).get("continues").is_none(), "the first reply continues nothing");
    assert!(meta_of(&replies[0]).get("continue_reason").is_none());
}

/// The same with a plain request: "Fix …" answered without any edit gets one reply too.
#[tokio::test]
async fn a_change_ask_with_no_edits_gets_no_link_continuation() {
    let env = setup().await;
    let a = env.a.clone();
    in_a_repo(&env, &a);

    send_direct(&env, &a, "Fix the login timeout. REPLYTAG:oaqnoedit", json!({})).await;
    let replies = settle(&env, &a, 1).await;
    assert_eq!(replies.len(), 1, "{replies:#?}");
    assert_eq!(continuations(&env), 0, "{:#?}", runs(&env));
}

/// S1 keeps the continuation where it finishes half-done work: a turn that edited a file and gave
/// no link is continued once. S2: that continuation's reply names the first reply in
/// `meta.continues`, as a string; the first reply has no `continues`.
#[tokio::test]
async fn a_continuation_carries_meta_continues() {
    let env = setup().await;
    let a = env.a.clone();
    in_a_repo(&env, &a);

    send_direct(&env, &a, &format!("Fix the login timeout. {} REPLYTAG:oaqedit", edits_a_file()), json!({})).await;
    let replies = settle(&env, &a, 2).await;
    assert_eq!(replies.len(), 2, "the reply and its one continuation: {replies:#?}");
    assert_eq!(continuations(&env), 1, "{:#?}", runs(&env));
    let (first, second) = (meta_of(&replies[0]), meta_of(&replies[1]));
    assert_eq!(first["delivery"]["continues"], json!(true), "{first}");
    assert!(first.get("continues").is_none(), "{first}");
    assert_eq!(second["continues"], json!(replies[0].id), "the continuation points at the first reply: {second}");
    assert!(second["continues"].is_string(), "{second}");
    // ...and says why it ran, in one plain sentence (the label without its prefix)
    assert_eq!(second["continue_reason"], json!("The reply was missing what the person expected"), "{second}");
    assert!(first.get("continue_reason").is_none(), "{first}");
}

/// sent-back-only-when-something-is-missing: "Let's publish this game" with an edit on the way got
/// a second go for a PR link, though publishing had none to give. One ask, one reply.
#[tokio::test]
async fn publishing_what_is_built_is_not_sent_back_for_a_pr_link() {
    let env = setup().await;
    let a = env.a.clone();
    in_a_repo(&env, &a);

    send_direct(&env, &a, &format!("Let's publish this game. {} REPLYTAG:oaqpublish", edits_a_file()), json!({})).await;
    let replies = settle(&env, &a, 1).await;
    assert_eq!(replies.len(), 1, "one ask, one reply: {replies:#?}");
    assert_eq!(continuations(&env), 0, "no second go for a link: {:#?}", runs(&env));
}

/// The start of kwant's continuation prompt for a claimed deploy no deploy step made.
const DEPLOY_CONTINUATION: &str = "no deploy step in this reply worked";

/// One ask in a space with Dev mode on that the bot answers with `reply` and no tool: its replies
/// and how many turns asked it to prove a deploy.
async fn answered_in_dev_mode(reply: &str) -> (Vec<kwnt::db::models::Message>, usize) {
    use base64::Engine;
    let env = setup().await;
    let a = env.a.clone();
    let space = env.state.db.get_kwant(&a).await.unwrap().unwrap().space_id;
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();
    let text = base64::engine::general_purpose::STANDARD.encode(reply);
    send_direct(&env, &a, &format!("How is it going? REPLYTEXT:{text}"), json!({})).await;
    let replies = settle(&env, &a, 1).await;
    let asked = runs(&env).iter().filter(|r| r.contains(DEPLOY_CONTINUATION)).count();
    (replies, asked)
}

/// With Dev mode on, a reply that a podcast episode is live, or one with a "Live check" heading,
/// is no deploy: one reply, and no second turn to prove a deploy nobody spoke of.
#[tokio::test]
async fn an_episode_that_is_live_is_not_sent_back_to_prove_a_deploy() {
    let mut sent_back = Vec::new();
    for reply in [
        "**The Example Show is live.** Episode 3 went live on Thursday.",
        "The tests pass.\n\n**Live check (Task 7):** the form saves on the dev server.",
        "**Episode 3 is live:** the title, published today.",
    ] {
        let (replies, asked) = answered_in_dev_mode(reply).await;
        assert_eq!(replies[0].text, reply);
        if replies.len() != 1 || asked != 0 {
            sent_back.push((reply, replies.len(), asked));
        }
    }
    assert!(sent_back.is_empty(), "sent back to prove a deploy (reply, replies, extra turns): {sent_back:#?}");
}

/// ...while a deploy no deploy step made is still sent back once, and then gets kwant's line.
#[tokio::test]
async fn a_claimed_deploy_is_still_sent_back_once() {
    let (replies, asked) = answered_in_dev_mode("Deployed to production. The site is now live.").await;
    assert_eq!((replies.len(), asked), (2, 1), "{replies:#?}");
    assert_eq!(meta_of(&replies[1])["continues"], json!(replies[0].id));
    assert!(replies[1].text.contains("_kwant: No deploy step worked in this reply"), "{}", replies[1].text);
}

/// A `curl` of the live site that worked, streamed before the reply.
fn reads_the_live_site() -> String {
    stream_lines_marker(&[
        json!({"type": "assistant", "message": {"id": "msg_live", "content": [{"type": "tool_use", "id": "toolu_live", "name": "Bash", "input": {"command": "curl -s https://example.com/version.txt"}}]}}),
        json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "toolu_live", "is_error": false, "content": "5"}]}}),
    ])
}

/// sent-back-only-when-something-is-missing: a bot that read the live site says "version 5 is
/// live". The second go lets it keep that, and kwant adds no line that contradicts it. Before, it
/// was told not to say it's live, and took a true line back.
#[tokio::test]
async fn a_live_version_the_bot_read_is_kept() {
    const KEPT: &str = "Version 5 is live. I read it from the site's version file in this chat.";
    let env = setup().await;
    let a = env.a.clone();
    let space = env.state.db.get_kwant(&a).await.unwrap().unwrap().space_id;
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();
    plan_replies("oaolive", &["Version 5 is live.", KEPT]);
    // Not "which version do people see?": "see" makes the plan expect a picture, and a reply
    // without one gets its own line for that
    send_direct(&env, &a, &format!("Which version is live? {} REPLYSEQ:oaolive", reads_the_live_site()), json!({})).await;

    let replies = settle(&env, &a, 2).await;
    assert_eq!(replies.len(), 2, "{replies:#?}");
    assert_eq!((replies[0].text.as_str(), replies[1].text.as_str()), ("Version 5 is live.", KEPT));
    let sent_back: Vec<String> = runs(&env).into_iter().filter(|r| r.contains(DEPLOY_CONTINUATION)).collect();
    assert_eq!(sent_back.len(), 1, "{sent_back:#?}");
    assert!(sent_back[0].contains("you checked it, keep it and say how you checked"), "{}", sent_back[0]);
}

/// a-look-counts-after-the-last-step: one ask in a space with Dev mode on that the bot answers
/// twice with "The fix is live." after the steps `calls` (`(tool, arguments)`): its replies.
async fn live_twice_after(tag: &str, calls: &[(&str, Value)]) -> Vec<kwnt::db::models::Message> {
    let env = setup().await;
    let a = env.a.clone();
    let space = env.state.db.get_kwant(&a).await.unwrap().unwrap().space_id;
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();
    let lines: Vec<Value> = calls
        .iter()
        .enumerate()
        .flat_map(|(i, (tool, input))| {
            let id = format!("toolu_{tag}{i}");
            [
                json!({"type": "assistant", "message": {"id": format!("msg_{tag}{i}"), "content": [{"type": "tool_use", "id": id, "name": tool, "input": input}]}}),
                json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": id, "is_error": false, "content": "ok"}]}}),
            ]
        })
        .collect();
    plan_replies(tag, &["The fix is live.", "The fix is live."]);
    send_direct(&env, &a, &format!("Which version is live? {} REPLYSEQ:{tag}", stream_lines_marker(&lines)), json!({})).await;
    settle(&env, &a, 2).await
}

/// A bot that read the live site, edited and says twice that the fix is live has not seen it live.
#[tokio::test]
async fn a_live_line_read_before_the_edit_still_gets_kwants_line() {
    let look = ("Bash", json!({"command": "curl -s https://example.com/version.txt"}));
    let edit = ("Edit", json!({"file_path": "src/login.rs", "old_string": "30", "new_string": "60"}));
    let replies = live_twice_after("oaolookedit", &[look, edit]).await;
    assert_eq!(replies.len(), 2, "{replies:#?}");
    assert!(replies[1].text.contains("_kwant: No deploy step worked in this reply"), "{}", replies[1].text);
}

/// ...and one that looked after the edit keeps it with no line. Passes before and after.
#[tokio::test]
async fn a_live_line_read_after_the_edit_is_kept() {
    let edit = ("Edit", json!({"file_path": "src/login.rs", "old_string": "30", "new_string": "60"}));
    let look = ("Bash", json!({"command": "curl -s https://example.com/version.txt"}));
    let replies = live_twice_after("oaoeditlook", &[edit, look]).await;
    assert_eq!(replies.len(), 2, "{replies:#?}");
    assert_eq!(replies[1].text, "The fix is live.");
}

/// ...while a deploy said with no deploy step gets no such way out, and "it's live" said twice
/// with no look at all still gets kwant's line.
#[tokio::test]
async fn a_live_line_nobody_checked_still_gets_kwants_line() {
    let (replies, asked) = answered_in_dev_mode("Version 5 is live.").await;
    assert_eq!((replies.len(), asked), (2, 1), "{replies:#?}");
    assert!(replies[1].text.contains("_kwant: No deploy step worked in this reply"), "{}", replies[1].text);
    let (replies, asked) = answered_in_dev_mode("Deployed to production.").await;
    assert_eq!((replies.len(), asked), (2, 1), "{replies:#?}");
    assert!(replies[1].text.contains("_kwant: No deploy step worked in this reply"), "{}", replies[1].text);
}

/// own-upload-backs-its-live: in a space with Dev mode on, the bot asks whether it may publish and
/// hears `answer` after its turn ended. The turn with the answer runs one long command, saved cut
/// inside the name of the upload script it ends with, and says "Version 6 is live.": the replies of
/// that turn on, and how many turns asked the bot to prove a deploy.
async fn live_after_the_answer(tag: &str, answer: &str) -> (Vec<kwnt::db::models::Message>, usize) {
    let env = setup().await;
    let a = env.a.clone();
    let space = env.state.db.get_kwant(&a).await.unwrap().unwrap().space_id;
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();
    env.state.questions.set_wait(Duration::from_millis(300));
    let ask = json!({
        "question": "The fix is ready. May it go on the public page?",
        "choices": ["Yes, publish it", "Not yet"],
        "why_you": "outside",
        "checked": "The build passes.",
    });
    send_direct(&env, &a, &format!("How is it going? {} REPLYTAG:{tag}asked", call_tool_marker("ask_user", ask)), json!({})).await;
    // The card, and the reply that ends the turn
    let before = settle(&env, &a, 2).await.len();
    let open = env.state.db.list_questions(Some("open"), Some(&a), None).await.unwrap();
    assert_eq!(open.len(), 1, "{open:#?}");

    let command = format!("npm run build:all && echo '{}' && python3 tools/upload.py --all site.zip", "checked ".repeat(56));
    let id = format!("toolu_{tag}");
    let steps = stream_lines_marker(&[
        json!({"type": "assistant", "message": {"id": format!("msg_{tag}"), "content": [{"type": "tool_use", "id": id, "name": "Bash", "input": {"command": command}}]}}),
        json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": id, "is_error": false, "content": "ok"}]}}),
    ]);
    plan_replies(tag, &["Version 6 is live."]);
    let answer = json!({ "text": format!("{answer} {steps} REPLYSEQ:{tag}") });
    let (status, body) = call(&env.app, "POST", &format!("/api/questions/{}/answer", open[0].id), Some(answer)).await;
    assert_eq!((status.as_u16(), &body["resumed"]), (200, &json!("new_turn")), "{body}");
    let replies = settle(&env, &a, before + 1).await.split_off(before);
    let saved = meta_of(&replies[0])["activity"]["steps"].to_string();
    assert!(saved.contains("python3 tools/") && !saved.contains("tools/upload.py"), "the saved command is cut in the name: {saved}");
    let asked = runs(&env).iter().filter(|r| r.contains(DEPLOY_CONTINUATION)).count();
    (replies, asked)
}

/// The person said yes to publishing it and the bot did something after that: one reply, no second
/// go and no line from kwant.
#[tokio::test]
async fn a_live_line_after_a_yes_and_an_upload_is_one_reply() {
    let (replies, asked) = live_after_the_answer("oaoyes", "Yes, publish it.").await;
    assert_eq!((replies.len(), asked), (1, 0), "{replies:#?}");
    assert_eq!(replies[0].text, "Version 6 is live.");
}

/// ...and after "Not yet" it is sent back once, as before.
#[tokio::test]
async fn a_live_line_after_not_yet_is_still_sent_back_once() {
    let (replies, asked) = live_after_the_answer("oaonotyet", "Not yet.").await;
    assert_eq!((replies.len(), asked), (2, 1), "{replies:#?}");
    assert!(replies[1].text.contains("_kwant: No deploy step worked in this reply"), "{}", replies[1].text);
}
