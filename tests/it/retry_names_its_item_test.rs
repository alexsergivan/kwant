//! retry-names-its-item: Retry above the message box names the "needs you" item it belongs to
//! (`waiting_id` on the send, "Send again" too). An item closed meanwhile, on another device for
//! example, sends nothing: no message is saved, no turn starts. The message is saved together with
//! closing the item, so of two presses at once one goes out. A send without the field is as before.

use crate::chat_busy_send_test::CHECK;
use crate::check_question_stays_test::{bot_token, idle, ids, item, may_have_sent, notice, open, team, thread};
use crate::common::*;
use crate::retry_asks_first_test::{on_db, send_as, times_sent, MESSAGE};
use axum::http::StatusCode;
use kwnt::db::waiting::WaitingItem;
use kwnt::drivers::events::RuntimeEvent;
use serde_json::{json, Value};
use tokio::sync::broadcast::{error::TryRecvError, Receiver};

const HANDLED: &str = "This is already handled, so your message wasn’t sent again.";

/// Retry of item `id` in `chat`: the first press, or "Send again" after the question.
async fn press(env: &Env, chat: (&str, &str), id: &str, again: bool) -> (StatusCode, Value) {
    send_as(env, chat, json!({"retry": !again, "waiting_id": id}), None).await
}

/// `sent` was refused as already handled, and [`MESSAGE`] stands `times` times in `chat`.
async fn handled(env: &Env, chat: &str, sent: (StatusCode, Value), times: usize) {
    let (s, v) = sent;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    assert_eq!((v["code"].as_str(), v["error"].as_str()), (Some("already_handled"), Some(HANDLED)), "{v}");
    assert_eq!(times_sent(env, chat).await, times, "nothing is saved");
    assert!(env.state.turns.active_turns().is_empty(), "nothing starts");
}

async fn mark_handled(env: &Env, id: &str) {
    let (s, v) = call(&env.app, "POST", &format!("/api/waiting/{id}/dismiss"), Some(json!({"kind": "stopped"}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
}

/// A question in a channel's main chat.
async fn channel_item(env: &Env, channel: &str) -> WaitingItem {
    let notice = notice(env, Some(channel), None, may_have_sent(), CHECK).await;
    env.state.db.add_stopped(&env.a, Some(channel), None, None, Some(&notice), CHECK, None).await.unwrap().0
}

/// How often the app heard that item `id` closed.
fn closes(events: &mut Receiver<RuntimeEvent>, id: &str) -> usize {
    let mut n = 0;
    loop {
        match events.try_recv() {
            Ok(RuntimeEvent::WaitingUpdated { item }) if item["id"] == id && item["status"] == "closed" => n += 1,
            Ok(_) => {}
            Err(TryRecvError::Lagged(missed)) => panic!("{missed} events were missed"),
            Err(_) => return n,
        }
    }
}

/// Why item `id` was closed, as kept for the watchdog.
async fn why_closed(env: &Env, id: &str) -> Vec<String> {
    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", env.tmp.path().join("data/kwnt.db").display())).await.unwrap();
    let why = sqlx::query_scalar("SELECT reason FROM attention_closed WHERE kind = 'waiting' AND ref_id = ?").bind(id).fetch_all(&pool).await.unwrap();
    pool.close().await;
    why
}

#[tokio::test]
async fn a_retry_of_an_item_marked_handled_sends_nothing() {
    let env = setup().await;
    let thread = thread(&env).await;
    let (_, channel) = team(&env).await;
    let direct = item(&env, None, may_have_sent(), CHECK).await;
    let threaded = item(&env, Some(&thread), may_have_sent(), CHECK).await;
    let shared = channel_item(&env, &channel).await;
    let places = [(("kwant_id", env.a.as_str()), direct), (("thread_id", thread.as_str()), threaded), (("channel_id", channel.as_str()), shared)];
    for (chat, asked) in &places {
        mark_handled(&env, &asked.id).await;
        for again in [false, true] {
            handled(&env, chat.1, press(&env, *chat, &asked.id, again).await, 0).await;
        }
    }
}

#[tokio::test]
async fn a_retry_after_the_person_wrote_sends_nothing() {
    let env = setup().await;
    let asked = item(&env, None, may_have_sent(), CHECK).await;
    send_direct(&env, &env.a, "It went out, thanks REPLYTAG:rniwrote", json!({})).await;
    wait_reply(&env, &env.a, "answer rniwrote").await;
    idle(&env).await;
    for again in [false, true] {
        handled(&env, &env.a, press(&env, ("kwant_id", &env.a), &asked.id, again).await, 0).await;
    }
}

#[tokio::test]
async fn a_retry_after_another_devices_retry_sends_nothing_more() {
    let env = setup().await;
    let asked = item(&env, None, may_have_sent(), CHECK).await;
    let chat = ("kwant_id", env.a.as_str());
    let (s, v) = press(&env, chat, &asked.id, true).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    wait_reply(&env, &env.a, "answer rafagain").await;
    idle(&env).await;
    for again in [false, true] {
        handled(&env, &env.a, press(&env, chat, &asked.id, again).await, 1).await;
    }
}

/// The question is on this screen while the item is marked handled on another one.
#[tokio::test]
async fn send_again_after_it_was_handled_meanwhile_sends_nothing() {
    let env = setup().await;
    let thread = thread(&env).await;
    for (chat, place) in [(("kwant_id", env.a.as_str()), None), (("thread_id", thread.as_str()), Some(thread.as_str()))] {
        let asked = item(&env, place, may_have_sent(), CHECK).await;
        let (s, v) = press(&env, chat, &asked.id, false).await;
        assert_eq!((s, v["code"].as_str()), (StatusCode::CONFLICT, Some("check_first")), "{v}");
        mark_handled(&env, &asked.id).await;
        handled(&env, chat.1, press(&env, chat, &asked.id, true).await, 0).await;
    }
}

#[tokio::test]
async fn two_presses_at_once_send_the_message_once() {
    let env = setup().await;
    let thread = thread(&env).await;
    for (chat, place) in [(("kwant_id", env.a.as_str()), None), (("thread_id", thread.as_str()), Some(thread.as_str()))] {
        let asked = item(&env, place, may_have_sent(), CHECK).await;
        let mut events = env.state.event_sender.subscribe();
        let (one, two) = tokio::join!(press(&env, chat, &asked.id, true), press(&env, chat, &asked.id, true));
        let (sent, refused) = if one.0 == StatusCode::OK { (one, two) } else { (two, one) };
        assert_eq!(sent.0, StatusCode::OK, "{}", sent.1);
        assert_eq!((refused.0, refused.1["code"].as_str()), (StatusCode::CONFLICT, Some("already_handled")), "{}", refused.1);
        assert_eq!(closes(&mut events, &asked.id), 1);
        assert_eq!(why_closed(&env, &asked.id).await, ["person_wrote"]);
        wait_reply(&env, chat.1, "answer rafagain").await;
        idle(&env).await;
        assert_eq!(times_sent(&env, chat.1).await, 1);
    }
}

/// A send with a `client_message_id` passes the first look (it may be the same send again), so
/// this one is refused where the message is saved. It doesn't use that id up.
#[tokio::test]
async fn an_item_closed_on_the_way_is_refused_where_the_message_is_saved() {
    let env = setup().await;
    let thread = thread(&env).await;
    for (chat, place) in [(("kwant_id", env.a.as_str()), None), (("thread_id", thread.as_str()), Some(thread.as_str()))] {
        let asked = item(&env, place, may_have_sent(), CHECK).await;
        mark_handled(&env, &asked.id).await;
        for _ in 0..2 {
            let sent = send_as(&env, chat, json!({"waiting_id": asked.id, "client_message_id": "rni-late"}), None).await;
            handled(&env, chat.1, sent, 0).await;
        }
    }
}

#[tokio::test]
async fn an_item_that_cant_be_read_asks_and_sends_nothing() {
    let env = setup().await;
    let asked = item(&env, None, may_have_sent(), CHECK).await;
    on_db(&env, "ALTER TABLE waiting_on_person RENAME TO waiting_away").await;
    let sent = [press(&env, ("kwant_id", &env.a), &asked.id, false).await, press(&env, ("kwant_id", &env.a), &asked.id, true).await];
    on_db(&env, "ALTER TABLE waiting_away RENAME TO waiting_on_person").await;
    for (s, v) in sent {
        assert_eq!((s, v["code"].as_str()), (StatusCode::CONFLICT, Some("check_first")), "{v}");
        assert!(v["question"].as_str().is_some_and(|q| q.contains("kwant couldn't check that itself")), "{v}");
    }
    assert_eq!(times_sent(&env, &env.a).await, 0);
    assert_eq!(ids(&open(&env).await), [asked.id.as_str()]);
}

#[tokio::test]
async fn an_item_of_another_chat_or_an_unknown_one_sends_nothing() {
    let env = setup().await;
    let thread = thread(&env).await;
    let direct = item(&env, None, may_have_sent(), CHECK).await;
    let threaded = item(&env, Some(&thread), may_have_sent(), CHECK).await;
    let (a, t) = (("kwant_id", env.a.as_str()), ("thread_id", thread.as_str()));
    for (chat, id) in [(a, threaded.id.as_str()), (t, direct.id.as_str()), (("kwant_id", env.b.as_str()), direct.id.as_str()), (a, "no-such-item"), (a, "")] {
        for again in [false, true] {
            let (s, v) = press(&env, chat, id, again).await;
            assert_eq!((s, v["code"].as_str()), (StatusCode::BAD_REQUEST, Some("wrong_item")), "{chat:?} {id}: {v}");
        }
        assert_eq!(times_sent(&env, chat.1).await, 0);
    }
    assert!(env.state.turns.active_turns().is_empty(), "nothing starts");
    assert_eq!(open(&env).await.len(), 2, "nothing closes");
}

// Guards, green before the change too

#[tokio::test]
async fn an_open_item_asks_first_and_send_again_closes_it_once() {
    let env = setup().await;
    let thread = thread(&env).await;
    for (chat, place) in [(("kwant_id", env.a.as_str()), None), (("thread_id", thread.as_str()), Some(thread.as_str()))] {
        let asked = item(&env, place, may_have_sent(), CHECK).await;
        let (s, v) = press(&env, chat, &asked.id, false).await;
        assert_eq!((s, v["code"].as_str(), v["question"].as_str()), (StatusCode::CONFLICT, Some("check_first"), Some(CHECK)), "{v}");
        assert_eq!(ids(&open(&env).await), [asked.id.as_str()]);
        let mut events = env.state.event_sender.subscribe();
        let (s, v) = press(&env, chat, &asked.id, true).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        assert_eq!(closes(&mut events, &asked.id), 1);
        assert_eq!(why_closed(&env, &asked.id).await, ["person_wrote"]);
        wait_reply(&env, chat.1, "answer rafagain").await;
        idle(&env).await;
        assert_eq!(times_sent(&env, chat.1).await, 1);
        assert!(open(&env).await.is_empty(), "{:?}", open(&env).await);
    }
}

/// An ordinary stop asks nothing; its Retry goes out at once.
#[tokio::test]
async fn a_retry_of_an_ordinary_stop_sends_at_once() {
    let env = setup().await;
    let stopped = item(&env, None, json!({"kind": "turn_failed"}), "The reply stopped.").await;
    let (s, v) = press(&env, ("kwant_id", &env.a), &stopped.id, false).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    idle(&env).await;
    assert_eq!(times_sent(&env, &env.a).await, 1);
    assert!(open(&env).await.is_empty(), "{:?}", open(&env).await);
}

#[tokio::test]
async fn a_message_that_cant_be_saved_leaves_the_item_open() {
    let env = setup().await;
    let thread = thread(&env).await;
    let no_save = format!("CREATE TRIGGER no_save BEFORE INSERT ON messages WHEN NEW.text = '{MESSAGE}' BEGIN SELECT RAISE(ABORT, 'full'); END");
    for (chat, place) in [(("kwant_id", env.a.as_str()), None), (("thread_id", thread.as_str()), Some(thread.as_str()))] {
        let asked = item(&env, place, may_have_sent(), CHECK).await;
        on_db(&env, &no_save).await;
        let mut events = env.state.event_sender.subscribe();
        let (s, v) = press(&env, chat, &asked.id, true).await;
        assert_eq!(s, StatusCode::INTERNAL_SERVER_ERROR, "{v}");
        assert_eq!(ids(&open(&env).await), [asked.id.as_str()]);
        assert_eq!(closes(&mut events, &asked.id), 0);
        assert!(why_closed(&env, &asked.id).await.is_empty());
        assert!(env.state.turns.active_turns().is_empty(), "nothing starts");
        // Once it can be saved, the same press goes out
        on_db(&env, "DROP TRIGGER no_save").await;
        let (s, v) = press(&env, chat, &asked.id, true).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        // Its turn starts after the answer to the send, so `idle` alone could be over before it
        wait_reply(&env, chat.1, "answer rafagain").await;
        idle(&env).await;
        assert_eq!(times_sent(&env, chat.1).await, 1);
    }
}

#[tokio::test]
async fn a_retry_without_the_field_is_as_before() {
    let env = setup().await;
    let asked = item(&env, None, may_have_sent(), CHECK).await;
    mark_handled(&env, &asked.id).await;
    for (n, extra) in [json!({"retry": true}), json!({"retry": true, "waiting_id": null})].into_iter().enumerate() {
        let (s, v) = send_as(&env, ("kwant_id", &env.a), extra, None).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        idle(&env).await;
        assert_eq!(times_sent(&env, &env.a).await, n + 1);
    }
}

/// The answer to the first one got lost: the same send again says it was delivered.
#[tokio::test]
async fn the_same_send_again_is_a_duplicate_and_not_already_handled() {
    let env = setup().await;
    let asked = item(&env, None, may_have_sent(), CHECK).await;
    for again in [false, true] {
        let (s, v) = send_as(&env, ("kwant_id", &env.a), json!({"waiting_id": asked.id, "client_message_id": "rni-same"}), None).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        assert_eq!(v["status"] == "already_delivered", again, "{v}");
    }
    idle(&env).await;
    assert_eq!(times_sent(&env, &env.a).await, 1);
}

/// The field is the person's: a bot's message goes out and leaves the question open.
#[tokio::test]
async fn a_bots_send_with_the_field_is_as_before() {
    let env = setup().await;
    let asked = item(&env, None, may_have_sent(), CHECK).await;
    let token = bot_token(&env).await;
    for id in [asked.id.as_str(), "no-such-item"] {
        let (s, v) = send_as(&env, ("kwant_id", &env.a), json!({"waiting_id": id}), Some(&token)).await;
        assert_eq!(s, StatusCode::OK, "{v}");
    }
    assert_eq!(ids(&open(&env).await), [asked.id.as_str()]);
}
