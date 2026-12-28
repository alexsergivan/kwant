//! late-answer-keeps-the-askers-model: a bot asked the person something and its turn ended. The turn
//! their answer starts goes on with that work, so it never runs below the tier of the turn that asked,
//! whatever Laya makes of kwant's words around the answer.

use crate::common::*;
use crate::late_answer_fails_test::{answer as answer_in_thread, asked as asked_in_a_hand_off, quiet};
use axum::{http::StatusCode, routing::post, Json, Router};
use kwnt::db::human_steps::HumanStepPlace;
use kwnt::db::models::{MessageExtra, NewMessage};
use kwnt::router::LayaRouter;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Bot A's and B's kwant with a Laya that rates every message the same, until told otherwise.
struct Rated {
    env: Env,
    effort: Arc<Mutex<&'static str>>,
}

impl Rated {
    fn laya_says(&self, effort: &'static str) {
        *self.effort.lock().unwrap() = effort;
    }
}

async fn rated() -> Rated {
    let effort = Arc::new(Mutex::new("medium"));
    let says = effort.clone();
    let laya = Router::new().route(
        "/v1/systemone",
        post(move || async move {
            let effort = *says.lock().unwrap();
            Json(json!({"answers": {"model_selection": {"choice": "claude", "confidence": 0.9}, "effort_level": {"choice": effort}}}))
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, laya).await;
    });
    let env = setup_with(|s| s.router = LayaRouter::new(url)).await;
    env.state.questions.set_wait(Duration::from_millis(300));
    env.state.human_steps.set_wait(Duration::from_millis(300));
    Rated { env, effort }
}

/// What each reply in the chat ran on, oldest first.
async fn ran_on(env: &Env, chat: &str) -> Vec<Value> {
    let meta = |m: kwnt::db::models::Message| serde_json::from_str::<Value>(m.meta.as_deref()?).ok();
    let replies = messages(env, chat).await.into_iter().filter(|m| m.sender_role == "kwant").filter_map(meta);
    replies.map(|m| m["ran_on"].clone()).filter(Value::is_object).collect()
}

/// What the reply after the first `n` ran on, once its turn is over.
async fn reply_after(env: &Env, chat: &str, n: usize) -> Value {
    wait_for("the next reply", || async { ran_on(env, chat).await.len() > n }).await;
    quiet(env).await;
    ran_on(env, chat).await[n].clone()
}

fn asks(question: &str) -> String {
    call_tool_marker("ask_user", json!({"question": question, "choices": ["eu", "us"], "why_you": "irreversible", "checked": "Read the notes."}))
}

/// Words that leave the rating to Laya: a message of a few words is always "low".
const NOTE: &str = "A note about the shop, long enough that nobody takes it for a short reply to something said before.";

/// Bot A asks in `chat` on the tier Laya's `effort` gives, and its turn ends. Returns the question's id.
async fn asked_in(r: &Rated, chat: Value, context: &str, effort: &'static str, tier: &str, tag: &str) -> String {
    r.laya_says(effort);
    let before = ran_on(&r.env, context).await.len();
    let mut body = json!({"prompt": format!("{NOTE} {} REPLYTAG:{tag}", asks(&format!("Which region for {tag}?"))), "sender_id": "user"});
    body.as_object_mut().unwrap().extend(chat.as_object().unwrap().clone());
    let (s, v) = call(&r.env.app, "POST", "/api/chat/send", Some(body)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(reply_after(&r.env, context, before).await["tier"], tier, "the turn that asked");
    let (_, open) = call(&r.env.app, "GET", &format!("/api/questions?status=open&context_id={context}"), None).await;
    open[0]["id"].as_str().expect("an open question").to_string()
}

async fn asked(r: &Rated, effort: &'static str, tier: &str, tag: &str) -> String {
    asked_in(r, json!({"kwant_id": r.env.a}), &r.env.a, effort, tier, tag).await
}

/// The person answers on the card with `effort` as Laya's rating: what the new turn ran on.
async fn answered_in(r: &Rated, context: &str, question: &str, text: &str, effort: &'static str) -> Value {
    r.laya_says(effort);
    let before = ran_on(&r.env, context).await.len();
    let (s, v) = call(&r.env.app, "POST", &format!("/api/questions/{question}/answer"), Some(json!({"text": text}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["resumed"], "new_turn");
    reply_after(&r.env, context, before).await
}

async fn answered(r: &Rated, question: &str, text: &str, effort: &'static str) -> Value {
    answered_in(r, &r.env.a, question, text, effort).await
}

/// Moves the question back in time.
async fn asked_minutes_ago(env: &Env, question: &str, minutes: i64) {
    let at = (chrono::Utc::now() - chrono::Duration::minutes(minutes)).to_rfc3339();
    let n = env.state.db.exec_raw_for_test(&format!("UPDATE questions SET created_at = '{at}' WHERE id = '{question}'")).await.unwrap();
    assert_eq!(n, 1);
}

/// The CLI's prompt with this answer in it.
fn prompt_with(answer: &str) -> String {
    let all = invocations_with(&format!("\nAnswer: {answer}\n"));
    assert_eq!(all.len(), 1, "{all:#?}");
    all[0].clone()
}

#[tokio::test]
async fn an_answer_to_a_deep_turns_question_runs_deep() {
    let r = rated().await;
    let q = asked(&r, "high", "deep", "ltdeep").await;
    assert_eq!(answered(&r, &q, "eu REPLYTAG:ltdeepgo", "low").await["tier"], "deep");
}

#[tokio::test]
async fn an_answer_to_a_balanced_turns_question_runs_balanced() {
    let r = rated().await;
    let q = asked(&r, "medium", "balanced", "ltbal").await;
    assert_eq!(answered(&r, &q, "eu REPLYTAG:ltbalgo", "low").await["tier"], "balanced");
}

/// The bot's newest messages may be its card and a reminder, which don't say what they ran on, with other
/// replies since.
#[tokio::test]
async fn cards_and_newer_replies_dont_hide_the_turn_that_asked() {
    let r = rated().await;
    let q = asked(&r, "high", "deep", "lthidden").await;
    let bot = r.env.state.db.get_kwant(&r.env.a).await.unwrap().unwrap().name;
    let add = |role: &str, sender: &str, text: String, meta: Option<Value>| {
        let (db, direct) = (r.env.state.db.clone(), r.env.a.clone());
        let m = NewMessage {
            channel_id: None,
            direct_kwant_id: Some(direct),
            sender_role: role.into(),
            sender_id: sender.into(),
            text,
            reasoning_content: None,
            tool_calls: None,
            tokens_used: 0,
        };
        async move { db.insert_message_with(&m, &MessageExtra { thread_id: None, meta }).await.unwrap() }
    };
    add("kwant", &bot, "Another matter".into(), Some(json!({"ran_on": {"tier": "fast", "effort": "low"}}))).await;
    for i in 0..25 {
        add("user", "user", format!("Note {i}"), None).await;
    }
    add("kwant", &bot, "Still waiting on you".into(), Some(json!({"kind": "waiting_reminder"}))).await;
    assert_eq!(answered(&r, &q, "eu REPLYTAG:lthiddengo", "low").await["tier"], "deep");
}

#[tokio::test]
async fn a_step_done_later_runs_on_the_tier_that_asked_for_it() {
    let r = rated().await;
    let id = step_asked(&r, "ltstep").await;
    assert_eq!(step_closed(&r, &id, "done").await["tier"], "deep");
}

/// A turn that ends on a site's sign-in page: kwant asks for the sign-in itself, after the reply.
#[tokio::test]
async fn a_sign_in_kwant_asked_for_after_the_reply_keeps_that_replys_tier() {
    let r = rated().await;
    r.laya_says("high");
    send_direct(&r.env, &r.env.a, &format!("{NOTE} REPLYTAG:ltwall"), json!({})).await;
    assert_eq!(reply_after(&r.env, &r.env.a, 0).await["tier"], "deep", "the turn that ended on the page");
    let bot = r.env.a.clone();
    let place = HumanStepPlace { kwant_id: bot.clone(), direct_kwant_id: Some(bot.clone()), turn_id: Some("ended".into()), ..Default::default() };
    let card = NewMessage {
        channel_id: None,
        direct_kwant_id: Some(bot.clone()),
        sender_role: "kwant".into(),
        sender_id: bot,
        text: "Sign in to example.com".into(),
        reasoning_content: None,
        tool_calls: None,
        tokens_used: 0,
    };
    let extra = MessageExtra { thread_id: None, meta: Some(json!({"kind": "human_step"})) };
    let url = Some("https://example.com/login");
    let made = r.env.state.db.create_human_step_with_card(&place, "sign_in", "Sign in to example.com", url, None, "auto", |_| Some((card, extra)));
    let id = made.await.unwrap().0.id;
    assert_eq!(step_closed(&r, &id, "done").await["tier"], "deep");
}

#[tokio::test]
async fn an_answer_in_an_ended_hand_offs_thread_keeps_its_tier() {
    let r = rated().await;
    r.laya_says("low");
    let d = asked_in_a_hand_off(&r.env, "lthand", "Region tier").await;
    // The hand-off's own turn is rated by its brief, not by Laya
    let first = ran_on(&r.env, &d.thread_id).await;
    assert_eq!((first.len(), &first[0]["tier"]), (1, &json!("balanced")), "{first:?}");
    answer_in_thread(&r.env, &d, "eu REPLYTAG:lthandgo").await;
    assert_eq!(reply_after(&r.env, &d.thread_id, 1).await["tier"], "balanced");
}

#[tokio::test]
async fn the_prompt_of_an_old_questions_answer_says_how_old_it_is() {
    let r = rated().await;
    let q = asked(&r, "medium", "balanced", "ltage").await;
    asked_minutes_ago(&r.env, &q, 22 * 60 + 5).await;
    answered(&r, &q, "eu REPLYTAG:ltagego", "medium").await;
    let prompt = prompt_with("eu REPLYTAG:ltagego");
    assert!(prompt.contains("You asked this 22 hours ago"), "{prompt}");
    assert!(prompt.contains("don't ask them to repeat it"), "{prompt}");
    assert!(prompt.contains("what you asked and nothing more"), "{prompt}");
}

// Guards, green before the change too

#[tokio::test]
async fn laya_may_still_pick_a_higher_tier() {
    let r = rated().await;
    let q = asked(&r, "medium", "balanced", "ltup").await;
    assert_eq!(answered(&r, &q, "eu REPLYTAG:ltupgo", "high").await["tier"], "deep");
}

#[tokio::test]
async fn an_answer_to_a_fast_turns_question_stays_fast() {
    let r = rated().await;
    let q = asked(&r, "low", "fast", "ltfast").await;
    assert_eq!(answered(&r, &q, "eu REPLYTAG:ltfastgo", "low").await["tier"], "fast");
}

#[tokio::test]
async fn a_plain_no_gets_no_bigger_model_and_no_push_to_go_on() {
    let r = rated().await;
    let q = asked(&r, "high", "deep", "ltno").await;
    asked_minutes_ago(&r.env, &q, 22 * 60 + 5).await;
    assert_eq!(answered(&r, &q, "No, leave it as it is", "low").await["tier"], "fast");
    assert!(!prompt_with("No, leave it as it is").contains("You asked this"));
}

#[tokio::test]
async fn a_fresh_questions_answer_has_the_prompt_it_had() {
    let r = rated().await;
    let q = asked(&r, "medium", "balanced", "ltfresh").await;
    asked_minutes_ago(&r.env, &q, 5).await;
    answered(&r, &q, "eu REPLYTAG:ltfreshgo", "medium").await;
    let prompt = prompt_with("eu REPLYTAG:ltfreshgo");
    assert!(prompt.contains("Continue the task with this answer.") && !prompt.contains("You asked this"), "{prompt}");
}

#[tokio::test]
async fn a_pinned_model_runs_at_the_effort_laya_gives() {
    let r = rated().await;
    let (_, bots) = call(&r.env.app, "GET", "/api/kwants", None).await;
    let mut bot = bots.as_array().unwrap().iter().find(|k| k["id"] == r.env.a.as_str()).unwrap().clone();
    let keep = ["name", "title", "persona_prompt", "soul", "avatar_sprite"];
    bot.as_object_mut().unwrap().retain(|k, _| keep.contains(&k.as_str()));
    bot["preferred_model"] = json!("claude/sonnet");
    let (s, v) = call(&r.env.app, "PUT", &format!("/api/kwants/{}", r.env.a), Some(bot)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let q = asked(&r, "high", "balanced", "ltpin").await;
    let after = answered(&r, &q, "eu REPLYTAG:ltpingo", "low").await;
    assert_eq!((&after["model"], &after["effort"]), (&json!("sonnet"), &json!("low")), "{after}");
}

#[tokio::test]
async fn a_skipped_step_gets_no_bigger_model() {
    let r = rated().await;
    let id = step_asked(&r, "ltskip").await;
    assert_eq!(step_closed(&r, &id, "decline").await["tier"], "fast");
}

/// A thread somebody outside writes in: its turns keep the options they had.
#[tokio::test]
async fn a_guests_thread_is_rated_as_before() {
    let r = rated().await;
    let (s, thread) = call(&r.env.app, "POST", &format!("/api/kwants/{}/threads", r.env.a), Some(json!({"title": "Guest"}))).await;
    assert_eq!(s, StatusCode::CREATED, "{thread}");
    let thread = thread["id"].as_str().unwrap();
    let q = asked_in(&r, json!({"thread_id": thread}), thread, "high", "deep", "ltguest").await;
    let source = kwnt::server::desk_turns::SOURCE;
    r.env.state.db.exec_raw_for_test(&format!("UPDATE threads SET created_by = '{source}' WHERE id = '{thread}'")).await.unwrap();
    assert_eq!(answered_in(&r, thread, &q, "eu REPLYTAG:ltguestgo", "low").await["tier"], "fast");
}

/// Bot A asks for a step in its browser on the deep tier, and its turn ends. Returns the step's id.
async fn step_asked(r: &Rated, tag: &str) -> String {
    r.laya_says("high");
    let step = json!({"kind": "sign_in", "reason": format!("Log in for {tag}"), "url": "https://example.com/login"});
    send_direct(&r.env, &r.env.a, &format!("{NOTE} {} REPLYTAG:{tag}", call_tool_marker("request_human_step", step)), json!({})).await;
    assert_eq!(reply_after(&r.env, &r.env.a, 0).await["tier"], "deep", "the turn that asked");
    let (_, open) = call(&r.env.app, "GET", &format!("/api/human-steps?status=open&context_id={}", r.env.a), None).await;
    open[0]["id"].as_str().expect("an open step").to_string()
}

/// The person closes the step with Laya at "low": what the new turn ran on.
async fn step_closed(r: &Rated, id: &str, how: &str) -> Value {
    r.laya_says("low");
    let (s, v) = call(&r.env.app, "POST", &format!("/api/human-steps/{id}/{how}"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["resumed"], "new_turn", "{v}");
    reply_after(&r.env, &r.env.a, 1).await
}
