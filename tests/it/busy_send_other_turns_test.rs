//! three-turns-remember-a-busy-send: the turns that used to forget a browser step that met a busy
//! browser and may have sent something: a reply kwant would continue by itself, a hand-off carried
//! on after a late answer, a round of a team discussion, the turns that decide a held reply, and the
//! results turn of a lead that works on a hand-off itself. Nothing runs again by itself, and whoever
//! reads that turn is told once to check the step first.

use crate::chat_busy_send_test::{ended_in, not_run_again, replies, CHECK};
use crate::common::*;
use crate::unwatched_busy_send_test::{busy_step, hand_off, ran_once, settled};
use axum::http::StatusCode;
use kwnt::db::{models::Message, waiting::STOPPED};
use kwnt::drivers::RuntimeEvent;
use serde_json::{json, Value};
use std::time::Duration;

fn send() -> Value {
    json!({"action": "click", "name": "Send"})
}

fn harmless() -> Value {
    json!({"action": "scroll"})
}

/// A request that `path` accepts; its answer.
async fn post(env: &Env, path: &str, body: Value) -> Value {
    let (s, v) = call(&env.app, "POST", path, Some(body)).await;
    assert!(s.is_success(), "{path}: {s} {v}");
    v
}

/// A new bot on the fake claude. Returns its id.
async fn bot(env: &Env, name: &str) -> String {
    let body = json!({"name": name, "title": format!("{name} the engineer"), "persona_prompt": "Test persona",
        "avatar_sprite": "s", "driver_type": "cli", "preferred_model": "claude"});
    post(env, "/api/kwants", body).await["id"].as_str().unwrap().to_string()
}

fn with_meta<'a>(chat: &'a [Message], needle: &str) -> Vec<&'a Message> {
    chat.iter().filter(|m| m.meta.as_deref().is_some_and(|x| x.contains(needle))).collect()
}

/// The fake CLI's runs whose text has both `words` and `tag`.
fn runs_with(words: &str, tag: &str) -> usize {
    invocations_with(words).iter().filter(|p| p.contains(tag)).count()
}

// A reply kwant would continue by itself

/// The start of kwant's continuation prompt for a change with no link.
const CONTINUATION: &str = "your reply has no link to it";

/// Bot A changes a file in a repository and replies with no link, so the reply is one kwant
/// continues by itself; its last browser step is `step`, on a busy browser.
async fn reply_without_its_link(env: &Env, tag: &str, step: Value) {
    let ws = kwnt::tools::bot_workspace(&env.tmp.path().join("data"), &env.a);
    std::fs::create_dir_all(ws.join(".git")).unwrap();
    let edit = stream_lines_marker(&[
        json!({"type": "assistant", "message": {"id": format!("msg_{tag}"), "content": [{"type": "tool_use", "id": format!("toolu_{tag}"),
            "name": "Edit", "input": {"file_path": "src/footer.rs", "old_string": "a", "new_string": "b"}}]}}),
        json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": format!("toolu_{tag}"),
            "is_error": false, "content": "ok"}]}}),
    ]);
    send_direct(env, &env.a, &format!("Fix the footer spacing. {edit} HANGONCE:{tag}:2500 REPLYTAG:{tag}"), json!({})).await;
    busy_step(env, &env.a, &step).await;
}

#[tokio::test]
async fn a_reply_without_its_link_is_not_continued_after_a_busy_send() {
    let env = setup().await;
    let rx = env.state.event_sender.subscribe();
    reply_without_its_link(&env, "bsolink", send()).await;
    wait_reply(&env, &env.a, "answer bsolink").await;
    let end = ended_in(&env, rx, &env.a).await;
    end.keeps_one_ask(CHECK);
    assert_eq!(runs_with(CONTINUATION, "bsolink"), 0, "it isn't continued by itself");
    assert!(with_meta(&end.chat, "\"continues\":true").is_empty(), "nor does it say so: {:#?}", end.chat);
    not_run_again(&env, &end, "HANGONCE:bsolink").await;
}

// A hand-off carried on after a late answer

/// Bot A hands bot B a task that asks the person; the wait runs out and A hears so. Then the person
/// answers, and B's turn after it hangs a while. Returns the hand-off's thread.
async fn answered_late(env: &Env, tag: &str, title: &str) -> String {
    env.state.questions.set_wait(Duration::from_millis(300));
    let ask = json!({"question": "Which region?", "choices": ["eu", "us"], "why_you": "irreversible", "checked": "Read the notes."});
    let task = format!("Pick a region. {} REPLYTAG:{tag}asked", call_tool_marker("ask_user", ask));
    let body = json!({"lead_kwant_id": env.a, "specialist_kwant_id": env.b, "kwant_id": env.a, "task": task, "title": title});
    let thread = post(env, "/api/delegations", body).await["thread_id"].as_str().unwrap().to_string();
    let told = format!("finished the task you delegated (“{title}”)");
    wait_for("the lead's turn", || async { !invocations_with(&told).is_empty() && env.state.turns.active_turns().is_empty() }).await;
    let (_, open) = call(&env.app, "GET", &format!("/api/questions?status=open&context_id={thread}"), None).await;
    let id = open[0]["id"].as_str().expect("an open question").to_string();
    let answer = json!({"text": format!("eu HANGONCE:{tag}:2500 REPLYTAG:{tag}")});
    assert_eq!(post(env, &format!("/api/questions/{id}/answer"), answer).await["resumed"], "new_turn");
    thread
}

/// The results that reached the lead's chat after the late answer.
async fn late_results(env: &Env) -> Vec<String> {
    let chat = messages(env, &env.a).await;
    let late = with_meta(&chat, "\"delegation_result\"").into_iter().filter(|m| {
        let meta: Value = serde_json::from_str(m.meta.as_deref().unwrap()).unwrap();
        meta["late"] == true
    });
    late.map(|m| m.text.clone()).collect()
}

fn lead_hears_the_late_result(title: &str) -> Vec<String> {
    invocations_with("got the person's reply").into_iter().filter(|p| p.contains(title)).collect()
}

#[tokio::test]
async fn a_late_answer_whose_turn_ends_on_a_busy_send_tells_the_lead_to_check_it() {
    let env = setup().await;
    let thread = answered_late(&env, "bsolate", "Region post").await;
    busy_step(&env, &env.b, &send()).await;
    wait_for("the lead's turn after it", || async { !lead_hears_the_late_result("Region post").is_empty() }).await;
    wait_for("every turn to end", || async { env.state.turns.active_turns().is_empty() }).await;
    let late = late_results(&env).await;
    assert_eq!(late.len(), 1, "{late:?}");
    assert!(late[0].starts_with("Couldn't finish “Region post” after your reply:") && late[0].contains(CHECK), "{}", late[0]);
    let lead = lead_hears_the_late_result("Region post");
    assert_eq!(lead.len(), 1, "the lead is resumed once");
    assert!(lead[0].contains(CHECK), "and hears what to check");
    let in_thread = messages(&env, &thread).await;
    assert_eq!(in_thread.iter().filter(|m| m.text == "answer bsolate").count(), 1, "it ran once: {in_thread:#?}");
    assert!(env.state.db.list_parked().await.unwrap().is_empty());
}

/// As in the hand-off itself: kwant runs it again after a wait, and a Stop then ends it.
#[tokio::test]
async fn a_late_answer_whose_turn_ends_on_a_harmless_busy_step_waits_to_retry_until_a_stop() {
    let env = setup().await;
    let thread = answered_late(&env, "bsoread", "Region read").await;
    busy_step(&env, &env.b, &harmless()).await;
    wait_for("it to say it runs again, or the result", || async {
        !with_meta(&messages(&env, &thread).await, "browser_busy_retry").is_empty() || !late_results(&env).await.is_empty()
    })
    .await;
    assert!(late_results(&env).await.is_empty(), "no result yet: {:?}", late_results(&env).await);
    post(&env, "/api/chat/cancel", json!({"thread_id": thread})).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(late_results(&env).await.is_empty(), "stopped: nothing is reported");
    assert!(lead_hears_the_late_result("Region read").is_empty(), "nor is the lead resumed");
    let in_thread = messages(&env, &thread).await;
    assert_eq!(in_thread.iter().filter(|m| m.text == "answer bsoread").count(), 1, "it ran once: {in_thread:#?}");
}

// An automatic continuation at the model-call cap

#[tokio::test]
async fn a_hand_off_out_of_model_calls_after_a_busy_send_is_not_continued() {
    let env = setup().await;
    let id = hand_off(&env, "Post it BSOCAPPED HANGONCE:bsocapped:2500 CAPPED:bsocapped").await;
    busy_step(&env, &env.b, &send()).await;
    let (status, error) = settled(&env, &id).await;
    ran_once(&env, "BSOCAPPED").await;
    assert_eq!(status, "failed", "{error}");
    assert!(error.contains(CHECK), "{error}");
}

// The turns that decide a held reply

/// A reply decide-first holds. The turn it is quoted to does what `marker` says; the held reply's
/// own turn doesn't (its prompt has the text encoded).
fn held(marker: &str, line: &str) -> String {
    replies(&format!("Three directions are ready {marker}. {line}\n\nTwo decisions for you:\n1. A, B or C?\n2. FM monogram or plain?"))
}

const DECIDES: &str = "[Decide first] Your last reply";

async fn decided(env: &Env, chat: &str) {
    wait_for("the decided reply", || async { !with_meta(&messages(env, chat).await, "\"decide_first\"").is_empty() }).await;
}

#[tokio::test]
async fn a_deciding_turn_that_ends_on_a_busy_send_asks_once() {
    let env = setup().await;
    let rx = env.state.event_sender.subscribe();
    send_direct(&env, &env.a, &format!("Make three directions {}", held("HANGONCE:bsodecide:2500", "")), json!({})).await;
    wait_for("the deciding turn", || async { runs_with(DECIDES, "bsodecide") == 1 }).await;
    busy_step(&env, &env.a, &send()).await;
    decided(&env, &env.a).await;
    let end = ended_in(&env, rx, &env.a).await;
    end.keeps_one_ask(CHECK);
    assert!(end.parked.is_empty(), "{:?}", end.parked);
    assert_eq!(runs_with(DECIDES, "bsodecide"), 1, "it ran once");
}

/// The held reply is posted instead, and doesn't close the ask.
#[tokio::test]
async fn a_deciding_turn_that_fails_after_a_busy_send_asks_once() {
    let env = setup().await;
    let rx = env.state.event_sender.subscribe();
    let held = held("HANGONCE:bsodies:2500 LATEERROR:", "");
    send_direct(&env, &env.a, &format!("Make three directions {held}"), json!({})).await;
    wait_for("the deciding turn", || async { runs_with(DECIDES, "bsodies") == 1 }).await;
    busy_step(&env, &env.a, &send()).await;
    decided(&env, &env.a).await;
    let end = ended_in(&env, rx, &env.a).await;
    assert_eq!(with_meta(&end.chat, "posted_original").len(), 1, "the held reply is posted: {:#?}", end.chat);
    end.keeps_one_ask(CHECK);
    assert!(end.parked.is_empty(), "{:?}", end.parked);
    assert_eq!(runs_with(DECIDES, "bsodies"), 1, "it ran once");
}

/// A teammate asked for its view isn't in the chat, but it has the browser.
#[tokio::test]
async fn a_teammate_asked_about_a_held_reply_that_ends_on_a_busy_send_asks_once() {
    let env = setup().await;
    let (ann, bob) = (bot(&env, "Ann").await, bot(&env, "Bob").await);
    let desk = post(&env, "/api/channels", json!({"name": "desk", "lead_kwant_id": ann, "member_kwants": [bob]})).await;
    let desk = desk["id"].as_str().unwrap();
    let rx = env.state.event_sender.subscribe();
    let held = held("HANGONCE:bsoview:2500", "Bob only looked at B; nobody looked at A and C.");
    post(&env, "/api/chat/send", json!({"channel_id": desk, "sender_id": "user", "prompt": format!("Make three directions {held}")})).await;
    busy_step(&env, &bob, &send()).await;
    decided(&env, desk).await;
    let end = ended_in(&env, rx, desk).await;
    // The decided reply's own question may wait on the person too: it's another bot's
    assert!(end.asks.len() == 1 && end.asks[0].contains(CHECK) && end.asks[0].contains("Bob"), "{:?}", end.asks);
    let notes = with_meta(&end.chat, "browser_busy_stopped");
    assert!(notes.len() == 1 && notes[0].text == end.asks[0], "the chat says it too: {:#?}", end.chat);
    assert!(end.parked.is_empty(), "{:?}", end.parked);
}

// A team discussion

/// The lead opens on a busy Send; its summary at the end doesn't close the ask.
#[tokio::test]
async fn a_discussion_round_that_ends_on_a_busy_send_asks_once() {
    let env = setup().await;
    let (ann, bob, cody) = (bot(&env, "Ann").await, bot(&env, "Bob").await, bot(&env, "Cody").await);
    let team = post(&env, "/api/teams", json!({"name": "infra", "lead_kwant_id": ann, "member_kwants": [ann, bob, cody]})).await;
    let (s, channels) = call(&env.app, "GET", "/api/channels", None).await;
    assert_eq!(s, StatusCode::OK, "{channels}");
    let mut listed = channels.as_array().or_else(|| channels["channels"].as_array()).unwrap().iter();
    let chat = listed.find(|c| c["name"] == "team-infra").expect("the team's chat")["id"].as_str().unwrap().to_string();
    let (rx, mut events) = (env.state.event_sender.subscribe(), env.state.event_sender.subscribe());
    let prompt = "How should we design the zero-downtime database migration architecture? Weigh the tradeoff. \
        HANGONCE:bsotalk:2500 REPLYTAG:bsotalk";
    post(&env, "/api/chat/send", json!({"channel_id": chat, "team_id": team["id"], "sender_id": "user", "prompt": prompt})).await;
    busy_step(&env, &ann, &send()).await;
    let over = async {
        loop {
            if let Ok(RuntimeEvent::DiscussionCompleted { .. }) = events.recv().await {
                break;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(60), over).await.expect("the discussion ends");
    let end = ended_in(&env, rx, &chat).await;
    assert!(end.chat.iter().filter(|m| m.sender_role == "kwant").count() >= 3, "the others and the summary: {:#?}", end.chat);
    end.keeps_one_ask(CHECK);
    assert!(end.parked.is_empty(), "{:?}", end.parked);
}

// A lead that works on a hand-off itself

/// Bot B works on A's hand-off and handed part of it to Cody. Its turn with Cody's result ends on a
/// busy Send: the line is in the thread B answers in, and the person isn't asked in Needs you.
#[tokio::test]
async fn a_nested_leads_results_turn_that_ends_on_a_busy_send_says_so_once_in_its_thread() {
    let env = setup().await;
    let cody = bot(&env, "Cody").await;
    let id = hand_off(&env, "Read it REPLYTAG:bsoparent").await;
    assert_eq!(settled(&env, &id).await.0, "completed");
    let thread = env.state.db.get_delegation(&id).await.unwrap().unwrap().thread_id;
    let body = json!({"lead_kwant_id": env.b, "specialist_kwant_id": cody, "thread_id": thread, "title": "Nested post",
        "task": format!("Write it. {}", replies("The draft is ready HANGONCE:bsonest:2500."))});
    post(&env, "/api/delegations", body).await;
    let results = "finished the task you delegated (“Nested post”)";
    wait_for("the nested lead's results turn", || async { runs_with(results, "bsonest") == 1 }).await;
    busy_step(&env, &env.b, &send()).await;
    wait_for("every turn to end", || async { env.state.turns.active_turns().is_empty() }).await;
    let in_thread = messages(&env, &thread).await;
    let notes = with_meta(&in_thread, "browser_busy_stopped");
    assert_eq!(notes.len(), 1, "{in_thread:#?}");
    assert!(notes[0].text.contains(CHECK), "{}", notes[0].text);
    let waiting = env.state.db.list_waiting(None).await.unwrap();
    assert!(!waiting.iter().any(|i| i.kind.as_deref() == Some(STOPPED)), "the person isn't asked: {waiting:?}");
    assert!(env.state.db.list_parked().await.unwrap().is_empty());
    assert_eq!(runs_with(results, "bsonest"), 1, "it ran once");
}

// Guard, green before the change too

/// The reply only missed its link: kwant continues it once, as before.
#[tokio::test]
async fn a_reply_without_its_link_is_still_continued_after_a_harmless_busy_step() {
    let env = setup().await;
    let rx = env.state.event_sender.subscribe();
    reply_without_its_link(&env, "bsostill", harmless()).await;
    wait_for("its continuation", || async { runs_with(CONTINUATION, "bsostill") == 1 }).await;
    let end = ended_in(&env, rx, &env.a).await;
    assert_eq!(runs_with(CONTINUATION, "bsostill"), 1, "once");
    assert!(end.asks.is_empty() && end.parked.is_empty(), "{:?} {:?}", end.asks, end.parked);
}
