//! enter-can-send-too: Enter can send a message as a click on "Send" does. When its answer never
//! came, the person is asked by what had focus, and Enter isn't pressed again by itself. Where
//! Enter only searches, the reply goes on as before.

use crate::common::*;
use crate::lost_browser_answer_test::{browser_that_drops, token_of_running};
use crate::restart_browser_step_test::{act, env_with, restart, running, start, After, Dropped, FakeBrowser};
use crate::unwatched_busy_send_test::{ran_once, CHECK};
use kwnt::db::waiting::STOPPED;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;

/// A name of the page's own, which must not be kept.
const BOX: &str = "Write to Zoe";

fn press(key: &str) -> Value {
    json!({"action": "key", "key": key})
}

fn type_in(text: &str) -> Value {
    json!({"action": "type", "text": text})
}

fn message_box() -> Value {
    json!({"label": BOX, "kind": "field", "takes_text": true, "enter_looks_up": false, "enter_presses": []})
}

fn search_field() -> Value {
    json!({"label": "Search", "kind": "field", "takes_text": true, "enter_looks_up": true, "enter_presses": []})
}

fn button(label: &str) -> Value {
    json!({"label": label, "kind": "button", "takes_text": false, "enter_looks_up": false, "enter_presses": []})
}

/// A browser with `focus`, whose connection ends when `step` reaches it.
fn browser_on(focus: Option<Value>, step: Dropped) -> FakeBrowser {
    let browser = browser_that_drops(step);
    *browser.focus.lock().unwrap() = focus;
    browser
}

/// The bot's step got no answer, then kwnt restarted.
async fn lost_then_restarted(turn: &str, focus: Option<Value>, step: Dropped, args: Value) -> (Env, After) {
    let browser = browser_on(focus, step);
    let env = env_with(&browser).await;
    let token = start(&env, &running(&env, turn)).await;
    let (text, failed) = act(env.app.clone(), token, args).await;
    assert!(failed, "{text}");
    assert_eq!(browser.clicked.load(Ordering::SeqCst), step == Dropped::Key, "the key reached the browser");
    let after = restart(&env).await;
    (env, after)
}

#[tokio::test]
async fn a_lost_enter_in_a_message_box_is_asked_about_after_a_restart() {
    let (env, after) = lost_then_restarted("enter-message", Some(message_box()), Dropped::Key, press("Enter")).await;
    after.asks_to_check(&env).await;
}

#[tokio::test]
async fn a_lost_enter_in_a_search_field_lets_the_reply_continue() {
    lost_then_restarted("enter-search", Some(search_field()), Dropped::Key, press("Enter")).await.1.continues();
}

/// Nobody knows where that Enter went.
#[tokio::test]
async fn a_lost_enter_is_asked_about_when_what_has_focus_could_not_be_read() {
    let (env, after) = lost_then_restarted("enter-unread", None, Dropped::Key, press("Enter")).await;
    after.asks_to_check(&env).await;
}

#[tokio::test]
async fn a_lost_space_on_a_send_button_is_asked_about_after_a_restart() {
    let (env, after) = lost_then_restarted("space-send", Some(button("Send")), Dropped::Key, press("Space")).await;
    after.asks_to_check(&env).await;
}

#[tokio::test]
async fn a_lost_space_in_a_message_box_or_a_lost_tab_lets_the_reply_continue() {
    lost_then_restarted("space-message", Some(message_box()), Dropped::Key, press("Space")).await.1.continues();
    lost_then_restarted("tab-message", Some(message_box()), Dropped::Key, press("Tab")).await.1.continues();
}

/// Chrome takes a lone line break typed into a one-line field for Enter.
#[tokio::test]
async fn a_lost_line_break_typed_alone_is_asked_about_after_a_restart() {
    let (env, after) = lost_then_restarted("type-break", Some(message_box()), Dropped::Insert, type_in("\n")).await;
    after.asks_to_check(&env).await;
}

#[tokio::test]
async fn lost_text_with_a_line_break_in_it_lets_the_reply_continue() {
    lost_then_restarted("type-lines", Some(message_box()), Dropped::Insert, type_in("Hello\nBerlin\n")).await.1.continues();
}

#[tokio::test]
async fn the_step_saved_for_a_lost_enter_holds_no_words_of_the_page() {
    let browser = browser_on(Some(message_box()), Dropped::Key);
    let env = env_with(&browser).await;
    let token = start(&env, &running(&env, "enter-saved")).await;
    let (text, failed) = act(env.app.clone(), token, press("Enter")).await;
    assert!(failed, "{text}");
    let saved = env.state.db.running_turn("enter-saved").await.unwrap().unwrap().browser_step;
    let saved = saved.map(|step| serde_json::from_str::<Value>(&step).unwrap());
    let step = json!({
        "id": "enter-saved", "name": "browser_act", "args": press("Enter").to_string(),
        "read_only": false, "done": false, "sends": true,
    });
    assert_eq!(saved, Some(step), "saved as one that may have sent something, with nothing of the page");
}

/// While kwnt runs: the reply ends on it, the person is asked once, and Enter isn't pressed again.
#[tokio::test]
async fn a_reply_that_ends_on_a_lost_enter_asks_once_to_check_it() {
    let browser = browser_on(Some(message_box()), Dropped::Key);
    let env = env_with(&browser).await;
    send_direct(&env, &env.a, "Post it ECSCHAT HANGONCE:ecschat:12000 REPLYTAG:ecschat", json!({})).await;
    let token = token_of_running(&env, &env.a).await;
    let (text, failed) = act(env.app.clone(), token, press("Enter")).await;
    assert!(failed && browser.clicked.swap(false, Ordering::SeqCst), "{text}");
    wait_for("the reply to end", || async { env.state.turns.active_turns().is_empty() }).await;
    ran_once(&env, "ECSCHAT").await;
    assert!(!browser.clicked.load(Ordering::SeqCst), "Enter isn't pressed again");
    let items = env.state.db.list_waiting(None).await.unwrap();
    let asks: Vec<_> = items.iter().filter(|i| i.kind.as_deref() == Some(STOPPED)).map(|i| &i.question).collect();
    assert!(asks.len() == 1 && asks[0].contains(CHECK), "{asks:?}");
}
