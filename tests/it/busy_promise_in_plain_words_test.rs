//! busy-promise-in-plain-words: what the chat says when a browser step met a busy browser. No tool
//! name, and the time of the next try on the person's own clock. The bot's prompt keeps the tool.

use crate::chat_busy_send_test::{ended, run_by_itself, CHECK};
use crate::common::*;
use crate::unwatched_busy_send_test::{busy_step, hand_off};
use kwnt::db::{models::Message, parked::ParkedTurn};
use kwnt::server::{busy_retry, profile_turn::clock_text_in};
use serde_json::{json, Value};

/// The `kind` in the promise's meta.
const PROMISED: &str = "\"browser_busy_retry\"";

fn send() -> Value {
    json!({"action": "click", "name": "Send"})
}

fn harmless() -> Value {
    json!({"action": "scroll"})
}

async fn name(env: &Env, bot: &str) -> String {
    env.state.db.get_kwant(bot).await.unwrap().unwrap().name
}

/// The promise in `chat`, once it is there.
async fn promise(env: &Env, chat: &str) -> Message {
    let is_promise = |m: &Message| m.meta.as_deref().is_some_and(|x| x.contains(PROMISED));
    wait_for("the promise", || async { messages(env, chat).await.iter().any(is_promise) }).await;
    messages(env, chat).await.into_iter().find(is_promise).unwrap()
}

/// Bot A's reply ends on a harmless busy step while the person's saved zone is `tz`. Returns the
/// promise in the chat and the retry it is about.
async fn promised_in(env: &Env, tz: &str, tag: &str) -> (String, ParkedTurn) {
    env.state.db.set_setting("timezone", tz).await.unwrap();
    send_direct(env, &env.a, &format!("Read it HANGONCE:{tag}:2500 REPLYTAG:{tag}"), json!({})).await;
    busy_step(env, &env.a, &harmless()).await;
    let said = promise(env, &env.a).await.text;
    let mut parked = env.state.db.list_parked().await.unwrap();
    assert_eq!(parked.len(), 1, "{parked:?}");
    (said, parked.remove(0))
}

/// The promise names the retry's own time in `tz`, with the zone's name.
async fn says_the_time_in(tz: &str, zone: &str, tag: &str) {
    let env = setup().await;
    let (said, retry) = promised_in(&env, tz, tag).await;
    let clock = clock_text_in(tz, retry.retry_at);
    assert!(clock.ends_with(zone), "{clock}");
    assert_eq!(said, format!("The browser is busy, so {} tries that step again at {clock} (try 1 of 2).", name(&env, &env.a).await));
}

#[tokio::test]
async fn the_promise_says_the_time_in_a_zone_to_the_east() {
    says_the_time_in("Asia/Tokyo", " JST", "bpweast").await;
}

#[tokio::test]
async fn the_promise_says_the_time_in_a_zone_to_the_west() {
    // no summer time there, so its name is the same all year
    says_the_time_in("America/Phoenix", " MST", "bpwwest").await;
}

#[tokio::test]
async fn the_promise_says_utc_when_the_zone_cannot_be_read() {
    says_the_time_in("Not/AZone", " UTC", "bpwnozone").await;
}

/// A turn nobody watches says it in its own thread.
#[tokio::test]
async fn a_hand_offs_promise_says_the_persons_time_too() {
    let env = setup().await;
    env.state.db.set_setting("timezone", "Asia/Tokyo").await.unwrap();
    let id = hand_off(&env, "Read it HANGONCE:bpwhand:2500 REPLYTAG:bpwhand").await;
    busy_step(&env, &env.b, &harmless()).await;
    let thread = env.state.db.get_delegation(&id).await.unwrap().unwrap().thread_id;
    let said = promise(&env, &thread).await.text;
    let start = format!("The browser is busy, so {} tries that step again at ", name(&env, &env.b).await);
    assert!(said.starts_with(&start) && said.ends_with(" JST (try 1 of 2)."), "{said}");
}

#[tokio::test]
async fn the_question_about_a_step_to_check_names_no_tool() {
    let env = setup().await;
    let rx = env.state.event_sender.subscribe();
    send_direct(&env, &env.a, "Post it HANGONCE:bpwsend:2500 REPLYTAG:bpwsend", json!({})).await;
    busy_step(&env, &env.a, &send()).await;
    let end = ended(&env, rx).await;
    let bot = name(&env, &env.a).await;
    end.keeps_one_ask(&format!(
        "{bot}'s browser step failed because the browser was busy, and it may reach outside (a send, a post, a payment), \
         so kwant won't run it again by itself. Check whether it went through, then tell {bot} in the chat whether to do it again."
    ));
}

#[tokio::test]
async fn the_line_after_the_last_try_names_no_tool() {
    let env = setup().await;
    let rx = env.state.event_sender.subscribe();
    run_by_itself(&env, "Read it HANGONCE:bpwspent:2500 REPLYTAG:bpwspent".into(), busy_retry::REASON_2).await;
    busy_step(&env, &env.a, &harmless()).await;
    let end = ended(&env, rx).await;
    let bot = name(&env, &env.a).await;
    end.keeps_one_ask(&format!(
        "{bot} couldn't finish: the browser stayed busy after 2 automatic retries. Retry in the chat sends your message again."
    ));
}

// Guards, green before the change too

/// The bot has to know which step to run again.
#[tokio::test]
async fn the_bots_own_prompt_still_names_the_tool() {
    let env = setup().await;
    let (_, retry) = promised_in(&env, "Asia/Tokyo", "bpwprompt").await;
    assert!(retry.prompt.contains("`browser_act` with {\"action\":\"scroll\"}"), "{}", retry.prompt);
}

#[tokio::test]
async fn the_needs_you_row_still_says_to_check() {
    let env = setup().await;
    let rx = env.state.event_sender.subscribe();
    send_direct(&env, &env.a, "Post it HANGONCE:bpwcheck:2500 REPLYTAG:bpwcheck", json!({})).await;
    busy_step(&env, &env.a, &send()).await;
    ended(&env, rx).await.keeps_one_ask(CHECK);
    let items = env.state.db.list_waiting(None).await.unwrap();
    assert!(items.len() == 1 && items[0].check_question, "{items:?}");
}
