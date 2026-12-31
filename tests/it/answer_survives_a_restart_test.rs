//! answer-survives-a-restart: the person answers a bot's question after its turn has ended, and kwant
//! stops before the turn with that answer begins: while a push the yes lets go is on its way, or while
//! the turn waits in its bot's line. The next start says so where the question was asked, once per
//! answer, and says nothing about any other answer.

use crate::answer_whose_turn_cant_begin_test::not_begun;
use crate::common::*;
use crate::parked_task_moves_on_test::*;
use crate::waiting_hand_off_keeps_its_place_test::*;
use axum::http::StatusCode;
use chrono::Utc;
use kwnt::db::models::{MessageExtra, NewMessage};
use kwnt::db::questions::{QuestionPlace, QuestionReason};
use kwnt::db::threads::NewDelegation;
use kwnt::server::{keep_going, questions, routes};
use serde_json::{json, Value};

/// What a start of kwant does about the turns the last run left.
async fn restart(env: &Env) -> usize {
    routes::interrupt_running_turns(&env.state).await
}

/// A question of `by` in its own chat, whose turn is over.
async fn asked_in_chat(env: &Env, by: &str) -> String {
    let place = QuestionPlace { kwant_id: by.into(), direct_kwant_id: Some(by.into()), ..Default::default() };
    env.state.db.create_question(&place, "Which region?", &[]).await.unwrap().id
}

/// `question` is answered, and kwant stops before anything goes on with the answer.
async fn cut_off(env: &Env, question: &str, text: &str) {
    let (answer, _go) = answer_that_takes_long(env, question, text).await;
    answer.abort();
    assert!(answer.await.is_err(), "it never got to the turn");
}

/// `place` says `said` after the first start, and no more after two others.
async fn said_once(env: &Env, place: &str, said: &[&str]) {
    restart(env).await;
    assert_eq!(not_begun(env, place).await, said, "after the first start");
    restart(env).await;
    restart(env).await;
    assert_eq!(not_begun(env, place).await, said, "no other start says it again");
}

/// Bot `id` has one place, and it is taken for as long as the returned value lives.
fn only_place_taken(env: &Env, id: &str) -> kwnt::server::turns::Slot {
    env.state.turns.limiter.set_limits(1, 6);
    env.state.turns.limiter.try_acquire(id).ok().expect("the bot's only place")
}

async fn in_line(env: &Env, n: usize) {
    wait_for("the answers' turns to wait in line", || async {
        env.state.turns.active_turns().iter().filter(|t| t.state == "queued").count() == n
    })
    .await;
}

// --- kwant stopped in between: the place where the question was asked says so, once ---

#[tokio::test]
async fn a_chat_says_that_a_restart_swallowed_the_answer() {
    let env = setup().await;
    let bot = add_bot(&env, "Numbers").await;
    let question = asked_in_chat(&env, &bot).await;
    cut_off(&env, &question, "eu").await;
    said_once(&env, &bot, &["Numbers couldn't start on your answer. Please write it here again."]).await;
}

#[tokio::test]
async fn a_channel_says_that_a_restart_swallowed_the_answer() {
    let env = setup().await;
    let bot = add_bot(&env, "Shop helper").await;
    let (s, v) = call(&env.app, "POST", "/api/channels", Some(json!({"name": "desk", "member_kwants": [env.a, bot]}))).await;
    assert!(s.is_success(), "{s} {v}");
    let channel = v["id"].as_str().or(v["channel"]["id"].as_str()).unwrap().to_string();
    let place = QuestionPlace { kwant_id: bot, channel_id: Some(channel.clone()), ..Default::default() };
    let question = env.state.db.create_question(&place, "Which colour?", &[]).await.unwrap().id;
    cut_off(&env, &question, "blue").await;
    said_once(&env, &channel, &["Shop helper couldn't start on your answer. Please write it here again, starting with @ShopHelper."]).await;
}

#[tokio::test]
async fn a_hand_offs_thread_says_that_a_restart_swallowed_the_answer() {
    let env = setup().await;
    let who = bot(&env, &env.b).await.name;
    let first = save(&env, saved(&env, "Asthread first", "First")).await;
    end_with(&env, &first, "The plan is ready.").await;
    let question = asked_in(&env, &first, &env.b).await;
    cut_off(&env, &question, "Yes").await;
    let said = format!("{who} couldn't start on your answer. Please write it here again.");
    said_once(&env, &first.thread_id, &[&said]).await;
    assert!(not_begun(&env, &env.a).await.is_empty(), "only where it was asked");
}

/// The turns with the answers wait in their bot's line, which can take as long as its other turns do.
/// Each answer gets its own line.
#[tokio::test]
async fn answers_whose_turns_waited_in_line_are_each_told_once() {
    let env = setup().await;
    let who = bot(&env, &env.b).await.name;
    let first = save(&env, saved(&env, "Asline first", "First")).await;
    end_with(&env, &first, "The plan is ready.").await;
    let asked = [asked_in_chat(&env, &env.b).await, asked_in_chat(&env, &env.b).await, asked_in(&env, &first, &env.b).await];
    let _taken = only_place_taken(&env, &env.b);
    for question in &asked {
        let (_, live) = questions::answer_with(&env.state, question, "Yes").await.expect("it was open");
        assert!(!live);
    }
    in_line(&env, 3).await;

    let said = format!("{who} couldn't start on your answer. Please write it here again.");
    said_once(&env, &env.b, &[&said, &said]).await;
    assert_eq!(not_begun(&env, &first.thread_id).await, [said], "the hand-off's thread");
}

/// The question can't be read at the first start: the one after it says it.
#[tokio::test]
async fn an_answer_that_cant_be_read_is_told_at_the_next_start() {
    let env = setup().await;
    let bot = add_bot(&env, "Numbers").await;
    let question = asked_in_chat(&env, &bot).await;
    cut_off(&env, &question, "eu").await;
    run_sql(&env, &format!("UPDATE questions SET question = x'ff' WHERE id = '{question}'")).await;
    assert!(env.state.db.get_question(&question).await.is_err(), "it can't be read");
    restart(&env).await;
    assert!(not_begun(&env, &bot).await.is_empty());
    run_sql(&env, &format!("UPDATE questions SET question = 'Which region?' WHERE id = '{question}'")).await;
    said_once(&env, &bot, &["Numbers couldn't start on your answer. Please write it here again."]).await;
}

// --- Told already, before kwant stopped: no start says it again ---

/// In the team chat a hand-off came from, which waits for the answer (question-in-the-chat-holds-the-review).
/// The bot that asked can't begin, and the chat says so at once.
#[tokio::test]
async fn an_answer_told_as_not_started_in_the_team_chat_is_not_told_again_at_a_start() {
    let env = setup().await;
    let asker = add_bot(&env, "Numbers").await;
    let space = bot(&env, &asker).await.space_id;
    let team = json!({"name": "desk", "lead_kwant_id": env.a, "member_kwants": [env.a, asker]});
    let (s, v) = call(&env.app, "POST", "/api/channels", Some(team)).await;
    assert!(s.is_success(), "{s} {v}");
    let chat = v["id"].as_str().or(v["channel"]["id"].as_str()).unwrap().to_string();
    let new = NewDelegation {
        specialist_kwant_id: asker.clone(),
        origin_channel_id: Some(chat.clone()),
        origin_kwant_id: None,
        ..saved(&env, "Astold cup", "Upload the cup")
    };
    let d = save(&env, new).await;
    let place = QuestionPlace { kwant_id: asker.clone(), channel_id: Some(chat.clone()), ..Default::default() };
    let question = env.state.db.create_question(&place, "May I upload the cup?", &[]).await.unwrap().id;
    end_with(&env, &d, "The cup is ready.").await;
    let (waits_for, _) = env.state.db.waits_in_chat(&d.id, Utc::now(), false).await.unwrap();
    assert_eq!(waits_for, std::slice::from_ref(&question), "the hand-off waits for it");

    garble_bot(&env, &asker).await;
    assert!(questions::answer_with(&env.state, &question, "Yes").await.is_some(), "it was open");
    let said = ["Numbers couldn't start on your answer. Please write it here again, starting with @Numbers."];
    assert_eq!(not_begun(&env, &chat).await, said, "told at once");
    run_sql(&env, &format!("UPDATE kwants SET title = 'Growth Marketer', space_id = '{space}' WHERE id = '{asker}'")).await;
    said_once(&env, &chat, &said).await;
}

// --- Every other answer: nothing is said ---

/// A turn that waited in line and then ran, in the bot's chat and in a hand-off's thread.
#[tokio::test]
async fn nothing_is_said_about_an_answer_whose_turn_is_over() {
    let env = setup().await;
    let first = save(&env, saved(&env, "Asover first", "First")).await;
    end_with(&env, &first, "The plan is ready.").await;
    let (chat, thread) = (asked_in_chat(&env, &env.b).await, asked_in(&env, &first, &env.b).await);
    let taken = only_place_taken(&env, &env.b);
    assert!(questions::answer_with(&env.state, &chat, "eu REPLYTAG:asoverchat").await.is_some());
    assert!(questions::answer_with(&env.state, &thread, "Yes REPLYTAG:asoverthread").await.is_some());
    in_line(&env, 2).await;
    drop(taken);
    wait_reply(&env, &env.b, "answer asoverchat").await;
    wait_reply(&env, &first.thread_id, "answer asoverthread").await;
    wait_for("their jobs to end", || async { !env.state.turns.has_job(&chat) && !env.state.turns.has_job(&thread) }).await;

    restart(&env).await;
    assert!(not_begun(&env, &env.b).await.is_empty());
    assert!(not_begun(&env, &first.thread_id).await.is_empty());
}

/// The turn had begun: the start goes by its own record, and nothing else is said about the answer.
#[tokio::test]
async fn a_turn_that_had_begun_gets_only_its_own_line() {
    let env = setup().await;
    let question = asked_in_chat(&env, &env.b).await;
    assert!(questions::answer_with(&env.state, &question, "eu HANGONCE:asbegun:4000 REPLYTAG:asbegun").await.is_some());
    wait_for("the turn to run", || async { !invocations_with("HANGONCE:asbegun").is_empty() }).await;
    assert_eq!(restart(&env).await, 1, "it has its record");
    assert!(not_begun(&env, &env.b).await.is_empty());
    wait_for("its job to end", || async { !env.state.turns.has_job(&question) }).await;
}

/// The person stopped it while it waited in line.
#[tokio::test]
async fn nothing_is_said_about_an_answer_the_person_stopped() {
    let env = setup().await;
    let question = asked_in_chat(&env, &env.b).await;
    let _taken = only_place_taken(&env, &env.b);
    assert!(questions::answer_with(&env.state, &question, "eu").await.is_some());
    in_line(&env, 1).await;
    let (s, v) = call(&env.app, "POST", "/api/chat/cancel", Some(json!({"kwant_id": env.b}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    wait_for("its job to end", || async { !env.state.turns.has_job(&question) }).await;
    restart(&env).await;
    assert!(not_begun(&env, &env.b).await.is_empty());
}

/// A turn still waits for the answer: it has its own record, so that is what the start goes by.
#[tokio::test]
async fn nothing_is_said_about_an_answer_a_waiting_turn_takes() {
    let env = setup().await;
    let ask = json!({"question": "Which branch?", "choices": ["main", "next"], "why_you": "irreversible", "checked": "Read the release notes."});
    send_direct(&env, &env.a, &format!("Ship it? {} REPLYTAG:aslive", call_tool_marker("ask_user", ask)), json!({})).await;
    let open = || async { env.state.db.list_questions(Some("open"), Some(&env.a), None).await.unwrap().first().map(|q| q.id.clone()) };
    wait_for("the question", || async { open().await.is_some_and(|q| env.state.questions.is_waiting(&q)) }).await;
    let question = open().await.unwrap();
    let (answer, go) = answer_that_takes_long(&env, &question, "main").await;
    assert_eq!(restart(&env).await, 1, "the turn that waits");
    assert!(not_begun(&env, &env.a).await.is_empty());
    go.notify_one();
    assert!(answer.await.unwrap());
    wait_reply(&env, &env.a, "answer aslive").await;
}

/// Answers that start no turn with them: "That's enough for now" on a "Keep going?" card, one to a Dev
/// mode brief's question, and a question the person cancelled.
#[tokio::test]
async fn nothing_is_said_about_an_answer_that_starts_no_turn() {
    let env = setup().await;
    let place = QuestionPlace { kwant_id: env.b.clone(), direct_kwant_id: Some(env.b.clone()), ..Default::default() };
    let choices = [keep_going::KEEP_GOING.to_string(), keep_going::ENOUGH.to_string()];
    let card = env.state.db.create_question_with_card(&place, "Keep going?", &choices, QuestionReason::default(), |q| {
        let mut meta = json!({"kind": "ask_user", "question_id": q.id});
        meta[keep_going::CARD_KEY] = json!(true);
        Some((line(&env.b, "kwant", &env.b, &q.question), MessageExtra { thread_id: None, meta: Some(meta) }))
    });
    let card = card.await.unwrap().0.id;
    let brief = asked_in_chat(&env, &env.b).await;
    env.state.db.add_ticket_question(&brief, "spc_default", "TRAIL-1", 0, "eu").await.unwrap();
    let cancelled = asked_in_chat(&env, &env.b).await;

    cut_off(&env, &card, keep_going::ENOUGH).await;
    cut_off(&env, &brief, "eu").await;
    let (s, v) = call(&env.app, "POST", &format!("/api/questions/{cancelled}/cancel"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    restart(&env).await;
    assert!(not_begun(&env, &env.b).await.is_empty());
}

/// An answer an older kwant saved, with nothing after it in the chat: the first start after the update
/// says nothing about it.
#[tokio::test]
async fn nothing_is_said_about_answers_from_before_the_update() {
    let env = setup().await;
    let question = asked_in_chat(&env, &env.b).await;
    assert!(env.state.db.close_question(&question, "answered", Some("eu")).await.unwrap());
    let meta: Value = json!({"kind": "question_answer", "question_id": question});
    env.state.db.insert_message_with(&line(&env.b, "user", "user", "eu"), &MessageExtra { thread_id: None, meta: Some(meta) }).await.unwrap();
    restart(&env).await;
    assert!(not_begun(&env, &env.b).await.is_empty());
}

/// A message in bot `chat`'s own chat.
fn line(chat: &str, role: &str, sender: &str, text: &str) -> NewMessage {
    NewMessage {
        channel_id: None,
        direct_kwant_id: Some(chat.into()),
        sender_role: role.into(),
        sender_id: sender.into(),
        text: text.into(),
        reasoning_content: None,
        tool_calls: None,
        tokens_used: 0,
    }
}
