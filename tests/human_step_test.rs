//! Human steps: `request_human_step` pauses the turn with a card and a `human_step`
//! notification, Done or Decline resumes it with that outcome, Stop cancels it, a late answer
//! starts a new turn, and the bot's browser tools are refused while a step is open. Two turns of
//! a bot in one chat asking for the same sign-in share one step. A file the person sends in the
//! chat while a turn waits on a step returns that turn at once (22m).

mod common;

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
};
use common::*;
use kwnt::server::continuity::{SelfScope, TurnOrigin};
use kwnt::server::mcp_runtime;
use kwnt::RuntimeEvent;
use serde_json::{json, Value};
use std::time::Duration;
use tower::ServiceExt;

fn step_marker(kind: &str, reason: &str) -> String {
    call_tool_marker("request_human_step", json!({"kind": kind, "reason": reason, "url": "https://me:pw@example.com/login?token=abc"}))
}

/// Waits until `ctx` has an open step, and returns it.
async fn open_step(env: &Env, ctx: &str) -> Value {
    for _ in 0..300 {
        let (s, list) = call(&env.app, "GET", &format!("/api/human-steps?status=open&context_id={ctx}"), None).await;
        assert_eq!(s, StatusCode::OK);
        if let Some(step) = list.as_array().and_then(|l| l.first()) {
            return step.clone();
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("no open human step in {ctx}");
}

async fn step(env: &Env, id: &str) -> Value {
    let (s, v) = call(&env.app, "GET", &format!("/api/human-steps/{id}"), None).await;
    assert_eq!(s, StatusCode::OK);
    v
}

#[tokio::test]
async fn done_resumes_the_waiting_turn() {
    let env = setup().await;
    let mut rx = env.state.event_sender.subscribe();
    send_direct(&env, &env.a, &format!("Open the PR {} REPLYTAG:h1", step_marker("sign_in", "Log in to Example")), json!({})).await;
    let s = open_step(&env, &env.a).await;
    let id = s["id"].as_str().unwrap().to_string();
    assert_eq!(s["kind"], "sign_in");
    assert_eq!(s["source"], "bot");
    assert_eq!(s["url"], "https://example.com/login", "no password or query kept");
    assert!(step(&env, &id).await["waiting"].as_bool().unwrap());

    let card = messages(&env, &env.a).await.into_iter().find(|m| m.text.starts_with("Sign in needed")).unwrap();
    let meta: Value = serde_json::from_str(card.meta.as_deref().unwrap()).unwrap();
    assert_eq!((meta["kind"].as_str(), meta["human_step_id"].as_str(), meta["status"].as_str()), (Some("human_step"), Some(id.as_str()), Some("open")));
    assert!(!card.text.contains("pw") && !card.text.contains("token"));

    // The bot's browser page (the job's own, 0.9.3) is the person's while the step is open
    if let Some(target) = s["page_key"].as_str().or(s["sandbox_target"].as_str()) {
        assert!(kwnt::server::human_steps::browser_is_held(&env.state, target).await);
    }

    let (code, v) = call(&env.app, "POST", &format!("/api/human-steps/{id}/done"), None).await;
    assert_eq!(code, StatusCode::OK, "{v}");
    assert_eq!(v["resumed"], "turn");
    let reply = wait_reply(&env, &env.a, "answer h1").await;
    assert!(reply.text.contains("TOOL[The person says the step is done"), "{}", reply.text);
    assert_eq!(step(&env, &id).await["step"]["status"], "done");
    if let Some(target) = s["page_key"].as_str().or(s["sandbox_target"].as_str()) {
        assert!(!kwnt::server::human_steps::browser_is_held(&env.state, target).await, "handed back");
    }
    let card = messages(&env, &env.a).await.into_iter().find(|m| m.id == card.id).unwrap();
    assert!(card.meta.as_deref().unwrap().contains("\"status\":\"done\""));

    let (mut opened, mut closed, mut notified, mut waiting, mut settled) = (false, false, false, false, false);
    while let Ok(e) = rx.try_recv() {
        match e.unscoped() {
            RuntimeEvent::HumanStepUpdated { step } if step["id"] == id.as_str() => match step["status"].as_str() {
                Some("open") => opened = true,
                Some("done") => closed = true,
                _ => {}
            },
            RuntimeEvent::Notify { kind, body, .. } if kind == "human_step" => {
                assert!(!body.contains("Example") && !body.contains("example.com"), "no reason or URL in the notification");
                notified = true;
            }
            RuntimeEvent::Activity { step, .. } if step["ref_id"] == id.as_str() => {
                assert_eq!(step["kind"], "human_step");
                match step["status"].as_str() {
                    Some("waiting") => waiting = true,
                    Some("done") => settled = true,
                    _ => {}
                }
            }
            _ => {}
        }
    }
    assert!(opened && closed && notified, "opened {opened} closed {closed} notified {notified}");
    assert!(waiting && settled, "activity waiting {waiting} settled {settled}");

    let (code, _) = call(&env.app, "POST", &format!("/api/human-steps/{id}/decline"), None).await;
    assert_eq!(code, StatusCode::CONFLICT, "closed once only");
}

#[tokio::test]
async fn decline_tells_the_turn_to_carry_on_without_it() {
    let env = setup().await;
    send_direct(&env, &env.a, &format!("{} REPLYTAG:h2", step_marker("captcha", "Solve the check")), json!({})).await;
    let s = open_step(&env, &env.a).await;
    let (code, v) = call(&env.app, "POST", &format!("/api/human-steps/{}/decline", s["id"].as_str().unwrap()), None).await;
    assert_eq!(code, StatusCode::OK, "{v}");
    assert_eq!(v["step"]["status"], "declined");
    let reply = wait_reply(&env, &env.a, "answer h2").await;
    assert!(reply.text.contains("declined the step"), "{}", reply.text);
    assert!(!reply.text.contains("TOOLERROR"));
}

#[tokio::test]
async fn stop_cancels_the_step() {
    let env = setup().await;
    send_direct(&env, &env.a, &format!("{} REPLYTAG:h3", step_marker("other", "Approve the 2FA prompt")), json!({})).await;
    let s = open_step(&env, &env.a).await;
    let id = s["id"].as_str().unwrap();
    let (code, v) = call(&env.app, "POST", "/api/chat/cancel", Some(json!({"kwant_id": env.a}))).await;
    assert_eq!(code, StatusCode::OK, "{v}");
    wait_for("step cancelled", || async { step(&env, id).await["step"]["status"] == "cancelled" }).await;
    let (code, _) = call(&env.app, "POST", &format!("/api/human-steps/{id}/done"), None).await;
    assert_eq!(code, StatusCode::CONFLICT);
}

#[tokio::test]
async fn a_late_done_starts_a_new_turn() {
    let env = setup().await;
    env.state.human_steps.set_wait(Duration::from_millis(300));
    send_direct(&env, &env.a, &format!("{} REPLYTAG:h4", step_marker("sign_in", "LATE_STEP log in")), json!({})).await;
    let reply = wait_reply(&env, &env.a, "answer h4").await;
    assert!(reply.text.contains("hasn't done the step yet"), "{}", reply.text);
    let s = open_step(&env, &env.a).await;
    let id = s["id"].as_str().unwrap();
    assert_eq!(step(&env, id).await["waiting"], false);
    let (code, v) = call(&env.app, "POST", &format!("/api/human-steps/{id}/done"), None).await;
    assert_eq!(code, StatusCode::OK, "{v}");
    assert_eq!(v["resumed"], "new_turn");
    wait_for("the resumed turn", || async { !invocations_with("Step: LATE_STEP log in").is_empty() }).await;
    assert_eq!(invocations_with("Step: LATE_STEP log in").len(), 1);
}

/// handoff-after-signin: a team lead's turn that a late Done starts (the card outlived its wait)
/// ends with "@Teammate, please …": that hands the work on, as it does after any other reply in
/// the team chat. It used to end there, so the teammate never started (kwant.jumpin.games, Dec 7:
/// EpisodeLead's "@PublishPrep, please upload and publish Episode 9 now" after an RSS.com sign-in).
#[tokio::test]
async fn a_hand_off_in_the_turn_a_late_done_starts_reaches_the_teammate() {
    use base64::Engine as _;
    let env = setup().await;
    env.state.human_steps.set_wait(Duration::from_millis(300));
    let (s, v) = call(&env.app, "POST", "/api/teams", Some(json!({"name": "pods", "lead_kwant_id": env.a, "member_kwants": [env.a, env.b]}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (_, channels) = call(&env.app, "GET", "/api/channels", None).await;
    let channel = channels.as_array().unwrap().iter().find(|c| c["name"] == "team-pods").unwrap()["id"].as_str().unwrap().to_string();
    let a_name = env.state.db.get_kwant(&env.a).await.unwrap().unwrap().name;
    let b_name = env.state.db.get_kwant(&env.b).await.unwrap().unwrap().name;

    // The resumed turn's prompt quotes the step's reason, so the reason says what that turn replies
    let after_done = format!("Signed in to RSS.com, thanks.\n\n@{b_name}, please upload and publish HANDOFF_AFTER_SIGNIN_E09 now.");
    let reason = format!(
        "Please sign in to RSS.com. REPLYTEXT:{}",
        base64::engine::general_purpose::STANDARD.encode(after_done.as_bytes())
    );
    let ask = format!("@{a_name} publish episode 9 {} REPLYTAG:hs_lead", step_marker("sign_in", &reason));
    let (s, v) = call(&env.app, "POST", "/api/chat/send", Some(json!({"channel_id": channel, "prompt": ask, "sender_id": "user"}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let reply = wait_reply(&env, &channel, "answer hs_lead").await;
    assert!(reply.text.contains("hasn't done the step yet"), "{}", reply.text);
    let step = open_step(&env, &channel).await;
    let id = step["id"].as_str().unwrap();
    assert_eq!(step["kwant_id"], env.a.as_str(), "{step}");
    let handed = || async {
        env.state.db.list_delegations(Some(&env.a), None, 50).await.unwrap().into_iter().any(|d| d.specialist_kwant_id == env.b)
    };
    assert!(!handed().await, "nothing was handed on before the Done");

    let (code, v) = call(&env.app, "POST", &format!("/api/human-steps/{id}/done"), None).await;
    assert_eq!(code, StatusCode::OK, "{v}");
    assert_eq!(v["resumed"], "new_turn");
    wait_reply(&env, &channel, "HANDOFF_AFTER_SIGNIN_E09").await;
    wait_for("the hand-off to the teammate named after the Done", handed).await;
    let d = env.state.db.list_delegations(Some(&env.a), None, 50).await.unwrap().into_iter().find(|d| d.specialist_kwant_id == env.b).unwrap();
    assert!(d.task.contains("HANDOFF_AFTER_SIGNIN_E09"), "the teammate gets the lead's ask: {}", d.task);
}

/// Starts a delegation from A to B whose task asks for a browser step that outlives its wait,
/// and returns the open step's id and the delegation's id once the delegation has ended.
async fn ended_delegation_with_a_late_step(env: &Env, title: &str, reason: &str) -> (String, String) {
    env.state.human_steps.set_wait(Duration::from_millis(300));
    let task = format!("Publish it. {} REPLYTAG:asked", step_marker("sign_in", reason));
    let (s, d) = call(
        &env.app,
        "POST",
        "/api/delegations",
        Some(json!({"lead_kwant_id": env.a, "specialist_kwant_id": env.b, "task": task, "title": title, "kwant_id": env.a})),
    )
    .await;
    assert_eq!(s, StatusCode::ACCEPTED, "{d}");
    let (id, thread) = (d["id"].as_str().unwrap().to_string(), d["thread_id"].as_str().unwrap().to_string());
    let finished = format!("finished the task you delegated (“{title}”)");
    wait_for("the lead's turn", || async { !invocations_with(&finished).is_empty() }).await;
    let d = env.state.db.get_delegation(&id).await.unwrap().unwrap();
    assert!(!d.is_open(), "the delegation ended while its step waits: {}", d.status);
    let step = open_step(env, &thread).await;
    assert_eq!(step["kwant_id"], env.b.as_str(), "{step}");
    assert_eq!(step["thread_id"], thread.as_str(), "{step}");
    (step["id"].as_str().unwrap().to_string(), id)
}

/// The specialist's results in the chat the task came from, `late` ones or the others. Told apart by
/// their meta, not their text: that chat and the lead's turn quote the step's reason, which holds the
/// tag the specialist answers with, so the fake CLI answers for the lead with the same words.
async fn results_in_origin(env: &Env, late: bool) -> Vec<String> {
    let is_one = |m: &kwnt::db::models::Message| {
        let meta: Value = m.meta.as_deref().and_then(|t| serde_json::from_str(t).ok()).unwrap_or_default();
        meta["kind"] == "delegation_result" && meta["late"].as_bool().unwrap_or(false) == late
    };
    messages(env, &env.a).await.into_iter().filter(is_one).map(|m| m.text).collect()
}

/// How many turns the lead got with the result `title` had before the Done.
fn turns_with_the_first_result(title: &str) -> usize {
    invocations_with(&format!("finished the task you delegated (“{title}”)")).len()
}

/// human-step-late-done-reaches-lead: the specialist's browser step in a delegation thread that
/// the person does after the delegation ended. The specialist continues in the thread, its new
/// result is posted where the task came from (late), and the lead is resumed with it, as for a
/// late answer to a question. It used to stop in the thread, so the task stalled for the person.
#[tokio::test]
async fn a_late_done_in_an_ended_delegation_reaches_the_lead() {
    let env = setup().await;
    let (id, _) = ended_delegation_with_a_late_step(&env, "Publish pick", "LATE_DELEGATED_STEP log in REPLYTAG:afterdone").await;
    let (code, v) = call(&env.app, "POST", &format!("/api/human-steps/{id}/done"), None).await;
    assert_eq!(code, StatusCode::OK, "{v}");
    assert_eq!(v["resumed"], "new_turn");

    wait_for("the lead's turn with the late result", || async { !invocations_with("continued the task you delegated (“Publish pick”)").is_empty() }).await;
    let lead = invocations_with("continued the task you delegated (“Publish pick”)").pop().unwrap();
    assert!(!lead.contains("answer to its question"), "a Done/Decline isn't an answer to a question: {lead}");
    // Quoted to it as the result, so after the opening: the chat above it holds the same words
    let (_, told) = lead.split_once("continued the task you delegated (“Publish pick”)").unwrap();
    assert!(told.contains("answer afterdone"), "{lead}");
    assert_eq!(results_in_origin(&env, true).await, ["answer afterdone"], "the late result in the origin chat");
    assert_eq!(turns_with_the_first_result("Publish pick"), 1, "the waiting step gave the lead no turn of its own");
    assert_eq!(invocations_with("Step: LATE_DELEGATED_STEP log in").len(), 1, "the specialist is resumed once");
    assert_eq!(invocations_with("continued the task you delegated (“Publish pick”)").len(), 1, "the lead is resumed once");
}

/// The same with the delegation open again (say, its lead's review sent it back): the late Done is
/// just a new turn in the thread, as before, and nothing goes to the origin chat.
#[tokio::test]
async fn a_late_done_in_an_open_delegation_stays_in_its_thread() {
    let env = setup().await;
    let (id, d) = ended_delegation_with_a_late_step(&env, "Publish open", "OPEN_DELEGATED_STEP log in REPLYTAG:afteropen").await;
    assert!(env.state.db.reopen_reviewed_delegation(&d).await.unwrap(), "reopened");
    let thread = env.state.db.get_delegation(&d).await.unwrap().unwrap().thread_id;
    let (code, v) = call(&env.app, "POST", &format!("/api/human-steps/{id}/done"), None).await;
    assert_eq!(code, StatusCode::OK, "{v}");
    assert_eq!(v["resumed"], "new_turn");

    wait_reply(&env, &thread, "answer afteropen").await;
    assert_eq!(invocations_with("Step: OPEN_DELEGATED_STEP log in").len(), 1);
    // The job ends after the reply is saved: give a wrong late post time to land before checking
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(results_in_origin(&env, true).await.is_empty(), "no late result went to the origin chat");
    assert_eq!(results_in_origin(&env, false).await.len(), 1, "only the result from before the Done is there");
    assert!(invocations_with("continued the task you delegated (“Publish open”)").is_empty(), "the lead isn't resumed");
    assert_eq!(turns_with_the_first_result("Publish open"), 1, "the lead had its one turn before the Done");
}

#[tokio::test]
async fn input_and_routes_are_checked() {
    let env = setup().await;
    for (m, u) in [("GET", "/api/human-steps/nope"), ("POST", "/api/human-steps/nope/done"), ("POST", "/api/human-steps/nope/decline")] {
        let (s, _) = call(&env.app, m, u, None).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{m} {u}");
    }
    let (s, _) = call(&env.app, "GET", "/api/human-steps?status=bogus", None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    for (tag, args) in [
        ("v1", json!({"kind": "login", "reason": "x"})),
        ("v2", json!({"kind": "sign_in", "reason": " "})),
        ("v3", json!({"kind": "other", "reason": "x", "url": "file:///etc/passwd"})),
    ] {
        send_direct(&env, &env.b, &format!("{} REPLYTAG:{tag}", call_tool_marker("request_human_step", args)), json!({})).await;
        let r = wait_reply(&env, &env.b, &format!("answer {tag}")).await;
        assert!(r.text.contains("TOOLERROR"), "{}", r.text);
    }
    let (_, list) = call(&env.app, "GET", &format!("/api/human-steps?context_id={}", env.b), None).await;
    assert!(list.as_array().unwrap().is_empty());
    for (m, u) in [
        ("GET", "/api/human-steps"),
        ("GET", "/api/human-steps/x"),
        ("POST", "/api/human-steps/x/done"),
        ("POST", "/api/human-steps/x/decline"),
    ] {
        assert_eq!(call_remote(&env.app, m, u).await, StatusCode::UNAUTHORIZED, "{m} {u}");
    }
}

/// A turn of bot `a` in its direct chat (the person's, or one a closed step started), as the CLI
/// sees it: its token for kwnt's self tools.
async fn turn_token(env: &Env, turn_id: &str) -> String {
    let bot = env.state.db.get_kwant(&env.a).await.unwrap().unwrap();
    let scope = SelfScope {
        kwant_id: bot.id.clone(),
        kwant_name: bot.name.clone(),
        origin: Some(TurnOrigin { direct_kwant_id: Some(bot.id.clone()), ..Default::default() }),
        cancel: Some(tokio_util::sync::CancellationToken::new()),
        turn_id: Some(turn_id.into()),
        sandbox_target: Some(bot.id.clone()),
        ..Default::default()
    };
    mcp_runtime::prepare_turn_with_self(&env.state, &bot, Some(turn_id.into()), None, Some(scope)).await.unwrap().1
}

/// The turn asks for a sign-in at `url`, in the background as the CLI would while it waits;
/// gives the tool's text and whether it was an error.
fn ask_sign_in(env: &Env, token: &str, url: &str) -> tokio::task::JoinHandle<(String, bool)> {
    let (app, auth) = (env.app.clone(), format!("Bearer {token}"));
    let args = json!({"kind": "sign_in", "reason": "Please sign in to Instagram in the browser panel", "url": url});
    tokio::spawn(async move {
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "request_human_step", "arguments": args}});
        let (code, v) = call_with(&app, "POST", "/api/mcp/self", Some(body), &[("authorization", auth.as_str())]).await;
        assert_eq!(code, StatusCode::OK, "{v}");
        (v["result"]["content"][0]["text"].as_str().unwrap_or("").to_string(), v["result"]["isError"].as_bool().unwrap_or(false))
    })
}

async fn finished(task: tokio::task::JoinHandle<(String, bool)>) -> (String, bool) {
    tokio::time::timeout(Duration::from_secs(20), task).await.expect("the tool call never hangs").unwrap()
}

async fn sign_in_cards(env: &Env) -> usize {
    messages(env, &env.a).await.iter().filter(|m| m.text.starts_with("Sign in needed")).count()
}

/// Rigel's QA of #269: the person's turn and a turn a closed CAPTCHA step started both asked for
/// the Instagram sign-in, and the person got two identical cards.
#[tokio::test]
async fn a_second_turn_asking_for_the_same_sign_in_steps_aside_and_the_first_hears_the_answer() {
    let env = setup().await;
    let first = ask_sign_in(&env, &turn_token(&env, "turn-person").await, "https://www.instagram.com/accounts/login/");
    let s = open_step(&env, &env.a).await;
    let id = s["id"].as_str().unwrap().to_string();
    wait_for("the first turn waiting", || async { step(&env, &id).await["waiting"] == true }).await;

    // Same site, another page of it, another turn of the same bot in the same chat
    let second = ask_sign_in(&env, &turn_token(&env, "turn-resumed").await, "https://www.instagram.com/?next=x");
    let (text, is_error) = finished(second).await;
    assert!(!is_error, "{text}");
    assert!(text.contains("already asked the person for this sign-in") && text.contains("Don't ask again"), "{text}");
    let (_, open) = call(&env.app, "GET", &format!("/api/human-steps?status=open&context_id={}", env.a), None).await;
    assert_eq!(open.as_array().unwrap().len(), 1, "one step: {open}");
    assert_eq!(sign_in_cards(&env).await, 1, "one card");
    assert_eq!(step(&env, &id).await["waiting"], true, "the first turn still waits on it");

    let (code, v) = call(&env.app, "POST", &format!("/api/human-steps/{id}/decline"), None).await;
    assert_eq!(code, StatusCode::OK, "{v}");
    assert_eq!(v["resumed"], "turn");
    let (text, is_error) = finished(first).await;
    assert!(!is_error, "{text}");
    assert!(text.contains("declined the step") && text.contains("Don't ask for it again in this turn unless the person brings it up"), "{text}");
}

/// A sign-in no turn waits on any more (the asking turn's wait ran out) is picked up by the next
/// turn that asks for the same site: it waits on that step and hears the answer.
#[tokio::test]
async fn a_turn_asking_for_a_sign_in_nobody_waits_on_any_more_waits_on_that_step() {
    let env = setup().await;
    env.state.human_steps.set_wait(Duration::from_millis(300));
    let (text, _) = finished(ask_sign_in(&env, &turn_token(&env, "turn-early").await, "https://www.instagram.com/accounts/login/")).await;
    assert!(text.contains("hasn't done the step yet"), "{text}");
    let s = open_step(&env, &env.a).await;
    let id = s["id"].as_str().unwrap().to_string();
    assert_eq!(step(&env, &id).await["waiting"], false);

    env.state.human_steps.set_wait(Duration::from_secs(30));
    let later = ask_sign_in(&env, &turn_token(&env, "turn-later").await, "https://www.instagram.com/accounts/login/");
    wait_for("the later turn waiting", || async { step(&env, &id).await["waiting"] == true }).await;
    assert_eq!(sign_in_cards(&env).await, 1, "no second card");
    let (code, v) = call(&env.app, "POST", &format!("/api/human-steps/{id}/done"), None).await;
    assert_eq!(code, StatusCode::OK, "{v}");
    assert_eq!(v["resumed"], "turn");
    let (text, is_error) = finished(later).await;
    assert!(!is_error && text.contains("The person says the step is done"), "{text}");
}

#[tokio::test]
async fn a_late_decline_tells_the_new_turn_not_to_ask_again() {
    let env = setup().await;
    env.state.human_steps.set_wait(Duration::from_millis(300));
    send_direct(&env, &env.a, &format!("{} REPLYTAG:h5", step_marker("sign_in", "LATE_DECLINE log in")), json!({})).await;
    wait_reply(&env, &env.a, "answer h5").await;
    let s = open_step(&env, &env.a).await;
    let (code, v) = call(&env.app, "POST", &format!("/api/human-steps/{}/decline", s["id"].as_str().unwrap()), None).await;
    assert_eq!(code, StatusCode::OK, "{v}");
    assert_eq!(v["resumed"], "new_turn");
    wait_for("the resumed turn", || async { !invocations_with("Step: LATE_DECLINE log in").is_empty() }).await;
    let prompt = invocations_with("Step: LATE_DECLINE log in").remove(0);
    assert!(prompt.contains("declined the browser step") && prompt.contains("Don't ask for it again unless the person brings it up"), "{prompt}");
}

/// Rigel's QA of #273: the dedupe is per site. While the bot's Instagram sign-in is open and
/// waited on, another turn of the same bot in the same chat asking for TikTok gets its own step
/// and card, waits on it, and neither answer reaches the other turn.
#[tokio::test]
async fn a_sign_in_for_another_site_gets_its_own_step_while_one_is_open() {
    let env = setup().await;
    let instagram = ask_sign_in(&env, &turn_token(&env, "turn-person").await, "https://www.instagram.com/accounts/login/");
    let s = open_step(&env, &env.a).await;
    let ig = s["id"].as_str().unwrap().to_string();
    wait_for("the Instagram turn waiting", || async { step(&env, &ig).await["waiting"] == true }).await;

    let tiktok = ask_sign_in(&env, &turn_token(&env, "turn-resumed").await, "https://www.tiktok.com/login");
    let open_steps = || async {
        let (_, open) = call(&env.app, "GET", &format!("/api/human-steps?status=open&context_id={}", env.a), None).await;
        open.as_array().unwrap().clone()
    };
    wait_for("a second open step", || async { open_steps().await.len() == 2 }).await;
    let tt = open_steps().await.into_iter().find(|s| s["id"] != ig.as_str()).unwrap();
    let tt_id = tt["id"].as_str().unwrap().to_string();
    assert!(tt["url"].as_str().unwrap_or("").starts_with("https://www.tiktok.com/"), "{tt}");
    wait_for("the TikTok turn waiting", || async { step(&env, &tt_id).await["waiting"] == true }).await;
    assert!(!tiktok.is_finished(), "the TikTok ask was not stepped aside as AlreadyAsked");
    assert_eq!(sign_in_cards(&env).await, 2, "one card per site");

    let (code, v) = call(&env.app, "POST", &format!("/api/human-steps/{tt_id}/done"), None).await;
    assert_eq!(code, StatusCode::OK, "{v}");
    assert_eq!(v["resumed"], "turn");
    let (text, is_error) = finished(tiktok).await;
    assert!(!is_error && text.contains("The person says the step is done"), "{text}");
    assert!(!text.contains("already asked"), "{text}");
    assert_eq!(step(&env, &ig).await["step"]["status"], "open", "Instagram is still open");
    assert!(!instagram.is_finished(), "the TikTok answer did not reach the Instagram turn");

    let (code, v) = call(&env.app, "POST", &format!("/api/human-steps/{ig}/decline"), None).await;
    assert_eq!(code, StatusCode::OK, "{v}");
    let (text, is_error) = finished(instagram).await;
    assert!(!is_error && text.contains("declined the step"), "{text}");
}

/// Uploads a small text file, as the composer does before sending; gives its id.
async fn upload(env: &Env, name: &str) -> String {
    let req = Request::builder()
        .method("POST")
        .uri(format!("/api/attachments?name={name}"))
        .header("content-type", "application/octet-stream")
        .body(Body::from(format!("contents of {name}\n")))
        .unwrap();
    let resp = env.app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let v: Value = serde_json::from_slice(&to_bytes(resp.into_body(), usize::MAX).await.unwrap()).unwrap();
    v["id"].as_str().unwrap().to_string()
}

/// 22m: while bot a waits on its "needs you in the browser" card in its 1:1, typed text and a file
/// sent to another bot leave the wait alone; a file sent to a returns the waiting turn at once
/// (not after the 290 s wait), the card closes as `left_for_message` (never "done") with the
/// browser handed back, and the message's own turn gets the file on its `[Attached files]` line.
#[tokio::test]
async fn a_file_sent_in_the_chat_returns_the_turn_waiting_on_its_step() {
    let env = setup().await;
    send_direct(&env, &env.a, &format!("{} REPLYTAG:w1", step_marker("other", "Upload the MP3 on rss.com")), json!({})).await;
    let s = open_step(&env, &env.a).await;
    let id = s["id"].as_str().unwrap().to_string();
    wait_for("the turn waiting", || async { step(&env, &id).await["waiting"] == true }).await;

    // Typed text (the person may be mid sign-in) and another bot's file don't wake it
    send_direct(&env, &env.a, "doing it now REPLYTAG:w0", json!({})).await;
    let other = upload(&env, "other.txt").await;
    send_direct(&env, &env.b, "for b REPLYTAG:wb", json!({"attachment_ids": [other]})).await;
    wait_reply(&env, &env.b, "answer wb").await;
    let st = step(&env, &id).await;
    assert_eq!((st["step"]["status"].as_str(), st["waiting"].as_bool()), (Some("open"), Some(true)), "{st}");

    let file = upload(&env, "episode.txt").await;
    let started = std::time::Instant::now();
    send_direct(&env, &env.a, "here it is REPLYTAG:w2", json!({"attachment_ids": [file]})).await;
    let first = wait_reply(&env, &env.a, "answer w1").await;
    assert!(started.elapsed() < Duration::from_secs(30), "returned at once, not after the wait");
    assert!(first.text.contains("sent a file in this chat") && first.text.contains("End this turn now"), "{}", first.text);
    assert!(!first.text.contains("TOOLERROR") && !first.text.contains("says the step is done"), "{}", first.text);
    let st = step(&env, &id).await;
    assert_eq!((st["step"]["status"].as_str(), st["waiting"].as_bool()), (Some("left_for_message"), Some(false)), "{st}");
    if let Some(target) = s["page_key"].as_str().or(s["sandbox_target"].as_str()) {
        assert!(!kwnt::server::human_steps::browser_is_held(&env.state, target).await, "the browser is the bot's again");
    }
    let card = messages(&env, &env.a).await.into_iter().find(|m| m.text.starts_with("Your help is needed")).unwrap();
    assert!(card.meta.as_deref().unwrap().contains("\"status\":\"left_for_message\""));
    assert!(!messages(&env, &env.a).await.iter().any(|m| m.sender_role == "user" && m.text == "Done"), "no Done reply is made up");

    // The message's own turn reads the file; the typed one still runs too
    wait_reply(&env, &env.a, "answer w2").await;
    // Any prompt carrying the tag (a later turn may quote it as history): one of them is w2's own, with the file
    let prompts = invocations_with("REPLYTAG:w2");
    assert!(prompts.iter().any(|p| p.contains("[Attached files]") && p.contains(&format!("id {file}"))), "{prompts:?}");
    wait_reply(&env, &env.a, "answer w0").await;
    let (code, _) = call(&env.app, "POST", &format!("/api/human-steps/{id}/done"), None).await;
    assert_eq!(code, StatusCode::CONFLICT, "closed once only");
}

/// 22m in a thread: a file sent to the same bot's 1:1 doesn't wake the thread's wait; one sent in
/// the thread does.
#[tokio::test]
async fn a_file_wakes_only_the_wait_in_its_own_thread() {
    let env = setup().await;
    let thread = env.state.db.create_thread(&env.a, "Podcast upload", "chat", None, "user").await.unwrap();
    let to_thread = |prompt: String, extra: Value| {
        let mut body = json!({"prompt": prompt, "sender_id": "user", "thread_id": thread.id});
        for (k, v) in extra.as_object().unwrap() {
            body[k] = v.clone();
        }
        let app = env.app.clone();
        async move {
            let (code, v) = call(&app, "POST", "/api/chat/send", Some(body)).await;
            assert_eq!(code, StatusCode::OK, "{v}");
        }
    };
    to_thread(format!("{} REPLYTAG:t1", step_marker("sign_in", "Sign in to rss.com")), json!({})).await;
    let s = open_step(&env, &thread.id).await;
    let id = s["id"].as_str().unwrap().to_string();
    wait_for("the thread turn waiting", || async { step(&env, &id).await["waiting"] == true }).await;

    let dm_file = upload(&env, "dm.txt").await;
    send_direct(&env, &env.a, "in the 1:1 REPLYTAG:t0", json!({"attachment_ids": [dm_file]})).await;
    let st = step(&env, &id).await;
    assert_eq!((st["step"]["status"].as_str(), st["waiting"].as_bool()), (Some("open"), Some(true)), "another chat of the same bot: {st}");

    let file = upload(&env, "thread.txt").await;
    to_thread("here REPLYTAG:t2".into(), json!({"attachment_ids": [file]})).await;
    let first = wait_reply(&env, &thread.id, "answer t1").await;
    assert!(first.text.contains("sent a file in this chat"), "{}", first.text);
    assert_eq!(step(&env, &id).await["step"]["status"], "left_for_message");
    wait_reply(&env, &thread.id, "answer t2").await;
    assert!(invocations_with("REPLYTAG:t2").iter().any(|p| p.contains("[Attached files]") && p.contains(&format!("id {file}"))));
}

/// sign-in-wall-uses-tools D: the person types in a bot's chat while sign-in cards kwnt raised by
/// itself are up there and no turn waits on them ("you have github mcp access!"). Those close as
/// `left_for_message`, so the "needs you" strip clears. A step the bot asked for, a CAPTCHA, a
/// step in another chat of the bot, and another bot's step stay open. (A step a turn still waits
/// on stays open on typed text: `a_file_sent_in_the_chat_returns_the_turn_waiting_on_its_step`.
/// A plain `other` step: `typed_text_leaves_a_plain_other_step_kwnt_raised_open`.) A bot may hold
/// at most MAX_OPEN_PER_KWANT (5) open steps, so Arch holds exactly five here.
#[tokio::test]
async fn typed_text_closes_the_sign_in_cards_kwnt_raised_that_nobody_waits_on() {
    use kwnt::db::human_steps::HumanStepPlace;
    let env = setup().await;
    let thread = env.state.db.create_thread(&env.a, "Elsewhere", "chat", None, "user").await.unwrap();
    let dm = |kwant: &str, turn: &str| HumanStepPlace {
        kwant_id: kwant.into(),
        direct_kwant_id: Some(kwant.into()),
        turn_id: Some(turn.into()),
        ..Default::default()
    };
    let make = |place: HumanStepPlace, kind: &'static str, source: &'static str| {
        let db = env.state.db.clone();
        async move { db.create_human_step_with_card(&place, kind, "Sign in to github.com", None, None, source, |_| None).await.unwrap().0.id }
    };
    let sign_in = make(dm(&env.a, "ended-1"), "sign_in", "auto").await;
    // The tools step carries its marker (fix_in "tools"), as ask_to_fix_tools raises it
    let tools_place = HumanStepPlace {
        tools: Some(kwnt::db::human_steps::ToolsFix { server_id: "mcp-gh".into(), server: "github".into() }),
        ..dm(&env.a, "ended-2")
    };
    let tools = make(tools_place, "other", "auto").await;
    let captcha = make(dm(&env.a, "ended-3"), "captcha", "auto").await;
    let asked = make(dm(&env.a, "ended-4"), "sign_in", "bot").await;
    let in_thread = make(HumanStepPlace { thread_id: Some(thread.id.clone()), ..dm(&env.a, "ended-5") }, "sign_in", "auto").await;
    let other_bot = make(dm(&env.b, "ended-6"), "sign_in", "auto").await;

    send_direct(&env, &env.a, "you have github mcp access! REPLYTAG:d1", json!({})).await;
    for (id, status) in [
        (&sign_in, "left_for_message"),
        (&tools, "left_for_message"),
        (&captcha, "open"),
        (&asked, "open"),
        (&in_thread, "open"),
        (&other_bot, "open"),
    ] {
        assert_eq!(step(&env, id).await["step"]["status"], status, "{id} should be {status}");
    }
}

/// sign-in-wall-uses-tools D: a plain `other` step kwnt raised without the tools marker isn't a
/// sign-in step, so typed text leaves it open while the sign-in card beside it closes. (Its own
/// test so the one above stays within MAX_OPEN_PER_KWANT open steps for Arch.)
#[tokio::test]
async fn typed_text_leaves_a_plain_other_step_kwnt_raised_open() {
    use kwnt::db::human_steps::HumanStepPlace;
    let env = setup().await;
    let make = |turn: &'static str, kind: &'static str| {
        let db = env.state.db.clone();
        let place = HumanStepPlace {
            kwant_id: env.a.clone(),
            direct_kwant_id: Some(env.a.clone()),
            turn_id: Some(turn.into()),
            ..Default::default()
        };
        async move { db.create_human_step_with_card(&place, kind, "Sign in to github.com", None, None, "auto", |_| None).await.unwrap().0.id }
    };
    let sign_in = make("ended-po-1", "sign_in").await;
    let plain_other = make("ended-po-2", "other").await;

    send_direct(&env, &env.a, "you have github mcp access! REPLYTAG:d2", json!({})).await;
    assert_eq!(step(&env, &sign_in).await["step"]["status"], "left_for_message");
    assert_eq!(step(&env, &plain_other).await["step"]["status"], "open");
}

/// A tools step (sign-in-wall-uses-tools B): kwnt raised it for a turn that already ended, so no
/// turn waits on it, in Arch's direct chat.
async fn tools_step(env: &Env, turn: &str, reason: &str) -> String {
    use kwnt::db::human_steps::{HumanStepPlace, ToolsFix};
    let place = HumanStepPlace {
        kwant_id: env.a.clone(),
        direct_kwant_id: Some(env.a.clone()),
        turn_id: Some(turn.into()),
        tools: Some(ToolsFix { server_id: "mcp-gh".into(), server: "github".into() }),
        ..Default::default()
    };
    let (s, created, _) = env.state.db.create_human_step_with_card(&place, "other", reason, None, None, "auto", |_| None).await.unwrap();
    assert!(created);
    assert_eq!(s.fix_in.as_deref(), Some("tools"));
    s.id
}

/// Rigel's F5: Done on a tools step starts exactly one new turn, told the tools were fixed.
#[tokio::test]
async fn done_on_a_tools_step_starts_one_turn_that_uses_the_tools() {
    let env = setup().await;
    let id = tools_step(&env, "tools-done-turn", "TOOLS_DONE_STEP the secret saved for github was rejected").await;
    let (code, v) = call(&env.app, "POST", &format!("/api/human-steps/{id}/done"), None).await;
    assert_eq!(code, StatusCode::OK, "{v}");
    assert_eq!(v["resumed"], "new_turn");
    wait_for("the resumed turn", || async { !invocations_with("Step: TOOLS_DONE_STEP").is_empty() }).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let turns = invocations_with("Step: TOOLS_DONE_STEP");
    assert_eq!(turns.len(), 1, "exactly one turn");
    assert!(turns[0].contains("[The person fixed your tools in Tools]\nStep: TOOLS_DONE_STEP"), "{}", turns[0]);
    assert!(turns[0].contains("using those tools rather than the browser"), "{}", turns[0]);
    assert_eq!(step(&env, &id).await["step"]["status"], "done");
}

/// Rigel's F5: Skip on a tools step starts exactly one new turn, told the person skipped fixing
/// those tools (not that it declined a browser step it asked for).
#[tokio::test]
async fn skip_on_a_tools_step_starts_one_turn_that_carries_on_without_them() {
    let env = setup().await;
    let id = tools_step(&env, "tools-skip-turn", "TOOLS_SKIP_STEP the secret saved for github was rejected").await;
    let (code, v) = call(&env.app, "POST", &format!("/api/human-steps/{id}/decline"), None).await;
    assert_eq!(code, StatusCode::OK, "{v}");
    assert_eq!(v["resumed"], "new_turn");
    wait_for("the resumed turn", || async { !invocations_with("Step: TOOLS_SKIP_STEP").is_empty() }).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let turns = invocations_with("Step: TOOLS_SKIP_STEP");
    assert_eq!(turns.len(), 1, "exactly one turn");
    assert!(turns[0].contains("[The person skipped fixing your github tools]\nStep: TOOLS_SKIP_STEP"), "{}", turns[0]);
    assert!(turns[0].contains("tell the person plainly what you can't do without them"), "{}", turns[0]);
    assert!(!turns[0].contains("browser step"), "{}", turns[0]);
    assert_eq!(step(&env, &id).await["step"]["status"], "declined");
}

/// signin-clears-siblings: a sign-in step no turn waits on any more, asked in `kwant`'s direct
/// chat in bot browser `browser`, as a turn that already ended left it.
async fn browser_step(env: &Env, kwant: &str, turn: &str, kind: &str, browser: &str, url: Option<&str>, reason: &str) -> String {
    use kwnt::db::human_steps::HumanStepPlace;
    let place = HumanStepPlace {
        kwant_id: kwant.into(),
        direct_kwant_id: Some(kwant.into()),
        turn_id: Some(turn.into()),
        sandbox_target: Some(browser.into()),
        ..Default::default()
    };
    let card = |s: &kwnt::db::human_steps::HumanStep| {
        Some((
            kwnt::db::models::NewMessage {
                channel_id: None,
                direct_kwant_id: Some(kwant.to_string()),
                sender_role: "kwant".into(),
                sender_id: kwant.to_string(),
                text: format!("Sign in needed: {}", s.reason),
                reasoning_content: None,
                tool_calls: None,
                tokens_used: 0,
            },
            kwnt::db::models::MessageExtra { thread_id: None, meta: Some(json!({"kind": "human_step", "human_step_id": s.id, "status": "open"})) },
        ))
    };
    let (s, created, _) = env.state.db.create_human_step_with_card(&place, kind, reason, url, None, "bot", card).await.unwrap();
    assert!(created, "{reason}");
    s.id
}

/// The person's kwant.jumpin.games, Dec 8: EpisodeLead's RSS.com sign-in was done in the team
/// browser, and PublishPrep's older ask for the same site in the same browser stayed open for
/// 42 h ("1 needs you" that said "Sign in"). Done on one now closes the other, says why in its
/// chat, and its bot carries on in a new turn.
#[tokio::test]
async fn done_on_a_sign_in_closes_the_same_sites_sign_in_in_the_same_browser() {
    let env = setup().await;
    let lead = env.state.db.get_kwant(&env.a).await.unwrap().unwrap().name;
    let sibling = browser_step(&env, &env.b, "sib-pp", "sign_in", "team-rss", Some("https://dashboard.rss.com/auth/sign-in/"), "SIB_RSS_PUBLISHPREP sign in to RSS.com").await;
    let done = browser_step(&env, &env.a, "sib-el", "sign_in", "team-rss", Some("https://rss.com/login"), "SIB_RSS_LEAD sign in to RSS.com").await;

    let (code, v) = call(&env.app, "POST", &format!("/api/human-steps/{done}/done"), None).await;
    assert_eq!(code, StatusCode::OK, "{v}");
    assert_eq!(v["closed_siblings"], json!([sibling]), "{v}");
    let sib = step(&env, &sibling).await["step"].clone();
    assert_eq!(sib["status"], "done");
    assert_eq!(sib["closed_reason"], format!("You signed in for {lead}"));
    assert!(step(&env, &done).await["step"].get("closed_reason").is_none(), "the person's own Done has no reason");

    // Its chat says why, as a step reply, and its card reads closed
    let msgs = messages(&env, &env.b).await;
    let why = msgs.iter().find(|m| m.meta.as_deref().is_some_and(|m| m.contains("closed_reason"))).expect("the closing line");
    let meta: Value = serde_json::from_str(why.meta.as_deref().unwrap()).unwrap();
    assert_eq!(meta["kind"], "human_step_reply");
    assert_eq!(meta["human_step_id"], sibling.as_str());
    assert_eq!(meta["closed_by_step"], done.as_str());
    assert_eq!(why.text, format!("You signed in for {lead}"));
    assert_eq!(why.sender_role, "system");
    let card = msgs.iter().find(|m| m.text.starts_with("Sign in needed")).unwrap();
    let card: Value = serde_json::from_str(card.meta.as_deref().unwrap()).unwrap();
    assert_eq!(card["status"], "done");

    // Its bot hears it in a new turn, told why; the Done's own bot too
    wait_for("the sibling's turn", || async { !invocations_with("Step: SIB_RSS_PUBLISHPREP").is_empty() }).await;
    wait_for("the lead's turn", || async { !invocations_with("Step: SIB_RSS_LEAD").is_empty() }).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let turns = invocations_with("Step: SIB_RSS_PUBLISHPREP");
    assert_eq!(turns.len(), 1, "one turn");
    assert!(turns[0].contains(&format!("Why: You signed in for {lead}")) && turns[0].contains("Look at the browser page again"), "{}", turns[0]);
    let (_, open) = call(&env.app, "GET", "/api/human-steps?status=open", None).await;
    assert_eq!(open.as_array().unwrap().len(), 0, "nothing needs the person: {open}");
}

/// A sibling whose turn still waits on it hears the Done in that turn, not a new one.
#[tokio::test]
async fn done_on_a_sign_in_wakes_a_turn_waiting_on_the_same_sites_sign_in() {
    let env = setup().await;
    let waiting = ask_sign_in(&env, &turn_token(&env, "sib-wait").await, "https://www.instagram.com/accounts/login/");
    let s = open_step(&env, &env.a).await;
    let id = s["id"].as_str().unwrap().to_string();
    wait_for("the turn waiting", || async { step(&env, &id).await["waiting"] == true }).await;
    // Bot b's sign-in in bot a's browser (a team browser both use), on another page of the site
    let done = browser_step(&env, &env.b, "sib-other", "sign_in", s["sandbox_target"].as_str().unwrap(), Some("https://instagram.com/"), "SIB_IG_OTHER").await;
    let (code, v) = call(&env.app, "POST", &format!("/api/human-steps/{done}/done"), None).await;
    assert_eq!(code, StatusCode::OK, "{v}");
    assert_eq!(v["closed_siblings"], json!([id]), "{v}");
    let (text, is_error) = finished(waiting).await;
    assert!(!is_error && text.contains("The person says the step is done"), "{text}");
    assert_eq!(step(&env, &id).await["step"]["status"], "done");
}

/// Only the same site in the same browser: another browser, another site, a step without a URL,
/// a CAPTCHA or a sign-in code on that site stay open, and a Decline closes nothing else.
/// The same-site sign-in belongs to B: a second ask by A in A's chat for rss.com would get A's
/// open one back (one open sign-in per bot, chat and site), and each bot keeps under
/// MAX_OPEN_PER_KWANT open steps.
#[tokio::test]
async fn done_on_a_sign_in_leaves_other_browsers_sites_and_kinds_open() {
    let env = setup().await;
    let rss = Some("https://dashboard.rss.com/auth/sign-in/");
    let others = [
        browser_step(&env, &env.b, "keep-1", "sign_in", "team-other", rss, "KEEP other browser").await,
        browser_step(&env, &env.b, "keep-2", "sign_in", "team-rss", Some("https://www.podbean.com/login"), "KEEP other site").await,
        browser_step(&env, &env.b, "keep-3", "sign_in", "team-rss", None, "KEEP no url").await,
        browser_step(&env, &env.a, "keep-4", "captcha", "team-rss", rss, "KEEP captcha").await,
        browser_step(&env, &env.a, "keep-5", "two_factor", "team-rss", rss, "KEEP code").await,
    ];
    let same = browser_step(&env, &env.b, "keep-6", "sign_in", "team-rss", Some("https://rss.com/"), "KEEP same site").await;
    let declined = browser_step(&env, &env.a, "keep-7", "sign_in", "team-rss", Some("https://rss.com/login"), "KEEP declined one").await;
    let (code, v) = call(&env.app, "POST", &format!("/api/human-steps/{declined}/decline"), None).await;
    assert_eq!(code, StatusCode::OK, "{v}");
    assert!(v.get("closed_siblings").is_some_and(|c| c == &json!([])), "a Decline closes nothing else: {v}");
    assert_eq!(step(&env, &same).await["step"]["status"], "open");

    let done = browser_step(&env, &env.a, "keep-8", "sign_in", "team-rss", Some("https://rss.com/login"), "KEEP done one").await;
    let (code, v) = call(&env.app, "POST", &format!("/api/human-steps/{done}/done"), None).await;
    assert_eq!(code, StatusCode::OK, "{v}");
    assert_eq!(v["closed_siblings"], json!([same]), "{v}");
    for id in &others {
        let s = step(&env, id).await["step"].clone();
        assert_eq!(s["status"], "open", "{s}");
    }
}

/// signin-clears-siblings 3: at startup, an ask an older kwnt left open after the same sign-in was
/// done later in its browser closes with why (no new turn); a lone ask, and one asked after the
/// Done (the bot met the wall again), stay open.
#[tokio::test]
async fn startup_closes_a_sign_in_left_open_after_the_same_sign_in_was_done() {
    let env = setup().await;
    let lead = env.state.db.get_kwant(&env.a).await.unwrap().unwrap().name;
    let orphan = browser_step(&env, &env.b, "heal-1", "sign_in", "team-rss", Some("https://dashboard.rss.com/auth/sign-in/"), "HEAL_ORPHAN sign in").await;
    // EpisodeLead's ask, done by a kwnt before this rule: straight in the table, nothing else closed
    let done = browser_step(&env, &env.a, "heal-2", "sign_in", "team-rss", Some("https://rss.com/login"), "HEAL_DONE sign in").await;
    assert!(env.state.db.close_human_step(&done, "done").await.unwrap());
    let lone = browser_step(&env, &env.b, "heal-3", "sign_in", "team-lone", Some("https://x.com/login"), "HEAL_LONE sign in").await;
    let before = browser_step(&env, &env.a, "heal-4", "sign_in", "team-y", Some("https://y.com/login"), "HEAL_BEFORE sign in").await;
    assert!(env.state.db.close_human_step(&before, "done").await.unwrap());
    tokio::time::sleep(Duration::from_millis(5)).await;
    let after = browser_step(&env, &env.b, "heal-5", "sign_in", "team-y", Some("https://y.com/login"), "HEAL_AFTER sign in").await;

    assert_eq!(kwnt::server::human_steps::heal_left_behind_sign_ins(&env.state).await, 1);
    let healed = step(&env, &orphan).await["step"].clone();
    assert_eq!((healed["status"].as_str(), healed["closed_reason"].as_str()), (Some("done"), Some(format!("You signed in for {lead}").as_str())));
    assert!(messages(&env, &env.b).await.iter().any(|m| m.meta.as_deref().is_some_and(|m| m.contains("closed_reason") && m.contains(&orphan))));
    for id in [&lone, &after] {
        assert_eq!(step(&env, id).await["step"]["status"], "open");
    }
    assert_eq!(kwnt::server::human_steps::heal_left_behind_sign_ins(&env.state).await, 0, "once");
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(invocations_with("Step: HEAL_ORPHAN").is_empty(), "no turn for an old ask");
}
