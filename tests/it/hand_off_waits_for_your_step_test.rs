//! hand-off-waits-for-your-step: a teammate asks the person for a step in the browser and its turn
//! ends. The hand-off went to review all the same, its lead sent it back until its tries were used
//! up, and every new run asked for the same step again: two cards, and the work done twice. It now
//! waits for the person, as it does for an answer.

use crate::common::*;
use crate::late_answer_fails_test::{answer, asked, runs_of, waits_for};
use crate::waiting_hand_off_keeps_its_place_test::*;
use axum::http::StatusCode;
use chrono::{Duration, Utc};
use kwnt::db::human_steps::{HumanStep, HumanStepPlace};
use kwnt::db::missions::Task;
use kwnt::db::threads::Delegation;
use kwnt::server::{create_router, delegation, missions::listener, AppState};
use kwnt::tools::ToolRunner;
use serde_json::json;
use std::time::Duration as Wait;

/// Mission Control follows the hand-offs, and no third bot looks at a result.
pub(crate) async fn board(env: &Env) {
    let (s, v) = call(&env.app, "POST", "/api/settings", Some(json!({"mission_board": true, "auditor": "off"}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    listener::spawn(env.state.clone(), tokio_util::sync::CancellationToken::new());
}

/// Nothing of `d` runs any more, nor any other turn, also not one that starts a moment later.
pub(crate) async fn settled(env: &Env, d: &Delegation) {
    for _ in 0..2 {
        wait_for("every turn to end", || async { !env.state.turns.has_job(&d.id) && env.state.turns.active_turns().is_empty() }).await;
        tokio::time::sleep(Wait::from_millis(700)).await;
    }
}

/// Bot A hands bot B the task `title`. B asks the person for the step `reason`, which outlasts its
/// turn: the hand-off ends as completed and A hears so.
async fn handed(env: &Env, title: &str, reason: &str) -> Delegation {
    env.state.human_steps.set_wait(Wait::from_millis(300));
    let step = call_tool_marker("request_human_step", json!({"kind": "other", "reason": reason, "url": "https://example.com/new"}));
    let task = format!("Do it in the browser. {step} REPLYTAG:notyet");
    let body = json!({"lead_kwant_id": env.a, "specialist_kwant_id": env.b, "kwant_id": env.a, "task": task, "title": title});
    let (s, d) = call(&env.app, "POST", "/api/delegations", Some(body)).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{d}");
    let told = format!("finished the task you delegated (“{title}”)");
    wait_for("the lead's turn", || async { !invocations_with(&told).is_empty() }).await;
    let d = stored(env, d["id"].as_str().unwrap()).await;
    settled(env, &d).await;
    assert_eq!(d.status, "completed");
    d
}

/// The one step open in `d`'s thread.
async fn open_step(env: &Env, d: &Delegation) -> HumanStep {
    let mut open = env.state.db.list_human_steps(Some("open"), Some(&d.thread_id), None).await.unwrap();
    assert_eq!(open.len(), 1, "one step is open: {open:?}");
    open.remove(0)
}

/// Bot `by` asks the person for a step in `thread`, or in its own chat, with no turn waiting on it.
async fn step_in(env: &Env, by: &str, thread: Option<&str>, kind: &str) -> String {
    let own_chat = thread.is_none().then(|| by.to_string());
    let place = HumanStepPlace { kwant_id: by.into(), thread_id: thread.map(Into::into), direct_kwant_id: own_chat, ..Default::default() };
    env.state.db.create_human_step_with_card(&place, kind, "Press Publish", None, None, "bot", |_| None).await.unwrap();
    let context = thread.unwrap_or(by);
    env.state.db.list_human_steps(Some("open"), Some(context), None).await.unwrap().remove(0).id
}

/// The person presses Done (`done`) or Skip (`decline`), which starts a new turn.
pub(crate) async fn press(env: &Env, step: &str, button: &str) {
    let (s, v) = call(&env.app, "POST", &format!("/api/human-steps/{step}/{button}"), None).await;
    assert_eq!((s, v["resumed"].as_str()), (StatusCode::OK, Some("new_turn")), "{v}");
}

/// How the closed step `id` reads, and that Done on its card does nothing any more.
async fn closed_with(env: &Env, id: &str) -> String {
    let s = env.state.db.get_human_step(id).await.unwrap().unwrap();
    assert_eq!(s.status, "cancelled");
    let (code, v) = call(&env.app, "POST", &format!("/api/human-steps/{id}/done"), None).await;
    assert_eq!(code, StatusCode::CONFLICT, "{v}");
    s.closed_reason.unwrap_or_default()
}

pub(crate) async fn card(env: &Env, d: &Delegation) -> Task {
    env.state.db.task_by_source("delegation", &d.id).await.unwrap().expect("a card on the board")
}

/// What Mission Control does by itself over a long time: it brings the cards up to date and asks
/// leads for the reviews that are due.
pub(crate) async fn time_passes(env: &Env, d: &Delegation) {
    for _ in 0..3 {
        listener::reconcile(&env.state).await;
        listener::sweep_unreviewed(&env.state, Wait::ZERO).await;
        settled(env, d).await;
    }
}

/// The turns that asked the lead to review `title`.
pub(crate) fn reviews(title: &str) -> usize {
    invocations_with("Review each one now").iter().filter(|p| p.contains(title)).count()
}

/// The turns bot B got from the person's Done or Skip on the step `reason`.
fn went_on(reason: &str) -> usize {
    invocations_with(&format!("Step: {reason}")).len()
}

/// The hand-off's card waits for the person: no review, no reminder and no try used up.
pub(crate) async fn waits_for_the_person(env: &Env, d: &Delegation) {
    time_passes(env, d).await;
    let card = card(env, d).await;
    assert_eq!((card.state.as_str(), card.attempts), ("needs_you", 0));
    assert_eq!(reviews(&d.title), 0, "nobody is asked to review it");
    let events = env.state.db.task_events(&card.id, 200).await.unwrap();
    assert!(events.iter().all(|e| e.to_state.as_deref() != Some("review")), "it was never in review");
}

/// The card is in review with the one result that holds `text`, and the lead is asked once.
pub(crate) async fn reviewed_once(env: &Env, d: &Delegation, text: &str) {
    wait_for("the card in review", || async { card(env, d).await.state == "review" }).await;
    wait_for("the lead's review", || async { reviews(&d.title) > 0 }).await;
    settled(env, d).await;
    assert_eq!(reviews(&d.title), 1);
    let results = env.state.db.list_evidence(&card(env, d).await.id).await.unwrap();
    let results: Vec<_> = results.into_iter().filter(|e| e.label == listener::RESULT_LABEL).map(|e| e.excerpt.unwrap_or_default()).collect();
    assert_eq!(results.len(), 1, "one result: {results:?}");
    assert!(results[0].contains(text), "{results:?}");
}

// --- Case 1: an upload that waits for the person's click ---

#[tokio::test]
async fn an_upload_that_waits_for_your_step_is_reviewed_once_after_done() {
    let env = setup().await;
    board(&env).await;
    let reason = "Press Upload for the lamp REPLYTAG:lampuploaded";
    let d = handed(&env, "Upload the lamp", reason).await;
    waits_for_the_person(&env, &d).await;

    press(&env, &open_step(&env, &d).await.id, "done").await;
    reviewed_once(&env, &d, "answer lampuploaded").await;
    assert_eq!(went_on(reason), 1, "the upload carries on once");
    assert_eq!(card(&env, &d).await.attempts, 0);
}

#[tokio::test]
async fn the_chat_and_the_lead_hear_that_a_step_waits() {
    let env = setup().await;
    let d = handed(&env, "Upload the vase", "Press Upload for the vase.").await;
    let who = bot(&env, &env.b).await.name;
    let line = format!(
        "{who} is waiting for you to do a step: “Press Upload for the vase”. Do it in the thread of “Upload the vase” and press Done or Skip there; \
         the result will come back here."
    );
    assert_eq!(messages(&env, &env.a).await.iter().filter(|m| m.text == line).count(), 1, "the chat says where to press");
    let heard = invocations_with("finished the task you delegated (“Upload the vase”)").remove(0);
    assert!(heard.contains("“Press Upload for the vase”, and its card is open"), "the lead knows what it waits for: {heard}");
    assert!(heard.contains("don't ask for the same step yourself"), "and doesn't ask for it too: {heard}");
    assert_eq!(open_step(&env, &d).await.status, "open");
}

/// The lead sends it back all the same: the new run asks for what it needs, so Done on the old card
/// must not start the upload a second time.
#[tokio::test]
async fn a_task_that_is_sent_back_closes_the_step_it_left() {
    let env = setup().await;
    let reason = "Press Upload for the clock";
    let d = handed(&env, "Upload the clock", reason).await;
    let step = open_step(&env, &d).await.id;
    assert!(delegation::send_back(&env.state, &d, "The clock isn't there").await);
    settled(&env, &d).await;
    assert_eq!(closed_with(&env, &step).await, "The task was sent back");
    assert_eq!(went_on(reason), 0, "closing it starts nothing");
    assert_eq!(stored(&env, &d.id).await.status, "completed");
    assert_eq!(invocations_with("The clock isn't there").iter().filter(|p| p.contains("sent it back")).count(), 1, "it ran again once");
}

// --- Case 2: an update whose step stays open while the lead gets impatient ---

#[tokio::test]
async fn an_update_isnt_failed_while_its_step_is_open_and_skip_brings_its_result() {
    let env = setup().await;
    board(&env).await;
    let reason = "Press Publish for the puzzle REPLYTAG:puzzleskipped";
    let d = handed(&env, "Update the puzzle", reason).await;
    waits_for_the_person(&env, &d).await;

    // Done on a step the lead asked for itself is not the hand-off's
    let own = step_in(&env, &env.a, None, "other").await;
    press(&env, &own, "done").await;
    waits_for_the_person(&env, &d).await;
    assert_eq!(went_on(reason), 0);

    press(&env, &open_step(&env, &d).await.id, "decline").await;
    reviewed_once(&env, &d, "answer puzzleskipped").await;
    assert_eq!(went_on(reason), 1);
}

#[tokio::test]
async fn cancelling_the_card_closes_the_step_and_starts_nothing() {
    let env = setup().await;
    board(&env).await;
    let reason = "Press Publish for the kite";
    let d = handed(&env, "Update the kite", reason).await;
    let next = waits_for(&env, &d.id, "Tell the players YSKITENEXT", "Kite news").await;
    let step = open_step(&env, &d).await.id;

    let (s, v) = call(&env.app, "POST", &format!("/api/tasks/{}/cancel", card(&env, &d).await.id), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let is_open = || async { env.state.db.get_human_step(&step).await.unwrap().unwrap().status == "open" };
    wait_for("the step to close", || async { !is_open().await }).await;
    settled(&env, &d).await;
    assert_eq!(closed_with(&env, &step).await, "The task was cancelled");
    assert_eq!(stored(&env, &next).await.status, "cancelled", "what waited for it is stopped too");
    assert_eq!((went_on(reason), runs_of("YSKITENEXT").len()), (0, 0), "nothing starts");
}

// --- The same for a question ---

#[tokio::test]
async fn an_open_question_gets_no_review_until_it_is_answered() {
    let env = setup().await;
    board(&env).await;
    let d = asked(&env, "ysregion", "Pick the region").await;
    waits_for_the_person(&env, &d).await;
    answer(&env, &d, "eu REPLYTAG:ysregiondone").await;
    reviewed_once(&env, &d, "answer ysregiondone").await;
}

// --- What waits behind the hand-off ---

/// Over a restart too, and however long nobody presses anything.
#[tokio::test]
async fn a_task_behind_the_step_waits_over_a_restart_and_starts_with_the_result() {
    let env = setup().await;
    let d = handed(&env, "Upload the lantern", "Press Upload for the lantern REPLYTAG:lanternup").await;
    let next = waits_for(&env, &d.id, "Write the news YSLANTERNNEXT", "Lantern news").await;

    let tools = ToolRunner::new(env.tmp.path().join("data/workspace"));
    let restarted = AppState::new(env.state.config.clone(), env.state.db.clone(), tools, env.state.broker.clone(), env.state.router.clone());
    delegation::interrupt_open(&restarted).await;
    for half in 0..=120 {
        delegation::follow_ups(&restarted, Utc::now() + Duration::seconds(half * 30)).await;
    }
    assert_eq!(stored(&env, &next).await.status, "queued", "an hour later it still waits");
    assert_eq!(runs_of("YSLANTERNNEXT").len(), 0);

    let (s, v) = call(&create_router(restarted), "POST", &format!("/api/human-steps/{}/done", open_step(&env, &d).await.id), None).await;
    assert_eq!((s, v["resumed"].as_str()), (StatusCode::OK, Some("new_turn")), "{v}");
    completed(&env, &stored(&env, &next).await).await;
    let runs = runs_of("YSLANTERNNEXT");
    assert_eq!(runs.len(), 1, "it starts once: {runs:?}");
    assert!(runs[0].contains("answer lanternup"), "with the result after Done: {}", runs[0]);
}

/// As behind a question: the lead's newer task for that teammate brings a result first.
#[tokio::test]
async fn a_task_behind_the_step_starts_with_a_newer_result_of_that_teammate() {
    let env = setup().await;
    let (first, second) = ended_with_one_waiting(&env, "Ysnewer", Some("The old draft.")).await;
    step_in(&env, &env.b, Some(&first.thread_id), "other").await;
    let newer = delegation::start(&env.state, request(&env, "Ysnewer again", "Do it anew REPLYTAG:ysnewdraft").await).await.unwrap();
    completed(&env, &newer).await;
    ran_with(&env, &second, "answer ysnewdraft").await;
    assert!(only_run("Ysnewer second").contains("The old draft."), "and with the earlier one");
}

/// `d` still waits for `newer` and hasn't run.
async fn still_behind(env: &Env, d: &Delegation, newer: &Delegation, when: &str) {
    let now = stored(env, &d.id).await;
    assert_eq!((now.status.as_str(), now.after_delegation_id.as_ref()), ("queued", Some(&newer.id)), "{when}");
    assert_eq!(invocations_with(&format!("Task: {}\n", d.title)).len(), 0, "{when}: it hasn't run");
}

/// The newer task asks for a step of its own while the earlier one's is still open. What waited follows
/// the newer one and waits for that step: neither the newer task's end nor Done on the old step starts it.
#[tokio::test]
async fn a_task_that_follows_a_newer_one_waits_for_the_step_that_one_asks_for() {
    let env = setup().await;
    let (first, second) = ended_with_one_waiting(&env, "Ysboth", Some("The old draft.")).await;
    let old = step_in(&env, &env.b, Some(&first.thread_id), "other").await;
    env.state.human_steps.set_wait(Wait::from_millis(300));
    let ask = json!({"kind": "other", "reason": "Upload the new draft REPLYTAG:ysbothup", "url": "https://example.com/new"});
    let task = format!("Do it anew. {} REPLYTAG:ysbothnotyet", call_tool_marker("request_human_step", ask));
    let newer = delegation::start(&env.state, request(&env, "Ysboth again", &task).await).await.unwrap();
    still_behind(&env, &second, &newer, "it follows the newer task").await;

    completed(&env, &newer).await;
    settled(&env, &newer).await;
    let step = open_step(&env, &newer).await.id;
    still_behind(&env, &second, &newer, "the newer task ended, its step is open").await;
    press(&env, &old, "done").await;
    settled(&env, &first).await;
    let now = Utc::now();
    for half in 0..=10 {
        delegation::follow_ups(&env.state, now + Duration::seconds(half * 30)).await;
    }
    still_behind(&env, &second, &newer, "the old step is done, the newer one is open").await;

    press(&env, &step, "done").await;
    ran_with(&env, &second, "answer ysbothup").await;
    settled(&env, &second).await;
    assert!(only_run("Ysboth second").contains("The old draft."), "with the earlier result too");
    let task = stored(&env, &second.id).await.task;
    assert!(!task.contains("answer ysbothnotyet"), "and without the one from before the step: {task}");
}

// --- A step nobody has to act on any more holds nothing ---

/// Closed without a turn: its page was gone, or its time was up. The result the hand-off has counts.
#[tokio::test]
async fn a_step_that_closes_by_itself_lets_the_review_come() {
    let env = setup().await;
    board(&env).await;
    let d = handed(&env, "Upload the mirror", "Press Upload for the mirror").await;
    waits_for_the_person(&env, &d).await;
    assert!(env.state.db.close_human_step(&open_step(&env, &d).await.id, "resolved_auto").await.unwrap());
    listener::reconcile(&env.state).await;
    listener::sweep_unreviewed(&env.state, Wait::ZERO).await;
    reviewed_once(&env, &d, "answer notyet").await;
}

/// Nothing closes a CAPTCHA step whose time ran out while kwant was off.
#[tokio::test]
async fn a_captcha_holds_a_task_only_while_it_can_be_solved() {
    let env = setup().await;
    let (first, second) = ended_with_one_waiting(&env, "Yscaptcha", Some("The list is ready.")).await;
    let step = step_in(&env, &env.b, Some(&first.thread_id), "captcha").await;
    let now = Utc::now();
    for half in 0..=10 {
        delegation::follow_ups(&env.state, now + Duration::seconds(half * 30)).await;
    }
    assert_eq!(stored(&env, &second.id).await.status, "queued", "the person can still solve it");

    let long_ago = (now - Duration::days(2)).to_rfc3339();
    run_sql(&env, &format!("UPDATE human_steps SET created_at = '{long_ago}' WHERE id = '{step}'")).await;
    for half in 20..=30 {
        delegation::follow_ups(&env.state, now + Duration::seconds(half * 30)).await;
    }
    ran_with(&env, &second, "The list is ready.").await;
}

/// Guard, green before the change too: a hand-off that asks for nothing goes to review at once.
#[tokio::test]
async fn a_hand_off_without_a_step_is_reviewed_at_once() {
    let env = setup().await;
    board(&env).await;
    let body = json!({"lead_kwant_id": env.a, "specialist_kwant_id": env.b, "kwant_id": env.a, "task": "Count them REPLYTAG:ysplain", "title": "Count the chairs"});
    let (s, d) = call(&env.app, "POST", "/api/delegations", Some(body)).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{d}");
    let d = stored(&env, d["id"].as_str().unwrap()).await;
    wait_for("the card", || async { env.state.db.task_by_source("delegation", &d.id).await.unwrap().is_some() }).await;
    reviewed_once(&env, &d, "answer ysplain").await;
}
