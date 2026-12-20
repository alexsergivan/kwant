//! Hand-off cards don't pile up in Review (Oleks, 2026-10-29: "many tasks in review column, who
//! is going to check them??"). A finished hand-off's result is evidence on its card, the lead's
//! results turn names the card and how to review it, and only the lead's review counts: a pass
//! verifies the card, a fail sends the work back to the teammate with the note, on the same card.
//! Every card in Review gets a lead review turn, or isn't put there: a lead that doesn't review is
//! reminded once, a card the batch turn missed (blocked at the time, or a restart) gets its own
//! turn, and a one-way hand-off is closed. A fake claude CLI on PATH answers every turn with
//! "done" (so a lead never calls task_review). Its own test binary: it changes PATH.

#[path = "common/exe.rs"]
mod exe;

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{missions::Task, Database},
    router::LayaRouter,
    server::{continuity::SelfScope, create_router, missions, AppState},
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tower::ServiceExt;

const FAKE_CLAUDE: &str = r#"#!/bin/sh
case "$1" in
  auth) echo '{"loggedIn":true}'; exit 0 ;;
esac
for a; do last="$a"; done
printf '%s' "$last" > "$KWNT_TEST_PROMPTS/$$-$(date +%s%N)"
out=done
case "$last" in
  *"[Decide first]"*) out="I'd pick B." ;;
  *HOLDMARK*"Review each one now"*) out='The count looks right.\n\nTwo decisions for you:\n1. A, B or C?\n2. FM monogram or plain?' ;;
  *ONEREPLYMARK*"Review each one now"*) out='Pass ONEREVIEW: the invoices are sorted.' ;;
  *"finished the task you delegated"*ONEREPLYMARK*) out='ONERESULTS: the invoices are sorted, next I file them.' ;;
  *VERDICTPASS*"Review each one now"*) out='I passed the hardware lookup VERDICTPASS. PR #36 is merged on main, and the docs list GPU memory. I still need to know which GPU you have.' ;;
  *VERDICTFAIL*"Review each one now"*) out='I sent the hardware lookup back VERDICTFAIL: it lists no GPU memory. PR #36 is merged, and the rest is fine.' ;;
  *RESULTSFAIL*"Review each one now"*) out='I passed the hardware lookup RESULTSFAIL. PR #36 is merged, and the docs list GPU memory.' ;;
  *"finished the task you delegated"*RESULTSFAIL*) out='' ;;
  *MISSEDPASS*"Review each one now"*) out='I passed the key rotation MISSEDPASS. Both keys are new, and the old ones are revoked.' ;;
  *"finished the task you delegated"*VERDICT*) out='VERDICTSUMMARY: the lookup is in. Which GPU do you have?' ;;
esac
# review-verdict-on-card: a review turn waits for REVIEWWAIT:<file>, so the test can make the lead's
# task_review call while the turn runs, as a real lead does before its reply. The brief (with the
# marker) comes before "Review each one now" in the review prompt (delegation.rs review_turn_as)
case "$last" in
  *REVIEWWAIT:*"Review each one now"*)
    hold=$(printf '%s\n' "$last" | sed -n 's/.*REVIEWWAIT:\([^ ]*\).*/\1/p' | head -n 1)
    i=0
    while [ ! -f "$hold" ] && [ $i -lt 600 ]; do sleep 0.1; i=$((i+1)); done ;;
esac
# #1480: the model provider answers a teammate's hand-off turn with a 400 (Claude flags is_error)
case "$last" in
  *"delegated this task to you"*PROVIDER400*)
    printf '%s\n' '{"type":"result","subtype":"success","is_error":true,"num_turns":2,"result":"API Error: 400 invalid_request_error: messages.1: tool_use ids must be unique"}'
    exit 0 ;;
esac
release=$(printf '%s\n' "$last" | sed -n 's/.*LONGTASK:\([^ ]*\).*/\1/p' | head -n 1)
if [ -n "$release" ]; then
  i=0
  while [ ! -f "$release" ] && [ $i -lt 600 ]; do sleep 0.1; i=$((i+1)); done
fi
printf '%s\n' "{\"type\":\"result\",\"is_error\":false,\"num_turns\":1,\"result\":\"$out\"}"
"#;

fn prompts_dir() -> &'static PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let root = tempfile::tempdir().unwrap().keep();
        let bin = root.join("bin");
        let prompts = root.join("prompts");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&prompts).unwrap();
        let fake = bin.join("claude");
        exe::write_executable(&fake, FAKE_CLAUDE);
        std::env::set_var("KWNT_TEST_PROMPTS", &prompts);
        std::env::set_var("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()));
        prompts
    })
}

/// Prompts the fake CLI got that contain every one of `markers`.
fn prompts_with(markers: &[&str]) -> Vec<String> {
    std::fs::read_dir(prompts_dir())
        .unwrap()
        .filter_map(|e| std::fs::read_to_string(e.unwrap().path()).ok())
        .filter(|p| markers.iter().all(|m| p.contains(m)))
        .collect()
}

async fn call(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let req = Request::builder().method(method).uri(uri).header("content-type", "application/json");
    let body = body.map(|v| Body::from(v.to_string())).unwrap_or_else(Body::empty);
    let resp = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let s = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (s, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}


struct Env {
    app: Router,
    state: AppState,
    lead: String,
    specialist: String,
    other: String,
}

async fn setup() -> Env {
    prompts_dir();
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let db = Database::init(&data).await.unwrap();
    // These chains predate keep-going turns; a stalled lead isn't nudged here.
    db.set_setting("keep_going_turns", "0").await.unwrap();
    // Laya is unreachable: turns use the kwant's preferred model, the fake claude
    let config = Config {
        data_dir: data.clone(),
        laya_url: "http://127.0.0.1:9".into(),
        browser_cdp_url: Some("http://127.0.0.1:9".into()),
        ..Config::default()
    };
    let state = AppState::new(
        config.clone(),
        db,
        ToolRunner::new(data.join("workspace")),
        PermissionBroker::new(),
        LayaRouter::new(config.laya_url.clone()),
    );
    let app = create_router(state.clone());
    let (_, kwants) = call(&app, "GET", "/api/kwants", None).await;
    let mut ids = Vec::new();
    for k in kwants.as_array().unwrap().iter().take(3) {
        let id = k["id"].as_str().unwrap().to_string();
        let mut body = k.clone();
        body.as_object_mut()
            .unwrap()
            .retain(|key, _| ["name", "title", "persona_prompt", "soul", "avatar_sprite"].contains(&key.as_str()));
        body["preferred_model"] = json!("claude");
        let (s, v) = call(&app, "PUT", &format!("/api/kwants/{id}"), Some(body)).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        ids.push(id);
    }
    // The lead's review is what these tests cover; the Swarm Auditor (on by default) holds review during an audit
    let (s, v) = call(&app, "POST", "/api/settings", Some(json!({"mission_board": true, "auditor": "off"}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    // The board follows hand-offs on the event bus, as the scheduler starts it in kwnt
    missions::listener::spawn(state.clone(), tokio_util::sync::CancellationToken::new());
    std::mem::forget(tmp);
    Env { app, state, lead: ids[0].clone(), specialist: ids[1].clone(), other: ids[2].clone() }
}

async fn wait_for<F, Fut>(what: &str, mut check: F)
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    for _ in 0..300 {
        if check().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("timed out waiting for {what}");
}

/// A hand-off from the lead to the specialist that reports back to the lead.
async fn delegate(env: &Env, task: &str, title: &str) -> Value {
    let body = json!({"lead_kwant_id": env.lead, "specialist_kwant_id": env.specialist, "task": task, "title": title, "kwant_id": env.lead});
    let (s, d) = call(&env.app, "POST", "/api/delegations", Some(body)).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{d}");
    d
}


async fn status_of(env: &Env, id: &str) -> String {
    env.state.db.get_delegation(id).await.unwrap().map(|d| d.status).unwrap_or_default()
}

async fn card(env: &Env, delegation_id: &str) -> Option<Task> {
    env.state.db.task_by_source("delegation", delegation_id).await.unwrap()
}

async fn card_state(env: &Env, delegation_id: &str) -> String {
    card(env, delegation_id).await.map(|t| t.state).unwrap_or_default()
}

fn id(v: &Value) -> String {
    v["id"].as_str().unwrap().to_string()
}

/// Moves of the task, as "from>to".
async fn moves(env: &Env, task_id: &str) -> Vec<String> {
    let events = env.state.db.task_events(task_id, 200).await.unwrap();
    events.iter().filter_map(|e| Some(format!("{}>{}", e.from_state.as_deref()?, e.to_state.as_deref()?))).collect()
}


async fn review(env: &Env, by: &str, task_id: &str, verdict: &str, evidence: &[String], note: &str) -> (Value, bool) {
    let bot = env.state.db.get_kwant(by).await.unwrap().unwrap();
    let scope = SelfScope { kwant_id: bot.id.clone(), kwant_name: bot.name.clone(), ..Default::default() };
    let args = json!({"task_id": task_id, "verdict": verdict, "evidence_ids": evidence, "note": note});
    let (text, is_error) = missions::tools::call(&env.state, &scope, "task_review", &args).await;
    (serde_json::from_str(&text).unwrap_or(Value::String(text)), is_error)
}

/// A finished hand-off waiting in review, with its result attached: (delegation id, card).
async fn finished(env: &Env, task: &str, title: &str) -> (String, Task) {
    let d = delegate(env, task, title).await;
    let did = id(&d);
    wait_for("the card to reach review", || async { card_state(env, &did).await == "review" }).await;
    (did.clone(), card(env, &did).await.unwrap())
}

async fn result_evidence(env: &Env, task_id: &str) -> Vec<String> {
    let ev = env.state.db.list_evidence(task_id).await.unwrap();
    ev.iter().filter(|e| e.label == missions::listener::RESULT_LABEL).map(|e| e.id.clone()).collect()
}

/// The lead is told which card to review and how; its pass verifies the card.
#[tokio::test]
async fn the_lead_reviews_a_finished_hand_off_and_a_pass_verifies_it() {
    let env = setup().await;
    let (did, task) = finished(&env, "Check the parser PASSMARK", "Parser check").await;
    let ev = result_evidence(&env, &task.id).await;
    assert_eq!(ev.len(), 1, "the result is attached once");
    wait_for("the lead's results turn", || async { !prompts_with(&["finished the task you delegated", "Parser check"]).is_empty() }).await;
    // B1: the review is asked in its own fresh-eyes turn, with the brief and the result
    wait_for("the lead's review turn", || async { !prompts_with(&[FRESH, "Parser check"]).is_empty() }).await;
    let lead_prompt = prompts_with(&[FRESH, "Parser check"]).remove(0);
    assert!(lead_prompt.contains(&task.id) && lead_prompt.contains("task_review") && lead_prompt.contains(&ev[0]), "{lead_prompt}");
    assert!(lead_prompt.contains("Check the parser PASSMARK"), "the brief: {lead_prompt}");

    let card_json = missions::task_json(&env.state, &task).await;
    assert_eq!(card_json["reviewer"]["kwant_id"], json!(env.lead), "the card names its reviewer");

    // The review is made in the fresh-eyes turn (the fake CLI can't call tools, so the test
    // makes the call as that turn): it is labelled "Checked with fresh eyes"
    let bot = env.state.db.get_kwant(&env.lead).await.unwrap().unwrap();
    let scope = SelfScope { kwant_id: bot.id.clone(), kwant_name: bot.name.clone(), turn_id: Some("fe-review-turn".into()), ..Default::default() };
    let args = json!({"task_id": task.id, "verdict": "pass", "evidence_ids": ev, "note": "Parser handles the new format"});
    let (out, err) = {
        let _fresh = kwnt::server::fresh_eyes::Guard::new("fe-review-turn");
        missions::tools::call(&env.state, &scope, "task_review", &args).await
    };
    assert!(!err, "{out}");
    assert_eq!(card_state(&env, &did).await, "verified");
    let checks = env.state.db.list_checks(&task.id).await.unwrap();
    let peer = checks.iter().find(|c| c.kind == "peer_review").expect("the review is a check");
    let label = &peer.spec_value()["fresh_eyes"];
    assert_eq!(label["checked"], true, "{label}");
    assert_eq!(label["saw"], json!(["brief", "result"]));
    assert_eq!((label["spec_source"].as_str(), label["reviewer_kwant_id"].as_str()), (Some("brief"), Some(env.lead.as_str())));
}

/// A review made outside a fresh-eyes turn (a teammate on the board) never says it was.
#[tokio::test]
async fn a_review_outside_a_fresh_eyes_turn_is_not_labelled_fresh() {
    let env = setup().await;
    let (_, task) = finished(&env, "Check the lexer NOTFRESHMARK", "Lexer check").await;
    let ev = result_evidence(&env, &task.id).await;
    let (out, err) = review(&env, &env.lead, &task.id, "pass", &ev, "Lexer handles the new format").await;
    assert!(!err, "{out}");
    let checks = env.state.db.list_checks(&task.id).await.unwrap();
    let label = checks.iter().find(|c| c.kind == "peer_review").unwrap().spec_value()["fresh_eyes"].clone();
    assert_eq!((label["checked"].as_bool(), label["spec_source"].as_str()), (Some(false), Some("none")), "{label}");
}

/// A fail goes back to Ready with the lead's note and on to the teammate in the hand-off's own
/// thread; the fixed result comes back to review on the same card, for the lead to review again.
#[tokio::test]
async fn a_failed_review_sends_the_work_back_to_the_teammate_with_the_reason() {
    let env = setup().await;
    let (did, task) = finished(&env, "Write the backend fix FAILMARK", "Backend fix").await;
    let ev = result_evidence(&env, &task.id).await;
    let first = ev.clone();
    let note = "The retry path has no test NOTEMARK";
    let (out, err) = review(&env, &env.lead, &task.id, "fail", &ev, note).await;
    assert!(!err, "{out}");

    let m = moves(&env, &task.id).await;
    assert!(m.iter().any(|x| x == "review>ready"), "{m:?}");
    let events = env.state.db.task_events(&task.id, 200).await.unwrap();
    let back = events.iter().find(|e| e.from_state.as_deref() == Some("review") && e.to_state.as_deref() == Some("ready")).unwrap();
    assert!(back.detail.contains("peer_review"), "the move gives its reason: {}", back.detail);

    wait_for("the teammate's fix turn", || async { !prompts_with(&["sent it back", "NOTEMARK", "FAILMARK"]).is_empty() }).await;
    wait_for("the fixed result back in review", || async {
        moves(&env, &task.id).await.iter().filter(|x| *x == "working>review").count() == 2 && card_state(&env, &did).await == "review"
    })
    .await;
    assert_eq!(status_of(&env, &did).await, "completed");
    let ev = result_evidence(&env, &task.id).await;
    assert_eq!(ev.len(), 2, "the new result is attached too");
    wait_for("the lead's second results turn", || async { !prompts_with(&["after it was sent back", "Backend fix"]).is_empty() }).await;
    // The fixed result is reviewed in its own fresh-eyes turn, not in the results turn (B1)
    let fixed = ev.iter().find(|e| !first.contains(e)).unwrap().clone();
    wait_for("the lead's review of the fix", || async { !prompts_with(&[FRESH, "Backend fix", "task_review", &fixed]).is_empty() }).await;
    assert!(
        prompts_with(&["after it was sent back", "Backend fix"]).iter().all(|p| !p.contains("task_review with task_id")),
        "the results turn, which has the chat, doesn't ask for the review"
    );

    let space = env.state.db.space_of_kwant(&env.lead).await.unwrap().unwrap();
    let cards = env.state.db.list_tasks(&space, None, None, Some("delegation"), 200).await.unwrap();
    assert_eq!(cards.iter().filter(|t| t.source_id.as_deref() == Some(did.as_str())).count(), 1, "one hand-off, one card");
}

/// The teammate who did the work can't approve it, and neither can a bystander: only the lead.
#[tokio::test]
async fn only_the_lead_reviews_a_hand_off_card() {
    let env = setup().await;
    let (did, task) = finished(&env, "Draft the release notes OWNERMARK", "Release notes").await;
    let ev = result_evidence(&env, &task.id).await;
    let (out, err) = review(&env, &env.specialist, &task.id, "pass", &ev, "looks good to me").await;
    assert!(err, "the owner's own review is refused: {out}");
    let (out, err) = review(&env, &env.other, &task.id, "pass", &ev, "fine").await;
    assert!(err && out.to_string().contains("who handed this task out"), "{out}");
    assert_eq!(card_state(&env, &did).await, "review");
    assert!(env.state.db.list_checks(&task.id).await.unwrap().is_empty(), "no review was recorded");
}

/// Prompts that asked the lead to review card `task_id` (results turn, review turn or reminder).
/// The opening of a fresh-eyes review's instructions (B1).
const FRESH: &str = "You see only each brief and its result here";

/// B1: the lead reviews a hand-off in a turn that sees the brief and the result, never the chat
/// the hand-off came from: the results turn carries the lead's chat, the review turn doesn't.
#[tokio::test]
async fn the_lead_reviews_with_fresh_eyes_never_the_chat() {
    let env = setup().await;
    let (s, v) = call(&env.app, "POST", "/api/chat/send", Some(json!({"kwant_id": env.lead, "sender_id": "user",
        "prompt": "Our secret plan is LEADCHATMARK, keep it between us"}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    wait_for("the lead's chat turn", || async { !prompts_with(&["LEADCHATMARK"]).is_empty() }).await;
    let (_, task) = finished(&env, "Count the widgets FRESHBRIEF", "Widget count").await;
    wait_for("the lead's review turn", || async { !prompts_with(&[FRESH, "Widget count"]).is_empty() }).await;
    // The fake lead never calls task_review, yet no reminder follows straight after (0.9.59): it
    // comes from the sweep after its grace time (see the reminder tests below)
    settle().await;
    let fresh = prompts_with(&[FRESH, "Widget count"]);
    let (reminders, reviews): (Vec<_>, Vec<_>) = fresh.iter().partition(|p| p.contains("Reminder: the result on"));
    assert_eq!(reviews.len(), 1, "one review turn: {fresh:?}");
    assert!(reminders.is_empty(), "no reminder straight after the review turn: {fresh:?}");
    let review = reviews[0];
    assert!(review.contains("Count the widgets FRESHBRIEF"), "the brief: {review}");
    assert!(review.contains(&task.id) && review.contains("done"), "the card and the result: {review}");
    for p in &fresh {
        assert!(!p.contains("LEADCHATMARK"), "a review turn never gets the lead's chat: {p}");
        assert!(!p.contains("finished the task you delegated"), "nor the results turn: {p}");
    }
}

/// B1 through Decide-first (Ada's review of #456, must-fix 1): a review reply that ends by asking
/// the person to pick is never held, so no consult turn and no follow-up lead turn (which see the
/// whole chat and every tool) ever runs for it.
#[tokio::test]
async fn a_review_that_asks_to_pick_never_goes_to_the_hidden_round() {
    let env = setup().await;
    let (s, v) = call(&env.app, "POST", "/api/settings", Some(json!({"decide_first": true}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (s, v) = call(&env.app, "POST", "/api/chat/send", Some(json!({"kwant_id": env.lead, "sender_id": "user",
        "prompt": "Keep HOLDCHATMARK between us"}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    wait_for("the lead's chat turn", || async { !prompts_with(&["HOLDCHATMARK"]).is_empty() }).await;
    finished(&env, "Count the gadgets HOLDMARK", "Gadget count").await;
    wait_for("the lead's review turn", || async { !prompts_with(&[FRESH, "Gadget count"]).is_empty() }).await;
    settle().await;
    // The review did answer with a choice (the fake's reply), and nothing held it
    let decide = prompts_with(&["[Decide first]", "The count looks right"]);
    assert!(decide.is_empty(), "no hidden round for a review: {decide:?}");
}

fn review_asks_for(task_id: &str) -> usize {
    prompts_with(&[&format!("task_id \"{task_id}\"")]).len()
}

async fn asks_logged(env: &Env, task_id: &str) -> usize {
    missions::listener::review_asks(&env.state, task_id).await.0
}

/// Lets background turns that would wrongly start show up before a test counts prompts.
async fn settle() {
    tokio::time::sleep(Duration::from_millis(1500)).await;
}

/// The lead was asked once about card `task_id` (its review turn) and that turn is over, so the
/// sweep may remind it.
async fn asked_once(env: &Env, delegation_id: &str, task_id: &str) {
    wait_for("the review turn's ask", || async { asks_logged(env, task_id).await == 1 }).await;
    wait_for("the review turn to end", || async {
        !env.state.turns.has_job(delegation_id) && !env.state.turns.has_job(&format!("review:{delegation_id}"))
    })
    .await;
}

/// The lead's turn ends (outcome, reply, quiet), as the notifier hears them, from now on.
fn lead_turn_ends(env: &Env) -> Arc<Mutex<Vec<(String, String, bool)>>> {
    use kwnt::drivers::events::RuntimeEvent;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut rx = env.state.event_sender.subscribe();
    let (lead, out) = (env.lead.clone(), seen.clone());
    tokio::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(e) => {
                    if let RuntimeEvent::TurnEnded { kwant_id, outcome, quiet, reply, .. } = e.unscoped() {
                        if *kwant_id == lead {
                            let reply = reply.as_deref().unwrap_or("").to_string();
                            out.lock().unwrap().push((outcome.clone(), reply, *quiet));
                        }
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => panic!("missed {n} events"),
                Err(_) => return,
            }
        }
    });
    seen
}

/// 0.9.59 (Mira's team-job walk: the lead posted the same reply three times in a second, with
/// three "Assistant replied" pushes, after every result): one result gives one results reply that
/// pushes, one review line that is saved to the chat but pushes nothing, and no reminder in the
/// same second. The one reminder comes from the sweep, once the grace time passed, and is quiet too.
#[tokio::test]
async fn one_result_gets_one_lead_reply_one_push_and_a_late_reminder() {
    let env = setup().await;
    let ends = lead_turn_ends(&env);
    let (did, task) = finished(&env, "Sort the invoices", "Invoice sort ONEREPLYMARK").await;
    asked_once(&env, &did, &task.id).await;
    wait_for("the review turn's end", || async { ends.lock().unwrap().iter().any(|(_, r, _)| r.contains("ONEREVIEW")) }).await;
    settle().await;

    let seen = ends.lock().unwrap().clone();
    let results: Vec<_> = seen.iter().filter(|(o, r, _)| o == "completed" && r.contains("ONERESULTS")).collect();
    let reviews: Vec<_> = seen.iter().filter(|(o, r, _)| o == "completed" && r.contains("ONEREVIEW")).collect();
    assert_eq!(results.len(), 1, "one results reply: {seen:?}");
    assert!(!results[0].2, "the results reply notifies: {seen:?}");
    assert_eq!(reviews.len(), 1, "one review line, and no reminder in the same second: {seen:?}");
    assert!(reviews[0].2, "the review line sends no push: {seen:?}");
    let pushes = seen.iter().filter(|(o, _, q)| (o == "completed" || o == "failed") && !q).count();
    assert_eq!(pushes, 1, "one push for one result: {seen:?}");
    assert!(prompts_with(&["Reminder:", "ONEREPLYMARK"]).is_empty(), "no reminder yet");
    assert_eq!(asks_logged(&env, &task.id).await, 1);
    // The review line is still saved to the lead's chat
    let chat = env.state.db.list_messages(&env.lead, 50).await.unwrap();
    assert!(chat.iter().any(|m| m.text.contains("ONEREVIEW")), "the review line is in the chat");
    assert_eq!(chat.iter().filter(|m| m.text.contains("ONERESULTS")).count(), 1, "the results reply is posted once");

    // Within the grace time the sweep doesn't remind
    missions::listener::sweep_unreviewed(&env.state, missions::listener::REVIEW_GRACE).await;
    settle().await;
    assert!(prompts_with(&["Reminder:", "ONEREPLYMARK"]).is_empty(), "no reminder within {:?}", missions::listener::REVIEW_GRACE);
    // Past it, the one reminder, which pushes nothing either
    missions::listener::sweep_unreviewed(&env.state, Duration::ZERO).await;
    wait_for("the reminder", || async { asks_logged(&env, &task.id).await == 2 }).await;
    wait_for("the reminder's end", || async { ends.lock().unwrap().iter().filter(|(_, r, _)| r.contains("ONEREVIEW")).count() == 2 }).await;
    settle().await;
    let seen = ends.lock().unwrap().clone();
    assert_eq!(prompts_with(&["Reminder:", "ONEREPLYMARK"]).len(), 1, "one reminder");
    assert_eq!(seen.iter().filter(|(o, _, q)| (o == "completed" || o == "failed") && !q).count(), 1, "still one push: {seen:?}");
}

/// The results turn asks the lead to review; a lead that doesn't gets exactly one reminder,
/// then the card waits, named for its reviewer, and a sweep doesn't ask again.
#[tokio::test]
async fn a_lead_that_doesnt_review_is_reminded_once_and_then_the_card_waits() {
    let env = setup().await;
    let (did, task) = finished(&env, "Tidy the logs REMINDMARK", "Log tidy").await;
    asked_once(&env, &did, &task.id).await;
    settle().await;
    assert!(prompts_with(&["Reminder:", "Log tidy"]).is_empty(), "no reminder straight after the review turn");
    // The reminder comes from the sweep, past the grace time
    missions::listener::sweep_unreviewed(&env.state, missions::listener::REVIEW_GRACE).await;
    settle().await;
    assert_eq!(asks_logged(&env, &task.id).await, 1, "not within the grace time");
    missions::listener::sweep_unreviewed(&env.state, Duration::ZERO).await;
    wait_for("the reminder", || async { !prompts_with(&["Reminder:", "Log tidy", &task.id]).is_empty() }).await;
    wait_for("both asks logged", || async { asks_logged(&env, &task.id).await == 2 }).await;
    settle().await;
    missions::listener::sweep_unreviewed(&env.state, Duration::ZERO).await;
    settle().await;
    assert_eq!(review_asks_for(&task.id), 2, "the results turn and one reminder, nothing more");
    assert_eq!(asks_logged(&env, &task.id).await, 2);
    assert_eq!(card_state(&env, &did).await, "review");
    let t = card(&env, &did).await.unwrap();
    let lead_name = env.state.db.get_kwant(&env.lead).await.unwrap().unwrap().name;
    assert_eq!(missions::task_json(&env.state, &t).await["reviewer"]["name"], json!(lead_name));
}

/// A hand-off that doesn't report back to its lead is a one-way notice: nobody is resumed with
/// its result, so its card is closed with a note instead of waiting in Review.
#[tokio::test]
async fn a_one_way_hand_off_is_closed_instead_of_left_in_review() {
    let env = setup().await;
    let body = json!({"lead_kwant_id": env.lead, "specialist_kwant_id": env.specialist, "task": "FYI the deploy moved NOTICEMARK",
        "title": "Deploy notice", "kwant_id": env.lead, "continue_lead": false});
    let (s, d) = call(&env.app, "POST", "/api/delegations", Some(body)).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{d}");
    let did = id(&d);
    wait_for("the card to close", || async { card_state(&env, &did).await == "cancelled" }).await;
    let t = card(&env, &did).await.unwrap();
    assert!(!moves(&env, &t.id).await.iter().any(|m| m.ends_with(">review")), "it never went to review");
    let events = env.state.db.task_events(&t.id, 200).await.unwrap();
    assert!(events.iter().any(|e| e.detail.contains("Notice, no review needed")), "the close says why");
    assert_eq!(missions::task_json(&env.state, &t).await["closed_note"], json!("Notice, no review needed"), "it reads as Closed");
    settle().await;
    assert_eq!(review_asks_for(&t.id), 0, "nobody is asked to review a notice");
}

/// The hand-off finished while its card was blocked, so the lead's results turn didn't see the
/// card. When the person unblocks it, it goes to Review and the lead gets a review turn for it.
#[tokio::test]
async fn a_card_unblocked_after_its_hand_off_finished_gets_a_review_turn() {
    let env = setup().await;
    let release = tempfile::tempdir().unwrap().keep().join("go");
    let d = delegate(&env, &format!("Long job BLOCKMARK LONGTASK:{} ", release.display()), "Long job").await;
    let did = id(&d);
    wait_for("the card to be worked on", || async { card_state(&env, &did).await == "working" }).await;
    let t = card(&env, &did).await.unwrap();
    let (s, v) = call(&env.app, "POST", &format!("/api/tasks/{}/block", t.id), Some(json!({"reason": "wait for the release"}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    std::fs::write(&release, "go").unwrap();
    wait_for("the hand-off to finish", || async { status_of(&env, &did).await == "completed" }).await;
    wait_for("the lead's results turn", || async { !prompts_with(&["finished the task you delegated", "Long job"]).is_empty() }).await;
    settle().await;
    assert_eq!(card_state(&env, &did).await, "blocked");
    assert_eq!(review_asks_for(&t.id), 0, "a blocked card isn't up for review yet");

    let (s, v) = call(&env.app, "POST", &format!("/api/tasks/{}/unblock", t.id), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    wait_for("the card in review", || async { card_state(&env, &did).await == "review" }).await;
    wait_for("the lead's review turn", || async { !prompts_with(&["its card is waiting for your review", &t.id]).is_empty() }).await;
    asked_once(&env, &did, &t.id).await;
    missions::listener::sweep_unreviewed(&env.state, Duration::ZERO).await;
    wait_for("the one reminder", || async { asks_logged(&env, &t.id).await == 2 }).await;
}

/// kwnt restarted after the card reached Review but before the lead's turn (here: the hand-off
/// ended without kwant reporting it). The sweep gives the lead its review turn, a later sweep the
/// one reminder, and then it leaves the card alone.
#[tokio::test]
async fn the_sweep_asks_the_lead_about_a_card_whose_review_turn_was_lost() {
    let env = setup().await;
    let lead = env.state.db.get_kwant(&env.lead).await.unwrap().unwrap();
    let new = kwnt::db::threads::NewDelegation {
        lead_kwant_id: env.lead.clone(),
        specialist_kwant_id: env.specialist.clone(),
        origin_channel_id: None,
        origin_kwant_id: Some(lead.id.clone()),
        origin_thread_id: None,
        team_id: None,
        task: "Rotate the keys SWEEPMARK".into(),
        title: "Key rotation".into(),
        continue_lead: true,
        depth: 1,
        follow_up_at: None,
    };
    let (_, d) = env.state.db.create_delegation(&new).await.unwrap();
    assert!(env.state.db.finish_delegation(&d.id, "completed", None, None).await.unwrap());
    missions::listener::on_delegation(&env.state, &d.id).await;
    assert_eq!(card_state(&env, &d.id).await, "review");
    let t = card(&env, &d.id).await.unwrap();
    assert_eq!(review_asks_for(&t.id), 0, "nobody asked the lead yet");

    missions::listener::sweep_unreviewed(&env.state, Duration::from_secs(3600)).await;
    settle().await;
    assert_eq!(review_asks_for(&t.id), 0, "within the grace time the sweep waits for the batch turn");

    missions::listener::sweep_unreviewed(&env.state, Duration::ZERO).await;
    wait_for("the lead's review turn", || async { !prompts_with(&["its card is waiting for your review", &t.id]).is_empty() }).await;
    asked_once(&env, &d.id, &t.id).await;
    settle().await;
    assert_eq!(asks_logged(&env, &t.id).await, 1, "no reminder straight after the review turn");
    missions::listener::sweep_unreviewed(&env.state, Duration::ZERO).await;
    wait_for("the one reminder", || async { asks_logged(&env, &t.id).await == 2 }).await;
    settle().await;
    missions::listener::sweep_unreviewed(&env.state, Duration::ZERO).await;
    settle().await;
    assert_eq!(review_asks_for(&t.id), 2, "asked once and reminded once, then left for the lead or the person");
    assert_eq!(card_state(&env, &d.id).await, "review");
}

/// Each hand-off from one message is named after what the lead asked that teammate.
#[test]
fn a_hand_off_is_named_after_what_its_teammate_was_asked() {
    use kwnt::server::routes::handoff_title;
    let text = "On it.\n@QA, run the smoke tests on staging. Then report.\n@Backend: fix the rancher reconnect\n@QA please re-check the login flow!";
    assert_eq!(handoff_title(text, "QA").as_deref(), Some("Run the smoke tests on staging."));
    assert_eq!(handoff_title(text, "backend").as_deref(), Some("Fix the rancher reconnect"));
    assert_eq!(handoff_title("**@Parser** — parse the new feed", "Parser").as_deref(), Some("Parse the new feed"));
    assert_eq!(handoff_title("Thanks @QA.", "QA"), None, "nothing asked: the message's title is kept");
    assert_eq!(handoff_title("no mention here", "QA"), None);
    assert_eq!(handoff_title("@Social @Writer draft the launch post", "Social"), None, "one line for several teammates names none of them apart");
}

/// A lead that answers the reminder by reviewing: its pass verifies the card, and nothing asks
/// it again. (The fake CLI can't call tools, so the test makes the lead's task_review call once
/// the reminder has gone out, as the lead would in that turn.)
#[tokio::test]
async fn a_lead_that_reviews_after_the_reminder_verifies_the_card() {
    let env = setup().await;
    let (did, task) = finished(&env, "Check the cron entry ONREMINDMARK", "Cron check").await;
    asked_once(&env, &did, &task.id).await;
    missions::listener::sweep_unreviewed(&env.state, Duration::ZERO).await;
    wait_for("the reminder", || async {
        !prompts_with(&["Reminder:", "Cron check", &task.id]).is_empty()
    })
    .await;
    wait_for("both asks logged", || async {
        asks_logged(&env, &task.id).await == 2
    })
    .await;
    let ev = result_evidence(&env, &task.id).await;
    let (out, err) = review(
        &env,
        &env.lead,
        &task.id,
        "pass",
        &ev,
        "The cron entry is right",
    )
    .await;
    assert!(!err, "{out}");
    assert_eq!(card_state(&env, &did).await, "verified");
    missions::listener::sweep_unreviewed(&env.state, Duration::ZERO).await;
    settle().await;
    assert_eq!(
        review_asks_for(&task.id),
        2,
        "a verified card is never asked about again"
    );
}

/// Two hand-offs of one lead that finish together: one results prompt names both cards, and the
/// one reminder covers both, in a single turn.
#[tokio::test]
async fn a_batch_of_two_cards_gets_one_prompt_and_one_reminder() {
    let env = setup().await;
    let release = tempfile::tempdir().unwrap().keep().join("release");
    let mut dids = Vec::new();
    for (who, title) in [(&env.specialist, "Batch alpha"), (&env.other, "Batch beta")] {
        let body = json!({"lead_kwant_id": env.lead, "specialist_kwant_id": who, "title": title, "kwant_id": env.lead,
            "task": format!("Part of the batch BATCHMARK LONGTASK:{}", release.display())});
        let (s, d) = call(&env.app, "POST", "/api/delegations", Some(body)).await;
        assert_eq!(s, StatusCode::ACCEPTED, "{d}");
        dids.push(id(&d));
    }
    std::fs::write(&release, "go").unwrap();
    let mut ids = Vec::new();
    for did in &dids {
        wait_for("the card to reach review", || async {
            card_state(&env, did).await == "review"
        })
        .await;
        ids.push(card(&env, did).await.unwrap().id);
    }
    let both = [
        format!("task_id \"{}\"", ids[0]),
        format!("task_id \"{}\"", ids[1]),
    ];
    let both: Vec<&str> = both.iter().map(String::as_str).collect();
    for (did, t) in dids.iter().zip(&ids) {
        asked_once(&env, did, t).await;
    }
    settle().await;
    assert!(prompts_with(&[&["Reminder:"][..], &both].concat()).is_empty(), "no reminder straight after the review turn");
    // The sweep reminds about both cards in one turn
    missions::listener::sweep_unreviewed(&env.state, Duration::ZERO).await;
    wait_for("the reminder", || async {
        !prompts_with(&[&["Reminder:"][..], &both].concat()).is_empty()
    })
    .await;
    for t in &ids {
        wait_for("both asks logged", || async {
            asks_logged(&env, t).await == 2
        })
        .await;
    }
    settle().await;
    assert_eq!(
        prompts_with(&both).len(),
        2,
        "one review prompt and one reminder, each naming both cards"
    );
    assert_eq!(
        prompts_with(&[&["Reminder:"][..], &both].concat()).len(),
        1,
        "one reminder for the batch"
    );
    for t in &ids {
        assert_eq!(review_asks_for(t), 2, "no card was asked about on its own");
    }
}

/// A hand-off made in the database, finished, that no board event has seen yet (no card).
async fn ended_unseen(env: &Env, task: &str, title: &str) -> kwnt::db::threads::Delegation {
    let new = kwnt::db::threads::NewDelegation {
        lead_kwant_id: env.lead.clone(),
        specialist_kwant_id: env.specialist.clone(),
        origin_channel_id: None,
        origin_kwant_id: Some(env.lead.clone()),
        origin_thread_id: None,
        team_id: None,
        task: task.into(),
        title: title.into(),
        continue_lead: true,
        depth: 1,
        follow_up_at: None,
    };
    let (_, d) = env.state.db.create_delegation(&new).await.unwrap();
    assert!(env.state.db.finish_delegation(&d.id, "completed", None, None).await.unwrap());
    env.state.db.get_delegation(&d.id).await.unwrap().unwrap()
}

/// The lead's results turn can run before the board's listener has seen the hand-off (a slow
/// listener; the batch test timed out on CI for this): its card is made then, in review with its
/// result, and the lead is asked about it in that turn instead of only by the sweep minutes later.
#[tokio::test]
async fn the_lead_is_asked_about_a_card_the_board_had_not_seen_yet() {
    let env = setup().await;
    let d = ended_unseen(&env, "Index the archive UNSEENMARK", "Archive index").await;
    assert!(card(&env, &d.id).await.is_none(), "no event made its card");
    let note = missions::listener::lead_review_note(&env.state, &d, "Specialist").await;
    let t = card(&env, &d.id).await.expect("the results turn made the card");
    assert!(note.is_some_and(|n| n.contains(&t.id)), "the lead is asked about it in this turn");
    assert_eq!(t.state, "review");
    assert_eq!(result_evidence(&env, &t.id).await.len(), 1, "with its result");
    assert_eq!(asks_logged(&env, &t.id).await, 1);
}

/// A results turn that runs late, after the lead's review already sent the work back, carries
/// the hand-off as it was when it ended. It must not push the card of the fix still running to
/// review: the fix's own result would then never be attached (CI, #170: one result, not two).
#[tokio::test]
async fn a_late_results_turn_leaves_the_card_of_a_running_fix_alone() {
    let env = setup().await;
    let ended = ended_unseen(&env, "Fix the importer STALEMARK", "Importer fix").await;
    missions::listener::on_delegation(&env.state, &ended.id).await;
    assert_eq!(card_state(&env, &ended.id).await, "review");
    let t = card(&env, &ended.id).await.unwrap();
    let ev = result_evidence(&env, &t.id).await;
    let release = tempfile::tempdir().unwrap().keep().join("fixed");
    let (out, err) = review(&env, &env.lead, &t.id, "fail", &ev, &format!("Handle empty rows LONGTASK:{} ", release.display())).await;
    assert!(!err, "{out}");
    wait_for("the fix to run", || async { status_of(&env, &ended.id).await == "running" && card_state(&env, &ended.id).await == "working" }).await;

    let note = missions::listener::lead_review_note(&env.state, &ended, "Specialist").await;
    assert!(note.is_none(), "the old end isn't up for review any more");
    assert_eq!(card_state(&env, &ended.id).await, "working", "the fix's card stays with the fix");

    std::fs::write(&release, "go").unwrap();
    wait_for("the fixed result in review", || async { card_state(&env, &ended.id).await == "review" }).await;
    assert_eq!(result_evidence(&env, &t.id).await.len(), 2, "the fix's result is attached too");
}

/// #1480: a hand-off whose model provider answers with an error (a 400) ends `failed` with the
/// error, never `completed` with it as its result. Its card fails instead of going to Review, so no
/// review passes it (no "Checked", no "Verified"); the failed row has a task to Retry, the lead
/// is told it failed, and the teammate's thread shows the error as a failed turn.
#[tokio::test]
async fn a_hand_off_that_ends_in_a_provider_error_fails_and_is_never_verified() {
    let env = setup().await;
    let d = delegate(&env, "Draft the listing PROVIDER400", "Provider check").await;
    let did = id(&d);
    wait_for("the hand-off to end", || async { !matches!(status_of(&env, &did).await.as_str(), "queued" | "running" | "") }).await;
    let ended = env.state.db.get_delegation(&did).await.unwrap().unwrap();
    assert_eq!(ended.status, "failed", "a provider error is a failed hand-off: {:?}", ended.error);
    let error = ended.error.clone().unwrap_or_default();
    assert!(error.contains("API Error: 400"), "it keeps the provider's error: {error}");

    // (b) the card fails, never goes to Review, and no review check passes it
    wait_for("the card to fail", || async { card_state(&env, &did).await == "failed" }).await;
    let t = card(&env, &did).await.unwrap();
    assert!(!moves(&env, &t.id).await.iter().any(|m| m.ends_with(">review") || m.ends_with(">verified")), "{:?}", moves(&env, &t.id).await);
    assert!(result_evidence(&env, &t.id).await.is_empty(), "the error is not attached as a result");
    let checks = env.state.db.list_checks(&t.id).await.unwrap();
    assert!(!checks.iter().any(|c| c.kind == "peer_review" && c.status == "passed"), "nothing verified it: {checks:?}");

    // (c) the failed row offers Retry (its board task), and the lead hears it failed
    assert_eq!(env.state.db.retryable_hand_off_task(&did).await.unwrap(), Some(t.id.clone()), "Retry reruns its task");
    wait_for("the lead to hear it failed", || async { !prompts_with(&["(It failed.", "Provider check"]).is_empty() }).await;
    let told = prompts_with(&["(It failed.", "Provider check"]).remove(0);
    assert!(told.contains("API Error: 400"), "the lead gets the error: {told}");
    let origin = env.state.db.list_messages(&env.lead, 200).await.unwrap();
    assert!(origin.iter().any(|m| m.text.contains("Couldn't finish “Provider check”") && m.text.contains("API Error: 400")), "the origin chat says it failed");

    // The teammate's thread shows the error as a failed turn, not as a reply
    let thread = env.state.db.list_messages(&ended.thread_id, 200).await.unwrap();
    let failed: Vec<_> = thread.iter().filter(|m| m.meta.as_deref().is_some_and(|x| x.contains("\"turn_failed\""))).collect();
    assert_eq!(failed.len(), 1, "{:?}", thread.iter().map(|m| (&m.text, &m.meta)).collect::<Vec<_>>());
    assert!(failed[0].text.contains("API Error: 400"), "{}", failed[0].text);
    settle().await;
    assert_eq!(review_asks_for(&t.id), 0, "nobody is asked to review a failed hand-off");
}

/// The lead's own messages in its chat (not the hand-off cards kwnt posts there).
async fn lead_lines(env: &Env) -> Vec<String> {
    let name = env.state.db.get_kwant(&env.lead).await.unwrap().unwrap().name;
    let chat = env.state.db.list_messages(&env.lead, 100).await.unwrap();
    chat.iter()
        .filter(|m| m.sender_role == "kwant" && m.sender_id == name)
        .filter(|m| !m.meta.as_deref().unwrap_or("").contains("\"delegation_"))
        .map(|m| m.text.clone())
        .collect()
}

/// `delegation_updated` events for `delegation_id` that carry a review verdict, from now on.
fn review_updates(env: &Env, delegation_id: &str) -> Arc<Mutex<Vec<Value>>> {
    use kwnt::drivers::events::RuntimeEvent;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut rx = env.state.event_sender.subscribe();
    let (want, out) = (delegation_id.to_string(), seen.clone());
    tokio::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(e) => {
                    if let RuntimeEvent::DelegationUpdated { delegation } = e.unscoped() {
                        if delegation["id"] == json!(want) && delegation.get("review_verdict").is_some() {
                            out.lock().unwrap().push(delegation.clone());
                        }
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => panic!("missed {n} events"),
                Err(_) => return,
            }
        }
    });
    seen
}

/// A hand-off whose lead review turn waits for the test (see REVIEWWAIT): (delegation id, card,
/// the file that lets the review turn reply). The title carries `marker` too: the lead's results
/// turn sees the title and the result, not the brief, and answers VERDICTSUMMARY only for it.
async fn finished_with_held_review(env: &Env, marker: &str, title: &str) -> (String, Task, PathBuf) {
    let hold = tempfile::tempdir().unwrap().keep().join("review");
    let (did, task) = finished(env, &format!("Look up the hardware {marker} REVIEWWAIT:{} ", hold.display()), &format!("{title} {marker}")).await;
    wait_for("the lead's review turn", || async { !prompts_with(&["Review each one now", marker, &task.id]).is_empty() }).await;
    (did, task, hold)
}

/// review-verdict-on-card, the Dec 19 shape (StudioLead, 18:26:47 summary + question, then 18:27:07
/// "I passed YuEResearcher's hardware lookup. PR #36 is merged …"): the teammate finishes, the
/// lead's results turn replies, its review turn passes the card with a note. The chat gets the
/// summary only; the verdict and note go on the hand-off, with one `delegation_updated`.
#[tokio::test]
async fn a_passing_review_after_the_results_goes_on_the_card_not_in_the_chat() {
    let env = setup().await;
    let ends = lead_turn_ends(&env);
    let lead_name = env.state.db.get_kwant(&env.lead).await.unwrap().unwrap().name;
    let (did, task, hold) = finished_with_held_review(&env, "VERDICTPASS", "Hardware lookup").await;
    let updates = review_updates(&env, &did);
    let result_card = env.state.db.get_delegation(&did).await.unwrap().unwrap().result_message_id;
    assert!(result_card.is_some(), "the result card is posted before the review");
    let ev = result_evidence(&env, &task.id).await;
    let note = "PR #36 is merged on main, and docs/hardware.md lists GPU memory per card. I still need the person's GPU model.";
    let (out, err) = review(&env, &env.lead, &task.id, "pass", &ev, note).await;
    assert!(!err, "{out}");
    std::fs::write(&hold, "go").unwrap();
    wait_for("the review turn's end", || async { ends.lock().unwrap().iter().any(|(_, r, _)| r.contains("VERDICTPASS")) }).await;
    settle().await;

    let lines = lead_lines(&env).await;
    assert_eq!(lines.len(), 1, "exactly one lead message, the summary: {lines:?}");
    assert!(lines[0].contains("VERDICTSUMMARY"), "{lines:?}");
    assert_eq!(card_state(&env, &did).await, "verified");

    let d = env.state.db.get_delegation(&did).await.unwrap().unwrap();
    assert_eq!(d.review_verdict.as_deref(), Some("passed"));
    assert_eq!(d.review_note.as_deref(), Some("PR #36 is merged on main, and docs/hardware.md lists GPU memory per card."), "the note's first sentence");
    assert_eq!(d.review_by.as_deref(), Some(lead_name.as_str()));
    assert_eq!(d.review_message_id, result_card, "about the result card");
    assert!(d.reviewed_at.is_some());
    let seen = updates.lock().unwrap().clone();
    assert_eq!(seen.len(), 1, "one delegation_updated carries the verdict: {seen:?}");
    assert_eq!(seen[0]["review_verdict"], json!("passed"));
    assert_eq!(seen[0]["review_note"], json!(d.review_note));
    assert_eq!(seen[0]["review_by"], json!(lead_name));
    assert_eq!(seen[0]["review_message_id"], json!(result_card));
    // GET shows it too, so a reloaded chat's card has it
    let (s, v) = call(&env.app, "GET", &format!("/api/delegations/{did}"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let got = if v.get("delegation").is_some() { &v["delegation"] } else { &v };
    assert_eq!(got["review_verdict"], json!("passed"), "{v}");
}

/// The same shape with a send-back: the chat gets one line, clipped to its first sentence, after
/// the summary, and the result card that was sent back shows the verdict.
#[tokio::test]
async fn a_send_back_after_the_results_keeps_one_clipped_line_and_the_card_shows_it() {
    let env = setup().await;
    let ends = lead_turn_ends(&env);
    let (did, task, hold) = finished_with_held_review(&env, "VERDICTFAIL", "Hardware lookup").await;
    let updates = review_updates(&env, &did);
    let result_card = env.state.db.get_delegation(&did).await.unwrap().unwrap().result_message_id;
    let (out, err) = review(&env, &env.lead, &task.id, "fail", &[], "It lists no GPU memory. Add the VRAM of each card.").await;
    assert!(!err, "{out}");
    std::fs::write(&hold, "go").unwrap();
    wait_for("the review turn's end", || async { ends.lock().unwrap().iter().any(|(_, r, _)| r.contains("VERDICTFAIL")) }).await;
    wait_for("the review line", || async { lead_lines(&env).await.iter().any(|l| l.contains("VERDICTFAIL")) }).await;

    // The send-back runs the hand-off again, whose own results and review turns follow: only the
    // first summary and the line right after it are this review's
    let lines = lead_lines(&env).await;
    assert!(lines[0].contains("VERDICTSUMMARY"), "the summary first: {lines:?}");
    assert_eq!(lines[1], "I sent the hardware lookup back VERDICTFAIL: it lists no GPU memory.", "one line, its first sentence: {lines:?}");
    assert!(!lines.iter().any(|l| l.contains("the rest is fine")), "never the whole reply: {lines:?}");

    // The send-back reopens the hand-off and its re-run emits its own updates, which carry the
    // stored verdict too, and the re-run can finish ("completed" again, with a new result card)
    // before this check. The review's own update is the one about the card that was reviewed.
    let all: Vec<Value> = updates.lock().unwrap().clone();
    let seen: Vec<Value> = all.iter().filter(|u| u["status"] == json!("completed") && u["result_message_id"] == json!(result_card)).cloned().collect();
    assert_eq!(seen.len(), 1, "one delegation_updated carries the verdict: {all:?}");
    // The re-run's updates still name the old card, so its new result card shows no verdict
    for u in all.iter().filter(|u| u["result_message_id"] != json!(result_card)) {
        assert_eq!(u["review_message_id"], json!(result_card), "the verdict stays about the card that was sent back: {u:?}");
    }
    assert_eq!(seen[0]["review_verdict"], json!("sent_back"));
    assert_eq!(seen[0]["review_note"], json!("It lists no GPU memory."));
    assert_eq!(seen[0]["review_message_id"], json!(result_card), "about the result card that was sent back");
}

/// Unchanged: a review turn for a card whose lead never heard the result (here a restart; a
/// blocked card is the same turn) has no summary before it, so its line is saved whole, pass or
/// not. The verdict still goes on the hand-off.
#[tokio::test]
async fn a_review_turn_for_a_missed_card_keeps_its_whole_line() {
    let env = setup().await;
    let ends = lead_turn_ends(&env);
    let lead = env.state.db.get_kwant(&env.lead).await.unwrap().unwrap();
    let hold = tempfile::tempdir().unwrap().keep().join("review");
    let new = kwnt::db::threads::NewDelegation {
        lead_kwant_id: env.lead.clone(),
        specialist_kwant_id: env.specialist.clone(),
        origin_channel_id: None,
        origin_kwant_id: Some(lead.id.clone()),
        origin_thread_id: None,
        team_id: None,
        task: format!("Rotate the keys MISSEDPASS REVIEWWAIT:{} ", hold.display()),
        title: "Key rotation".into(),
        continue_lead: true,
        depth: 1,
        follow_up_at: None,
    };
    let (_, d) = env.state.db.create_delegation(&new).await.unwrap();
    assert!(env.state.db.finish_delegation(&d.id, "completed", None, None).await.unwrap());
    missions::listener::on_delegation(&env.state, &d.id).await;
    let t = card(&env, &d.id).await.unwrap();
    missions::listener::sweep_unreviewed(&env.state, Duration::ZERO).await;
    wait_for("the lead's review turn", || async { !prompts_with(&["its card is waiting for your review", "MISSEDPASS", &t.id]).is_empty() }).await;
    let ev = result_evidence(&env, &t.id).await;
    let (out, err) = review(&env, &env.lead, &t.id, "pass", &ev, "Both keys are new.").await;
    assert!(!err, "{out}");
    std::fs::write(&hold, "go").unwrap();
    wait_for("the review turn's end", || async { ends.lock().unwrap().iter().any(|(_, r, _)| r.contains("MISSEDPASS")) }).await;
    settle().await;
    let lines = lead_lines(&env).await;
    assert_eq!(lines, vec!["I passed the key rotation MISSEDPASS. Both keys are new, and the old ones are revoked.".to_string()]);
    let d = env.state.db.get_delegation(&d.id).await.unwrap().unwrap();
    assert_eq!(d.review_verdict.as_deref(), Some("passed"));
}

/// #2440 QA F2: when the lead's results turn failed (here an empty reply, #1807), the chat has no
/// summary, so the review turn after it is saved whole like a missed card's, even for a pass.
#[tokio::test]
async fn a_review_after_a_failed_results_turn_keeps_its_whole_line() {
    let env = setup().await;
    let ends = lead_turn_ends(&env);
    let (did, task, hold) = finished_with_held_review(&env, "RESULTSFAIL", "Hardware lookup").await;
    let ev = result_evidence(&env, &task.id).await;
    let (out, err) = review(&env, &env.lead, &task.id, "pass", &ev, "PR #36 is merged.").await;
    assert!(!err, "{out}");
    std::fs::write(&hold, "go").unwrap();
    wait_for("the review turn's end", || async { ends.lock().unwrap().iter().any(|(_, r, _)| r.contains("RESULTSFAIL")) }).await;
    settle().await;
    let lines = lead_lines(&env).await;
    let whole = "I passed the hardware lookup RESULTSFAIL. PR #36 is merged, and the docs list GPU memory.";
    assert!(lines.iter().any(|l| l == whole), "the review line is saved whole: {lines:?}");
    let d = env.state.db.get_delegation(&did).await.unwrap().unwrap();
    assert_eq!(d.review_verdict.as_deref(), Some("passed"));
}
