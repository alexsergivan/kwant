//! retry-asks-while-a-question-is-open: kwant asked the person to check whether a step went out, and
//! something else failed later. That failure's Retry (`retry: true` on the send) sends the person's
//! last message again, so it is refused with the question while one is open there: nothing is saved,
//! started or closed. "Send again" is the same send without the field. A typed message is as before.

use crate::chat_busy_send_test::{run_by_itself, CHECK, RETRY};
use crate::check_question_stays_test::{bot_token, idle, ids, item, may_have_sent, notice, open, question, team, thread};
use crate::common::*;
use axum::http::StatusCode;
use serde_json::{json, Value};

pub(crate) const MESSAGE: &str = "Post it again REPLYTAG:rafagain";

/// The person's message to `chat`, with `extra` in the request.
async fn send(env: &Env, chat: (&str, &str), extra: Value) -> (StatusCode, Value) {
    send_as(env, chat, extra, None).await
}

pub(crate) async fn send_as(env: &Env, chat: (&str, &str), extra: Value, token: Option<&str>) -> (StatusCode, Value) {
    let mut body = json!({"prompt": MESSAGE, "sender_id": "user"});
    body[chat.0] = json!(chat.1);
    body.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    let bearer = token.map(|t| format!("Bearer {t}"));
    let headers: Vec<(&str, &str)> = bearer.iter().map(|b| ("authorization", b.as_str())).collect();
    call_with(&env.app, "POST", "/api/chat/send", Some(body), &headers).await
}

/// How many times [`MESSAGE`] stands in `chat`.
pub(crate) async fn times_sent(env: &Env, chat: &str) -> usize {
    messages(env, chat).await.iter().filter(|m| m.text == MESSAGE).count()
}

/// A Retry in `chat` is refused with `asked`: nothing new in the chat, no turn, the same items open.
async fn refused(env: &Env, chat: (&str, &str), extra: Value, asked: &str) {
    let (before, items) = (messages(env, chat.1).await.len(), open(env).await);
    let (s, v) = send(env, chat, extra).await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    assert_eq!((v["code"].as_str(), v["question"].as_str()), (Some("check_first"), Some(asked)), "{v}");
    assert_eq!(messages(env, chat.1).await.len(), before, "nothing is saved");
    assert!(env.state.turns.active_turns().is_empty(), "nothing starts");
    assert_eq!(ids(&open(env).await), ids(&items), "nothing closes");
}

/// Runs `sql` on the test's database, beside the server.
pub(crate) async fn on_db(env: &Env, sql: &str) {
    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", env.tmp.path().join("data/kwnt.db").display())).await.unwrap();
    sqlx::query(sql).execute(&pool).await.unwrap();
    pool.close().await;
}

/// As it happens: a busy Send leaves the question, then a turn kwant started by itself fails and
/// offers Retry.
#[tokio::test]
async fn a_retry_in_a_bots_chat_asks_first() {
    let env = setup().await;
    let asked = question(&env, "rafdirect").await;
    run_by_itself(&env, format!("Read it {}", late_error_marker("")), "usage_limit").await;
    wait_for("the failure's item", || async { open(&env).await.iter().any(|i| i.question.contains(RETRY)) }).await;
    idle(&env).await;
    refused(&env, ("kwant_id", &env.a), json!({"retry": true}), &asked.question).await;
}

#[tokio::test]
async fn a_retry_in_a_thread_asks_first() {
    let env = setup().await;
    let thread = thread(&env).await;
    item(&env, Some(&thread), may_have_sent(), CHECK).await;
    refused(&env, ("thread_id", &thread), json!({"retry": true}), CHECK).await;
}

#[tokio::test]
async fn a_retry_in_a_channel_asks_first() {
    let env = setup().await;
    let (_, chat) = team(&env).await;
    let notice = notice(&env, Some(&chat), None, may_have_sent(), CHECK).await;
    env.state.db.add_stopped(&env.a, Some(&chat), None, None, Some(&notice), CHECK, None).await.unwrap();
    refused(&env, ("channel_id", &chat), json!({"retry": true}), CHECK).await;
}

/// The refused Retry didn't use up its `client_message_id`, so "Send again" isn't taken for a
/// duplicate; a second one is.
#[tokio::test]
async fn send_again_after_the_question_goes_out_once() {
    let env = setup().await;
    item(&env, None, may_have_sent(), CHECK).await;
    let chat = ("kwant_id", env.a.as_str());
    refused(&env, chat, json!({"retry": true, "client_message_id": "raf-send-again"}), CHECK).await;
    for again in [false, true] {
        let (s, v) = send(&env, chat, json!({"client_message_id": "raf-send-again"})).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        assert_eq!(v["status"] == "already_delivered", again, "{v}");
    }
    wait_reply(&env, &env.a, "answer rafagain").await;
    idle(&env).await;
    assert_eq!(times_sent(&env, &env.a).await, 1);
    assert!(open(&env).await.is_empty(), "{:?}", open(&env).await);
}

#[tokio::test]
async fn of_two_questions_a_retry_names_the_newest_and_send_again_closes_both() {
    let env = setup().await;
    item(&env, None, may_have_sent(), "Check whether the post went out.").await;
    item(&env, None, may_have_sent(), "Check whether the picture went out.").await;
    assert_eq!(open(&env).await.len(), 2);
    refused(&env, ("kwant_id", &env.a), json!({"retry": true}), "Check whether the picture went out.").await;
    let (s, v) = send(&env, ("kwant_id", &env.a), json!({})).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(open(&env).await.is_empty(), "{:?}", open(&env).await);
}

#[tokio::test]
async fn a_retry_asks_when_the_questions_cant_be_read() {
    let env = setup().await;
    on_db(&env, "ALTER TABLE waiting_on_person RENAME TO waiting_away").await;
    let (s, v) = send(&env, ("kwant_id", &env.a), json!({"retry": true})).await;
    on_db(&env, "ALTER TABLE waiting_away RENAME TO waiting_on_person").await;
    assert_eq!((s, v["code"].as_str()), (StatusCode::CONFLICT, Some("check_first")), "{v}");
    assert_eq!(v["question"], "Look back in this chat for a step that may already have gone out. kwant couldn't check that itself just now.");
    assert_eq!(times_sent(&env, &env.a).await, 0);
}

// Guards, green before the change too

#[tokio::test]
async fn a_retry_with_no_question_or_after_an_ordinary_stop_sends_at_once() {
    let env = setup().await;
    // A question in another chat doesn't hold it
    let thread = thread(&env).await;
    let other = item(&env, Some(&thread), may_have_sent(), CHECK).await;
    for n in 1..=2 {
        let (s, v) = send(&env, ("kwant_id", &env.a), json!({"retry": true})).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        assert_eq!(times_sent(&env, &env.a).await, n);
        idle(&env).await;
        item(&env, None, json!({"kind": "turn_failed"}), "The reply stopped.").await;
    }
    assert!(open(&env).await.iter().any(|i| i.id == other.id));
}

#[tokio::test]
async fn a_send_without_the_field_goes_out_and_closes_the_question() {
    let env = setup().await;
    for extra in [json!({}), json!({"retry": false})] {
        item(&env, None, may_have_sent(), CHECK).await;
        let (s, v) = send(&env, ("kwant_id", &env.a), extra).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        assert!(open(&env).await.is_empty(), "{:?}", open(&env).await);
        idle(&env).await;
    }
    assert_eq!(times_sent(&env, &env.a).await, 2);
}

/// A bot can't be asked, and its message never closes the question.
#[tokio::test]
async fn a_bots_send_with_the_field_is_as_before() {
    let env = setup().await;
    let asked = item(&env, None, may_have_sent(), CHECK).await;
    let token = bot_token(&env).await;
    let (s, v) = send_as(&env, ("kwant_id", &env.a), json!({"retry": true}), Some(&token)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(ids(&open(&env).await), [asked.id.as_str()]);
}
