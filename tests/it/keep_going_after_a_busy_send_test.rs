//! keep-going-turns-wait-for-the-check: a lead's turn whose last browser step met a busy browser and
//! may have sent something. kwant asked the person to check the step first, so it starts nothing by
//! itself after that turn: no keep-going turn, no "Keep going?" card and no next Framework step. A
//! harmless step (kwant runs it again), a `Done:` and a `Blocked:` go on as before.

use crate::chat_busy_send_test::{replies, CHECK};
use crate::common::*;
use crate::unwatched_busy_send_test::busy_step;
use axum::http::StatusCode;
use kwnt::db::{models::Message, waiting::STOPPED};
use kwnt::server::keep_going::{self, ASK_KEY, CARD_KEY, DONE_KEY};
use serde_json::{json, Value};
use std::time::Duration;

/// Words only a keep-going turn's prompt has.
const KEEP_GOING_TURN: &str = "The person's request isn't marked done";
const STOPPED_NOTE: &str = "browser_busy_stopped";

fn send() -> Value {
    json!({"action": "click", "name": "Send"})
}

/// A request that `path` accepts; its answer.
pub(crate) async fn post(env: &Env, path: &str, body: Value) -> Value {
    let (s, v) = call(&env.app, "POST", path, Some(body)).await;
    assert!(s.is_success(), "{path}: {s} {v}");
    v
}

/// The messages in `chat` whose meta has `needle`.
async fn with_meta(env: &Env, chat: &str, needle: &str) -> Vec<Message> {
    messages(env, chat).await.into_iter().filter(|m| m.meta.as_deref().is_some_and(|x| x.contains(needle))).collect()
}

/// The fake CLI's runs whose text has both `words` and `tag`.
fn runs_with(words: &str, tag: &str) -> usize {
    invocations_with(words).iter().filter(|p| p.contains(tag)).count()
}

/// [`setup`] with `turns` keep-going turns per message, and the Mission board off: with it on, the
/// lead's review of the result is a turn too.
pub(crate) async fn setup_chain(turns: &str) -> Env {
    let env = setup().await;
    env.state.db.set_setting(keep_going::SETTING, turns).await.unwrap();
    env.state.db.set_setting("mission_board", "false").await.unwrap();
    env
}

/// Bot A hands bot B a task and gets the result, whose text goes on into A's turns: they answer
/// `plan` in turn, and with `hangs` the first of them takes a while.
pub(crate) async fn results_turn(env: &Env, tag: &str, hangs: bool, plan: &[&str]) {
    plan_replies(tag, plan);
    let wait = if hangs { format!("HANGONCE:{tag}:2500 ") } else { String::new() };
    let body = json!({"lead_kwant_id": env.a, "specialist_kwant_id": env.b, "kwant_id": env.a, "title": format!("Post {tag}"),
        "task": format!("Write the post. {}", replies(&format!("The draft is ready. {wait}REPLYSEQ:{tag}.")))});
    post(env, "/api/delegations", body).await;
    let results = format!("finished the task you delegated (“Post {tag}”)");
    wait_for("the lead's results turn", || async { runs_with(&results, tag) == 1 }).await;
}

/// Everything that follows in `chat` is over.
pub(crate) async fn chain_over(env: &Env, chat: &str) {
    wait_for("the chain to end", || async { !env.state.turns.has_job(chat) && env.state.turns.active_turns().is_empty() }).await;
}

/// The person was asked to check the step, once, in Needs you and in `chat`.
async fn asked_once(env: &Env, chat: &str) {
    let waiting = env.state.db.list_waiting(None).await.unwrap();
    let asks: Vec<_> = waiting.iter().filter(|i| i.kind.as_deref() == Some(STOPPED)).collect();
    assert!(asks.len() == 1 && asks[0].question.contains(CHECK), "{waiting:?}");
    let notes = with_meta(env, chat, STOPPED_NOTE).await;
    assert!(notes.len() == 1 && notes[0].text == asks[0].question, "the chat says it too: {notes:#?}");
}

/// The one open question in `chat`.
async fn open_question(env: &Env, chat: &str) -> String {
    let path = format!("/api/questions?status=open&context_id={chat}");
    wait_for("a question", || async { call(&env.app, "GET", &path, None).await.1[0]["id"].is_string() }).await;
    let (_, open) = call(&env.app, "GET", &path, None).await;
    assert_eq!(open.as_array().map(Vec::len), Some(1), "{open}");
    open[0]["id"].as_str().unwrap().to_string()
}

async fn answer(env: &Env, question: &str, text: &str) {
    let v = post(env, &format!("/api/questions/{question}/answer"), json!({ "text": text })).await;
    assert_eq!(v["resumed"], "new_turn", "{v}");
}

#[tokio::test]
async fn a_results_turn_that_ends_on_a_busy_send_starts_no_keep_going_turn() {
    let env = setup_chain("2").await;
    results_turn(&env, "kbsresults", true, &["I pressed Send."]).await;
    busy_step(&env, &env.a, &send()).await;
    chain_over(&env, &env.a).await;
    assert_eq!(runs_with(KEEP_GOING_TURN, "kbsresults"), 0, "nothing goes on before the person checked");
    assert!(with_meta(&env, &env.a, CARD_KEY).await.is_empty(), "nor is there a second question");
    asked_once(&env, &env.a).await;
}

/// With the Mission board on, the lead also reviews the result, in a turn of its own after this one.
#[tokio::test]
async fn a_results_turn_with_a_review_after_it_starts_no_keep_going_turn_either() {
    let env = setup_chain("2").await;
    env.state.db.set_setting("mission_board", "true").await.unwrap();
    results_turn(&env, "kbsboard", true, &["I pressed Send."]).await;
    busy_step(&env, &env.a, &send()).await;
    chain_over(&env, &env.a).await;
    assert_eq!(runs_with(KEEP_GOING_TURN, "kbsboard"), 0, "nothing goes on before the person checked");
    assert!(with_meta(&env, &env.a, CARD_KEY).await.is_empty(), "nor is there a second question");
    assert_eq!(with_meta(&env, &env.a, STOPPED_NOTE).await.len(), 1, "the chat says what to check, once");
}

/// The lead asked the person something; its turn with the answer ends on the Send.
#[tokio::test]
async fn an_answered_questions_turn_that_ends_on_a_busy_send_starts_no_keep_going_turn() {
    let env = setup_chain("2").await;
    let blocked = "The post needs one thing. HANGONCE:kbsanswer:2500\nBlocked: the region is missing. Tell me which one.";
    results_turn(&env, "kbsanswer", false, &[blocked, "I pressed Send."]).await;
    let question = open_question(&env, &env.a).await;
    chain_over(&env, &env.a).await;
    answer(&env, &question, "eu").await;
    busy_step(&env, &env.a, &send()).await;
    chain_over(&env, &env.a).await;
    assert_eq!(runs_with(KEEP_GOING_TURN, "kbsanswer"), 0, "nothing goes on before the person checked");
    assert!(with_meta(&env, &env.a, CARD_KEY).await.is_empty(), "nor is there a second question");
    asked_once(&env, &env.a).await;
}

/// The person pressed "Keep going"; the turn it starts ends on the Send, with no turn left after it.
#[tokio::test]
async fn a_turn_after_keep_going_was_pressed_that_ends_on_a_busy_send_brings_no_new_card() {
    let env = setup_chain("1").await;
    let second = "Part two is done.\nHANGONCE:kbspressed:2500";
    results_turn(&env, "kbspressed", false, &["Part one is done.", second, "I pressed Send."]).await;
    let question = open_question(&env, &env.a).await;
    chain_over(&env, &env.a).await;
    assert_eq!(with_meta(&env, &env.a, CARD_KEY).await.len(), 1, "the card the person answers");
    answer(&env, &question, keep_going::KEEP_GOING).await;
    busy_step(&env, &env.a, &send()).await;
    chain_over(&env, &env.a).await;
    assert_eq!(runs_with(KEEP_GOING_TURN, "kbspressed"), 2, "the one before the card and the one it started");
    assert_eq!(with_meta(&env, &env.a, CARD_KEY).await.len(), 1, "no new card");
    asked_once(&env, &env.a).await;
}

#[tokio::test]
async fn a_keep_going_turn_that_ends_on_a_busy_send_is_the_last_one() {
    let env = setup_chain("2").await;
    results_turn(&env, "kbsfirst", false, &["Part one is done.\nHANGONCE:kbsfirst:2500", "I pressed Send."]).await;
    wait_for("the first keep-going turn", || async { runs_with(KEEP_GOING_TURN, "kbsfirst") == 1 }).await;
    busy_step(&env, &env.a, &send()).await;
    chain_over(&env, &env.a).await;
    assert_eq!(runs_with(KEEP_GOING_TURN, "kbsfirst"), 1, "no second one before the person checked");
    assert!(with_meta(&env, &env.a, CARD_KEY).await.is_empty(), "nor is there a second question");
    asked_once(&env, &env.a).await;
}

/// A team on a Framework: the lead asked the person something, and its turn with the answer finishes
/// the Brief but ends on the Send. The Requirements wait too.
#[tokio::test]
async fn a_step_finished_by_a_turn_that_ends_on_a_busy_send_does_not_start_the_next_step() {
    let env = setup_chain("0").await;
    env.state.questions.set_wait(Duration::from_millis(300));
    let mut bots = Vec::new();
    for (name, title) in [("Ann", "Tech Lead"), ("Bob", "Backend Engineer")] {
        let body = json!({"name": name, "title": title, "persona_prompt": "", "avatar_sprite": "s", "driver_type": "cli", "preferred_model": "claude"});
        bots.push(post(&env, "/api/kwants", body).await["id"].as_str().unwrap().to_string());
    }
    let team = post(&env, "/api/teams", json!({"name": "search", "lead_kwant_id": bots[0], "member_kwants": bots})).await;
    let team = team["id"].as_str().or(team["team"]["id"].as_str()).expect("the team's id").to_string();
    env.state.db.set_team_framework(&team, Some("bmad"), None).await.unwrap();
    let (s, channels) = call(&env.app, "GET", "/api/channels", None).await;
    assert_eq!(s, StatusCode::OK, "{channels}");
    let mut listed = channels.as_array().or_else(|| channels["channels"].as_array()).unwrap().iter();
    let chat = listed.find(|c| c["name"] == "team-search").expect("the team's chat")["id"].as_str().unwrap().to_string();

    let brief = "Brief drafted.\nDone: brief at `_bmad-output/brief-search/brief-search.md`.";
    plan_replies("kbsstep", &[brief, "Requirements drafted for your read."]);
    let ask = json!({"question": "Which region?", "choices": ["eu", "us"], "why_you": "irreversible", "checked": "Read the notes."});
    let prompt = format!("@Ann add a search page {} REPLYTAG:kbsasked", call_tool_marker("ask_user", ask));
    post(&env, "/api/chat/send", json!({"channel_id": chat, "sender_id": "user", "prompt": prompt})).await;
    let question = open_question(&env, &chat).await;
    chain_over(&env, &chat).await;
    answer(&env, &question, "eu HANGONCE:kbsstep:2500 REPLYSEQ:kbsstep").await;
    busy_step(&env, &bots[0], &send()).await;
    chain_over(&env, &chat).await;
    assert!(messages(&env, &chat).await.iter().any(|m| m.text.contains("Brief drafted.")), "the Brief is done");
    assert_eq!(runs_with("step is next", "kbsstep"), 0, "the next step waits for the person's check");
    asked_once(&env, &chat).await;
}

// Guards, green before the change too

#[tokio::test]
async fn a_results_turn_that_just_stops_still_gets_its_keep_going_turn() {
    let env = setup_chain("2").await;
    results_turn(&env, "kbsplain", false, &["Part one is done.", "Checked it.\nDone: the post is ready."]).await;
    chain_over(&env, &env.a).await;
    assert_eq!(runs_with(KEEP_GOING_TURN, "kbsplain"), 1, "it goes on, until it is done");
    assert!(with_meta(&env, &env.a, CARD_KEY).await.is_empty());
}

/// kwant runs a harmless step again by itself, so there is nothing for the person to check.
#[tokio::test]
async fn a_results_turn_that_ends_on_a_harmless_busy_step_still_gets_its_keep_going_turn() {
    let env = setup_chain("2").await;
    results_turn(&env, "kbsscroll", true, &["I read the page.", "Checked it.\nDone: the post is ready."]).await;
    busy_step(&env, &env.a, &json!({"action": "scroll"})).await;
    chain_over(&env, &env.a).await;
    assert_eq!(with_meta(&env, &env.a, "browser_busy_retry").await.len(), 1, "the step is set to run again");
    assert_eq!(runs_with(KEEP_GOING_TURN, "kbsscroll"), 1, "it goes on, until it is done");
    assert!(with_meta(&env, &env.a, STOPPED_NOTE).await.is_empty(), "and nobody is asked");
}

#[tokio::test]
async fn a_done_after_a_busy_send_still_ends_the_chain() {
    let env = setup_chain("2").await;
    results_turn(&env, "kbsdone", true, &["I pressed Send.\nDone: the post is out."]).await;
    busy_step(&env, &env.a, &send()).await;
    chain_over(&env, &env.a).await;
    assert_eq!(with_meta(&env, &env.a, DONE_KEY).await.len(), 1, "the request is marked done");
    assert_eq!(runs_with(KEEP_GOING_TURN, "kbsdone"), 0);
    asked_once(&env, &env.a).await;
}

#[tokio::test]
async fn a_blocked_after_a_busy_send_still_asks_its_question() {
    let env = setup_chain("2").await;
    results_turn(&env, "kbsblocked", true, &["I pressed Send.\nBlocked: the picture is missing. Add one to the chat."]).await;
    busy_step(&env, &env.a, &send()).await;
    chain_over(&env, &env.a).await;
    let cards = with_meta(&env, &env.a, ASK_KEY).await;
    assert!(cards.len() == 1 && cards[0].text.contains("the picture is missing"), "{cards:#?}");
    assert_eq!(runs_with(KEEP_GOING_TURN, "kbsblocked"), 0);
    assert_eq!(with_meta(&env, &env.a, STOPPED_NOTE).await.len(), 1, "the chat says what to check, once");
}
