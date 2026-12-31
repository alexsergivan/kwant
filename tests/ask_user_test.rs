//! One-tap questions (batch 2 / C): `ask_user` pauses the turn with a question card, an answer
//! resumes it, Stop still works, a late answer starts a new turn, and the agent's other chats keep
//! running while it waits.

mod common;

use axum::http::StatusCode;
use common::*;
use kwnt::db::models::NewMessage;
use kwnt::db::questions::{QuestionPlace, QuestionReason};
use kwnt::server::continuity::SelfScope;
use kwnt::server::delegation::pause_release;
use kwnt::server::questions;
use kwnt::RuntimeEvent;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Notify;

fn ask_marker(question: &str, choices: &[&str]) -> String {
    call_tool_marker(
        "ask_user",
        json!({"question": question, "choices": choices, "why_you": "irreversible", "checked": "Read the release notes."}),
    )
}

/// Waits until `ctx` has an open question, and returns it.
async fn open_question(env: &Env, ctx: &str) -> Value {
    for _ in 0..300 {
        let (s, list) = call(&env.app, "GET", &format!("/api/questions?status=open&context_id={ctx}"), None).await;
        assert_eq!(s, StatusCode::OK);
        if let Some(q) = list.as_array().and_then(|l| l.first()) {
            return q.clone();
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("no open question in {ctx}");
}

async fn question(env: &Env, id: &str) -> Value {
    let (s, v) = call(&env.app, "GET", &format!("/api/questions/{id}"), None).await;
    assert_eq!(s, StatusCode::OK);
    v
}

/// What a CLI invocation was asked to do now, without its instructions and the chat before it.
fn request_of(invocation: &str) -> &str {
    invocation.rsplit_once("### Current User Request:\n").map_or(invocation, |(_, r)| r)
}

#[tokio::test]
async fn ask_pauses_the_turn_and_a_choice_resumes_it() {
    let env = setup().await;
    let mut rx = env.state.event_sender.subscribe();
    send_direct(&env, &env.a, &format!("Ship it? {} REPLYTAG:q1", ask_marker("Which branch should I ship?", &["main", "batch2"])), json!({})).await;
    let q = open_question(&env, &env.a).await;
    let id = q["id"].as_str().unwrap().to_string();
    assert_eq!(q["choices"], json!(["main", "batch2"]));
    assert_eq!(q["kwant_id"], env.a.as_str());
    assert!(question(&env, &id).await["waiting"].as_bool().unwrap(), "the turn is waiting");

    // The card is a chat message with the question in meta
    let card = messages(&env, &env.a).await.into_iter().find(|m| m.text.starts_with("Which branch")).unwrap();
    let meta: Value = serde_json::from_str(card.meta.as_deref().unwrap()).unwrap();
    assert_eq!(meta["kind"], "ask_user");
    assert_eq!(meta["question_id"], id.as_str());
    assert_eq!(meta["status"], "open");
    assert_eq!((meta["why_you"].as_str(), meta["checked"].as_str()), (Some("irreversible"), Some("Read the release notes.")));
    assert_eq!(q["why_you"], "irreversible");

    let (s, v) = call(&env.app, "POST", &format!("/api/questions/{id}/answer"), Some(json!({"choice": 1}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["resumed"], "turn");
    let reply = wait_reply(&env, &env.a, "answer q1").await;
    assert!(reply.text.contains("TOOL[The user answered: batch2]"), "{}", reply.text);

    // Stored: answered, the answer is a user message, the card shows it
    let q = &question(&env, &id).await["question"];
    assert_eq!(q["status"], "answered");
    assert_eq!(q["answer"], "batch2");
    let msgs = messages(&env, &env.a).await;
    let ans = msgs.iter().find(|m| m.meta.as_deref().is_some_and(|x| x.contains("question_answer"))).unwrap();
    assert_eq!((ans.sender_role.as_str(), ans.text.as_str()), ("user", "batch2"));
    let card = msgs.iter().find(|m| m.id == card.id).unwrap();
    assert!(card.meta.as_deref().unwrap().contains("\"status\":\"answered\""));

    let (mut asked, mut answered, mut notified) = (false, false, false);
    while let Ok(e) = rx.try_recv() {
        match e.unscoped() {
            RuntimeEvent::QuestionUpdated { question } if question["id"] == id.as_str() => match question["status"].as_str() {
                Some("open") => asked = true,
                Some("answered") => answered = true,
                _ => {}
            },
            RuntimeEvent::Notify { kind, body, .. } if kind == "question_asked" => {
                // question-push-choices-first: the title shows the whole question, so the body is the choices (questions::question_push)
                assert_eq!(body, "main / batch2");
                notified = true;
            }
            _ => {}
        }
    }
    assert!(asked && answered && notified);

    // Answering twice is refused
    let (s, _) = call(&env.app, "POST", &format!("/api/questions/{id}/answer"), Some(json!({"choice": 0}))).await;
    assert_eq!(s, StatusCode::CONFLICT);
}

/// The question, its card and its waiting turn appear together: polled as fast as possible,
/// the first sighting of an open question already has its card message and a live waiter.
#[tokio::test]
async fn a_question_is_never_visible_without_its_card_and_waiter() {
    let env = setup().await;
    send_direct(&env, &env.a, &format!("Go? {} REPLYTAG:r1", ask_marker("Deploy now?", &["yes", "no"])), json!({})).await;
    let q = loop {
        let (s, list) = call(&env.app, "GET", &format!("/api/questions?status=open&context_id={}", env.a), None).await;
        assert_eq!(s, StatusCode::OK);
        if let Some(q) = list.as_array().and_then(|l| l.first()) {
            break q.clone();
        }
        tokio::task::yield_now().await;
    };
    let id = q["id"].as_str().unwrap().to_string();
    let mid = q["message_id"].as_str().unwrap_or_else(|| panic!("open question without its card: {q}")).to_string();
    // Why the bot asked and what it checked are saved with the question, not after it
    assert_eq!((q["why_you"].as_str(), q["checked"].as_str()), (Some("irreversible"), Some("Read the release notes.")), "{q}");
    assert!(question(&env, &id).await["waiting"].as_bool().unwrap(), "open question without a waiting turn");
    assert!(messages(&env, &env.a).await.iter().any(|m| m.id == mid), "card message missing");
    let (s, v) = call(&env.app, "POST", &format!("/api/questions/{id}/answer"), Some(json!({"choice": 0}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["resumed"], "turn", "an immediate answer resumes the waiting turn");
    wait_reply(&env, &env.a, "answer r1").await;
}

#[tokio::test]
async fn other_bots_keep_working_while_one_waits_and_its_other_chats_are_held() {
    let env = setup().await;
    send_direct(&env, &env.a, &format!("{} REPLYTAG:w1", ask_marker("Pick a colour", &["red", "blue"])), json!({})).await;
    let q = open_question(&env, &env.a).await;

    // The other agent answers meanwhile; a thread of the waiting agent is held until the answer (H3)
    let (s, thread) = call(&env.app, "POST", &format!("/api/kwants/{}/threads", env.a), Some(json!({"title": "side"}))).await;
    assert_eq!(s, StatusCode::CREATED);
    let tid = thread["id"].as_str().unwrap();
    let (s, v) = call(&env.app, "POST", "/api/chat/send", Some(json!({"prompt": "quick one REPLYTAG:w2", "sender_id": "user", "thread_id": tid}))).await;
    assert_eq!((s, v["status"].as_str()), (StatusCode::OK, Some("held")), "{v}");
    send_direct(&env, &env.b, "disk space? REPLYTAG:w3", json!({})).await;
    wait_reply(&env, &env.b, "answer w3").await;
    assert_eq!(question(&env, q["id"].as_str().unwrap()).await["question"]["status"], "open", "still waiting");
    assert!(!messages(&env, tid).await.iter().any(|m| m.sender_role == "kwant"), "the held thread has no reply yet");

    // Free text answer: the question's turn goes on, then the held thread
    let (s, _) = call(&env.app, "POST", &format!("/api/questions/{}/answer", q["id"].as_str().unwrap()), Some(json!({"text": "  green, actually "}))).await;
    assert_eq!(s, StatusCode::OK);
    let reply = wait_reply(&env, &env.a, "answer w1").await;
    assert!(reply.text.contains("The user answered: green, actually]"), "{}", reply.text);
    wait_reply(&env, tid, "answer w2").await;
}

#[tokio::test]
async fn stop_cancels_the_waiting_question() {
    let env = setup().await;
    send_direct(&env, &env.a, &format!("{} REPLYTAG:c1", ask_marker("Delete the old logs?", &["yes", "no"])), json!({})).await;
    let q = open_question(&env, &env.a).await;
    let id = q["id"].as_str().unwrap();
    let (s, v) = call(&env.app, "POST", "/api/chat/cancel", Some(json!({"kwant_id": env.a}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    wait_for("question cancelled", || async { question(&env, id).await["question"]["status"] == "cancelled" }).await;
    let (s, _) = call(&env.app, "POST", &format!("/api/questions/{id}/answer"), Some(json!({"choice": 0}))).await;
    assert_eq!(s, StatusCode::CONFLICT, "a stopped turn's question can't be answered");
    wait_for("turn gone", || async {
        let (_, t) = call(&env.app, "GET", "/api/turns", None).await;
        t["turns"].as_array().unwrap().is_empty()
    })
    .await;
}

#[tokio::test]
async fn dismissing_lets_the_turn_carry_on() {
    let env = setup().await;
    send_direct(&env, &env.a, &format!("{} REPLYTAG:d1", ask_marker("Tabs or spaces?", &["tabs", "spaces"])), json!({})).await;
    let q = open_question(&env, &env.a).await;
    let (s, v) = call(&env.app, "POST", &format!("/api/questions/{}/cancel", q["id"].as_str().unwrap()), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["status"], "cancelled");
    let reply = wait_reply(&env, &env.a, "answer d1").await;
    assert!(reply.text.contains("dismissed the question"), "{}", reply.text);
    assert!(!reply.text.contains("TOOLERROR"));
}

#[tokio::test]
async fn a_late_answer_starts_a_new_turn() {
    let env = setup().await;
    env.state.questions.set_wait(Duration::from_millis(300));
    send_direct(&env, &env.a, &format!("{} REPLYTAG:l1", ask_marker("Which region?", &["eu", "us"])), json!({})).await;
    let reply = wait_reply(&env, &env.a, "answer l1").await;
    assert!(reply.text.contains("hasn't answered yet"), "{}", reply.text);
    let q = open_question(&env, &env.a).await;
    let id = q["id"].as_str().unwrap();
    assert_eq!(question(&env, id).await["waiting"], false);

    let (s, v) = call(&env.app, "POST", &format!("/api/questions/{id}/answer"), Some(json!({"text": "LATE_ANSWER_EU"}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["resumed"], "new_turn");
    wait_for("the resumed turn", || async { !invocations_with("Answer: LATE_ANSWER_EU").is_empty() }).await;
    let args = invocations_with("Answer: LATE_ANSWER_EU").pop().unwrap();
    assert!(args.contains("Question: Which region?"));
    assert_eq!(invocations_with("Answer: LATE_ANSWER_EU").len(), 1, "one new turn, the tool isn't called again");
}

#[tokio::test]
async fn answers_and_tool_input_are_validated() {
    let env = setup().await;
    let (s, _) = call(&env.app, "POST", "/api/questions/nope/answer", Some(json!({"choice": 0}))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = call(&env.app, "POST", "/api/questions/nope/cancel", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = call(&env.app, "GET", "/api/questions/nope", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = call(&env.app, "GET", "/api/questions?status=bogus", None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    send_direct(&env, &env.a, &format!("{} REPLYTAG:v1", ask_marker("Ok?", &["yes", "no"])), json!({})).await;
    let q = open_question(&env, &env.a).await;
    let url = format!("/api/questions/{}/answer", q["id"].as_str().unwrap());
    for bad in [json!({"choice": 2}), json!({"text": "   "}), json!({}), json!({"choice": 0, "text": "x"}), json!({"text": "x".repeat(2001)})] {
        let (s, _) = call(&env.app, "POST", &url, Some(bad.clone())).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{bad}");
    }
    let (s, _) = call(&env.app, "POST", &url, Some(json!({"choice": 0}))).await;
    assert_eq!(s, StatusCode::OK);
    wait_reply(&env, &env.a, "answer v1").await;

    // Bad tool input never creates a question
    for (tag, args) in [
        ("v2", json!({"question": "Only one?", "choices": ["a"]})),
        ("v3", json!({"question": "Six?", "choices": ["a", "b", "c", "d", "e", "f"]})),
        ("v4", json!({"question": "", "choices": ["a", "b"]})),
    ] {
        let args = json!({"why_you": "irreversible", "checked": "x", "question": args["question"], "choices": args["choices"]});
        send_direct(&env, &env.b, &format!("{} REPLYTAG:{tag}", call_tool_marker("ask_user", args)), json!({})).await;
        let r = wait_reply(&env, &env.b, &format!("answer {tag}")).await;
        assert!(r.text.contains("TOOLERROR"), "{}", r.text);
    }
    // Without a reason only the person can answer, the bot is told to decide itself
    for (tag, args) in [
        ("v5", json!({"question": "Which colour?", "choices": ["red", "blue"]})),
        ("v6", json!({"question": "Which colour?", "choices": ["red", "blue"], "why_you": "because", "checked": "x"})),
        ("v7", json!({"question": "Which colour?", "choices": ["red", "blue"], "why_you": "irreversible", "checked": "  "})),
    ] {
        send_direct(&env, &env.b, &format!("{} REPLYTAG:{tag}", call_tool_marker("ask_user", args)), json!({})).await;
        let r = wait_reply(&env, &env.b, &format!("answer {tag}")).await;
        assert!(r.text.contains("TOOLERROR") && r.text.contains("decide it yourself"), "{}", r.text);
    }
    let (_, open) = call(&env.app, "GET", &format!("/api/questions?context_id={}", env.b), None).await;
    assert!(open.as_array().unwrap().is_empty());

    // With decide-first off, a question needs no reason
    call(&env.app, "POST", "/api/settings", Some(json!({"decide_first": false}))).await;
    send_direct(&env, &env.b, &format!("{} REPLYTAG:v8", call_tool_marker("ask_user", json!({"question": "Red?", "choices": ["yes", "no"]}))), json!({})).await;
    let q = open_question(&env, &env.b).await;
    assert_eq!(q["why_you"], Value::Null);

    // Outside a live chat turn the tool isn't offered
    env.state
        .self_tools
        .lock()
        .await
        .insert("tok".into(), SelfScope { kwant_id: env.a.clone(), kwant_name: "A".into(), ..Default::default() });
    let (_, list) = call_with(
        &env.app,
        "POST",
        "/api/mcp/self",
        Some(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {}})),
        &[("authorization", "Bearer tok")],
    )
    .await;
    assert!(!list.to_string().contains("ask_user"));
}

#[tokio::test]
async fn every_question_route_needs_auth() {
    let env = setup().await;
    for (m, u) in [
        ("GET", "/api/questions"),
        ("GET", "/api/questions/x"),
        ("POST", "/api/questions/x/answer"),
        ("POST", "/api/questions/x/cancel"),
    ] {
        assert_eq!(call_remote(&env.app, m, u).await, StatusCode::UNAUTHORIZED, "{m} {u}");
    }
}

/// A specialist's question in a delegation thread that the person answers after the wait ran
/// out: the lead hears the question is waiting, and once answered, the specialist continues, its
/// new result is posted where the task came from, and the lead is resumed with it.
#[tokio::test]
async fn a_late_answer_in_a_delegation_reaches_the_lead() {
    let env = setup().await;
    env.state.questions.set_wait(Duration::from_millis(300));
    let task = format!("Pick a region. {} REPLYTAG:asked", ask_marker("Which region for the delegated job?", &["eu", "us"]));
    let (s, d) = call(
        &env.app,
        "POST",
        "/api/delegations",
        Some(json!({"lead_kwant_id": env.a, "specialist_kwant_id": env.b, "task": task, "title": "Region pick", "kwant_id": env.a})),
    )
    .await;
    assert_eq!(s, StatusCode::ACCEPTED, "{d}");
    let thread = d["thread_id"].as_str().unwrap().to_string();

    // The wait runs out: the lead is told the question is waiting, not to redo the work
    wait_for("the lead's turn", || async { !invocations_with("finished the task you delegated (“Region pick”)").is_empty() }).await;
    let lead = invocations_with("finished the task you delegated (“Region pick”)").pop().unwrap();
    assert!(lead.contains("Which region for the delegated job?") && lead.contains("Don't redo this task"), "{lead}");
    let origin = messages(&env, &env.a).await;
    assert!(origin.iter().any(|m| m.text.contains("is waiting for your answer") && m.text.contains("Which region")), "{origin:?}");

    let q = open_question(&env, &thread).await;
    let id = q["id"].as_str().unwrap();
    let (s, v) = call(&env.app, "POST", &format!("/api/questions/{id}/answer"), Some(json!({"text": "eu REPLYTAG:afteranswer"}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["resumed"], "new_turn");

    // The specialist continues in the thread, the result comes back, and the lead gets it
    wait_for("the lead's turn with the late result", || async { !invocations_with("got the person's reply").is_empty() }).await;
    let lead = invocations_with("got the person's reply").pop().unwrap();
    assert!(lead.contains("“Region pick”") && lead.contains("answer afteranswer"), "{lead}");
    let origin = messages(&env, &env.a).await;
    let late = origin.iter().find(|m| m.text == "answer afteranswer").expect("the late result in the origin chat");
    let meta: Value = serde_json::from_str(late.meta.as_deref().unwrap()).unwrap();
    assert_eq!((meta["kind"].as_str(), meta["late"].as_bool()), (Some("delegation_result"), Some(true)));
    assert_eq!(invocations_with("got the person's reply").len(), 1, "the lead is resumed once");
}

/// late-answer-error-fails: the specialist's turn after a late answer ends in a provider error (a
/// 400 its engine flags as an error, #1480). The origin chat gets "Couldn't finish … after your
/// reply: …", never the raw error as the specialist's result, and the delegation's thread shows
/// the error as a failed turn, as a hand-off's first turn does.
#[tokio::test]
async fn a_late_answer_whose_turn_ends_in_a_provider_error_says_it_failed() {
    let env = setup().await;
    env.state.questions.set_wait(Duration::from_millis(300));
    let task = format!("Pick a region. {} REPLYTAG:askedfail", ask_marker("Which region for the failing job?", &["eu", "us"]));
    let (s, d) = call(
        &env.app,
        "POST",
        "/api/delegations",
        Some(json!({"lead_kwant_id": env.a, "specialist_kwant_id": env.b, "task": task, "title": "Region fail", "kwant_id": env.a})),
    )
    .await;
    assert_eq!(s, StatusCode::ACCEPTED, "{d}");
    let thread = d["thread_id"].as_str().unwrap().to_string();
    wait_for("the lead's turn", || async { !invocations_with("finished the task you delegated (“Region fail”)").is_empty() }).await;

    let q = open_question(&env, &thread).await;
    let id = q["id"].as_str().unwrap();
    let (s, v) = call(&env.app, "POST", &format!("/api/questions/{id}/answer"), Some(json!({"text": "eu ERRRESULT:lateerr"}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["resumed"], "new_turn");

    let late_result = |m: &kwnt::db::models::Message| {
        let meta: Value = serde_json::from_str(m.meta.as_deref().unwrap_or("{}")).unwrap_or(Value::Null);
        meta["kind"] == "delegation_result" && meta["late"] == true
    };
    wait_for("the late result in the origin chat", || async { messages(&env, &env.a).await.iter().any(late_result) }).await;
    let origin = messages(&env, &env.a).await;
    let late: Vec<_> = origin.iter().filter(|m| late_result(m)).collect();
    assert_eq!(late.len(), 1, "{:?}", late.iter().map(|m| &m.text).collect::<Vec<_>>());
    assert!(
        late[0].text.starts_with("Couldn't finish “Region fail” after your reply:") && late[0].text.contains("API Error: 400"),
        "a provider error after the answer is a failure, not the specialist's result: {}",
        late[0].text
    );
    assert!(!origin.iter().any(|m| m.text.starts_with("API Error: 400")), "the raw error is never posted as a reply");

    // The thread shows the error as a failed turn, not as the specialist's reply
    let in_thread = messages(&env, &thread).await;
    let failed: Vec<_> = in_thread.iter().filter(|m| m.meta.as_deref().is_some_and(|x| x.contains("\"turn_failed\""))).collect();
    assert_eq!(failed.len(), 1, "{:?}", in_thread.iter().map(|m| (&m.text, &m.meta)).collect::<Vec<_>>());
    assert!(failed[0].text.contains("API Error: 400"), "{}", failed[0].text);
    assert!(!in_thread.iter().any(|m| m.text.starts_with("API Error: 400")), "no reply is the raw error");
}

/// Typed instead of tapped (#567): in a direct chat, a message sent while the bot's question card
/// is open answers it. The waiting turn goes on with the text, and no second turn starts.
#[tokio::test]
async fn a_typed_reply_answers_the_open_question_in_a_direct_chat() {
    let env = setup().await;
    send_direct(&env, &env.a, &format!("{} REPLYTAG:ta1", ask_marker("Which offer should the shop run this week?", &["15% off", "Free shipping"])), json!({})).await;
    let q = open_question(&env, &env.a).await;
    let id = q["id"].as_str().unwrap();

    let v = send_direct(&env, &env.a, "TYPED_DIRECT free shipping over $35, please", json!({})).await;
    assert_eq!((v["status"].as_str(), v["question_id"].as_str()), (Some("answered"), Some(id)), "{v}");
    let reply = wait_reply(&env, &env.a, "answer ta1").await;
    assert!(reply.text.contains("The user answered: TYPED_DIRECT free shipping over $35, please]"), "{}", reply.text);
    let q = &question(&env, id).await["question"];
    assert_eq!((q["status"].as_str(), q["answer"].as_str()), (Some("answered"), Some("TYPED_DIRECT free shipping over $35, please")));
    assert!(invocations_with("TYPED_DIRECT").is_empty(), "no second turn");
}

/// second-go-keeps-the-chats-place: the same for a question asked in a held reply's second go,
/// which keeps the chat: the answer reaches it and doesn't wait behind it.
#[tokio::test]
async fn a_typed_reply_answers_a_question_asked_in_a_second_go() {
    let env = setup().await;
    // The held reply ends by asking the person to pick; its second go reads it and asks with a card
    let held = format!(
        "Two offers are ready. {} REPLYTAG:tg1\n\nA decision for you:\n1. Which layout do you want, A or B?",
        ask_marker("Which offer should the shop run this month?", &["15% off", "Free shipping"])
    );
    send_direct(&env, &env.a, &format!("Prepare the offers. {}", reply_once_marker(&held)), json!({})).await;
    let q = open_question(&env, &env.a).await;
    let id = q["id"].as_str().unwrap();
    let asking = env.state.turns.active_turns().into_iter().find(|t| t.kwant_id == env.a).expect("the asking turn");
    assert_eq!(asking.purpose.as_deref(), Some("decide"), "asked in the second go");

    let v = send_direct(&env, &env.a, "TYPED_SECOND_GO free shipping, please", json!({})).await;
    assert_eq!((v["status"].as_str(), v["question_id"].as_str()), (Some("answered"), Some(id)), "{v}");
    let reply = wait_reply(&env, &env.a, "answer tg1").await;
    assert!(reply.text.contains("The user answered: TYPED_SECOND_GO free shipping, please]"), "{}", reply.text);
}

/// unknown-at-name-still-sends: a package name in the answer isn't a mention of someone else, so
/// the message still answers the open question.
#[tokio::test]
async fn a_typed_reply_with_a_package_name_answers_the_open_question() {
    let env = setup().await;
    for (kwant, ask, tag, text) in [
        (&env.a, "Which types package should the build use?", "tp1", "TYPED_PACKAGE use @types/node"),
        (&env.b, "Which devkit package should the build use?", "tp2", "TYPED_PACKAGE use @angular-devkit/core"),
    ] {
        send_direct(&env, kwant, &format!("{} REPLYTAG:{tag}", ask_marker(ask, &["none", "the usual"])), json!({})).await;
        let q = open_question(&env, kwant).await;
        let id = q["id"].as_str().unwrap();
        let v = send_direct(&env, kwant, text, json!({})).await;
        assert_eq!((v["status"].as_str(), v["question_id"].as_str()), (Some("answered"), Some(id)), "{text}: {v}");
        wait_reply(&env, kwant, &format!("answer {tag}")).await;
        assert_eq!(question(&env, id).await["question"]["answer"], text);
    }
    // The first answer is also a note on how the person decides, which every bot of the space reads
    // in its instructions: a second turn is one with the text as its own request
    let second: Vec<String> = invocations_with("TYPED_PACKAGE").into_iter().filter(|p| request_of(p).contains("TYPED_PACKAGE")).collect();
    assert!(second.is_empty(), "no second turn: {second:?}");
}

/// The same in a team chat (`team_id` and the team's channel): the member's open question takes
/// the typed message instead of the team router starting a new turn.
#[tokio::test]
async fn a_typed_reply_answers_the_open_question_in_a_team_chat() {
    let env = setup().await;
    let (s, v) = call(&env.app, "POST", "/api/teams", Some(json!({"name": "shop", "lead_kwant_id": env.a, "member_kwants": [env.a, env.b]}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let team = v["id"].as_str().or(v["team"]["id"].as_str()).unwrap().to_string();
    let (_, channels) = call(&env.app, "GET", "/api/channels", None).await;
    let channel = channels.as_array().unwrap().iter().find(|c| c["name"] == "team-shop").unwrap()["id"].as_str().unwrap().to_string();
    let app = &env.app;
    let say = |prompt: String| {
        let body = json!({"channel_id": channel, "team_id": team, "prompt": prompt, "sender_id": "user"});
        async move { call(app, "POST", "/api/chat/send", Some(body)).await }
    };

    // A's turn asks in the team chat (named, so it is A's turn whichever member the router would
    // pick). Each test asks its own question: the fake CLI calls a given tool marker only once.
    let a_name = env.state.db.get_kwant(&env.a).await.unwrap().unwrap().name;
    let ask = format!("@{a_name} {} REPLYTAG:tt1", ask_marker("Which offer should the team shop run?", &["15% off", "Free shipping"]));
    let (s, v) = call(app, "POST", "/api/chat/send", Some(json!({"channel_id": channel, "prompt": ask, "sender_id": "user"}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let q = open_question(&env, &channel).await;
    let id = q["id"].as_str().unwrap();
    assert_eq!(q["kwant_id"], env.a.as_str(), "{q}");

    let (s, v) = say("TYPED_TEAM free shipping over $35, please".into()).await;
    assert_eq!((s, v["status"].as_str(), v["question_id"].as_str()), (StatusCode::OK, Some("answered"), Some(id)), "{v}");
    let reply = wait_reply(&env, &channel, "answer tt1").await;
    assert!(reply.text.contains("The user answered: TYPED_TEAM free shipping over $35, please]"), "{}", reply.text);
    assert_eq!(question(&env, id).await["question"]["status"], "answered");
    assert!(invocations_with("TYPED_TEAM").is_empty(), "the team router started no turn");
}

/// Moves everything saved in the channel so far a minute back. Messages are saved with whole
/// seconds and questions with fractions, so within one second a card counts as newer than the
/// message after it.
async fn a_minute_passes(env: &Env, channel: &str) {
    for sql in [
        "UPDATE messages SET created_at = datetime(created_at, '-60 seconds')",
        "UPDATE questions SET created_at = strftime('%Y-%m-%dT%H:%M:%f+00:00', created_at, '-60 seconds')",
    ] {
        env.state.db.exec_raw_for_test(&format!("{sql} WHERE channel_id = '{channel}'")).await.unwrap();
    }
}

/// answer-goes-to-the-asker: a routine of the asking bot that ran in the team chat in between (its
/// text is saved as a "user" line) doesn't keep the typed reply from answering the open question.
#[tokio::test]
async fn a_typed_reply_in_a_team_chat_answers_after_the_askers_routine_ran() {
    let env = setup().await;
    let (s, v) = call(&env.app, "POST", "/api/teams", Some(json!({"name": "fair", "lead_kwant_id": env.a, "member_kwants": [env.a, env.b]}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let team = v["id"].as_str().or(v["team"]["id"].as_str()).unwrap().to_string();
    let (_, channels) = call(&env.app, "GET", "/api/channels", None).await;
    let channel = channels.as_array().unwrap().iter().find(|c| c["name"] == "team-fair").unwrap()["id"].as_str().unwrap().to_string();

    let a_name = env.state.db.get_kwant(&env.a).await.unwrap().unwrap().name;
    let ask = format!("@{a_name} {} REPLYTAG:tt2", ask_marker("Which colour should the fair poster be?", &["Blue", "Green"]));
    let (s, v) = call(&env.app, "POST", "/api/chat/send", Some(json!({"channel_id": channel, "prompt": ask, "sender_id": "user"}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let q = open_question(&env, &channel).await;
    let id = q["id"].as_str().unwrap();
    a_minute_passes(&env, &channel).await;
    for (role, who, text) in [
        ("user", "Routine: Poster check", "Check whether the poster can go on."),
        ("kwant", a_name.as_str(), "Still waiting for the colour."),
    ] {
        let line = NewMessage {
            channel_id: Some(channel.clone()),
            direct_kwant_id: None,
            sender_role: role.into(),
            sender_id: who.into(),
            text: text.into(),
            reasoning_content: None,
            tool_calls: None,
            tokens_used: 0,
        };
        env.state.db.insert_message(&line).await.unwrap();
    }

    let body = json!({"channel_id": channel, "team_id": team, "prompt": "TYPED_AFTER_ROUTINE dark blue, please", "sender_id": "user"});
    let (s, v) = call(&env.app, "POST", "/api/chat/send", Some(body)).await;
    assert_eq!((s, v["status"].as_str(), v["question_id"].as_str()), (StatusCode::OK, Some("answered"), Some(id)), "{v}");
    let reply = wait_reply(&env, &channel, "answer tt2").await;
    assert!(reply.text.contains("The user answered: TYPED_AFTER_ROUTINE dark blue, please]"), "{}", reply.text);
    assert_eq!(question(&env, id).await["question"]["status"], "answered");
}

/// `chars` characters that start with `head` and end in `last`, most of them more than one byte.
fn long_text(head: &str, last: &str, chars: usize) -> String {
    let fill = chars - head.chars().count() - last.chars().count() - 2;
    let text = format!("{head} {} {last}", "Größe–".chars().cycle().take(fill).collect::<String>());
    assert_eq!(text.chars().count(), chars);
    text
}

/// What was typed, shortened for a failed assert: its length and its end.
fn end_of(text: &str) -> String {
    let n = text.chars().count();
    format!("{n} chars ending {:?}", text.chars().skip(n.saturating_sub(60)).collect::<String>())
}

/// typed-answer-reaches-bot-whole: a long answer typed in the chat reaches the waiting turn to
/// its last word. It used to be cut to 2,000 characters, and nobody was told.
#[tokio::test]
async fn a_long_typed_answer_reaches_the_waiting_bot_whole() {
    let env = setup().await;
    send_direct(&env, &env.a, &format!("{} REPLYTAG:lt1", ask_marker("What should the spec say?", &["Short", "Long"])), json!({})).await;
    let q = open_question(&env, &env.a).await;
    let id = q["id"].as_str().unwrap();

    let long = long_text("TYPED_WHOLE", "LASTTYPEDWORD", 3000);
    let v = send_direct(&env, &env.a, &long, json!({})).await;
    assert_eq!((v["status"].as_str(), v["question_id"].as_str()), (Some("answered"), Some(id)), "{v}");
    let reply = wait_reply(&env, &env.a, "answer lt1").await;
    assert!(reply.text.contains(&format!("The user answered: {long}]")), "the bot got {}", end_of(&reply.text));
    assert!(messages(&env, &env.a).await.iter().any(|m| m.sender_role == "user" && m.text == long), "the chat keeps it whole");
}

/// The same for a reply from Telegram (up to 4,096 characters there): the waiting turn and the
/// chat message kwant saves for it both have the whole text.
#[tokio::test]
async fn a_long_telegram_answer_reaches_the_bot_and_the_chat_whole() {
    let env = setup().await;
    send_direct(&env, &env.a, &format!("{} REPLYTAG:lt2", ask_marker("What should the brief say?", &["Short", "Long"])), json!({})).await;
    let q = open_question(&env, &env.a).await;
    let id = q["id"].as_str().unwrap();

    let long = long_text("TELEGRAM_WHOLE", "LASTTELEGRAMWORD", 3000);
    let (_, live) = kwnt::server::questions::answer_via(&env.state, id, &long, Some("telegram")).await.expect("the question was open");
    assert!(live, "the turn was waiting");
    let reply = wait_reply(&env, &env.a, "answer lt2").await;
    assert!(reply.text.contains(&format!("The user answered: {long}]")), "the bot got {}", end_of(&reply.text));
    let msgs = messages(&env, &env.a).await;
    let saved = msgs.iter().find(|m| m.meta.as_deref().is_some_and(|x| x.contains("question_answer"))).unwrap();
    assert!(saved.text == long, "the chat has {}", end_of(&saved.text));
}

/// The same when the turn that asked is over: the new turn starts with the whole answer.
#[tokio::test]
async fn a_long_late_telegram_answer_starts_a_turn_with_all_of_it() {
    let env = setup().await;
    env.state.questions.set_wait(Duration::from_millis(300));
    send_direct(&env, &env.a, &format!("{} REPLYTAG:lt3", ask_marker("What should the plan say?", &["Short", "Long"])), json!({})).await;
    wait_reply(&env, &env.a, "answer lt3").await;
    let q = open_question(&env, &env.a).await;

    let long = long_text("LATE_WHOLE REPLYTAG:lt4", "LASTLATEWORD", 3000);
    let (_, live) = kwnt::server::questions::answer_via(&env.state, q["id"].as_str().unwrap(), &long, Some("telegram")).await.expect("the question was open");
    assert!(!live, "no turn was waiting");
    wait_reply(&env, &env.a, "answer lt4").await;
    let prompt = invocations_with("Answer: LATE_WHOLE").pop().expect("the resumed turn");
    assert!(prompt.contains(&format!("Answer: {long}\n")), "the new turn's prompt lacks the end of the answer");
}

/// What stays as it was: the question itself (and so its card) keeps at most 2,000 characters of
/// a typed answer, the card refuses a longer one, and a long answer that lets no held push go
/// comes back with no note for the caller to add.
#[tokio::test]
async fn a_long_answer_is_still_kept_short_on_the_question() {
    let env = setup().await;
    let place = QuestionPlace { kwant_id: env.a.clone(), direct_kwant_id: Some(env.a.clone()), ..Default::default() };
    let q = env.state.db.create_question(&place, "What should the notes say?", &["Short".into(), "Long".into()]).await.unwrap();

    let over = long_text("CARD_LONG", "LASTCARDWORD", 2001);
    let (s, v) = call(&env.app, "POST", &format!("/api/questions/{}/answer", q.id), Some(json!({"text": over}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(question(&env, &q.id).await["question"]["status"], "open");

    let long = long_text("KEPT_SHORT", "LASTKEPTWORD", 3000);
    let told = kwnt::server::questions::answer_typed(&env.state, &q.id, &long, true).await;
    assert_eq!(told, (false, None), "no turn was waiting, and there is no note");
    let q = &question(&env, &q.id).await["question"];
    assert_eq!(q["status"], "answered");
    assert_eq!(q["answer"].as_str().unwrap(), long.chars().take(2000).collect::<String>());
}

/// A direct chat only answers its own bot's question: another bot's open question (in its own
/// chat, or one it left in this chat) stays open, and the message is an ordinary new turn.
#[tokio::test]
async fn a_typed_reply_never_answers_another_bots_question() {
    let env = setup().await;
    send_direct(&env, &env.b, &format!("{} REPLYTAG:tn0", ask_marker("Which courier?", &["DHL", "UPS"])), json!({})).await;
    let theirs = open_question(&env, &env.b).await;
    let place = QuestionPlace { kwant_id: env.b.clone(), direct_kwant_id: Some(env.a.clone()), ..Default::default() };
    let left_here = env.state.db.create_question(&place, "Which warehouse?", &["north".into(), "south".into()]).await.unwrap();

    let v = send_direct(&env, &env.a, "Free shipping over $35, please REPLYTAG:tn1", json!({})).await;
    assert_ne!(v["status"], "answered", "{v}");
    wait_reply(&env, &env.a, "answer tn1").await;
    for id in [theirs["id"].as_str().unwrap(), left_here.id.as_str()] {
        assert_eq!(question(&env, id).await["question"]["status"], "open", "{id}");
    }

    let (s, _) = call(&env.app, "POST", &format!("/api/questions/{}/answer", theirs["id"].as_str().unwrap()), Some(json!({"choice": 0}))).await;
    assert_eq!(s, StatusCode::OK);
    wait_reply(&env, &env.b, "answer tn0").await;
}

/// Runs one statement on the test's database, past kwant.
async fn run_sql(env: &Env, sql: &str) {
    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", env.state.config.data_dir.join("kwnt.db").display())).await.unwrap();
    sqlx::query(sql).execute(&pool).await.unwrap();
    pool.close().await;
}

/// From the moment a question closes it can't be read any more.
async fn unreadable_once_closed(env: &Env) {
    let sql = "CREATE TRIGGER unreadable_once_closed AFTER UPDATE OF status ON questions \
               BEGIN UPDATE questions SET checked = x'ff' WHERE id = NEW.id; END";
    run_sql(env, sql).await;
}

/// telegram-says-when-an-answer-wasnt-taken: once the question is closed its answer goes on, also
/// when the question can't be read again right after. It used to reach nobody.
#[tokio::test]
async fn an_answer_reaches_the_waiting_bot_when_the_question_cant_be_read_again() {
    let env = setup().await;
    let mut rx = env.state.event_sender.subscribe();
    send_direct(&env, &env.a, &format!("{} REPLYTAG:ra1", ask_marker("Which photo goes on top?", &["Beach", "Forest"])), json!({})).await;
    let q = open_question(&env, &env.a).await;
    let id = q["id"].as_str().unwrap();
    unreadable_once_closed(&env).await;

    let (got, live) = kwnt::server::questions::answer_via(&env.state, id, "Forest", Some("telegram")).await.expect("the question was open");
    assert!(env.state.db.get_question(id).await.is_err(), "it can't be read again");
    assert!(live, "the turn was waiting");
    assert_eq!((got.status.as_str(), got.answer.as_deref(), got.answered_via.as_deref()), ("answered", Some("Forest"), Some("telegram")));
    assert!(got.answered_at.is_some());
    let reply = wait_reply(&env, &env.a, "answer ra1").await;
    assert!(reply.text.contains("The user answered: Forest]"), "{}", reply.text);

    // The open apps hear that it's answered
    let mut heard = false;
    while let Ok(e) = rx.try_recv() {
        if let RuntimeEvent::QuestionUpdated { question } = e.unscoped() {
            heard |= question["id"] == id && question["status"] == "answered" && question["answer"] == "Forest";
        }
    }
    assert!(heard);
}

/// The same when the turn that asked is over: the new turn starts with the answer.
#[tokio::test]
async fn a_late_answer_starts_a_turn_when_the_question_cant_be_read_again() {
    let env = setup().await;
    env.state.questions.set_wait(Duration::from_millis(300));
    send_direct(&env, &env.a, &format!("{} REPLYTAG:ra2", ask_marker("Which photo goes last?", &["Beach", "Forest"])), json!({})).await;
    wait_reply(&env, &env.a, "answer ra2").await;
    let q = open_question(&env, &env.a).await;
    unreadable_once_closed(&env).await;

    let late = "LATE_UNREAD REPLYTAG:ra3";
    let (_, live) = kwnt::server::questions::answer_with(&env.state, q["id"].as_str().unwrap(), late).await.expect("the question was open");
    assert!(!live, "no turn was waiting");
    wait_reply(&env, &env.a, "answer ra3").await;
    assert!(!invocations_with(&format!("Answer: {late}\n")).is_empty(), "the new turn got it");
}

/// The card in kwant: an answer that wasn't saved says so and isn't "just closed", so the card
/// stays; the next one counts.
#[tokio::test]
async fn an_answer_on_the_card_that_wasnt_saved_can_be_given_again() {
    let env = setup().await;
    let place = QuestionPlace { kwant_id: env.a.clone(), direct_kwant_id: Some(env.a.clone()), ..Default::default() };
    let q = env.state.db.create_question(&place, "Which photo is the cover?", &["Beach".into(), "Forest".into()]).await.unwrap();
    let uri = format!("/api/questions/{}/answer", q.id);
    let line = "kwant couldn't save it. Try again";

    run_sql(&env, &format!("UPDATE questions SET checked = x'ff' WHERE id = '{}'", q.id)).await;
    let (s, v) = call(&env.app, "POST", &uri, Some(json!({"choice": 1}))).await;
    assert_eq!((s, v["error"].as_str()), (StatusCode::SERVICE_UNAVAILABLE, Some(line)), "it can't be read");
    run_sql(&env, &format!("UPDATE questions SET checked = NULL WHERE id = '{}'", q.id)).await;

    run_sql(&env, "CREATE TRIGGER refuse_answers BEFORE UPDATE OF status ON questions BEGIN SELECT RAISE(ABORT, 'not saved'); END").await;
    let (s, v) = call(&env.app, "POST", &uri, Some(json!({"choice": 1}))).await;
    assert_eq!((s, v["error"].as_str()), (StatusCode::SERVICE_UNAVAILABLE, Some(line)), "it can't be saved");
    run_sql(&env, "DROP TRIGGER refuse_answers").await;
    assert_eq!(question(&env, &q.id).await["question"]["status"], "open");

    let (s, v) = call(&env.app, "POST", &uri, Some(json!({"choice": 1}))).await;
    assert_eq!((s, v["question"]["answer"].as_str()), (StatusCode::OK, Some("Forest")), "{v}");
    // Really closed: that is still a 409
    let (s, _) = call(&env.app, "POST", &uri, Some(json!({"choice": 0}))).await;
    assert_eq!(s, StatusCode::CONFLICT);
}

/// What stays as it was: of two answers at the same time one counts, and the other is told the
/// question isn't open any more.
#[tokio::test]
async fn two_answers_at_once_count_as_one() {
    let env = setup().await;
    let place = QuestionPlace { kwant_id: env.a.clone(), direct_kwant_id: Some(env.a.clone()), ..Default::default() };
    let q = env.state.db.create_question(&place, "Which photo is the last one?", &["Beach".into(), "Forest".into()]).await.unwrap();
    let (one, two) = tokio::join!(
        kwnt::server::questions::answer_via(&env.state, &q.id, "Beach", Some("telegram")),
        kwnt::server::questions::answer_via(&env.state, &q.id, "Forest", None),
    );
    assert!(one.is_some() != two.is_some(), "one of them counts");
    let won = if one.is_some() { "Beach" } else { "Forest" };
    assert_eq!(question(&env, &q.id).await["question"]["answer"], won);
    let msgs = messages(&env, &env.a).await;
    let answers: Vec<&str> = msgs.iter().filter(|m| m.meta.as_deref().is_some_and(|x| x.contains("question_answer"))).map(|m| m.text.as_str()).collect();
    assert_eq!(answers, [won]);
}

/// Answers the question that was just saved in `chat`, before its asker told anyone of it, and lets
/// the asker go on. Returns the question's id.
async fn answered_before_it_is_announced(env: &Env, chat: &str, pause: (Arc<Notify>, Arc<Notify>)) -> String {
    tokio::time::timeout(Duration::from_secs(60), pause.0.notified()).await.expect("a question is saved");
    let id = open_question(env, chat).await["id"].as_str().unwrap().to_string();
    let (s, v) = call(&env.app, "POST", &format!("/api/questions/{id}/answer"), Some(json!({"choice": 1}))).await;
    assert_eq!((s, v["question"]["status"].as_str()), (StatusCode::OK, Some("answered")), "{v}");
    pause.1.notify_one();
    id
}

/// an-answer-stays-on-its-card: a question can be answered as soon as it is saved, before its asker
/// has told anyone of it. Its card keeps the answer, and nobody hears afterwards that it is open. The
/// same for a bot's `ask_user`, a question kwant asks itself and one from claude's own question tool.
#[tokio::test]
async fn an_answer_before_the_question_is_announced_stays_on_its_card() {
    let env = setup().await;
    let mut rx = env.state.event_sender.subscribe();
    let mut ids = Vec::new();

    let pause = pause_release(&format!("asked:{}", env.a));
    send_direct(&env, &env.a, &format!("Pack it? {} REPLYTAG:e1", ask_marker("Which box?", &["small", "large"])), json!({})).await;
    ids.push(answered_before_it_is_announced(&env, &env.a, pause).await);
    let reply = wait_reply(&env, &env.a, "answer e1").await;
    assert!(reply.text.contains("TOOL[The user answered: large]"), "{}", reply.text);

    let place = QuestionPlace { kwant_id: env.b.clone(), direct_kwant_id: Some(env.b.clone()), ..Default::default() };
    for native in [false, true] {
        let pause = pause_release(&format!("asked:{}", env.b));
        let (state, place) = (env.state.clone(), place.clone());
        let asker = tokio::spawn(async move {
            if native {
                let args = json!({"questions": [{"question": "Which ribbon?", "options": [{"label": "red"}, {"label": "blue"}]}]});
                questions::record_native(&state, &place, "Mia", &args).await == 1
            } else {
                let choices = ["today".to_string(), "tomorrow".to_string()];
                questions::ask_without_waiter(&state, &place, "Mia", "Which day?", &choices, QuestionReason::default()).await.is_some()
            }
        });
        ids.push(answered_before_it_is_announced(&env, &env.b, pause).await);
        assert!(asker.await.unwrap(), "it was asked");
    }

    let mut said: Vec<(String, String)> = Vec::new();
    while let Ok(e) = rx.try_recv() {
        if let RuntimeEvent::QuestionUpdated { question } = e.unscoped() {
            said.push((question["id"].as_str().unwrap().into(), question["status"].as_str().unwrap().into()));
        }
    }
    let mut cards = Vec::new();
    for id in &ids {
        let q = &question(&env, id).await["question"];
        let card = env.state.db.get_message(q["message_id"].as_str().unwrap()).await.unwrap().unwrap();
        let meta: Value = serde_json::from_str(card.meta.as_deref().unwrap()).unwrap();
        cards.push((meta["status"].as_str().unwrap().to_string(), meta["answer"].as_str().unwrap_or_default().to_string()));
    }
    let answered = |a: &str| ("answered".to_string(), a.to_string());
    assert_eq!(cards, [answered("large"), answered("tomorrow"), answered("blue")], "each card keeps its answer");
    let once: Vec<_> = ids.iter().map(|id| (id.clone(), "answered".to_string())).collect();
    assert_eq!(said, once, "nobody hears that an answered question is open");
}
