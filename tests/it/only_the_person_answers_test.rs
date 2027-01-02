//! a-bots-message-answers-no-card: a question that waits for the person is answered by the person. What
//! a bot posts in the chat (`POST /api/chat/send` with its turn token, naming no bot) goes where it would
//! go if nobody had asked: the card stays open and a turn that waits on it waits on. What the person types
//! next may be for that bot, so it answers no card either: the card's own button does.

use crate::common::*;
use axum::http::StatusCode;
use kwnt::db::models::{MessageExtra, NewMessage};
use kwnt::db::questions::QuestionPlace;
use kwnt::server::continuity::SelfScope;
use serde_json::{json, Value};

const TOKEN: &str = "Bearer a-bots-turn-token";

/// Bot B posts `text` in the chat `place` names, with its own turn token.
async fn b_posts(env: &Env, place: &Value, text: &str) -> Value {
    let scope = SelfScope { kwant_id: env.b.clone(), kwant_name: "B".into(), ..Default::default() };
    env.state.self_tools.lock().await.insert("a-bots-turn-token".into(), scope);
    let (s, v) = call_with(&env.app, "POST", "/api/chat/send", Some(said(place, text)), &[("authorization", TOKEN)]).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v
}

fn said(place: &Value, text: &str) -> Value {
    let mut body = place.clone();
    body["prompt"] = json!(text);
    body["sender_id"] = json!("user");
    body
}

async fn person_types(env: &Env, place: &Value, text: &str) -> Value {
    let (s, v) = call(&env.app, "POST", "/api/chat/send", Some(said(place, text))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v
}

/// Messages are saved with whole seconds and questions with fractions: everything in `chat` so far
/// moves a minute back, so that what follows is later than it.
async fn a_minute_passes(env: &Env, chat: &str) {
    for sql in [
        "UPDATE messages SET created_at = datetime(created_at, '-60 seconds')",
        "UPDATE questions SET created_at = strftime('%Y-%m-%dT%H:%M:%f+00:00', created_at, '-60 seconds')",
    ] {
        env.state.db.exec_raw_for_test(&format!("{sql} WHERE channel_id = '{chat}' OR direct_kwant_id = '{chat}'")).await.unwrap();
    }
}

/// A channel led by A with both bots in it.
async fn channel(env: &Env, name: &str) -> String {
    let (s, v) = call(&env.app, "POST", "/api/channels", Some(json!({"name": name, "lead_kwant_id": env.a, "member_kwants": [env.a, env.b]}))).await;
    assert!(s.is_success(), "{s} {v}");
    v["id"].as_str().or(v["channel"]["id"].as_str()).expect("the channel's id").to_string()
}

/// A's turn asks `question` in `chat` and waits for the answer. B posts a question there and the person
/// types "Yes": the card waits on, and the person answers it on the card.
/// `place` is how the app names the chat when it sends.
async fn only_the_person_answers(env: &Env, chat: &str, place: Value, asks_in: Value, question: &str, tag: &str) {
    let ask = json!({"question": question, "choices": ["Blue", "Green"], "why_you": "irreversible", "checked": "Read the notes."});
    let name = env.state.db.get_kwant(&env.a).await.unwrap().unwrap().name;
    let to_a = if asks_in["kwant_id"].is_null() { format!("@{name} ") } else { String::new() };
    person_types(env, &asks_in, &format!("{to_a}{} REPLYTAG:{tag}", call_tool_marker("ask_user", ask))).await;
    let open = || async { env.state.db.list_questions(Some("open"), Some(chat), None).await.unwrap() };
    wait_for("the card", || async { !open().await.is_empty() }).await;
    let id = open().await[0].id.clone();
    a_minute_passes(env, chat).await;

    let posted = b_posts(env, &place, "The list is ready. Can I delete the old one?").await;
    let typed = person_types(env, &place, "Yes").await;
    for (v, who) in [(posted, "a bot's post"), (typed, "the person's answer to it")] {
        assert_ne!(v["status"], "answered", "{who} answered the card: {v}");
    }
    let q = env.state.db.get_question(&id).await.unwrap().unwrap();
    assert_eq!((q.status.as_str(), q.answer.as_deref()), ("open", None));
    assert!(env.state.questions.is_waiting(&id), "the turn that asked waits on");

    let (s, v) = call(&env.app, "POST", &format!("/api/questions/{id}/answer"), Some(json!({"choice": 0}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let reply = wait_reply(env, chat, &format!("answer {tag}")).await;
    assert!(reply.text.contains("The user answered: Blue]"), "{}", reply.text);
    wait_turns_over(env).await;
}

#[tokio::test]
async fn a_bots_post_answers_no_card_in_a_channel() {
    let env = setup().await;
    let chat = channel(&env, "posters").await;
    let place = json!({"channel_id": chat});
    only_the_person_answers(&env, &chat, place.clone(), place, "Which colour should the channel poster be?", "otpa1").await;
}

/// As the app sends in a team's own chat: it names the team too.
#[tokio::test]
async fn a_bots_post_answers_no_card_in_a_team_chat() {
    let env = setup().await;
    let (s, v) = call(&env.app, "POST", "/api/teams", Some(json!({"name": "print", "lead_kwant_id": env.a, "member_kwants": [env.a, env.b]}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let team = v["id"].as_str().or(v["team"]["id"].as_str()).unwrap().to_string();
    let (_, channels) = call(&env.app, "GET", "/api/channels", None).await;
    let chat = channels.as_array().unwrap().iter().find(|c| c["name"] == "team-print").unwrap()["id"].as_str().unwrap().to_string();
    let place = json!({"channel_id": chat, "team_id": team});
    only_the_person_answers(&env, &chat, place, json!({"channel_id": chat}), "Which colour should the team poster be?", "otpa2").await;
}

#[tokio::test]
async fn a_bots_post_answers_no_card_in_a_direct_chat() {
    let env = setup().await;
    let place = json!({"kwant_id": env.a});
    let chat = env.a.clone();
    only_the_person_answers(&env, &chat, place.clone(), place, "Which colour should your poster be?", "otpa3").await;
}

/// The lead's one list of what several bots asked: a bot's post closes none of its cards, nor does what
/// the person types after it. Each card's button closes its own.
#[tokio::test]
async fn a_bots_post_answers_no_gathered_list() {
    let env = setup().await;
    let chat = channel(&env, "fair").await;
    let line = |role: &str, who: &str, text: &str| NewMessage {
        channel_id: Some(chat.clone()),
        direct_kwant_id: None,
        sender_role: role.into(),
        sender_id: who.into(),
        text: text.into(),
        reasoning_content: None,
        tool_calls: None,
        tokens_used: 0,
    };
    env.state.db.insert_message(&line("user", "user", "Get the stand ready")).await.unwrap();
    let mut cards = Vec::new();
    for (bot, question) in [(&env.a, "Which day?"), (&env.b, "Which hall?")] {
        let place = QuestionPlace { kwant_id: bot.clone(), channel_id: Some(chat.clone()), ..Default::default() };
        cards.push(env.state.db.create_question(&place, question, &["One".into(), "Two".into()]).await.unwrap().id);
    }
    let link = json!({"consolidated_asks": {"kwant_id": env.a, "askers": [env.a, env.b], "question_ids": cards, "message_ids": []}});
    let list = line("kwant", &env.a, "Two things I need from you: the day and the hall.");
    env.state.db.insert_message_with(&list, &MessageExtra { thread_id: None, meta: Some(link) }).await.unwrap();
    a_minute_passes(&env, &chat).await;
    let open = || async { env.state.db.list_questions(Some("open"), Some(&chat), None).await.unwrap().len() };

    let place = json!({"channel_id": chat});
    b_posts(&env, &place, "One and two").await;
    assert_eq!(open().await, 2, "a bot's post closed a card of the list");
    wait_turns_over(&env).await;
    assert_eq!(open().await, 2);

    person_types(&env, &place, "Yes").await;
    wait_turns_over(&env).await;
    assert_eq!(open().await, 2, "“Yes” after a bot's post closed a card of the list");
    for id in &cards {
        let (s, v) = call(&env.app, "POST", &format!("/api/questions/{id}/answer"), Some(json!({"choice": 0}))).await;
        assert_eq!(s, StatusCode::OK, "{v}");
    }
    assert_eq!(open().await, 0);
    wait_turns_over(&env).await;
}
