//! A click by words ("newsletter") and typing by number, which clicks its control first, go by what
//! the control they hit reads. One that sends and whose answer never came is asked about, never run
//! again by itself; any other is as before.

use crate::chat_busy_send_test::{ended, not_run_again};
use crate::common::*;
use crate::lost_browser_answer_test::token_of_running;
use crate::number_browser::{Click, NumberBrowser, Reads};
use crate::restart_browser_step_test::{act, env_at, restart, running, start, After};
use serde_json::{json, Value};

fn click_newsletter() -> Value {
    json!({"action": "click", "text": "newsletter"})
}

fn type_into_3() -> Value {
    json!({"action": "type", "ref": 3, "text": "Hello"})
}

/// The step's click on control 3 gets no answer, then kwnt restarted.
async fn lost_then_restarted(browser: NumberBrowser, step: Value, turn: &str) -> (Env, After) {
    let env = env_at(browser.serve().await).await;
    let token = start(&env, &running(&env, turn)).await;
    let (text, failed) = act(env.app.clone(), token, step).await;
    assert!(failed && browser.clicks() == 1, "{text}");
    let after = restart(&env).await;
    (env, after)
}

fn lost(reads: Reads) -> NumberBrowser {
    NumberBrowser::new(reads, Click::Lost)
}

/// Clicks "newsletter", which never answers, in a chat reply that then fails.
async fn reply_fails_after_a_lost_click(label: &'static str, tag: &str) -> (Env, NumberBrowser, crate::chat_busy_send_test::End) {
    let browser = lost(Reads::Label(label));
    let env = env_at(browser.serve().await).await;
    let rx = env.state.event_sender.subscribe();
    let prompt = format!("Post it {tag} HANGONCE:{tag}:6000 {}", late_error_marker(""));
    send_direct(&env, &env.a, &prompt, json!({})).await;
    let token = token_of_running(&env, &env.a).await;
    let (text, failed) = act(env.app.clone(), token, click_newsletter()).await;
    assert!(failed && browser.clicks() == 1, "{text}");
    let end = ended(&env, rx).await;
    (env, browser, end)
}

#[tokio::test]
async fn a_lost_click_by_other_words_on_a_control_that_sends_is_asked_about_after_a_restart() {
    let (env, after) = lost_then_restarted(lost(Reads::Label("Send newsletter")), click_newsletter(), "words-send").await;
    after.asks_to_check(&env).await;
}

/// The read has a short time limit of its own, then the click runs.
#[tokio::test]
async fn a_lost_click_by_words_whose_control_is_read_too_slowly_is_asked_about() {
    let (env, after) = lost_then_restarted(lost(Reads::Silence), click_newsletter(), "words-slow").await;
    after.asks_to_check(&env).await;
}

/// While kwnt runs: the person is asked once, and nothing is clicked again.
#[tokio::test]
async fn a_reply_that_fails_after_a_lost_click_by_other_words_on_send_says_to_check_it_first() {
    let (env, browser, end) = reply_fails_after_a_lost_click("Send newsletter", "CSHSEND").await;
    end.asks_to_check("turn_failed", "Couldn't finish this reply");
    not_run_again(&env, &end, "CSHSEND").await;
    assert_eq!(browser.clicks(), 1);
}

#[tokio::test]
async fn lost_typing_by_number_on_a_send_button_is_asked_about_after_a_restart() {
    let (env, after) = lost_then_restarted(lost(Reads::Label("Send")), type_into_3(), "type-send").await;
    after.asks_to_check(&env).await;
}

#[tokio::test]
async fn lost_typing_by_number_whose_control_is_read_too_slowly_is_asked_about() {
    let (env, after) = lost_then_restarted(lost(Reads::Silence), type_into_3(), "type-slow").await;
    after.asks_to_check(&env).await;
}

// Guards, green before the change too

#[tokio::test]
async fn a_lost_click_by_words_on_a_control_that_does_not_send_lets_the_reply_continue() {
    lost_then_restarted(lost(Reads::Label("Open newsletter")), click_newsletter(), "words-open").await.1.continues();
}

#[tokio::test]
async fn a_reply_that_fails_after_a_lost_click_by_words_on_open_newsletter_reads_as_before() {
    let (_env, _browser, end) = reply_fails_after_a_lost_click("Open newsletter", "CSHOPEN").await;
    end.asks_as_before();
}

/// Its own words say it sends, whatever the control reads.
#[tokio::test]
async fn a_lost_click_by_words_that_say_send_is_asked_about_whatever_the_control_reads() {
    let step = json!({"action": "click_text", "text": "Send the newsletter"});
    let (env, after) = lost_then_restarted(lost(Reads::Label("Open newsletter")), step, "words-say-send").await;
    after.asks_to_check(&env).await;
}

#[tokio::test]
async fn a_click_by_words_that_match_nothing_asks_nothing() {
    let browser = lost(Reads::Nothing);
    let env = env_at(browser.serve().await).await;
    let token = start(&env, &running(&env, "words-nothing")).await;
    let (text, _) = act(env.app.clone(), token, click_newsletter()).await;
    assert!(text.contains("No clickable element") && browser.clicks() == 0, "{text}");
    restart(&env).await.continues();
}

#[tokio::test]
async fn an_answered_click_by_other_words_on_a_control_that_sends_asks_nothing() {
    let browser = NumberBrowser::new(Reads::Label("Send newsletter"), Click::Answered);
    let env = env_at(browser.serve().await).await;
    let token = start(&env, &running(&env, "words-answered")).await;
    let (text, failed) = act(env.app.clone(), token, click_newsletter()).await;
    assert!(!failed && browser.clicks() == 1, "{text}");
    restart(&env).await.continues();
}

/// A text box called "Reply" isn't a button: typing into it sends nothing.
#[tokio::test]
async fn lost_typing_by_number_into_a_field_or_on_another_button_lets_the_reply_continue() {
    let field = lost(Reads::Label("Reply (field)")).with_a_field();
    lost_then_restarted(field, type_into_3(), "type-field").await.1.continues();
    lost_then_restarted(lost(Reads::Label("Next page")), type_into_3(), "type-next").await.1.continues();
}
