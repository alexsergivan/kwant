//! a-message-sent-again-arrives-once: a send whose answer got lost is sent again with the same
//! `client_message_id`. For 24 hours, also after a restart, it is the same message: one bubble, one
//! run. A send whose caller hung up right after its message was saved still gets its turn, and so
//! does a message whose send failed after saving it, when it is sent again.

use crate::common::*;
use crate::retry_asks_first_test::on_db;
use axum::http::StatusCode;
use axum::Router;
use chrono::{Duration as Span, Utc};
use kwnt::broker::PermissionBroker;
use kwnt::db::models::{Message, MessageExtra, NewMessage};
use kwnt::db::Database;
use kwnt::router::LayaRouter;
use kwnt::server::delegation::pause_release;
use kwnt::server::{create_router, AppState};
use kwnt::tools::ToolRunner;
use serde_json::{json, Value};

const ID: &str = "cm-lost.1";

fn body(chat: (&str, &str), text: &str) -> Value {
    let mut body = json!({"prompt": text, "sender_id": "user", "client_message_id": ID});
    body[chat.0] = json!(chat.1);
    body
}

async fn send(app: &Router, chat: (&str, &str), text: &str) -> Value {
    let (s, v) = call(app, "POST", "/api/chat/send", Some(body(chat, text))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v
}

/// The first send in `chat`, answered. Returns its message's id.
async fn first(env: &Env, chat: (&str, &str), tag: &str) -> String {
    let v = send(&env.app, chat, &format!("Water the plants REPLYTAG:{tag}")).await;
    assert_eq!(v["status"], "dispatched", "{v}");
    wait_reply(env, chat.1, &format!("answer {tag}")).await;
    settled(&env.state).await;
    v["user_message_id"].as_str().unwrap().to_string()
}

/// Nothing runs any more.
async fn settled(state: &AppState) {
    wait_for("the turns to end", || async { state.turns.active_turns().is_empty() }).await;
}

/// What the person wrote in `chat`, and how many replies stand there.
async fn chat_holds(env: &Env, chat: &str) -> (Vec<String>, usize) {
    let all = messages(env, chat).await;
    let theirs = |role: &str| all.iter().filter(|m| m.sender_role == role).cloned().collect::<Vec<Message>>();
    (theirs("user").into_iter().map(|m| m.id).collect(), theirs("kwant").len())
}

/// The same send again in `chat` is the message `id`: nothing new is saved and nothing runs.
async fn arrives_once(env: &Env, app: &Router, state: &AppState, chat: (&str, &str), text: &str, id: &str) {
    let v = send(app, chat, text).await;
    assert_eq!((v["status"].as_str(), v["user_message_id"].as_str()), (Some("already_delivered"), Some(id)), "{v}");
    assert_eq!((v["deduped"].as_bool(), v["pending"].as_bool()), (Some(true), Some(false)), "{v}");
    assert!(v["already_delivered_at"].is_string(), "{v}");
    assert!(state.turns.active_turns().is_empty(), "no second run");
    assert_eq!(chat_holds(env, chat.1).await, (vec![id.to_string()], 1), "one message, one reply");
}

/// Everything in the chats was written `minutes` earlier.
async fn earlier(env: &Env, minutes: i64) {
    on_db(env, &format!("UPDATE messages SET created_at = datetime(created_at, '-{minutes} minutes')")).await;
}

/// kwant started again on the same data, with nothing left in memory.
async fn restarted(env: &Env) -> (AppState, Router) {
    let config = env.state.config.clone();
    let state = AppState::new(
        config.clone(),
        Database::init(&config.data_dir).await.unwrap(),
        ToolRunner::new(config.data_dir.join("workspace")),
        PermissionBroker::new(),
        LayaRouter::new(config.laya_url.clone()),
    );
    let app = create_router(state.clone());
    (state, app)
}

#[tokio::test]
async fn the_same_send_12_minutes_later_is_the_same_message() {
    let env = setup().await;
    let chat = ("kwant_id", env.a.as_str());
    let id = first(&env, chat, "so1").await;

    // The app finds its own message in the chat by the id it gave it
    let (s, listed) = call(&env.app, "GET", &format!("/api/channels/{}/messages", env.a), None).await;
    assert_eq!(s, StatusCode::OK, "{listed}");
    let rows = listed.as_array().or_else(|| listed["messages"].as_array()).unwrap_or_else(|| panic!("{listed}"));
    let mine = rows.iter().find(|m| m["id"] == id.as_str()).expect("the message is listed");
    let meta: Value = serde_json::from_str(mine["meta"].as_str().expect("its meta")).unwrap();
    assert_eq!(meta["client_message_id"], ID, "{mine}");

    // 12 minutes pass: any other send now drops what memory kept longer than its window
    earlier(&env, 12).await;
    env.state.turns.board(|b| b.reserve_send("another chat|cm-x", Utc::now() + Span::minutes(12), "m-x")).expect("a free key");
    arrives_once(&env, &env.app, &env.state, chat, "Water the plants REPLYTAG:so1", &id).await;

    // A day later the id is free again
    earlier(&env, 24 * 60).await;
    let v = send(&env.app, chat, "Water the plants REPLYTAG:so1").await;
    assert_eq!(v["status"], "dispatched", "{v}");
    assert_ne!(v["user_message_id"], id.as_str(), "{v}");
    settled(&env.state).await;
}

#[tokio::test]
async fn the_same_send_after_a_restart_is_the_same_message_in_each_chat() {
    let env = setup().await;
    let thread = env.state.db.create_thread(&env.a, "The garden", "chat", None, "person").await.unwrap().id;
    let chats = [(("kwant_id", env.a.as_str()), "so2"), (("kwant_id", env.b.as_str()), "so3"), (("thread_id", thread.as_str()), "so4")];
    // The same id in another chat is a message of its own
    let mut ids = Vec::new();
    for (chat, tag) in chats {
        ids.push(first(&env, chat, tag).await);
    }
    assert!(ids[0] != ids[1] && ids[1] != ids[2] && ids[0] != ids[2], "{ids:?}");

    earlier(&env, 1).await;
    let (state, app) = restarted(&env).await;
    for ((chat, tag), id) in chats.into_iter().zip(&ids) {
        arrives_once(&env, &app, &state, chat, &format!("Water the plants REPLYTAG:{tag}"), id).await;
    }
}

/// The server drops a request's work when its caller hangs up, as aborting the task here does.
#[tokio::test]
async fn a_send_whose_caller_hung_up_after_it_was_saved_gets_its_turn() {
    let env = setup().await;
    let thread = env.state.db.create_thread(&env.a, "The garden", "chat", None, "person").await.unwrap().id;
    for (chat, tag, with_id) in [
        (("kwant_id", env.a.as_str()), "so5", true),
        (("thread_id", thread.as_str()), "so6", true),
        (("kwant_id", env.b.as_str()), "so7", false),
    ] {
        let text = format!("Water the plants REPLYTAG:{tag}");
        let mut sent = body(chat, &text);
        if !with_id {
            sent.as_object_mut().unwrap().remove("client_message_id");
        }
        let (saved, go_on) = pause_release(chat.1);
        let app = env.app.clone();
        let caller = tokio::spawn(async move { call(&app, "POST", "/api/chat/send", Some(sent)).await });
        saved.notified().await;
        caller.abort();
        assert!(caller.await.unwrap_err().is_cancelled(), "the caller is gone before its answer");
        go_on.notify_one();

        wait_reply(&env, chat.1, &format!("answer {tag}")).await;
        settled(&env.state).await;
        let (theirs, replies) = chat_holds(&env, chat.1).await;
        assert_eq!((theirs.len(), replies), (1, 1), "one message, one reply in {chat:?}");
        if with_id {
            arrives_once(&env, &env.app, &env.state, chat, &text, &theirs[0]).await;
        }
    }
}

/// kwant stopped after it saved the message and before its turn began. "Already delivered" would
/// leave it unanswered, so the saved message gets its turn now, once.
#[tokio::test]
async fn a_message_a_restart_left_without_its_turn_gets_it_when_sent_again() {
    let env = setup().await;
    let text = "Water the plants REPLYTAG:so8";
    let msg = NewMessage {
        channel_id: None,
        direct_kwant_id: Some(env.a.clone()),
        sender_role: "user".into(),
        sender_id: "user".into(),
        text: text.into(),
        reasoning_content: None,
        tool_calls: None,
        tokens_used: 0,
    };
    let extra = MessageExtra { thread_id: None, meta: Some(json!({"client_message_id": ID})) };
    let left = env.state.db.insert_message_with(&msg, &extra).await.unwrap().id;
    earlier(&env, 1).await;

    let (state, app) = restarted(&env).await;
    let chat = ("kwant_id", env.a.as_str());
    let v = send(&app, chat, text).await;
    assert_eq!((v["status"].as_str(), v["user_message_id"].as_str()), (Some("dispatched"), Some(left.as_str())), "{v}");
    // Again while it is being answered, and after that
    let v = send(&app, chat, text).await;
    assert_eq!((v["status"].as_str(), v["user_message_id"].as_str()), (Some("already_delivered"), Some(left.as_str())), "{v}");
    wait_reply(&env, &env.a, "answer so8").await;
    settled(&state).await;
    arrives_once(&env, &app, &state, chat, text, &left).await;
}

/// The send failed after its message was saved, so no turn began. Sent again, that saved message
/// gets its turn, once.
#[tokio::test]
async fn a_message_whose_send_failed_after_it_was_saved_gets_its_turn_when_sent_again() {
    let env = setup().await;
    let thread = env.state.db.create_thread(&env.b, "The garden", "chat", None, "person").await.unwrap().id;
    for (chat, tag) in [(("kwant_id", env.a.as_str()), "so9"), (("thread_id", thread.as_str()), "so10")] {
        let text = format!("Water the plants REPLYTAG:{tag}");
        let note = NewMessage {
            channel_id: None,
            direct_kwant_id: (chat.0 == "kwant_id").then(|| chat.1.to_string()),
            sender_role: "system".into(),
            sender_id: "system".into(),
            text: "The garden is dry".into(),
            reasoning_content: None,
            tool_calls: None,
            tokens_used: 0,
        };
        let extra = MessageExtra { thread_id: (chat.0 == "thread_id").then(|| chat.1.to_string()), meta: None };
        let note = env.state.db.insert_message_with(&note, &extra).await.unwrap();
        let mut reply = body(chat, &text);
        reply["reply_to_message_id"] = json!(note.id);
        // Which message it replies to is written right after the message itself
        on_db(&env, "CREATE TRIGGER no_reply_to BEFORE UPDATE OF reply_to_message_id ON messages BEGIN SELECT RAISE(ABORT, 'full'); END").await;
        for _ in 0..2 {
            let (s, v) = call(&env.app, "POST", "/api/chat/send", Some(reply.clone())).await;
            assert_eq!(s, StatusCode::INTERNAL_SERVER_ERROR, "{v}");
        }
        on_db(&env, "DROP TRIGGER no_reply_to").await;
        let (theirs, replies) = chat_holds(&env, chat.1).await;
        assert_eq!((theirs.len(), replies), (1, 0), "saved once, not answered in {chat:?}");

        let (s, v) = call(&env.app, "POST", "/api/chat/send", Some(reply)).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        assert_eq!((v["status"].as_str(), v["user_message_id"].as_str()), (Some("dispatched"), Some(theirs[0].as_str())), "{v}");
        wait_reply(&env, chat.1, &format!("answer {tag}")).await;
        settled(&env.state).await;
        arrives_once(&env, &env.app, &env.state, chat, &text, &theirs[0]).await;
    }
}
