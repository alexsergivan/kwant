//! a-mark-keeps-the-table: kwant puts a mark on a reply it already saved ("Done: …", or the list it
//! gathered the reply's question into) and sends the message to the open pages again. A page puts that
//! copy in place of its own, so the copy has everything the chat shows with the message: its table, the
//! person's 👍 and the message it replies to. Without them they disappeared until the chat was loaded again.

use crate::chat_busy_send_test::replies;
use crate::common::*;
use crate::keep_going_after_a_busy_send_test::{chain_over, post, results_turn, setup_chain};
use axum::http::StatusCode;
use kwnt::db::models::NewMessage;
use kwnt::drivers::RuntimeEvent;
use kwnt::server::asks::INTO_KEY;
use kwnt::server::keep_going::DONE_KEY;
use serde_json::{json, Value};
use std::time::Duration;

type Events = tokio::sync::broadcast::Receiver<RuntimeEvent>;

/// The first message whose text has `words` that the open pages get with the mark `key`.
async fn sent_with_mark(events: &mut Events, words: &str, key: &str) -> Value {
    let marked = async {
        loop {
            let event = events.recv().await.expect("the pages' events");
            let RuntimeEvent::MessageAdded { message } = event.unscoped() else { continue };
            let has = |field: &str, part: &str| message[field].as_str().is_some_and(|t| t.contains(part));
            if has("text", words) && has("meta", key) {
                return message.clone();
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(60), marked).await.unwrap_or_else(|_| panic!("no message with {words:?} was sent with {key}"))
}

/// `message` as `chat` shows it when it is loaded.
async fn loaded(env: &Env, chat: &str, message: &Value) -> Value {
    let (s, list) = call(&env.app, "GET", &format!("/api/channels/{chat}/messages"), None).await;
    assert_eq!(s, StatusCode::OK, "{list}");
    list.as_array().unwrap().iter().find(|m| m["id"] == message["id"]).expect("the message is in the chat").clone()
}

#[tokio::test]
async fn a_reply_marked_done_is_sent_with_its_table() {
    let env = setup_chain("2").await;
    let mut events = env.state.event_sender.subscribe();
    let reply = "Compared them.\n\n| Plan | Price | Seats |\n|---|---|---|\n| Basic | EUR 12 | 1 |\n| Team | EUR 18 | 5 |\n| Business | EUR 26 | 20 |\n\nDone: the plans are compared.";
    results_turn(&env, "marktable", false, &[reply]).await;
    let sent = sent_with_mark(&mut events, "| Team | EUR 18 | 5 |", DONE_KEY).await;
    chain_over(&env, &env.a).await;

    let shown = loaded(&env, &env.a, &sent).await;
    assert_eq!(shown["results"]["blocks"][0]["type"], "comparison", "the chat has the table: {shown}");
    assert_eq!(sent["results"], shown["results"], "the open page gets it with the mark too");
}

/// Two bots asked the person something, so the lead gathers it into one list and both questions are
/// marked with it. The person had already given one of them a 👍.
#[tokio::test]
async fn a_marked_reply_is_sent_with_its_reaction_and_the_message_it_replies_to() {
    let env = setup().await;
    let bob = env.state.db.get_kwant(&env.b).await.unwrap().unwrap().name;
    let desk = post(&env, "/api/channels", json!({"name": "desk", "lead_kwant_id": env.a, "member_kwants": [env.b]})).await;
    let desk = desk["id"].as_str().unwrap();
    let mut events = env.state.event_sender.subscribe();
    let lead = replies("Venues found.\nWhat budget should I use?");
    let prompt = format!("Plan the offsite HANGONCE:markthumb:2500 {lead}");
    post(&env, "/api/chat/send", json!({"channel_id": desk, "sender_id": "user", "prompt": prompt})).await;
    wait_for("the lead's turn", || async { !invocations_with("HANGONCE:markthumb").is_empty() }).await;

    // While the lead works: the other bot's question, a reply to the person's message, with a 👍
    let asked = messages(&env, desk).await.into_iter().find(|m| m.sender_role == "user").expect("the person's message");
    let question = NewMessage {
        channel_id: Some(desk.to_string()),
        direct_kwant_id: None,
        sender_role: "kwant".into(),
        sender_id: bob,
        text: "The dates look tight.\nWhich month do you prefer?".into(),
        reasoning_content: None,
        tool_calls: None,
        tokens_used: 0,
    };
    let question = env.state.db.insert_message(&question).await.unwrap();
    env.state.db.set_reply_to(&question.id, &asked.id).await.unwrap();
    env.state.db.set_reaction(&question.id, Some("up")).await.unwrap();

    let sent = sent_with_mark(&mut events, "Which month do you prefer?", INTO_KEY).await;
    assert_eq!(sent["id"], question.id.as_str());
    let shown = loaded(&env, desk, &sent).await;
    assert_eq!((&shown["reaction"], &shown["reply_to"]["id"]), (&json!("up"), &json!(asked.id)), "the chat has both: {shown}");
    assert_eq!((&sent["reaction"], &sent["reply_to"]), (&shown["reaction"], &shown["reply_to"]), "the open page gets them with the mark too");
}
