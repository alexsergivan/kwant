//! a-question-outlives-kwants-own-turns: kwant asked the person to check whether a step went out.
//! A turn kwant starts by itself, a later stop and a bot's message leave that question open; the
//! person's own message there (a Retry is one) or their Dismiss closes it. Any other stopped item
//! closes and is replaced as before.

use crate::chat_busy_send_test::{run_by_itself, CHECK, RETRY};
use crate::common::*;
use crate::restart_browser_step_test::{running, start};
use axum::http::StatusCode;
use kwnt::db::{
    continuity::RunningTurn,
    human_steps::HumanStepPlace,
    models::{MessageExtra, NewMessage},
    waiting::{WaitingItem, STOPPED},
};
use kwnt::server::{busy_retry, routes};
use serde_json::{json, Value};
use std::time::Duration;

/// Why a turn that kwant runs again by itself waited.
const LIMIT_IS_OVER: &str = "usage_limit";

/// The open stopped items, oldest first.
pub(crate) async fn open(env: &Env) -> Vec<WaitingItem> {
    env.state.db.list_waiting(None).await.unwrap().into_iter().filter(|i| i.kind.as_deref() == Some(STOPPED)).collect()
}

pub(crate) fn ids(items: &[WaitingItem]) -> Vec<&str> {
    items.iter().map(|i| i.id.as_str()).collect()
}

pub(crate) async fn idle(env: &Env) {
    wait_for("every turn to end", || async { env.state.turns.active_turns().is_empty() }).await;
}

/// Bot A's running reply meets a busy browser when it presses Send with `tool`.
async fn busy_send(env: &Env, tool: &str) {
    for _ in 0..600 {
        let turns = env.state.turns.active_turns();
        if let Some(t) = turns.iter().find(|t| t.kwant_id == env.a && t.state == "running") {
            busy_retry::note(&t.turn_id, tool, &json!({"action": "click", "name": "Send"}), true);
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("no running reply");
}

/// The person's message gets a reply that ends on a busy Send. Returns the question about it.
pub(crate) async fn question(env: &Env, tag: &str) -> WaitingItem {
    send_direct(env, &env.a, &format!("Post it HANGONCE:{tag}:2500 REPLYTAG:{tag}"), json!({})).await;
    busy_send(env, "browser_act").await;
    wait_reply(env, &env.a, &format!("answer {tag}")).await;
    idle(env).await;
    let mut items = open(env).await;
    assert!(items.len() == 1 && items[0].question.contains(CHECK), "{items:?}");
    items.remove(0)
}

/// A turn kwant starts by itself in bot A's chat, to its end.
async fn a_turn_of_its_own(env: &Env, tag: &str) {
    run_by_itself(env, format!("Read it REPLYTAG:{tag}"), LIMIT_IS_OVER).await;
    wait_reply(env, &env.a, &format!("answer {tag}")).await;
    idle(env).await;
}

/// kwant's line with `meta` in a channel, in a thread or in bot A's own chat. Returns its id.
pub(crate) async fn notice(env: &Env, channel: Option<&str>, thread: Option<&str>, meta: Value, line: &str) -> String {
    let direct = (channel.is_none() && thread.is_none()).then(|| env.a.clone());
    let notice = NewMessage {
        channel_id: channel.map(String::from),
        direct_kwant_id: direct,
        sender_role: "system".into(),
        sender_id: "kwnt".into(),
        text: line.into(),
        reasoning_content: None,
        tool_calls: None,
        tokens_used: 0,
    };
    let extra = MessageExtra { thread_id: thread.map(String::from), meta: Some(meta) };
    env.state.db.insert_message_with(&notice, &extra).await.unwrap().id
}

/// An open stopped item whose notice has `meta`, in the thread or in bot A's own chat.
pub(crate) async fn item(env: &Env, thread: Option<&str>, meta: Value, line: &str) -> WaitingItem {
    let notice = notice(env, None, thread, meta, line).await;
    let direct = thread.is_none().then_some(env.a.as_str());
    env.state.db.add_stopped(&env.a, None, direct, thread, Some(&notice), line, None).await.unwrap().0
}

/// A team of bot A alone. Returns its id and its chat's.
pub(crate) async fn team(env: &Env) -> (String, String) {
    let body = json!({"name": "posts", "lead_kwant_id": env.a, "member_kwants": [env.a]});
    let (s, team) = call(&env.app, "POST", "/api/teams", Some(body)).await;
    assert!(s.is_success(), "{team}");
    let (s, channels) = call(&env.app, "GET", "/api/channels", None).await;
    assert_eq!(s, StatusCode::OK, "{channels}");
    let mut listed = channels.as_array().or_else(|| channels["channels"].as_array()).unwrap().iter();
    let chat = listed.find(|c| c["name"] == "team-posts").expect("the team's chat")["id"].as_str().unwrap();
    (team["id"].as_str().unwrap().to_string(), chat.to_string())
}

/// What a busy Send leaves ([`question`] shows the real one).
pub(crate) fn may_have_sent() -> Value {
    json!({"kind": "browser_busy_stopped", "outward": true})
}

pub(crate) async fn thread(env: &Env) -> String {
    env.state.db.create_thread(&env.a, "The post", "chat", None, "person").await.unwrap().id
}

/// A message to `chat`, sent with `token` (a bot's) or by the person.
async fn write(env: &Env, chat: (&str, &str), token: Option<&str>) {
    let mut body = json!({"prompt": "Any news? REPLYTAG:cqnews", "sender_id": "user"});
    body[chat.0] = json!(chat.1);
    let bearer = token.map(|t| format!("Bearer {t}"));
    let headers: Vec<(&str, &str)> = bearer.iter().map(|b| ("authorization", b.as_str())).collect();
    let (s, v) = call_with(&env.app, "POST", "/api/chat/send", Some(body), &headers).await;
    assert_eq!(s, StatusCode::OK, "{v}");
}

/// The token bot A's turn holds.
pub(crate) async fn bot_token(env: &Env) -> String {
    start(env, &running(env, "check-question-bot")).await
}

// The question stays open

#[tokio::test]
async fn a_turn_kwant_starts_leaves_the_question_open() {
    let env = setup().await;
    let asked = question(&env, "cqone").await;
    a_turn_of_its_own(&env, "cqonelater").await;
    assert_eq!(ids(&open(&env).await), [asked.id.as_str()]);
}

#[tokio::test]
async fn a_turn_kwant_starts_leaves_a_restarts_question_open() {
    let env = setup().await;
    let step = json!({"id": "", "name": "browser_act", "args": "{\"name\":\"Send\"}", "read_only": false, "done": false});
    let turn = RunningTurn { browser_step: Some(step.to_string()), ..running(&env, "check-question-restart") };
    env.state.db.add_running_turn(&turn).await.unwrap();
    assert_eq!(routes::interrupt_running_turns(&env.state).await, 1);
    let asked = open(&env).await;
    assert!(asked.len() == 1 && asked[0].question.contains("Check whether it went out"), "{asked:?}");
    a_turn_of_its_own(&env, "cqrestart").await;
    assert_eq!(ids(&open(&env).await), ids(&asked));
}

/// The failure says Retry sends the message again, so it must not take the question's place.
#[tokio::test]
async fn a_later_failure_gets_its_own_item_beside_the_question() {
    let env = setup().await;
    let asked = question(&env, "cqfail").await;
    run_by_itself(&env, format!("Read it {}", late_error_marker("")), LIMIT_IS_OVER).await;
    wait_for("the failure's item", || async { open(&env).await.iter().any(|i| i.question.contains(RETRY)) }).await;
    idle(&env).await;
    let items = open(&env).await;
    assert_eq!(items.len(), 2, "{items:?}");
    assert_eq!(items[0].id, asked.id, "{items:?}");
    assert!(!items[1].question.contains(CHECK), "{items:?}");
}

#[tokio::test]
async fn questions_about_two_steps_both_stay() {
    let env = setup().await;
    let first = question(&env, "cqtwo").await;
    run_by_itself(&env, "Add the picture HANGONCE:cqtwomore:2500 REPLYTAG:cqtwomore".into(), LIMIT_IS_OVER).await;
    busy_send(&env, "browser_upload").await;
    wait_reply(&env, &env.a, "answer cqtwomore").await;
    idle(&env).await;
    let items = open(&env).await;
    assert_eq!(items.len(), 2, "{items:?}");
    assert_eq!(items[0].id, first.id, "{items:?}");
    assert!(items[1].question.contains(CHECK) && items[1].question.contains("browser_upload"), "{items:?}");
}

/// The person wrote it before the question came up, so it doesn't answer it.
#[tokio::test]
async fn a_message_that_was_already_waiting_leaves_the_question_open() {
    let env = setup().await;
    send_direct(&env, &env.a, "Post it HANGONCE:cqfirst:4000 REPLYTAG:cqfirst", json!({})).await;
    busy_send(&env, "browser_act").await;
    send_direct(&env, &env.a, "And the weather? REPLYTAG:cqsecond", json!({})).await;
    assert!(open(&env).await.is_empty(), "the first reply still runs");
    wait_reply(&env, &env.a, "answer cqsecond").await;
    idle(&env).await;
    let items = open(&env).await;
    assert!(items.len() == 1 && items[0].question.contains(CHECK), "{items:?}");
}

#[tokio::test]
async fn a_bots_message_leaves_the_question_open() {
    let env = setup().await;
    let asked = item(&env, None, may_have_sent(), CHECK).await;
    let token = bot_token(&env).await;
    write(&env, ("kwant_id", &env.a), Some(&token)).await;
    assert_eq!(ids(&open(&env).await), [asked.id.as_str()]);
}

#[tokio::test]
async fn a_bots_message_in_a_thread_leaves_the_question_open() {
    let env = setup().await;
    let thread = thread(&env).await;
    let asked = item(&env, Some(&thread), may_have_sent(), CHECK).await;
    let token = bot_token(&env).await;
    write(&env, ("thread_id", &thread), Some(&token)).await;
    assert_eq!(ids(&open(&env).await), [asked.id.as_str()]);
}

// Guards, green before the change too

/// The same tool again gives the same words: one question, the newer one.
#[tokio::test]
async fn the_same_question_again_replaces_the_older_one() {
    let env = setup().await;
    let first = question(&env, "cqsame").await;
    run_by_itself(&env, "Post it HANGONCE:cqsamemore:2500 REPLYTAG:cqsamemore".into(), LIMIT_IS_OVER).await;
    busy_send(&env, "browser_act").await;
    wait_reply(&env, &env.a, "answer cqsamemore").await;
    idle(&env).await;
    let items = open(&env).await;
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0].question, first.question);
    assert_ne!(items[0].id, first.id);
}

#[tokio::test]
async fn the_persons_message_closes_the_question() {
    let env = setup().await;
    question(&env, "cqperson").await;
    write(&env, ("kwant_id", &env.a), None).await;
    assert!(open(&env).await.is_empty(), "{:?}", open(&env).await);
}

#[tokio::test]
async fn the_persons_message_in_a_thread_closes_the_question() {
    let env = setup().await;
    let thread = thread(&env).await;
    item(&env, Some(&thread), may_have_sent(), CHECK).await;
    write(&env, ("thread_id", &thread), None).await;
    assert!(open(&env).await.is_empty(), "{:?}", open(&env).await);
}

#[tokio::test]
async fn dismiss_closes_the_question() {
    let env = setup().await;
    let asked = item(&env, None, may_have_sent(), CHECK).await;
    let (s, v) = call(&env.app, "POST", &format!("/api/waiting/{}/dismiss", asked.id), Some(json!({"kind": "stopped"}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(open(&env).await.is_empty());
}

#[tokio::test]
async fn the_persons_message_in_a_channel_closes_the_question() {
    let env = setup().await;
    let (_, chat) = team(&env).await;
    let notice = notice(&env, Some(&chat), None, may_have_sent(), CHECK).await;
    env.state.db.add_stopped(&env.a, Some(&chat), None, None, Some(&notice), CHECK, None).await.unwrap();
    write(&env, ("channel_id", &chat), None).await;
    assert!(open(&env).await.is_empty(), "{:?}", open(&env).await);
}

/// The channel is archived between the reply's note and its question: nobody is asked there.
#[tokio::test]
async fn a_question_in_a_channel_archived_meanwhile_closes_when_the_reply_ends() {
    let env = setup().await;
    let (team, chat) = team(&env).await;
    let body = json!({"prompt": "Post it HANGONCE:cqgone:3000 REPLYTAG:cqgone", "sender_id": "user", "channel_id": chat});
    let (s, v) = call(&env.app, "POST", "/api/chat/send", Some(body)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    wait_for("the reply to run", || async { env.state.turns.active_turns().iter().any(|t| t.kwant_id == env.a && t.state == "running") }).await;
    let notice = notice(&env, Some(&chat), None, may_have_sent(), CHECK).await;
    // As deleting the team does, without stopping the reply
    assert!(env.state.db.delete_team(&team).await.unwrap());
    env.state.db.add_stopped(&env.a, Some(&chat), None, None, Some(&notice), CHECK, None).await.unwrap();
    assert_eq!(open(&env).await.len(), 1);
    idle(&env).await;
    assert!(open(&env).await.is_empty(), "{:?}", open(&env).await);
}

/// Notices much like the question's, but with nothing that may have gone out.
#[tokio::test]
async fn an_ordinary_stop_is_replaced_by_the_next_and_closes_when_a_later_reply_ends() {
    let env = setup().await;
    let metas = [
        json!({"kind": "turn_failed"}),
        json!({"kind": "browser_busy_stopped", "outward": false}),
        json!({"kind": "turn_interrupted", "interrupted": true}),
    ];
    for (n, meta) in metas.into_iter().enumerate() {
        let stop = item(&env, None, meta, &format!("Stop {n}.")).await;
        assert_eq!(ids(&open(&env).await), [stop.id.as_str()], "only the newest");
        a_turn_of_its_own(&env, &format!("cqplain{n}")).await;
        assert!(open(&env).await.is_empty(), "stop {n} is over");
        item(&env, None, json!({"kind": "turn_failed"}), "The next one replaces this.").await;
    }
}

#[tokio::test]
async fn a_bots_message_still_closes_an_ordinary_stop() {
    let env = setup().await;
    item(&env, None, json!({"kind": "turn_failed"}), "The reply stopped.").await;
    let token = bot_token(&env).await;
    write(&env, ("kwant_id", &env.a), Some(&token)).await;
    assert!(open(&env).await.is_empty());
}

// check-question-comes-first: the lists say which open items are such a question, so a bot's row can show it first

/// The open stopped items of `path`'s list, each with its `check_question`, or `None` without the field.
async fn marks(env: &Env, path: &str, list: &str) -> Vec<(String, Option<bool>)> {
    let (s, v) = call(&env.app, "GET", path, None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let stopped = v[list].as_array().unwrap().iter().filter(|i| i["kind"] == "stopped");
    let mut marks: Vec<_> = stopped.map(|i| (i["id"].as_str().unwrap().to_string(), i.get("check_question").map(|c| c.as_bool().unwrap()))).collect();
    marks.sort();
    marks
}

fn sorted(mut marks: Vec<(String, Option<bool>)>) -> Vec<(String, Option<bool>)> {
    marks.sort();
    marks
}

#[tokio::test]
async fn the_lists_say_which_item_is_a_check_question() {
    let env = setup().await;
    let busy = item(&env, Some(&thread(&env).await), may_have_sent(), CHECK).await;
    let restart = json!({"kind": "turn_interrupted", "interrupted": true, "outward_step": "browser_act"});
    let restart = item(&env, Some(&thread(&env).await), restart, "Check whether it went out.").await;
    let stop = item(&env, None, json!({"kind": "turn_failed"}), "The reply stopped.").await;
    let expected = sorted(vec![(busy.id, Some(true)), (restart.id, Some(true)), (stop.id, None)]);
    assert_eq!(marks(&env, "/api/away", "waiting").await, expected);
    assert_eq!(marks(&env, "/api/inbox", "items").await, expected);
}

/// A guard, green before the change too: only a check question has the field.
#[tokio::test]
async fn an_ordinary_stop_and_a_sign_in_step_are_not_marked() {
    let env = setup().await;
    let harmless = item(&env, Some(&thread(&env).await), json!({"kind": "browser_busy_stopped", "outward": false}), "The browser was busy.").await;
    let stop = item(&env, None, json!({"kind": "turn_failed"}), "The reply stopped.").await;
    let place = HumanStepPlace { kwant_id: env.a.clone(), direct_kwant_id: Some(env.a.clone()), ..Default::default() };
    let site = Some("https://example.com/login");
    let step = env.state.db.create_human_step_with_card(&place, "sign_in", "Sign in to the shop", site, None, "bot", |_| None).await.unwrap().0;
    let expected = sorted(vec![(harmless.id, None), (stop.id, None), (step.id, None)]);
    assert_eq!(marks(&env, "/api/away", "waiting").await, expected);
}

// row-names-the-step-to-check: such an item also says what may have gone out, in a fixed word or two

/// A restart's notice about the step it cut off.
fn cut_off(tool: Value) -> Value {
    json!({"kind": "turn_interrupted", "interrupted": true, "outward_step": tool})
}

/// The card of item `id` in `path`'s list.
async fn card(env: &Env, path: &str, list: &str, id: &str) -> Value {
    let (s, v) = call(&env.app, "GET", path, None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v[list].as_array().unwrap().iter().find(|i| i["id"] == id).unwrap_or_else(|| panic!("no card {id}: {v}")).clone()
}

#[tokio::test]
async fn a_cut_off_send_says_what_may_have_gone_out() {
    let env = setup().await;
    for (tool, noun) in [
        ("mcp__slack__send_message", "Slack message"),
        ("mcp__kwnt__send_email", "email"),
        ("mcp__github__create_pull_request", "pull request"),
    ] {
        let asked = item(&env, Some(&thread(&env).await), cut_off(json!(tool)), "Check whether it went out.").await;
        for (path, list) in [("/api/away", "waiting"), ("/api/inbox", "items")] {
            let card = card(&env, path, list, &asked.id).await;
            assert_eq!(card["check_question"], true, "{card}");
            assert_eq!(card["check_noun"], noun, "{path} {tool}: {card}");
        }
    }
}

/// A guard, green before the change too: without a word for the step the card says only that it is
/// a check question, and nothing of the tool or its server reaches it.
#[tokio::test]
async fn a_step_without_a_word_for_it_gets_no_noun() {
    let env = setup().await;
    let unknown = [json!("mcp__acme__send_message"), json!("mcp__slack__post_thing"), json!("browser_act"), json!(7), json!({"a": "send_email"})];
    let mut asked = Vec::new();
    for tool in unknown {
        asked.push(item(&env, Some(&thread(&env).await), cut_off(tool), "Check whether it went out.").await.id);
    }
    // A busy browser's step names none for now, even beside a tool kwant has a word for
    let mut busy = may_have_sent();
    busy["outward_step"] = json!("send_email");
    asked.push(item(&env, Some(&thread(&env).await), busy, CHECK).await.id);
    for id in asked {
        for (path, list) in [("/api/away", "waiting"), ("/api/inbox", "items")] {
            let card = card(&env, path, list, &id).await;
            assert_eq!(card["check_question"], true, "{card}");
            assert!(card.get("check_noun").is_none(), "{card}");
            assert!(!card.to_string().contains("acme") && !card.to_string().contains("post_thing"), "{card}");
        }
    }
}

/// A guard, green before the change too: only a check question can have a noun.
#[tokio::test]
async fn an_item_that_asks_no_check_has_no_noun() {
    let env = setup().await;
    let failed = json!({"kind": "turn_failed", "outward_step": "send_email"});
    let failed = item(&env, Some(&thread(&env).await), failed, "The reply stopped.").await;
    let harmless = item(&env, Some(&thread(&env).await), json!({"kind": "turn_interrupted", "interrupted": true}), "The reply stopped.").await;
    for id in [failed.id, harmless.id] {
        let card = card(&env, "/api/away", "waiting", &id).await;
        assert!(card.get("check_question").is_none() && card.get("check_noun").is_none(), "{card}");
    }
}
