//! a-step-without-an-answer-counts-as-unknown: a browser step that may reach outside and whose
//! answer never came (its connection ended, or Chrome took too long) may have gone out, so it is
//! treated like one that met a busy browser: asked about, never run again by itself. A step that
//! never ran says nothing about the one before it. Any other step is as before.

use crate::common::*;
use crate::restart_browser_step_test::{act, browser_tool, env_with, restart, running, send, start, token_is_for, Dropped, FakeBrowser};
use crate::unwatched_busy_send_test::{hand_off, limit, ran_once, says_to_check_first, settled, CHECK, LIMIT};
use kwnt::db::{human_steps::HumanStepPlace, waiting::STOPPED};
use kwnt::server::continuity::SelfScope;
use kwnt::server::{mcp_runtime, routes};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::time::Duration;

pub(crate) fn scroll() -> Value {
    json!({"action": "scroll"})
}

fn replace_with(text: &str) -> Value {
    json!({"action": "type", "replace": true, "text": text})
}

pub(crate) fn browser_that_drops(step: Dropped) -> FakeBrowser {
    let browser = FakeBrowser::default();
    *browser.drops.lock().unwrap() = Some(step);
    browser
}

/// "Send" was clicked in the page and its answer never came. Returns what the bot reads.
pub(crate) async fn lost_send(env: &Env, browser: &FakeBrowser, token: &str) -> String {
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

/// The bot reads the page while the browser is busy, which then recovers. The read waits for two
/// answers in a row (the page's, then the browser's), 15 s each: longer than the turn it belongs to.
/// So this browser's commands wait 3 s from here on.
async fn busy_read(env: &Env, browser: &FakeBrowser, token: &str) {
    kwnt::sandbox::quick_answers_at(&browser.url.lock().unwrap(), Duration::from_secs(3));
    browser.busy.store(true, Ordering::SeqCst);
    let (text, failed) = browser_tool(env.app.clone(), token.into(), "browser_page", json!({})).await;
    assert!(failed, "{text}");
    browser.busy.store(false, Ordering::SeqCst);
}

/// A sign-in is open on bot A's page, so its scroll is refused; then the person is done with it.
async fn scroll_while_a_sign_in_is_open(env: &Env, token: String) {
    let place = HumanStepPlace {
        kwant_id: env.a.clone(),
        direct_kwant_id: Some(env.a.clone()),
        turn_id: Some("an-earlier-turn".into()),
        sandbox_target: Some(env.a.clone()),
        ..Default::default()
    };
    let url = Some("https://example.com/login");
    let step = env.state.db.create_human_step_with_card(&place, "sign_in", "Sign in", url, None, "bot", |_| None).await.unwrap().0;
    let (text, failed) = act(env.app.clone(), token, scroll()).await;
    assert!(failed && text.contains("The browser is waiting on the person"), "{text}");
    assert!(env.state.db.close_human_step(&step.id, "done").await.unwrap());
}

/// "Send" got no answer, then `tool` was called with `args`, which can't settle it: after a
/// restart the person is asked. The bot reads an error with `says` in it.
async fn still_asked_after(turn: &str, tool: &str, args: Value, says: &str) {
    let browser = browser_that_drops(Dropped::Send);
    let env = env_with(&browser).await;
    let token = start(&env, &running(&env, turn)).await;
    lost_send(&env, &browser, &token).await;
    let (text, failed) = browser_tool(env.app.clone(), token, tool, args).await;
    assert!(failed && text.contains(says), "{text}");
    restart(&env).await.asks_to_check(&env).await;
}

// After a restart

#[tokio::test]
async fn a_lost_send_is_still_asked_about_after_a_busy_read() {
    let browser = browser_that_drops(Dropped::Send);
    let env = env_with(&browser).await;
    let token = start(&env, &running(&env, "lost-answer-busy-read")).await;
    lost_send(&env, &browser, &token).await;
    busy_read(&env, &browser, &token).await;
    restart(&env).await.asks_to_check(&env).await;
}

#[tokio::test]
async fn a_lost_send_is_still_asked_about_after_a_lost_scroll() {
    let browser = browser_that_drops(Dropped::Send);
    let env = env_with(&browser).await;
    let token = start(&env, &running(&env, "lost-answer-lost-scroll")).await;
    lost_send(&env, &browser, &token).await;
    *browser.drops.lock().unwrap() = Some(Dropped::Scroll);
    let (text, failed) = act(env.app.clone(), token, scroll()).await;
    assert!(failed, "{text}");
    restart(&env).await.asks_to_check(&env).await;
}

/// The page couldn't be read, though the call itself didn't fail: nobody saw whether it went out.
#[tokio::test]
async fn a_lost_send_is_still_asked_about_after_a_read_that_saw_nothing() {
    for (tool, args) in [("browser_page", json!({})), ("browser_cite", json!({"text": "A form"})), ("browser_act", json!({"action": "click"}))] {
        let browser = browser_that_drops(Dropped::Send);
        let env = env_with(&browser).await;
        let token = start(&env, &running(&env, "lost-answer-unread")).await;
        lost_send(&env, &browser, &token).await;
        *browser.drops.lock().unwrap() = Some(Dropped::Read);
        let (text, _) = browser_tool(env.app.clone(), token, tool, args).await;
        assert!(!text.contains("A form"), "{text}");
        restart(&env).await.asks_to_check(&env).await;
    }
}

#[tokio::test]
async fn a_lost_send_is_still_asked_about_after_a_call_without_its_argument() {
    still_asked_after("lost-answer-no-action", "browser_act", json!({}), "action is required").await;
    still_asked_after("lost-answer-no-url", "browser_open", json!({}), "url is required").await;
    still_asked_after("lost-answer-no-files", "browser_upload", json!({}), "files is required").await;
}

#[tokio::test]
async fn a_lost_send_is_still_asked_about_after_an_address_the_browser_does_not_open() {
    still_asked_after("lost-answer-file-path", "browser_open", json!({"url": "/etc/hosts"}), "is a file path").await;
}

#[tokio::test]
async fn a_lost_send_is_still_asked_about_after_a_key_that_does_not_exist() {
    still_asked_after("lost-answer-no-key", "browser_act", json!({"action": "key", "key": "Foo"}), "Can't press").await;
}

/// An open sign-in keeps the bot from the page, so the scroll never ran.
#[tokio::test]
async fn a_lost_send_is_still_asked_about_after_a_step_an_open_sign_in_refused() {
    let browser = browser_that_drops(Dropped::Send);
    let env = env_with(&browser).await;
    let token = start(&env, &running(&env, "lost-answer-sign-in")).await;
    lost_send(&env, &browser, &token).await;
    scroll_while_a_sign_in_is_open(&env, token).await;
    restart(&env).await.asks_to_check(&env).await;
}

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
            let token = mcp_runtime::prepare_turn_with_self(&env.state, &kwant, Some(t.turn_id.clone()), None, Some(scope)).await.unwrap().1;
            token_is_for(&token, &t.turn_id);
            return token;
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

/// The bot looked at the page after the send, but the browser was busy: nobody knows more than before.
#[tokio::test]
async fn a_reply_that_ends_on_a_busy_read_after_a_lost_send_asks_once_to_check_it() {
    let browser = browser_that_drops(Dropped::Send);
    let env = env_with(&browser).await;
    send_direct(&env, &env.a, "Post it LBAREAD HANGONCE:lbaread:25000 REPLYTAG:lbaread", json!({})).await;
    let token = token_of_running(&env, &env.a).await;
    lost_send(&env, &browser, &token).await;
    busy_read(&env, &browser, &token).await;
    assert!(!env.state.turns.active_turns().is_empty(), "the reply still runs");
    wait_for("the reply to end and ask, or to wait for its next run", || async {
        let asks = env.state.db.list_waiting(None).await.unwrap().iter().any(|i| i.kind.as_deref() == Some(STOPPED));
        let waits = !env.state.db.list_parked().await.unwrap().is_empty();
        env.state.turns.active_turns().is_empty() && (asks || waits)
    })
    .await;
    let items = env.state.db.list_waiting(None).await.unwrap();
    let asks: Vec<_> = items.iter().filter(|i| i.kind.as_deref() == Some(STOPPED)).map(|i| &i.question).collect();
    assert!(asks.len() == 1 && asks[0].contains(CHECK), "the person is asked once: {asks:?}");
    ran_once(&env, "LBAREAD").await;
}

#[tokio::test]
async fn a_hand_off_that_ends_on_a_busy_read_after_a_lost_send_fails_once_and_says_to_check_it() {
    let browser = browser_that_drops(Dropped::Send);
    let env = env_with(&browser).await;
    let id = hand_off(&env, "Post it LBALOOK HANGONCE:lbalook:25000 REPLYTAG:lbalook").await;
    let token = token_of_running(&env, &env.b).await;
    lost_send(&env, &browser, &token).await;
    busy_read(&env, &browser, &token).await;
    assert!(!env.state.turns.active_turns().is_empty(), "the hand-off still runs");
    // Not `settled`: a hand-off that waits to run again stays open and says so in its own chat
    wait_for("the hand-off to end, or to wait for its next run", || async {
        let d = env.state.db.get_delegation(&id).await.unwrap().unwrap();
        let waits = messages(&env, &d.thread_id).await.iter().any(|m| m.meta.as_deref().is_some_and(|x| x.contains("browser_busy_retry")));
        waits || (!d.is_open() && env.state.turns.active_turns().is_empty())
    })
    .await;
    let d = env.state.db.get_delegation(&id).await.unwrap().unwrap();
    let error = d.error.unwrap_or_default();
    assert_eq!(d.status, "failed", "{error}");
    assert!(error.contains(CHECK), "{error}");
    ran_once(&env, "LBALOOK").await;
}

/// The reply didn't end on the busy scroll but on one that never ran, so it isn't run again by itself.
#[tokio::test]
async fn a_busy_scroll_is_not_run_again_after_a_step_an_open_sign_in_refused() {
    let browser = FakeBrowser::default();
    let env = env_with(&browser).await;
    send_direct(&env, &env.a, "Look at it LBASIGNIN HANGONCE:lbasignin:25000 REPLYTAG:lbasignin", json!({})).await;
    let token = token_of_running(&env, &env.a).await;
    browser.busy.store(true, Ordering::SeqCst);
    let (text, failed) = act(env.app.clone(), token.clone(), scroll()).await;
    assert!(failed, "{text}");
    browser.busy.store(false, Ordering::SeqCst);
    scroll_while_a_sign_in_is_open(&env, token).await;
    assert!(!env.state.turns.active_turns().is_empty(), "the reply still runs");
    wait_for("the reply to end", || async { env.state.turns.active_turns().is_empty() }).await;
    ran_once(&env, "LBASIGNIN").await;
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

/// The whole page, or word that it is still as the bot last saw it: the browser answered both.
#[tokio::test]
async fn a_read_the_browser_answered_settles_a_lost_send() {
    for (args, says) in [(json!({"full": true}), "A form"), (json!({}), "Same as your last read of this page")] {
        let browser = browser_that_drops(Dropped::Send);
        let env = env_with(&browser).await;
        let token = start(&env, &running(&env, "lost-answer-read")).await;
        lost_send(&env, &browser, &token).await;
        let (text, failed) = browser_tool(env.app.clone(), token, "browser_page", args).await;
        assert!(!failed && text.contains(says), "{text}");
        restart(&env).await.continues();
    }
}

/// The words of the call were wrong, but its answer shows the page as it is now.
#[tokio::test]
async fn a_malformed_step_whose_answer_shows_the_page_settles_a_lost_send() {
    let browser = browser_that_drops(Dropped::Send);
    let env = env_with(&browser).await;
    let token = start(&env, &running(&env, "lost-answer-malformed")).await;
    lost_send(&env, &browser, &token).await;
    let (text, failed) = act(env.app.clone(), token, json!({"action": "click"})).await;
    assert!(failed && text.contains("click needs ref") && text.contains("A form"), "{text}");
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
