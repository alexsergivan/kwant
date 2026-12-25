//! a-step-without-an-answer-counts-as-unknown: a browser step that may reach outside and whose
//! answer never came (its connection ended, or Chrome took too long) may have gone out, so it is
//! treated like one that met a busy browser: asked about, never run again by itself. A step that
//! never ran says nothing about the one before it. Any other step is as before.

use crate::common::*;
use crate::restart_browser_step_test::{act, env_with, restart, running, send, start, Dropped, FakeBrowser};
use crate::unwatched_busy_send_test::{hand_off, limit, ran_once, says_to_check_first, settled, CHECK, LIMIT};
use kwnt::db::waiting::STOPPED;
use kwnt::server::continuity::SelfScope;
use kwnt::server::{mcp_runtime, routes};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::time::Duration;

fn scroll() -> Value {
    json!({"action": "scroll"})
}

fn replace_with(text: &str) -> Value {
    json!({"action": "type", "replace": true, "text": text})
}

fn browser_that_drops(step: Dropped) -> FakeBrowser {
    let browser = FakeBrowser::default();
    *browser.drops.lock().unwrap() = Some(step);
    browser
}

/// "Send" was clicked in the page and its answer never came. Returns what the bot reads.
async fn lost_send(env: &Env, browser: &FakeBrowser, token: &str) -> String {
    let (text, failed) = act(env.app.clone(), token.into(), send()).await;
    assert!(failed && browser.clicked.load(Ordering::SeqCst), "{text}");
    text
}

/// "Send" met a busy browser, which then recovers.
async fn busy_send(env: &Env, browser: &FakeBrowser, token: &str) {
    browser.busy.store(true, Ordering::SeqCst);
    let (text, failed) = act(env.app.clone(), token.into(), send()).await;
    assert!(failed, "{text}");
    browser.busy.store(false, Ordering::SeqCst);
}

/// A person has `bot`'s browser, so its scroll is refused; then they hand it back.
pub(crate) async fn scroll_while_a_person_has_the_browser(env: &Env, bot: &str, token: String) {
    let page = routes::open_page(&env.state, bot, Duration::from_secs(5)).await.expect("the page opens");
    let person = page.take_control().await.expect("the person takes over");
    let (text, failed) = act(env.app.clone(), token, scroll()).await;
    assert!(failed && text.contains("taken control"), "{text}");
    drop(person);
}

// After a restart

#[tokio::test]
async fn a_send_whose_connection_dropped_is_asked_about_after_a_restart() {
    let browser = browser_that_drops(Dropped::Send);
    let env = env_with(&browser).await;
    let token = start(&env, &running(&env, "lost-answer-dropped")).await;
    lost_send(&env, &browser, &token).await;
    restart(&env).await.asks_to_check(&env).await;
}

#[tokio::test]
async fn a_send_whose_connection_was_closed_is_asked_about_after_a_restart() {
    let browser = browser_that_drops(Dropped::SendWithClose);
    let env = env_with(&browser).await;
    let token = start(&env, &running(&env, "lost-answer-closed")).await;
    let text = lost_send(&env, &browser, &token).await;
    assert!(text.contains("Protocol error: Connection closed before response"), "the bot reads what it read before: {text}");
    restart(&env).await.asks_to_check(&env).await;
}

/// The 3rd identical click in a row is refused before it runs: the first two still may have sent.
#[tokio::test]
async fn a_lost_send_is_still_asked_about_when_its_repeat_is_refused() {
    let browser = browser_that_drops(Dropped::Send);
    let env = env_with(&browser).await;
    let token = start(&env, &running(&env, "lost-answer-repeat")).await;
    lost_send(&env, &browser, &token).await;
    lost_send(&env, &browser, &token).await;
    browser.clicked.store(false, Ordering::SeqCst);
    let (text, failed) = act(env.app.clone(), token, send()).await;
    assert!(failed && !browser.clicked.load(Ordering::SeqCst), "it didn't run: {text}");
    restart(&env).await.asks_to_check(&env).await;
}

#[tokio::test]
async fn a_busy_send_is_still_asked_about_after_a_step_that_found_no_page() {
    let browser = FakeBrowser::default();
    let env = env_with(&browser).await;
    let token = start(&env, &running(&env, "lost-answer-no-page")).await;
    busy_send(&env, &browser, &token).await;
    browser.no_page.store(true, Ordering::SeqCst);
    let (text, failed) = act(env.app.clone(), token, scroll()).await;
    assert!(failed, "{text}");
    restart(&env).await.asks_to_check(&env).await;
}

#[tokio::test]
async fn a_busy_send_is_still_asked_about_after_a_step_while_a_person_had_the_browser() {
    let browser = FakeBrowser::default();
    let env = env_with(&browser).await;
    let token = start(&env, &running(&env, "lost-answer-person")).await;
    busy_send(&env, &browser, &token).await;
    scroll_while_a_person_has_the_browser(&env, &env.a, token).await;
    restart(&env).await.asks_to_check(&env).await;
}

/// The words typed over a field can reach outside too.
#[tokio::test]
async fn a_replace_whose_answer_never_came_is_asked_about_after_a_restart() {
    let browser = browser_that_drops(Dropped::Insert);
    let env = env_with(&browser).await;
    let token = start(&env, &running(&env, "lost-answer-replace")).await;
    let (text, failed) = act(env.app.clone(), token, replace_with("Send")).await;
    assert!(failed, "{text}");
    restart(&env).await.asks_to_check(&env).await;
}

/// The page goes away under a harmless replace: the "Send" before it still may have gone out.
#[tokio::test]
async fn a_lost_send_is_still_asked_about_after_a_replace_on_a_page_that_went_away() {
    let browser = browser_that_drops(Dropped::Send);
    let env = env_with(&browser).await;
    let token = start(&env, &running(&env, "lost-answer-replace-gone")).await;
    lost_send(&env, &browser, &token).await;
    browser.page_vanishes.store(true, Ordering::SeqCst);
    let (text, failed) = act(env.app.clone(), token, replace_with("Berlin")).await;
    assert!(failed && text.contains("Browser session no longer exists"), "{text}");
    restart(&env).await.asks_to_check(&env).await;
}

// While kwnt runs

/// A tool token for `bot`'s running turn, as its engine has one.
pub(crate) async fn token_of_running(env: &Env, bot: &str) -> String {
    for _ in 0..600 {
        let turns = env.state.turns.active_turns();
        if let Some(t) = turns.iter().find(|t| t.kwant_id == bot && t.state == "running") {
            let kwant = env.state.db.get_kwant(bot).await.unwrap().unwrap();
            let scope = SelfScope {
                kwant_id: bot.into(),
                kwant_name: kwant.name.clone(),
                turn_id: Some(t.turn_id.clone()),
                sandbox_target: Some(bot.into()),
                ..Default::default()
            };
            return mcp_runtime::prepare_turn_with_self(&env.state, &kwant, Some(t.turn_id.clone()), None, Some(scope)).await.unwrap().1;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("no running turn");
}

#[tokio::test]
async fn a_hand_off_at_its_limit_after_a_lost_send_fails_once() {
    let browser = browser_that_drops(Dropped::Send);
    let env = env_with(&browser).await;
    let id = hand_off(&env, &format!("Post it LBALIMIT HANGONCE:lbalimit:12000 {}", limit())).await;
    let token = token_of_running(&env, &env.b).await;
    lost_send(&env, &browser, &token).await;
    let (status, error) = settled(&env, &id).await;
    ran_once(&env, "LBALIMIT").await;
    assert_eq!(status, "failed", "{error}");
    says_to_check_first(&error, LIMIT);
}

/// The bot says it is done, but nobody knows whether the send went out.
#[tokio::test]
async fn a_hand_off_that_ends_on_a_lost_send_fails_once_and_says_to_check_it() {
    let browser = browser_that_drops(Dropped::Send);
    let env = env_with(&browser).await;
    let id = hand_off(&env, "Post it LBADONE HANGONCE:lbadone:12000 REPLYTAG:lbadone").await;
    let token = token_of_running(&env, &env.b).await;
    lost_send(&env, &browser, &token).await;
    let (status, error) = settled(&env, &id).await;
    ran_once(&env, "LBADONE").await;
    assert_eq!(status, "failed", "{error}");
    assert!(error.contains(CHECK), "{error}");
}

#[tokio::test]
async fn a_reply_that_ends_on_a_lost_send_asks_once_to_check_it() {
    let browser = browser_that_drops(Dropped::Send);
    let env = env_with(&browser).await;
    send_direct(&env, &env.a, "Post it LBACHAT HANGONCE:lbachat:12000 REPLYTAG:lbachat", json!({})).await;
    let token = token_of_running(&env, &env.a).await;
    lost_send(&env, &browser, &token).await;
    wait_for("the reply to end", || async { env.state.turns.active_turns().is_empty() }).await;
    ran_once(&env, "LBACHAT").await;
    let items = env.state.db.list_waiting(None).await.unwrap();
    let asks: Vec<_> = items.iter().filter(|i| i.kind.as_deref() == Some(STOPPED)).map(|i| &i.question).collect();
    assert!(asks.len() == 1 && asks[0].contains(CHECK), "{asks:?}");
}

/// Chrome keeps the connection and never answers the click. Only this browser's commands wait 3 s
/// for their answer, not 15.
#[tokio::test]
async fn a_send_that_timed_out_is_asked_about_after_a_restart() {
    let browser = FakeBrowser::default();
    browser.holds_the_click.store(true, Ordering::SeqCst);
    let env = env_with(&browser).await;
    kwnt::sandbox::quick_answers_at(&browser.url.lock().unwrap(), Duration::from_secs(3));
    let token = start(&env, &running(&env, "lost-answer-timeout")).await;
    let text = lost_send(&env, &browser, &token).await;
    assert!(text.contains("Operation timed out"), "{text}");
    restart(&env).await.asks_to_check(&env).await;
}

// Guards, green before the change too

#[tokio::test]
async fn a_send_whose_button_is_gone_lets_the_reply_continue() {
    let browser = FakeBrowser::default();
    browser.no_button.store(true, Ordering::SeqCst);
    let env = env_with(&browser).await;
    let token = start(&env, &running(&env, "lost-answer-no-button")).await;
    let (text, failed) = act(env.app.clone(), token, send()).await;
    assert!(failed && text.contains("No clickable element matching"), "{text}");
    restart(&env).await.continues();
}

#[tokio::test]
async fn a_lost_scroll_lets_the_reply_continue() {
    let browser = browser_that_drops(Dropped::Scroll);
    let env = env_with(&browser).await;
    let token = start(&env, &running(&env, "lost-answer-scroll")).await;
    let (text, failed) = act(env.app.clone(), token, scroll()).await;
    assert!(failed, "{text}");
    restart(&env).await.continues();
}

#[tokio::test]
async fn a_later_step_the_browser_answered_settles_a_lost_send() {
    let browser = browser_that_drops(Dropped::Send);
    let env = env_with(&browser).await;
    let token = start(&env, &running(&env, "lost-answer-later")).await;
    lost_send(&env, &browser, &token).await;
    let (text, failed) = act(env.app.clone(), token, scroll()).await;
    assert!(!failed, "{text}");
    restart(&env).await.continues();
}
