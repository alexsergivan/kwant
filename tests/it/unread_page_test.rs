//! unread-page-settles-nothing: a step that may have gone out and got no answer stays open until
//! somebody saw the page. A later step that worked while the page couldn't be read after it, or an
//! address a site rule blocked before it opened, says nothing about it.

use crate::common::*;
use crate::lost_browser_answer_test::{browser_that_drops, lost_send, scroll, token_of_running};
use crate::restart_browser_step_test::{browser_tool, env_with, restart, running, send, start, Dropped, FakeBrowser};
use crate::unwatched_busy_send_test::{ran_once, CHECK};
use kwnt::db::waiting::STOPPED;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;

fn open() -> Value {
    json!({"url": "https://example.com/"})
}

/// Typing "Send" may reach outside, and the fake browser answers it whatever it drops.
fn typed_send() -> Value {
    json!({"action": "type", "text": "Send"})
}

/// From here on the page can't be read, or can again; every other step is answered.
fn reads_are_dropped(browser: &FakeBrowser, dropped: bool) {
    *browser.drops.lock().unwrap() = dropped.then_some(Dropped::Read);
}

/// The bot's call works, and its answer shows the page only when it was `read`.
async fn works(env: &Env, token: &str, tool: &str, args: Value, read: bool) {
    let (text, failed) = browser_tool(env.app.clone(), token.into(), tool, args).await;
    assert!(!failed, "{text}");
    assert_eq!(text.contains("A form"), read, "{text}");
}

/// "Send" got no answer, then `tool` worked, with the page read after it or not.
async fn lost_send_then(turn: &str, tool: &str, args: Value, read: bool) -> Env {
    let browser = browser_that_drops(Dropped::Send);
    let env = env_with(&browser).await;
    let token = start(&env, &running(&env, turn)).await;
    lost_send(&env, &browser, &token).await;
    reads_are_dropped(&browser, !read);
    works(&env, &token, tool, args, read).await;
    env
}

/// The arguments of the step saved with the running reply.
async fn saved_args(env: &Env, turn: &str) -> Option<String> {
    let step = env.state.db.running_turn(turn).await.unwrap().unwrap().browser_step?;
    Some(serde_json::from_str::<Value>(&step).unwrap()["args"].as_str().unwrap().to_string())
}

/// The bot may not open pages on blocked.example.
async fn block_a_site(env: &Env) {
    env.state.db.set_browser_sites(&env.a, None, Some(&["blocked.example".to_string()]), None).await.unwrap();
}

/// The bot opens `url`, and its site rules refuse blocked.example.
async fn refused_by_a_site_rule(env: &Env, token: &str, url: &str) {
    let (text, failed) = browser_tool(env.app.clone(), token.into(), "browser_open", json!({"url": url})).await;
    assert!(failed && text.starts_with("Not opened: blocked.example is on this bot's blocked sites"), "{text}");
}

async fn asks(env: &Env) -> Vec<String> {
    let items = env.state.db.list_waiting(None).await.unwrap();
    items.into_iter().filter(|i| i.kind.as_deref() == Some(STOPPED)).map(|i| i.question).collect()
}

// Red before the change

#[tokio::test]
async fn a_lost_send_is_still_asked_about_after_a_scroll_whose_page_was_not_read() {
    let env = lost_send_then("unread-scroll", "browser_act", scroll(), false).await;
    restart(&env).await.asks_to_check(&env).await;
}

#[tokio::test]
async fn a_lost_send_is_still_asked_about_after_an_address_whose_page_was_not_read() {
    let env = lost_send_then("unread-open", "browser_open", open(), false).await;
    restart(&env).await.asks_to_check(&env).await;
}

/// The second step got its own answer, so the open one is still the first.
#[tokio::test]
async fn a_lost_send_is_still_asked_about_after_another_whose_page_was_not_read() {
    let env = lost_send_then("unread-second", "browser_act", typed_send(), false).await;
    assert_eq!(saved_args(&env, "unread-second").await, Some(send().to_string()), "the first send stays saved");
    restart(&env).await.asks_to_check(&env).await;
}

#[tokio::test]
async fn a_lost_send_is_still_asked_about_after_an_address_a_site_rule_blocks() {
    let browser = browser_that_drops(Dropped::Send);
    let env = env_with(&browser).await;
    block_a_site(&env).await;
    let token = start(&env, &running(&env, "unread-blocked")).await;
    lost_send(&env, &browser, &token).await;
    refused_by_a_site_rule(&env, &token, "https://blocked.example/").await;
    restart(&env).await.asks_to_check(&env).await;
}

#[tokio::test]
async fn a_reply_that_ends_on_an_unread_page_after_a_lost_send_asks_once_to_check_it() {
    let browser = browser_that_drops(Dropped::Send);
    let env = env_with(&browser).await;
    send_direct(&env, &env.a, "Post it UPSCHAT HANGONCE:upschat:15000 REPLYTAG:upschat", json!({})).await;
    let token = token_of_running(&env, &env.a).await;
    lost_send(&env, &browser, &token).await;
    reads_are_dropped(&browser, true);
    works(&env, &token, "browser_act", scroll(), false).await;
    assert!(!env.state.turns.active_turns().is_empty(), "the reply still runs");
    wait_for("the reply to end", || async { env.state.turns.active_turns().is_empty() }).await;
    ran_once(&env, "UPSCHAT").await;
    let asks = asks(&env).await;
    assert!(asks.len() == 1 && asks[0].contains(CHECK), "the person is asked once: {asks:?}");
}

// Guards, green before the change too

#[tokio::test]
async fn the_same_steps_settle_a_lost_send_when_the_page_was_read() {
    for (turn, tool, args) in [
        ("unread-guard-scroll", "browser_act", scroll()),
        ("unread-guard-open", "browser_open", open()),
        ("unread-guard-second", "browser_act", typed_send()),
    ] {
        let env = lost_send_then(turn, tool, args, true).await;
        assert_eq!(saved_args(&env, turn).await, None, "{turn}");
        restart(&env).await.continues();
    }
}

/// A page without any text that was really read is an answer.
#[tokio::test]
async fn an_empty_page_that_was_read_settles_a_lost_send() {
    for (turn, tool, args) in [("unread-empty-scroll", "browser_act", scroll()), ("unread-empty-open", "browser_open", open())] {
        let browser = browser_that_drops(Dropped::Send);
        browser.empty_page.store(true, Ordering::SeqCst);
        let env = env_with(&browser).await;
        let token = start(&env, &running(&env, turn)).await;
        lost_send(&env, &browser, &token).await;
        reads_are_dropped(&browser, false);
        works(&env, &token, tool, args, false).await;
        restart(&env).await.continues();
    }
}

/// The address opened and led to a page the site rules refuse, so the browser did move on.
#[tokio::test]
async fn a_redirect_a_site_rule_refused_settles_a_lost_send() {
    let browser = browser_that_drops(Dropped::Send);
    *browser.redirects_to.lock().unwrap() = Some("https://blocked.example/".into());
    let env = env_with(&browser).await;
    block_a_site(&env).await;
    let token = start(&env, &running(&env, "unread-redirect")).await;
    lost_send(&env, &browser, &token).await;
    refused_by_a_site_rule(&env, &token, "https://example.com/").await;
    restart(&env).await.continues();
}

/// Its own answer came, so nobody has to check it, whether the page was read or not.
#[tokio::test]
async fn an_answered_send_whose_page_was_not_read_lets_the_reply_continue() {
    let browser = browser_that_drops(Dropped::Read);
    let env = env_with(&browser).await;
    let token = start(&env, &running(&env, "unread-answered")).await;
    works(&env, &token, "browser_act", typed_send(), false).await;
    restart(&env).await.continues();
}

#[tokio::test]
async fn a_reply_that_ends_on_an_unread_page_without_a_lost_send_ends_as_it_did() {
    let browser = browser_that_drops(Dropped::Read);
    let env = env_with(&browser).await;
    send_direct(&env, &env.a, "Look at it UPSLOOK HANGONCE:upslook:15000 REPLYTAG:upslook", json!({})).await;
    let token = token_of_running(&env, &env.a).await;
    works(&env, &token, "browser_open", open(), false).await;
    works(&env, &token, "browser_act", scroll(), false).await;
    assert!(!env.state.turns.active_turns().is_empty(), "the reply still runs");
    wait_for("the reply to end", || async { env.state.turns.active_turns().is_empty() }).await;
    ran_once(&env, "UPSLOOK").await;
    assert_eq!(asks(&env).await, Vec::<String>::new(), "nobody is asked");
}
