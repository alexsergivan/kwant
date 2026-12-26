//! chat-retry-says-check-the-send: in a person's own chat, a reply that fails right after a browser
//! step that met a busy browser and may have sent something. The person gets one item in Needs you,
//! which says to check the step first; the failure, its reason and its Retry stay in the chat; and
//! nothing runs the message again by itself. Any other failed reply reads as before.

use crate::common::*;
use crate::lost_browser_answer_test::{scroll_while_a_person_has_the_browser, token_of_running};
use crate::restart_browser_step_test::{env_with, FakeBrowser};
use kwnt::db::{
    models::Message,
    parked::{NewParkedTurn, ParkedTurn},
    waiting::STOPPED,
};
use kwnt::drivers::RuntimeEvent;
use kwnt::server::{busy_retry, parked, routes};
use serde_json::{json, Value};
use std::time::Duration;
use tokio::sync::broadcast::{error::TryRecvError, Receiver};

pub(crate) const CHECK: &str = "Check whether it went through";
pub(crate) const RETRY: &str = "Retry in the chat sends your message again";

fn send() -> Value {
    json!({"action": "click", "name": "Send"})
}

fn harmless() -> Value {
    json!({"action": "scroll"})
}

/// Sends `prompt` to bot A's chat; while the reply runs, its last browser step meets a busy
/// browser (noted as a browser tool call notes it). Returns the turn's id.
async fn send_with_busy_step(env: &Env, prompt: &str, step: Value) -> String {
    send_direct(env, &env.a, prompt, json!({})).await;
    note_busy_step(env, step).await
}

/// Bot A's running reply meets a busy browser at `step`. Returns the turn's id.
async fn note_busy_step(env: &Env, step: Value) -> String {
    for _ in 0..600 {
        let turns = env.state.turns.active_turns();
        if let Some(t) = turns.iter().find(|t| t.kwant_id == env.a && t.state == "running") {
            busy_retry::note(&t.turn_id, "browser_act", &step, true);
            return t.turn_id.clone();
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("no running reply");
}

/// How a reply ended: the chat, what is parked, and the open Needs-you lines.
pub(crate) struct End {
    pub(crate) chat: Vec<Message>,
    /// Still waiting to run: a turn that ran keeps its row (`run_by_itself` leaves one).
    pub(crate) parked: Vec<ParkedTurn>,
    pub(crate) asks: Vec<String>,
    /// Needs-you items opened since `rx` was made, also ones closed again since.
    opened: usize,
}

pub(crate) async fn ended(env: &Env, rx: Receiver<RuntimeEvent>) -> End {
    ended_in(env, rx, &env.a).await
}

/// [`ended`], for the reply in `chat`.
pub(crate) async fn ended_in(env: &Env, mut rx: Receiver<RuntimeEvent>, chat: &str) -> End {
    wait_for("the reply to end", || async { env.state.turns.active_turns().is_empty() }).await;
    let items = env.state.db.list_waiting(None).await.unwrap();
    let mut opened = 0;
    loop {
        match rx.try_recv() {
            Ok(RuntimeEvent::WaitingUpdated { item }) => opened += usize::from(item["status"] != "closed"),
            Ok(_) | Err(TryRecvError::Lagged(_)) => {}
            Err(_) => break,
        }
    }
    End {
        chat: messages(env, chat).await,
        parked: env.state.db.list_parked().await.unwrap().into_iter().filter(|p| p.status == "pending").collect(),
        asks: items.into_iter().filter(|i| i.kind.as_deref() == Some(STOPPED)).map(|i| i.question).collect(),
        opened,
    }
}

impl End {
    fn with_meta(&self, needle: &str) -> Vec<&Message> {
        self.chat.iter().filter(|m| m.meta.as_deref().is_some_and(|x| x.contains(needle))).collect()
    }

    /// One ask, to check the step first; `reason` is still in the chat on the line Retry is offered on.
    pub(crate) fn asks_to_check(&self, kind: &str, reason: &str) {
        assert_eq!(self.asks.len(), 1, "one item: {:?}", self.asks);
        assert!(self.asks[0].contains(CHECK) && !self.asks[0].contains(RETRY), "{}", self.asks[0]);
        assert_eq!(self.opened, 1, "and only ever one");
        let failed = self.with_meta(&format!("\"{kind}\""));
        assert_eq!(failed.len(), 1, "{:#?}", self.chat);
        assert!(failed[0].text.contains(reason), "{}", failed[0].text);
        let notes = self.with_meta("browser_busy_stopped");
        assert_eq!(notes.len(), 1, "{:#?}", self.chat);
        assert_eq!(notes[0].text, self.asks[0], "the chat says it too");
    }

    /// One ask, the failure's own, with nothing about a step to check.
    pub(crate) fn asks_as_before(&self) {
        assert_eq!(self.asks.len(), 1, "one item: {:?}", self.asks);
        assert!(self.asks[0].contains(RETRY) && !self.asks[0].contains(CHECK), "{}", self.asks[0]);
        assert!(self.with_meta("browser_busy").is_empty(), "{:#?}", self.chat);
    }
}

/// Nothing waits to run, and nothing runs the message again.
pub(crate) async fn not_run_again(env: &Env, end: &End, tag: &str) {
    assert!(end.parked.is_empty(), "{:?}", end.parked);
    assert_eq!(parked::run_due(&env.state, chrono::Utc::now() + chrono::Duration::days(1)).await, 0);
    assert_eq!(invocations_with(tag).len(), 1, "it ran once");
}

fn limit() -> String {
    late_error_marker(&format!("Claude AI usage limit reached|{}", chrono::Utc::now().timestamp() + 3600))
}

/// The engine reports the browser step, as claude does when the model calls a tool.
fn reported_step(id: &str) -> String {
    stream_lines_marker(&[json!({"type": "assistant", "message": {"id": format!("msg_{id}"), "content": [
        {"type": "tool_use", "id": format!("toolu_{id}"), "name": "mcp__kwnt_tools__browser_act", "input": {"action": "click"}}]}})])
}

#[tokio::test]
async fn a_reply_whose_program_dies_after_a_busy_send_says_to_check_it_first() {
    let env = setup().await;
    let rx = env.state.event_sender.subscribe();
    send_with_busy_step(&env, &format!("Post it CBSDIES HANGONCE:cbsdies:2500 {}", late_error_marker("")), send()).await;
    let end = ended(&env, rx).await;
    end.asks_to_check("turn_failed", "Couldn't finish this reply");
    not_run_again(&env, &end, "CBSDIES").await;
}

/// The engine said nothing about the step, so only the browser knows a send may have gone out.
#[tokio::test]
async fn a_usage_limit_after_a_busy_send_asks_and_does_not_run_again_by_itself() {
    let env = setup().await;
    let rx = env.state.event_sender.subscribe();
    send_with_busy_step(&env, &format!("Post it CBSLIMIT HANGONCE:cbslimit:2500 {}", limit()), send()).await;
    let end = ended(&env, rx).await;
    end.asks_to_check("turn_failed", "usage");
    not_run_again(&env, &end, "CBSLIMIT").await;
}

#[tokio::test]
async fn a_usage_limit_after_a_reported_busy_send_says_to_check_it_first() {
    let env = setup().await;
    let rx = env.state.event_sender.subscribe();
    let prompt = format!("Post it CBSTOLD {} HANGONCE:cbstold:2500 {}", reported_step("cbstold"), limit());
    send_with_busy_step(&env, &prompt, send()).await;
    let end = ended(&env, rx).await;
    end.asks_to_check("turn_failed", "usage");
    not_run_again(&env, &end, "CBSTOLD").await;
}

#[tokio::test]
async fn a_lost_sign_in_after_a_busy_send_keeps_its_account_fix() {
    let env = setup().await;
    let rx = env.state.event_sender.subscribe();
    let lost = late_error_marker("Not logged in · Please run /login");
    send_with_busy_step(&env, &format!("Post it CBSLOGIN HANGONCE:cbslogin:2500 {lost}"), send()).await;
    let end = ended(&env, rx).await;
    end.asks_to_check("turn_failed", "");
    let meta: Value = serde_json::from_str(end.with_meta("\"turn_failed\"")[0].meta.as_deref().unwrap()).unwrap();
    assert!(meta["account"]["fix"].is_string(), "the chat's main action still fixes the account: {meta}");
    not_run_again(&env, &end, "CBSLOGIN").await;
}

#[tokio::test]
async fn an_empty_reply_after_a_busy_send_says_to_check_it_first() {
    let env = setup().await;
    let rx = env.state.event_sender.subscribe();
    // "ICA=" is two spaces
    send_with_busy_step(&env, "Post it CBSEMPTY HANGONCE:cbsempty:2500 REPLYTEXT:ICA=", send()).await;
    let end = ended(&env, rx).await;
    end.asks_to_check("turn_failed", "its model returned an empty reply");
    not_run_again(&env, &end, "CBSEMPTY").await;
}

/// A silent reply is started over once, but not when a send may have gone out.
#[tokio::test]
async fn a_reply_that_goes_silent_after_a_busy_send_is_not_started_over() {
    let env = setup().await;
    env.state.db.set_setting(routes::STALL_SETTING, "2").await.unwrap();
    let rx = env.state.event_sender.subscribe();
    send_with_busy_step(&env, "Post it CBSSILENT HANGONCE:cbssilent:20000 REPLYTAG:cbssilent", send()).await;
    let end = ended(&env, rx).await;
    end.asks_to_check("turn_stalled", "");
    not_run_again(&env, &end, "CBSSILENT").await;
}

// A reply that ends normally, its last step a busy one

impl End {
    /// One ask, opened once and still open; the chat says it too.
    pub(crate) fn keeps_one_ask(&self, needle: &str) {
        assert!(self.asks.len() == 1 && self.asks[0].contains(needle), "{:?}", self.asks);
        assert_eq!(self.opened, 1, "and only ever one");
        let notes = self.with_meta("browser_busy_stopped");
        assert!(notes.len() == 1 && notes[0].text == self.asks[0], "{:#?}", self.chat);
    }
}

/// The marker that makes the fake CLI reply exactly `text`.
pub(crate) fn replies(text: &str) -> String {
    use base64::Engine;
    format!("REPLYTEXT:{}", base64::engine::general_purpose::STANDARD.encode(text))
}

/// A turn of bot A's chat that no message of the person starts (their message closes what waits there).
pub(crate) async fn run_by_itself(env: &Env, prompt: String, reason: &'static str) {
    let now = chrono::Utc::now();
    let turn = NewParkedTurn {
        kwant_id: env.a.clone(),
        channel_id: None,
        direct_kwant_id: Some(env.a.clone()),
        thread_id: None,
        delegation_id: None,
        depth: 0,
        prompt,
        retry_at: now,
        reason,
    };
    env.state.db.park_turn(&turn).await.unwrap().expect("parked");
    assert_eq!(parked::run_due(&env.state, now + chrono::Duration::seconds(1)).await, 1);
}

#[tokio::test]
async fn a_reply_that_ends_on_a_busy_send_keeps_its_one_ask() {
    let env = setup().await;
    let rx = env.state.event_sender.subscribe();
    send_with_busy_step(&env, "Post it CBSDONE HANGONCE:cbsdone:2500 REPLYTAG:cbsdone", send()).await;
    let end = ended(&env, rx).await;
    end.keeps_one_ask(CHECK);
    not_run_again(&env, &end, "CBSDONE").await;
}

/// The reply's own last line would be a second item.
#[tokio::test]
async fn a_reply_that_ends_on_a_busy_send_and_says_blocked_keeps_one_ask() {
    let env = setup().await;
    let rx = env.state.event_sender.subscribe();
    let reply = replies("The text is ready.\n\nBlocked: there is no picture yet. Add one to the chat.");
    send_with_busy_step(&env, &format!("Post it CBSBLOCKED HANGONCE:cbsblocked:2500 {reply}"), send()).await;
    let end = ended(&env, rx).await;
    end.keeps_one_ask(CHECK);
    assert_eq!(env.state.db.list_waiting(None).await.unwrap().len(), 1, "nothing else waits on the person");
}

/// Decide-first holds the reply; the decided one is the same reply to the person.
#[tokio::test]
async fn a_held_reply_that_ended_on_a_busy_send_keeps_its_one_ask() {
    let env = setup().await;
    let rx = env.state.event_sender.subscribe();
    let reply = replies("Three directions are ready.\n\nTwo decisions for you:\n1. A, B or C?\n2. FM monogram or plain?");
    send_with_busy_step(&env, &format!("Make three directions CBSHELD HANGONCE:cbsheld:2500 {reply}"), send()).await;
    wait_for("the decided reply", || async {
        messages(&env, &env.a).await.iter().any(|m| m.meta.as_deref().is_some_and(|x| x.contains("\"decide_first\"")))
    })
    .await;
    ended(&env, rx).await.keeps_one_ask(CHECK);
}

#[tokio::test]
async fn a_reply_still_busy_after_its_retries_keeps_its_one_ask() {
    let env = setup().await;
    let rx = env.state.event_sender.subscribe();
    run_by_itself(&env, "Read it CBSSPENT HANGONCE:cbsspent:2500 REPLYTAG:cbsspent".into(), busy_retry::REASON_2).await;
    note_busy_step(&env, harmless()).await;
    let end = ended(&env, rx).await;
    end.keeps_one_ask("the browser stayed busy");
    not_run_again(&env, &end, "CBSSPENT").await;
}

/// The busy step was harmless and the reply didn't end on it: the person may have done the rest.
#[tokio::test]
async fn a_reply_whose_step_was_refused_after_a_harmless_busy_one_is_not_run_again() {
    let env = env_with(&FakeBrowser::default()).await;
    let rx = env.state.event_sender.subscribe();
    let prompt = "Read it CBSREFUSED HANGONCE:cbsrefused:12000 REPLYTAG:cbsrefused";
    send_with_busy_step(&env, prompt, harmless()).await;
    let token = token_of_running(&env, &env.a).await;
    scroll_while_a_person_has_the_browser(&env, &env.a, token).await;
    let end = ended(&env, rx).await;
    not_run_again(&env, &end, "CBSREFUSED").await;
    assert!(end.asks.is_empty() && end.opened == 0, "{:?}", end.asks);
    assert!(end.with_meta("browser_busy").is_empty(), "{:#?}", end.chat);
}

// Guards, green before the change too

#[tokio::test]
async fn a_reply_that_ends_on_a_harmless_busy_step_still_runs_again_by_itself() {
    let env = setup().await;
    let rx = env.state.event_sender.subscribe();
    send_with_busy_step(&env, "Read it CBSAGAIN HANGONCE:cbsagain:2500 REPLYTAG:cbsagain", harmless()).await;
    let end = ended(&env, rx).await;
    assert_eq!(end.parked.iter().map(|p| p.reason.as_str()).collect::<Vec<_>>(), [busy_retry::REASON_1], "{:#?}", end.chat);
    assert!(end.asks.is_empty(), "nothing to do: {:?}", end.asks);
}

#[tokio::test]
async fn a_reply_that_fails_after_a_harmless_busy_step_reads_as_before() {
    let env = setup().await;
    let rx = env.state.event_sender.subscribe();
    send_with_busy_step(&env, &format!("Read it CBSREAD HANGONCE:cbsread:2500 {}", late_error_marker("")), harmless()).await;
    let end = ended(&env, rx).await;
    end.asks_as_before();
    not_run_again(&env, &end, "CBSREAD").await;
}

#[tokio::test]
async fn a_usage_limit_after_a_harmless_busy_step_still_waits_for_the_reset() {
    let env = setup().await;
    let rx = env.state.event_sender.subscribe();
    send_with_busy_step(&env, &format!("Read it CBSWAIT HANGONCE:cbswait:2500 {}", limit()), harmless()).await;
    let end = ended(&env, rx).await;
    assert_eq!(end.parked.len(), 1, "it runs again when the limit resets: {:#?}", end.chat);
    assert!(end.asks.is_empty(), "nothing to do: {:?}", end.asks);
}

/// Settles the brief's question for the ordinary case: a step the engine reported already keeps a
/// limited reply from running again by itself, whatever the step was.
#[tokio::test]
async fn a_usage_limit_after_a_step_the_engine_reported_never_runs_again_by_itself() {
    let env = setup().await;
    let rx = env.state.event_sender.subscribe();
    let prompt = format!("Read it CBSSEEN {} HANGONCE:cbsseen:2500 {}", reported_step("cbsseen"), limit());
    send_with_busy_step(&env, &prompt, harmless()).await;
    let end = ended(&env, rx).await;
    end.asks_as_before();
    not_run_again(&env, &end, "CBSSEEN").await;
}

#[tokio::test]
async fn a_reply_the_person_stopped_after_a_busy_send_asks_nothing() {
    let env = setup().await;
    let rx = env.state.event_sender.subscribe();
    let turn = send_with_busy_step(&env, "Post it CBSSTOP HANGONCE:cbsstop:20000 REPLYTAG:cbsstop", send()).await;
    let (s, v) = call(&env.app, "POST", "/api/chat/cancel", Some(json!({"turn_id": turn}))).await;
    assert_eq!(s, axum::http::StatusCode::OK, "{v}");
    let end = ended(&env, rx).await;
    assert!(end.asks.is_empty() && end.opened == 0, "{:?}", end.asks);
    assert!(end.with_meta("browser_busy").is_empty(), "{:#?}", end.chat);
    assert_eq!(end.with_meta("stopped_by_person").len(), 1, "{:#?}", end.chat);
}

/// What stopped in the chat before a reply still closes when that reply finishes.
#[tokio::test]
async fn an_older_stop_still_closes_when_a_later_reply_ends() {
    let env = setup().await;
    let a = Some(env.a.as_str());
    let older = env.state.db.add_stopped(&env.a, None, a, None, Some("m1"), "The reply stopped.", None).await.unwrap().0;
    let mut rx = env.state.event_sender.subscribe();
    run_by_itself(&env, "Read it CBSLATER REPLYTAG:cbslater".into(), "usage_limit").await;
    wait_reply(&env, &env.a, "answer cbslater").await;
    wait_for("the reply to end", || async { env.state.turns.active_turns().is_empty() }).await;
    assert!(env.state.db.list_waiting(None).await.unwrap().is_empty());
    let mut why = None;
    loop {
        match rx.try_recv() {
            Ok(RuntimeEvent::WaitingUpdated { item }) if item["id"] == older.id => why = Some(item["reason"].clone()),
            Ok(_) | Err(TryRecvError::Lagged(_)) => {}
            Err(_) => break,
        }
    }
    assert_eq!(why, Some(json!("later_reply")));
}
