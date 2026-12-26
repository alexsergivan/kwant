//! send-clicked-by-number: `{"action":"click","ref":3}` says nothing about what it clicks, so what
//! the control reads is taken from the page before the click. One that sends and whose answer never
//! came is asked about and never run again by itself, like a click by words; so is one that can't
//! be read. A click that was answered, or on any other control, is as before.

use crate::chat_busy_send_test::{ended, not_run_again};
use crate::common::*;
use crate::lost_browser_answer_test::token_of_running;
use crate::number_browser::{Click, NumberBrowser, Reads};
use crate::restart_browser_step_test::{act, env_at, restart, running, start};
use serde_json::{json, Value};

fn click_3() -> Value {
    json!({"action": "click", "ref": 3})
}

/// Clicks control 3 in a running reply, restarts, and gives what the person finds.
async fn click_then_restart(reads: Reads, click: Click, turn: &str) -> (Env, crate::restart_browser_step_test::After) {
    let browser = NumberBrowser::new(reads, click);
    let env = env_at(browser.serve().await).await;
    let token = start(&env, &running(&env, turn)).await;
    let (text, failed) = act(env.app.clone(), token, click_3()).await;
    assert_eq!(failed, click != Click::Answered, "{text}");
    assert_eq!(browser.clicks(), 1, "{text}");
    let after = restart(&env).await;
    (env, after)
}

#[tokio::test]
async fn a_lost_click_by_number_on_send_is_asked_about_after_a_restart() {
    let (env, after) = click_then_restart(Reads::Label("Send"), Click::Lost, "number-send").await;
    after.asks_to_check(&env).await;
}

#[tokio::test]
async fn a_lost_click_by_number_on_a_control_that_says_it_sends_among_other_words_is_asked_about() {
    for (label, turn) in [("Send newsletter", "number-newsletter"), ("Post reply", "number-reply")] {
        let (env, after) = click_then_restart(Reads::Label(label), Click::Lost, turn).await;
        after.asks_to_check(&env).await;
    }
}

#[tokio::test]
async fn a_lost_click_by_number_on_a_control_that_cannot_be_read_is_asked_about() {
    let (env, after) = click_then_restart(Reads::Nothing, Click::Lost, "number-unread").await;
    after.asks_to_check(&env).await;
}

/// The read has a short time limit of its own, then the click runs.
#[tokio::test]
async fn a_lost_click_by_number_whose_control_is_read_too_slowly_is_asked_about() {
    let (env, after) = click_then_restart(Reads::Silence, Click::Lost, "number-slow").await;
    after.asks_to_check(&env).await;
}

#[tokio::test]
async fn a_restart_in_the_middle_of_a_click_by_number_on_send_asks_once() {
    let browser = NumberBrowser::new(Reads::Label("Send"), Click::Held);
    let env = env_at(browser.serve().await).await;
    let token = start(&env, &running(&env, "number-held")).await;
    let step = tokio::spawn(act(env.app.clone(), token, click_3()));
    wait_for("the click to reach the browser", || async { browser.clicks() == 1 }).await;
    assert!(!step.is_finished(), "the step is still open");
    restart(&env).await.asks_to_check(&env).await;
    step.abort();
}

/// Clicks control 3, which reads `reads` and never answers, in a chat reply that then fails.
async fn reply_fails_after_a_lost_click(reads: Reads, tag: &str) -> (Env, crate::chat_busy_send_test::End) {
    let browser = NumberBrowser::new(reads, Click::Lost);
    let env = env_at(browser.serve().await).await;
    let rx = env.state.event_sender.subscribe();
    let prompt = format!("Post it {tag} HANGONCE:{tag}:6000 {}", late_error_marker(""));
    send_direct(&env, &env.a, &prompt, json!({})).await;
    let token = token_of_running(&env, &env.a).await;
    let (text, failed) = act(env.app.clone(), token, click_3()).await;
    assert!(failed && browser.clicks() == 1, "{text}");
    let end = ended(&env, rx).await;
    (env, end)
}

#[tokio::test]
async fn a_reply_that_fails_after_a_lost_click_by_number_on_send_says_to_check_it_first() {
    let (env, end) = reply_fails_after_a_lost_click(Reads::Label("Send"), "CBNSEND").await;
    end.asks_to_check("turn_failed", "Couldn't finish this reply");
    not_run_again(&env, &end, "CBNSEND").await;
}

// Guards, green before the change too

#[tokio::test]
async fn a_reply_that_fails_after_a_lost_click_by_number_on_next_page_reads_as_before() {
    let (_env, end) = reply_fails_after_a_lost_click(Reads::Label("Next page"), "CBNNEXT").await;
    end.asks_as_before();
}

#[tokio::test]
async fn a_lost_click_by_number_on_a_control_that_does_not_send_lets_the_reply_continue() {
    for (label, turn) in [("Next page", "number-next"), ("Posts", "number-posts"), ("Sender", "number-sender")] {
        let (_env, after) = click_then_restart(Reads::Label(label), Click::Lost, turn).await;
        after.continues();
    }
}

#[tokio::test]
async fn an_answered_click_by_number_on_send_asks_nothing() {
    let (_env, after) = click_then_restart(Reads::Label("Send"), Click::Answered, "number-answered").await;
    after.continues();
}

#[tokio::test]
async fn an_answered_click_by_number_on_a_control_that_cannot_be_read_asks_nothing() {
    let (_env, after) = click_then_restart(Reads::Nothing, Click::Answered, "number-unread-answered").await;
    after.continues();
}
