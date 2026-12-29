//! question-in-the-chat-holds-the-review: a teammate works on a hand-off and asks the person for a yes
//! in the team chat the hand-off came from. The hand-off ended, was reviewed and checked without that
//! yes, and its card failed on the last try although only the yes was missing. It now waits, as for a
//! question in its own thread, and what the teammate replies after the answer is its result.

use crate::common::*;
use crate::hand_off_waits_for_your_step_test::*;
use crate::late_answer_fails_test::runs_of;
use crate::waiting_hand_off_keeps_its_place_test::*;
use axum::http::StatusCode;
use chrono::{Duration, Utc};
use kwnt::db::human_steps::HumanStepPlace;
use kwnt::db::questions::QuestionPlace;
use kwnt::db::threads::{Delegation, NewDelegation};
use kwnt::server::missions::listener;
use kwnt::server::{create_router, delegation, questions, AppState};
use kwnt::tools::ToolRunner;
use serde_json::json;
use std::time::Duration as Wait;

/// A team chat that bot A leads and bot B is in.
async fn team_chat(env: &Env, name: &str) -> String {
    let body = json!({"name": name, "lead_kwant_id": env.a, "member_kwants": [env.a, env.b]});
    let (s, v) = call(&env.app, "POST", "/api/channels", Some(body)).await;
    assert!(s.is_success(), "{s} {v}");
    v["id"].as_str().or(v["channel"]["id"].as_str()).unwrap().to_string()
}

/// Bot `by` asks the person in `chat`, with no turn waiting on it any more.
async fn asks_in(env: &Env, by: &str, chat: &str, question: &str) -> String {
    let place = QuestionPlace { kwant_id: by.into(), channel_id: Some(chat.into()), ..Default::default() };
    let choices = ["yes".to_string(), "no".to_string()];
    env.state.db.create_question(&place, question, &choices).await.unwrap().id
}

/// Bot A hands bot B the task `title` from `chat`. The run takes a moment and ends with "answer `tag`".
async fn hand_on(env: &Env, chat: &str, title: &str, tag: &str) -> Delegation {
    let task = format!("Make it ready. HANGONCE:{tag}:2500 REPLYTAG:{tag}");
    let body = json!({"lead_kwant_id": env.a, "specialist_kwant_id": env.b, "channel_id": chat, "task": task, "title": title});
    let (s, d) = call(&env.app, "POST", "/api/delegations", Some(body)).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{d}");
    stored(env, d["id"].as_str().unwrap()).await
}

/// The hand-off has ended, its lead heard so, and nothing runs any more.
async fn has_ended(env: &Env, d: &Delegation) -> Delegation {
    wait_for("the lead's turn", || async { !told(&d.title).is_empty() }).await;
    settled(env, d).await;
    let d = stored(env, &d.id).await;
    assert_eq!(d.status, "completed");
    d
}

/// Hands on `title`, and meanwhile bot B asks `question` in the chat. Returns both once it ended.
async fn handed(env: &Env, chat: &str, title: &str, tag: &str, question: &str) -> (Delegation, String) {
    let d = hand_on(env, chat, title, tag).await;
    let q = asks_in(env, &env.b, chat, question).await;
    assert!(stored(env, &d.id).await.is_open(), "it asked while the hand-off ran");
    (has_ended(env, &d).await, q)
}

/// The lead's turns with the first result of `title`.
fn told(title: &str) -> Vec<String> {
    invocations_with(&format!("finished the task you delegated (“{title}”)"))
}

/// The lead's turns with the result after the person's answer.
fn told_again(title: &str) -> Vec<String> {
    invocations_with(&format!("got the person's reply and continued the task you delegated (“{title}”)"))
}

/// The person answers on the card, which starts a new turn in the chat.
async fn answer(app: &axum::Router, question: &str, text: &str) {
    let (s, v) = call(app, "POST", &format!("/api/questions/{question}/answer"), Some(json!({"text": text}))).await;
    assert_eq!((s, v["resumed"].as_str()), (StatusCode::OK, Some("new_turn")), "{v}");
}

async fn status_of(env: &Env, question: &str) -> String {
    env.state.db.get_question(question).await.unwrap().unwrap().status
}

/// The one result on the card.
async fn result_on_card(env: &Env, d: &Delegation) -> String {
    let all = env.state.db.list_evidence(&card(env, d).await.id).await.unwrap();
    all.into_iter().find(|e| e.label == listener::RESULT_LABEL).and_then(|e| e.excerpt).expect("a result")
}

/// A task from `chat` for bot B that starts once `after` has its result.
async fn parked_behind(env: &Env, chat: &str, after: &Delegation, title: &str, task: &str) -> String {
    let new = NewDelegation { origin_channel_id: Some(chat.into()), origin_kwant_id: None, continue_lead: true, ..saved(env, title, task) };
    let d = save(env, new).await;
    env.state.db.set_delegation_after(&d.id, &after.id).await.unwrap();
    d.id
}

// --- The case: the work is ready and only needs a yes, asked in the team chat ---

#[tokio::test]
async fn work_that_waits_for_a_yes_in_the_chat_is_reviewed_once_after_it() {
    let env = setup().await;
    board(&env).await;
    let chat = team_chat(&env, "potters").await;
    let (d, q) = handed(&env, &chat, "Upload the cup", "qccupready", "May I upload the cup?").await;
    waits_for_the_person(&env, &d).await;
    let needs = kwnt::server::missions::needs_you(&env.state, &card(&env, &d).await).await;
    assert!(needs.iter().any(|n| n["id"] == q.as_str() && n["chat"]["channel_id"] == chat.as_str()), "the card leads to the question: {needs:?}");

    let heard = told("Upload the cup").remove(0);
    assert!(heard.contains("asked the person “May I upload the cup?” in this chat"), "the lead knows what it waits for: {heard}");
    assert!(heard.contains("don't ask the person the same thing yourself"), "and doesn't ask it again: {heard}");
    let lines = messages(&env, &chat).await;
    assert!(!lines.iter().any(|m| m.text.contains("is waiting for your answer")), "the card is in this chat already");

    answer(&env.app, &q, "yes REPLYTAG:qccupdone").await;
    reviewed_once(&env, &d, "answer qccupdone").await;
    assert!(result_on_card(&env, &d).await.contains("answer qccupready"), "with what it had reported before");
    let review = invocations_with("Review each one now").into_iter().find(|p| p.contains(&d.title)).expect("the review");
    assert!(review.contains("answer qccupdone") && review.contains("answer qccupready"), "the review sees both: {review}");
    assert_eq!(told_again("Upload the cup").len(), 1, "the lead hears it once");
    assert_eq!(invocations_with("Question: May I upload the cup?").len(), 1, "the upload runs once");
    assert_eq!(card(&env, &d).await.attempts, 0);
}

/// On its last try it isn't failed while the question is open. Dismissed, there is nothing to wait
/// for: the review comes with the result it has.
#[tokio::test]
async fn the_last_try_isnt_used_up_and_a_dismissed_question_lets_the_review_come() {
    let env = setup().await;
    board(&env).await;
    let chat = team_chat(&env, "weavers").await;
    let (d, q) = handed(&env, &chat, "Upload the rug", "qcrugready", "May I upload the rug?").await;
    run_sql(&env, &format!("UPDATE tasks SET attempts = 2, max_attempts = 3 WHERE source_id = '{}'", d.id)).await;
    time_passes(&env, &d).await;
    let now = card(&env, &d).await;
    assert_eq!((now.state.as_str(), now.attempts, reviews(&d.title)), ("needs_you", 2, 0));

    let (s, v) = call(&env.app, "POST", &format!("/api/questions/{q}/cancel"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    listener::reconcile(&env.state).await;
    listener::sweep_unreviewed(&env.state, Wait::ZERO).await;
    reviewed_once(&env, &d, "answer qcrugready").await;
    assert_eq!(told_again(&d.title).len(), 0);
}

/// The turn with the answer dies without a reply: the review comes with the result it has.
#[tokio::test]
async fn an_answer_whose_turn_fails_lets_the_review_come() {
    let env = setup().await;
    board(&env).await;
    let chat = team_chat(&env, "glaziers").await;
    let (d, q) = handed(&env, &chat, "Upload the pane", "qcpaneready", "May I upload the pane?").await;
    waits_for_the_person(&env, &d).await;
    answer(&env.app, &q, "yes FAILTURN").await;
    wait_for("the card to stop waiting", || async { card(&env, &d).await.state == "review" }).await;
    listener::sweep_unreviewed(&env.state, Wait::ZERO).await;
    reviewed_once(&env, &d, "answer qcpaneready").await;
    assert_eq!(told_again(&d.title).len(), 0, "there is nothing new to tell");
}

/// What it does after the answer asks for something else: still one review, after the last answer.
#[tokio::test]
async fn a_second_question_after_the_answer_holds_it_too() {
    let env = setup().await;
    board(&env).await;
    env.state.questions.set_wait(Wait::from_millis(300));
    let chat = team_chat(&env, "dyers").await;
    let (d, q) = handed(&env, &chat, "Upload the scarf", "qcscarfready", "May I upload the scarf?").await;
    let ask = json!({"question": "Which colour first?", "choices": ["red", "blue"], "why_you": "irreversible", "checked": "Read the notes."});
    answer(&env.app, &q, &format!("yes {} REPLYTAG:qcscarfasks", call_tool_marker("ask_user", ask))).await;
    wait_reply(&env, &chat, "answer qcscarfasks").await;
    waits_for_the_person(&env, &d).await;
    assert_eq!(told_again(&d.title).len(), 0, "not told in between");

    let open = env.state.db.list_questions(Some("open"), Some(&chat), None).await.unwrap();
    let second = open.iter().find(|q| q.question == "Which colour first?").expect("the second question");
    answer(&env.app, &second.id, "red REPLYTAG:qcscarfdone").await;
    reviewed_once(&env, &d, "answer qcscarfdone").await;
    assert_eq!(told_again(&d.title).len(), 1);
}

// --- However the answer comes ---

/// The turn that asked still waits: the answer goes on in it, and its reply is the result.
#[tokio::test]
async fn an_answer_to_a_turn_that_still_waits_brings_that_turns_reply() {
    let env = setup().await;
    board(&env).await;
    let chat = team_chat(&env, "bakers").await;
    let d = hand_on(&env, &chat, "Upload the loaf", "qcloafready").await;
    let ask = json!({"question": "May I upload the loaf?", "choices": ["yes", "no"], "why_you": "outside", "checked": "Read the notes."});
    let handle = kwnt::router::tags::mention_handle(&bot(&env, &env.b).await.name);
    let said = format!("@{handle} upload it {} REPLYTAG:qcloafdone", call_tool_marker("ask_user", ask));
    let (app, to) = (env.app.clone(), chat.clone());
    let asking = tokio::spawn(async move { call(&app, "POST", "/api/chat/send", Some(json!({"prompt": said, "sender_id": "user", "channel_id": to}))).await });
    let open = || async { env.state.db.list_questions(Some("open"), Some(&chat), None).await.unwrap() };
    wait_for("the question", || async { !open().await.is_empty() }).await;
    let q = open().await.remove(0);
    wait_for("the hand-off to end", || async { stored(&env, &d.id).await.status == "completed" }).await;
    wait_for("the card to need the person", || async { card(&env, &d).await.state == "needs_you" }).await;

    let (s, v) = call(&env.app, "POST", &format!("/api/questions/{}/answer", q.id), Some(json!({"choice": 0}))).await;
    assert_eq!((s, v["resumed"].as_str()), (StatusCode::OK, Some("turn")), "{v}");
    asking.await.unwrap();
    reviewed_once(&env, &d, "answer qcloafdone").await;
    assert_eq!(told_again(&d.title).len(), 1);
}

/// Typed in the chat instead of tapped on the card.
#[tokio::test]
async fn an_answer_typed_in_the_chat_counts_too() {
    let env = setup().await;
    board(&env).await;
    let chat = team_chat(&env, "carvers").await;
    let (d, q) = handed(&env, &chat, "Upload the spoon", "qcspoonready", "May I upload the spoon?").await;
    waits_for_the_person(&env, &d).await;
    assert!(!questions::answer_by_message(&env.state, &q, "yes").await, "no turn waits: the message starts one");
    let handle = kwnt::router::tags::mention_handle(&bot(&env, &env.b).await.name);
    let body = json!({"prompt": format!("@{handle} yes REPLYTAG:qcspoondone"), "sender_id": "user", "channel_id": chat});
    let (s, v) = call(&env.app, "POST", "/api/chat/send", Some(body)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    reviewed_once(&env, &d, "answer qcspoondone").await;
}

/// The same for a step only the person can do.
#[tokio::test]
async fn a_step_asked_in_the_chat_holds_it_until_done() {
    let env = setup().await;
    board(&env).await;
    let chat = team_chat(&env, "smiths").await;
    let d = hand_on(&env, &chat, "Upload the bell", "qcbellready").await;
    let place = HumanStepPlace { kwant_id: env.b.clone(), channel_id: Some(chat.clone()), ..Default::default() };
    env.state.db.create_human_step_with_card(&place, "other", "Press Upload for the bell REPLYTAG:qcbelldone", None, None, "bot", |_| None).await.unwrap();
    let d = has_ended(&env, &d).await;
    waits_for_the_person(&env, &d).await;
    assert!(told(&d.title)[0].contains("its card is open in this chat"), "{}", told(&d.title)[0]);

    let step = env.state.db.list_human_steps(Some("open"), Some(&chat), None).await.unwrap().remove(0);
    press(&env, &step.id, "done").await;
    reviewed_once(&env, &d, "answer qcbelldone").await;
}

// --- Over a restart, and what waits behind it ---

#[tokio::test]
async fn a_task_behind_it_waits_over_a_restart_and_starts_with_the_new_reply() {
    let env = setup().await;
    let chat = team_chat(&env, "printers").await;
    let (d, q) = handed(&env, &chat, "Upload the poster", "qcposterready", "May I upload the poster?").await;
    let next = parked_behind(&env, &chat, &d, "Poster news", "Write the news QCPOSTERNEXT").await;

    let tools = ToolRunner::new(env.tmp.path().join("data/workspace"));
    let restarted = AppState::new(env.state.config.clone(), env.state.db.clone(), tools, env.state.broker.clone(), env.state.router.clone());
    delegation::interrupt_open(&restarted).await;
    for half in 0..=120 {
        delegation::follow_ups(&restarted, Utc::now() + Duration::seconds(half * 30)).await;
    }
    assert_eq!(stored(&env, &next).await.status, "queued", "an hour later it still waits");
    assert_eq!(runs_of("QCPOSTERNEXT").len(), 0);

    answer(&create_router(restarted), &q, "yes REPLYTAG:qcposterdone").await;
    completed(&env, &stored(&env, &next).await).await;
    let runs = runs_of("QCPOSTERNEXT");
    assert_eq!(runs.len(), 1, "it starts once: {runs:?}");
    assert!(runs[0].contains("answer qcposterdone"), "with the reply after the answer: {}", runs[0]);
}

/// The person cancels the card: what waited for it is stopped. The question in the chat stays, as other
/// work there may need it, and its answer brings the hand-off nothing.
#[tokio::test]
async fn cancelling_the_card_leaves_the_question_in_the_chat() {
    let env = setup().await;
    board(&env).await;
    let chat = team_chat(&env, "tanners").await;
    let (d, q) = handed(&env, &chat, "Upload the bag", "qcbagready", "May I upload the bag?").await;
    let next = parked_behind(&env, &chat, &d, "Bag news", "Write the news QCBAGNEXT").await;
    let (s, v) = call(&env.app, "POST", &format!("/api/tasks/{}/cancel", card(&env, &d).await.id), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    wait_for("the waiting task to stop", || async { stored(&env, &next).await.status == "cancelled" }).await;
    settled(&env, &d).await;
    assert_eq!(status_of(&env, &q).await, "open");

    answer(&env.app, &q, "yes REPLYTAG:qcbagdone").await;
    wait_reply(&env, &chat, "answer qcbagdone").await;
    time_passes(&env, &d).await;
    assert_eq!(card(&env, &d).await.state, "cancelled");
    assert_eq!((told_again(&d.title).len(), reviews(&d.title), runs_of("QCBAGNEXT").len()), (0, 0, 0));
}

/// Sent back all the same: the question in the chat stays open. And once the bot went on there, a later
/// send-back tells it so, or it would do that part again.
#[tokio::test]
async fn sending_it_back_keeps_the_question_and_tells_what_was_done_in_the_chat() {
    let env = setup().await;
    let chat = team_chat(&env, "potters-two").await;
    let (d, q) = handed(&env, &chat, "Upload the jug", "qcjugready", "May I upload the jug?").await;
    assert!(delegation::send_back(&env.state, &d, "The handle is missing").await);
    settled(&env, &d).await;
    assert_eq!(status_of(&env, &q).await, "open");
    let runs = || invocations_with("you went on in the chat the task came from");
    assert!(runs().iter().all(|p| !p.contains("Upload the jug")), "nothing was done there yet");

    answer(&env.app, &q, "yes REPLYTAG:qcjugdone").await;
    wait_for("the lead to hear it", || async { !told_again("Upload the jug").is_empty() }).await;
    settled(&env, &d).await;
    let d = stored(&env, &d.id).await;
    assert!(delegation::send_back(&env.state, &d, "The lid is missing").await);
    settled(&env, &d).await;
    let runs: Vec<_> = runs().into_iter().filter(|p| p.contains("The lid is missing")).collect();
    assert_eq!(runs.len(), 1, "it ran again once");
    assert!(runs[0].contains("answer qcjugdone"), "and knows what it did in the chat: {}", runs[0]);
}

// --- What holds nothing ---

/// Guard, green before the change too: a question from before the hand-off, one in another chat, one in
/// the bot's own chat and one of the lead's.
#[tokio::test]
async fn other_questions_hold_nothing() {
    let env = setup().await;
    board(&env).await;
    let chat = team_chat(&env, "joiners").await;
    let elsewhere = team_chat(&env, "masons").await;
    let before = asks_in(&env, &env.b, &chat, "Which wood?").await;
    tokio::time::sleep(Wait::from_millis(20)).await;
    let d = hand_on(&env, &chat, "Upload the chair", "qcchairready").await;
    asks_in(&env, &env.b, &elsewhere, "Which stone?").await;
    asks_in(&env, &env.a, &chat, "Which day?").await;
    let own = QuestionPlace { kwant_id: env.b.clone(), direct_kwant_id: Some(env.b.clone()), ..Default::default() };
    env.state.db.create_question(&own, "Which name?", &[]).await.unwrap();
    let d = has_ended(&env, &d).await;
    reviewed_once(&env, &d, "answer qcchairready").await;

    answer(&env.app, &before, "oak REPLYTAG:qcchairoak").await;
    wait_reply(&env, &chat, "answer qcchairoak").await;
    settled(&env, &d).await;
    assert_eq!(told_again(&d.title).len(), 0, "its answer is no result of the hand-off");
}
