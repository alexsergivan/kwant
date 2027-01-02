//! Waiting on the person (F10): claude's own `AskUserQuestion` lands in the questions table, a
//! turn that ends waiting on the person gets one reminder later, answering or the person writing
//! cancels it (a card that stays open keeps it), and `GET /api/waiting` (person-only) lists what
//! waits. A fake claude CLI on PATH answers as the bot named in its system prompt ("You are <name>, …")
//! from `$KWNT_TEST_BEHAVE/<name>`;
//! a first line "ASK:<question>" makes it call `AskUserQuestion` (choices Yes / No) before it
//! replies with the rest. Its own test binary: it changes PATH.

#[path = "common/exe.rs"]
mod exe;

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use chrono::{Duration as Hours, Utc};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{models::Message, questions::QuestionPlace, waiting::NewWaitingItem, Database},
    drivers::RuntimeEvent,
    router::LayaRouter,
    server::{continuity::SelfScope, create_router, mcp_runtime, waiting, AppState},
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;
use tower::ServiceExt;

const FAKE_CLAUDE: &str = r#"#!/bin/sh
case "$1" in
  auth) echo '{"loggedIn":true}'; exit 0 ;;
esac
me=$(printf '%s\n' "$@" | sed -n 's/.*You are \([A-Za-z0-9]*\), .*/\1/p' | head -n 1)
file="$KWNT_TEST_BEHAVE/$me"
if [ ! -f "$file" ]; then
  echo '{"type":"result","is_error":false,"num_turns":1,"result":"Done."}'
  exit 0
fi
first=$(head -n 1 "$file")
case "$first" in
  ASK:*)
    q="${first#ASK:}"
    tu="tu_$(date +%s%N)"
    printf '{"type":"assistant","message":{"content":[{"type":"tool_use","id":"%s","name":"AskUserQuestion","input":{"questions":[{"question":"%s","header":"Q","multiSelect":false,"options":[{"label":"Yes","description":"go"},{"label":"No","description":"stop"}]}]}}]}}\n' "$tu" "$q"
    printf '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"%s","is_error":true,"content":"no tty"}]}}\n' "$tu"
    out=$(tail -n +2 "$file" | sed -e ':a' -e 'N' -e '$!ba' -e 's/\n/\\n/g') ;;
  *) out=$(sed -e ':a' -e 'N' -e '$!ba' -e 's/\n/\\n/g' "$file") ;;
esac
printf '{"type":"result","is_error":false,"num_turns":1,"result":"%s"}\n' "$out"
"#;

fn behave_dir() -> &'static PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let root = tempfile::tempdir().unwrap().keep();
        let (bin, behave) = (root.join("bin"), root.join("behave"));
        for d in [&bin, &behave] {
            std::fs::create_dir_all(d).unwrap();
        }
        let fake = bin.join("claude");
        exe::write_executable(&fake, FAKE_CLAUDE);
        std::env::set_var("KWNT_TEST_BEHAVE", &behave);
        std::env::set_var("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()));
        behave
    })
}

/// What bot `name` replies (see the module doc); names are unique per test.
fn behave(name: &str, reply: &str) {
    std::fs::write(behave_dir().join(name), reply).unwrap();
}

async fn call(app: &Router, method: &str, uri: &str, body: Option<Value>, bearer: Option<&str>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri).header("content-type", "application/json");
    if let Some(t) = bearer {
        req = req.header("authorization", format!("Bearer {t}"));
    }
    let resp = app
        .clone()
        .oneshot(req.body(body.map(|v| Body::from(v.to_string())).unwrap_or_else(Body::empty)).unwrap())
        .await
        .unwrap();
    let s = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (s, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

struct Env {
    app: Router,
    state: AppState,
    _tmp: tempfile::TempDir,
}

async fn setup() -> Env {
    behave_dir();
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let db = Database::init(&data).await.unwrap();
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
    Env { app: create_router(state.clone()), state, _tmp: tmp }
}

async fn add_bot(env: &Env, name: &str) -> String {
    let (s, v) = call(&env.app, "POST", "/api/kwants", Some(json!({"name": name, "title": "Specialist", "persona_prompt": "", "soul": "", "avatar_sprite": "default", "driver_type": "cli", "preferred_model": "claude"})), None).await;
    assert!(s.is_success(), "{s} {v}");
    v["id"].as_str().or(v["kwant"]["id"].as_str()).unwrap().to_string()
}

/// The person writes in `bot`'s direct chat and the bot's turn runs to its end.
async fn say_to(env: &Env, bot: &str, prompt: &str) {
    let (s, v) = call(&env.app, "POST", "/api/chat/send", Some(json!({"kwant_id": bot, "prompt": prompt, "sender_id": "user"})), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    settle(env).await;
}

async fn messages(env: &Env, bot: &str) -> Vec<Message> {
    env.state.db.list_messages(bot, 200).await.unwrap()
}

fn meta(m: &Message) -> Value {
    m.meta.as_deref().and_then(|s| serde_json::from_str(s).ok()).unwrap_or(Value::Null)
}

fn reminders(msgs: &[Message]) -> usize {
    msgs.iter().filter(|m| meta(m)["kind"] == "waiting_reminder").count()
}

async fn settle(env: &Env) {
    let mut quiet = 0;
    for _ in 0..400 {
        quiet = if env.state.turns.active_turns().is_empty() { quiet + 1 } else { 0 };
        if quiet >= 10 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the turn never ended");
}

async fn waiting_list(env: &Env) -> Vec<Value> {
    let (s, v) = call(&env.app, "GET", "/api/waiting", None, None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v["items"].as_array().cloned().unwrap_or_default()
}

/// One day and a bit from now: past any reminder scheduled with the default 24 h.
fn tomorrow() -> chrono::DateTime<Utc> {
    Utc::now() + Hours::hours(25)
}

#[tokio::test]
async fn claude_ask_user_question_is_a_question_and_is_reminded_once() {
    let env = setup().await;
    let bot = add_bot(&env, "Asker1").await;
    behave("Asker1", "ASK:Ship the release tonight?\nI asked whether to ship tonight.");
    say_to(&env, &bot, "get the release ready").await;

    let open = env.state.db.list_questions(Some("open"), None, None).await.unwrap();
    assert_eq!(open.len(), 1, "{open:?}");
    let q = &open[0];
    assert_eq!((q.question.as_str(), q.choice_list()), ("Ship the release tonight?", vec!["Yes".to_string(), "No".to_string()]));
    assert_eq!((q.kwant_id.as_str(), q.direct_kwant_id.as_deref()), (bot.as_str(), Some(bot.as_str())));
    let msgs = messages(&env, &bot).await;
    let card = msgs.iter().find(|m| Some(&m.id) == q.message_id.as_ref()).expect("the question has a card");
    assert_eq!((meta(card)["kind"].as_str(), meta(card)["status"].as_str()), (Some("ask_user"), Some("open")));

    // Waiting on the person, with one reminder in about a day
    let items = waiting_list(&env).await;
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!((items[0]["kind"].as_str(), items[0]["question_id"].as_str()), (Some("question"), Some(q.id.as_str())));
    let at: chrono::DateTime<Utc> = serde_json::from_value(items[0]["follow_up_at"].clone()).unwrap();
    assert!(at > Utc::now() + Hours::hours(23) && at < tomorrow(), "{at}");

    // Not before it's due; then once, never twice
    assert_eq!(waiting::run_due(&env.state, Utc::now()).await, 0);
    assert_eq!(waiting::run_due(&env.state, tomorrow()).await, 1);
    assert_eq!(waiting::run_due(&env.state, tomorrow() + Hours::hours(48)).await, 0);
    let msgs = messages(&env, &bot).await;
    assert_eq!(reminders(&msgs), 1);
    let r = msgs.iter().find(|m| meta(m)["kind"] == "waiting_reminder").unwrap();
    assert!(r.text.contains("Ship the release tonight?") && r.sender_role == "kwant", "{}", r.text);
    // A reminder isn't a turn and ends no turn: nothing new is scheduled from it
    settle(&env).await;
    assert_eq!(env.state.db.next_waiting_due().await.unwrap(), None);
    // Still waiting until the person answers
    let items = waiting_list(&env).await;
    assert_eq!(items.len(), 1);
    assert!(items[0]["follow_up_at"].is_null() && !items[0]["reminded_at"].is_null(), "{items:?}");
}

#[tokio::test]
async fn a_reply_that_asks_is_followed_up_and_a_plain_result_is_not() {
    let env = setup().await;
    let done = add_bot(&env, "Plain2").await;
    behave("Plain2", "Here is the summary you wanted.\nAnything else?");
    say_to(&env, &done, "summarise it").await;
    assert!(waiting_list(&env).await.is_empty(), "a finished answer with a closer isn't waiting");

    let asks = add_bot(&env, "Asks2").await;
    behave("Asks2", "I can book it.\nWhich city are you in?");
    say_to(&env, &asks, "book a table").await;
    let items = waiting_list(&env).await;
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!((items[0]["kind"].as_str(), items[0]["text"].as_str()), (Some("reply"), Some("Which city are you in?")));
    assert_eq!(items[0]["kwant_name"], "Asks2");

    // The person writes to that bot: no reminder, nothing waits any more
    behave("Asks2", "Booked.");
    say_to(&env, &asks, "Munich").await;
    assert!(waiting_list(&env).await.is_empty());
    assert_eq!(waiting::run_due(&env.state, tomorrow()).await, 0);
    assert_eq!(reminders(&messages(&env, &asks).await), 0);
}

#[tokio::test]
async fn answering_the_question_cancels_the_reminder() {
    let env = setup().await;
    let bot = add_bot(&env, "Asker3").await;
    behave("Asker3", "ASK:Delete the old branch?\nWaiting for your answer.");
    say_to(&env, &bot, "tidy the repo").await;
    let q = env.state.db.list_questions(Some("open"), None, None).await.unwrap().pop().expect("a question");
    behave("Asker3", "Deleted it.");
    let (s, v) = call(&env.app, "POST", &format!("/api/questions/{}/answer", q.id), Some(json!({"choice": 0})), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    settle(&env).await;
    assert!(waiting_list(&env).await.is_empty());
    assert_eq!(waiting::run_due(&env.state, tomorrow()).await, 0);
    assert_eq!(reminders(&messages(&env, &bot).await), 0);
}

#[tokio::test]
async fn zero_hours_turns_reminders_off() {
    let env = setup().await;
    let (s, v) = call(&env.app, "GET", "/api/settings", None, None).await;
    assert_eq!((s, v["waiting_follow_up_hours"].as_i64()), (StatusCode::OK, Some(24)));
    let bad = call(&env.app, "POST", "/api/settings", Some(json!({"waiting_follow_up_hours": -1})), None).await;
    assert_eq!(bad.0, StatusCode::BAD_REQUEST);

    // Scheduled with reminders on, then switched off: it never goes out
    let bot = add_bot(&env, "Asks4").await;
    behave("Asks4", "Which week should I chart?");
    say_to(&env, &bot, "chart the signups").await;
    assert!(env.state.db.next_waiting_due().await.unwrap().is_some());
    let (s, _) = call(&env.app, "POST", "/api/settings", Some(json!({"waiting_follow_up_hours": 0})), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(waiting::run_due(&env.state, tomorrow()).await, 0);

    // Asked with reminders off: listed, never scheduled
    let other = add_bot(&env, "Asks5").await;
    behave("Asks5", "ASK:Which plan?\nWaiting.");
    say_to(&env, &other, "pick a plan").await;
    let items = waiting_list(&env).await;
    assert_eq!(items.len(), 2, "{items:?}");
    assert!(items.iter().all(|i| i["follow_up_at"].is_null()), "{items:?}");
    assert_eq!(env.state.db.next_waiting_due().await.unwrap(), None);
    assert_eq!(waiting::run_due(&env.state, tomorrow()).await, 0);
    assert_eq!(reminders(&messages(&env, &bot).await) + reminders(&messages(&env, &other).await), 0);
}

#[tokio::test]
async fn the_waiting_list_is_for_the_person_only() {
    let env = setup().await;
    let bot = add_bot(&env, "Bot6").await;
    let kwant = env.state.db.get_kwant(&bot).await.unwrap().unwrap();
    let turn_id = uuid::Uuid::new_v4().to_string();
    let scope = SelfScope { kwant_id: bot.clone(), kwant_name: kwant.name.clone(), turn_id: Some(turn_id.clone()), ..Default::default() };
    let (_, token) = mcp_runtime::prepare_turn_with_opts(&env.state, &kwant, Some(turn_id), None, Some(scope), Default::default())
        .await
        .unwrap();
    let (s, v) = call(&env.app, "GET", "/api/waiting", None, Some(&token)).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "a bot's turn token: {v}");
    let (s, _) = call(&env.app, "GET", "/api/waiting", None, None).await;
    assert_eq!(s, StatusCode::OK);
    mcp_runtime::finish_turn(&env.state, &token).await;
}

/// The `reason`s of the `waiting_updated` events for item `id` received so far.
fn reasons_for(events: &mut tokio::sync::broadcast::Receiver<RuntimeEvent>, id: &str) -> Vec<Value> {
    let mut out = Vec::new();
    loop {
        match events.try_recv() {
            Ok(RuntimeEvent::WaitingUpdated { item }) if item["id"] == id => out.push(item["reason"].clone()),
            Ok(_) | Err(tokio::sync::broadcast::error::TryRecvError::Lagged(_)) => {}
            Err(_) => return out,
        }
    }
}

/// 33f (Mira's UX pass at 0.9.38, fix #3): a solo bot (its own chat, no team, depth 0) that ends
/// with `Blocked: <what>. <what unblocks it>` waits on the person as one that asks does: one
/// Needs-you item quoting the line, listed by `GET /api/waiting`, with its reminder, closed when the
/// person writes in that chat (reason person_wrote).
#[tokio::test]
async fn a_solo_bots_blocked_reply_waits_on_the_person_until_they_write() {
    let env = setup().await;
    let bot = add_bot(&env, "Writer7").await;
    behave("Writer7", "I looked.\n\nBlocked: the backup drive isn't mounted. Plug it in and tell me to try again.");
    say_to(&env, &bot, "back up the manuscript").await;
    let items = waiting_list(&env).await;
    assert_eq!(items.len(), 1, "{items:?}");
    let text = items[0]["text"].as_str().unwrap();
    assert!(text.starts_with("Blocked: the backup drive"), "{text}");
    assert_eq!(text, "Blocked: the backup drive isn't mounted. Plug it in and tell me to try again.");
    assert_eq!((items[0]["kind"].as_str(), items[0]["kwant_name"].as_str()), (Some("reply"), Some("Writer7")));
    assert!(!items[0]["follow_up_at"].is_null(), "{items:?}");
    let id = items[0]["id"].as_str().unwrap().to_string();
    // The Inbox's and Home's Needs you list it as a stopped row titled with the line (Retry in the
    // chat sends the person's message again), and count it
    let rows = away_rows(&env, &bot).await;
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!((rows[0]["kind"].as_str(), rows[0]["id"].as_str(), rows[0]["title"].as_str()), (Some("stopped"), Some(id.as_str()), Some(text)));
    assert_eq!(rows[0]["link"]["direct_kwant_id"], bot.as_str());
    let (_, inbox) = call(&env.app, "GET", "/api/inbox", None, None).await;
    let row = inbox["items"].as_array().unwrap().iter().find(|i| i["id"] == id.as_str()).cloned();
    assert_eq!(row.as_ref().map(|r| (r["kind"].as_str(), r["group"].as_str())), Some((Some("stopped"), Some("waiting_on_you"))), "{inbox}");

    // The person writes in that chat: it closes, as an answered question does, and is never reminded
    let mut events = env.state.event_sender.subscribe();
    behave("Writer7", "Backed it up.");
    say_to(&env, &bot, "Plugged in, try again").await;
    assert!(waiting_list(&env).await.is_empty());
    assert!(away_rows(&env, &bot).await.is_empty());
    assert_eq!(reasons_for(&mut events, &id), [json!(waiting::REASON_PERSON_WROTE)]);
    assert_eq!(waiting::run_due(&env.state, tomorrow()).await, 0);
    assert_eq!(reminders(&messages(&env, &bot).await), 0);
}

/// 33f: a reply with no question and no closing `Blocked:` line still opens nothing, also when a
/// Blocked line is followed by more text (only the last line counts, as for leads).
#[tokio::test]
async fn a_reply_without_a_question_or_a_closing_blocked_line_opens_nothing() {
    let env = setup().await;
    let plain = add_bot(&env, "Plain8").await;
    behave("Plain8", "Backed up the manuscript to the drive.");
    say_to(&env, &plain, "back it up").await;
    let later = add_bot(&env, "Later8").await;
    behave("Later8", "Blocked: the drive was busy for a minute.\nIt's free now, so I backed it up.");
    say_to(&env, &later, "back it up").await;
    assert!(waiting_list(&env).await.is_empty(), "{:?}", waiting_list(&env).await);
    // A prose question still only waits for its reminder: Needs you lists only Blocked lines
    let asks = add_bot(&env, "Asks8").await;
    behave("Asks8", "Which drive should I use?");
    say_to(&env, &asks, "back it up").await;
    assert_eq!(waiting_list(&env).await.len(), 1);
    assert!(away_rows(&env, &asks).await.is_empty());
}

/// `GET /api/away`'s waiting rows of bot `id`.
async fn away_rows(env: &Env, id: &str) -> Vec<Value> {
    let (s, away) = call(&env.app, "GET", "/api/away", None, None).await;
    assert_eq!(s, StatusCode::OK, "{away}");
    away["waiting"].as_array().unwrap().iter().filter(|i| i["kwant_id"] == id).cloned().collect()
}

/// `bot` waits on the person in `chat` (a channel, else the direct chat with that bot), with its
/// reminder due in `hours`: a question card for `card`, else a reply that ended with `text`.
/// Returns the waiting item's id.
async fn waits(env: &Env, bot: &str, chat: (Option<&str>, Option<&str>), text: &str, card: bool, hours: i64) -> String {
    let (channel_id, direct_kwant_id) = (chat.0.map(str::to_string), chat.1.map(str::to_string));
    let mut question_id = None;
    if card {
        let place = QuestionPlace {
            kwant_id: bot.into(),
            channel_id: channel_id.clone(),
            direct_kwant_id: direct_kwant_id.clone(),
            thread_id: None,
            turn_id: None,
        };
        question_id = Some(env.state.db.create_question(&place, text, &["Yes".into(), "No".into()]).await.unwrap().id);
    }
    let item = NewWaitingItem {
        kwant_id: bot.into(),
        channel_id,
        direct_kwant_id,
        thread_id: None,
        question_id,
        message_id: None,
        question: text.into(),
        due_at: Some(Utc::now() + Hours::hours(hours)),
    };
    env.state.db.add_waiting(&item).await.unwrap().expect("a new item").id
}

/// one-nudge-per-message: a bot asked in a reply and again with a card in the same chat. The person
/// gets one reminder, the card's, whichever is due first; the reply's item closes as replaced.
#[tokio::test]
async fn a_reply_and_a_card_that_ask_in_one_chat_send_one_reminder() {
    let env = setup().await;
    for (name, reply_due, card_due) in [("Twice9", 2, 4), ("Twice10", 4, 2)] {
        let bot = add_bot(&env, name).await;
        let here = (None, Some(bot.as_str()));
        let reply = waits(&env, &bot, here, "Which printer should I use?", false, reply_due).await;
        let card = waits(&env, &bot, here, "Use the office printer?", true, card_due).await;
        let mut events = env.state.event_sender.subscribe();
        let sent = waiting::run_due(&env.state, Utc::now() + Hours::hours(3)).await;
        assert_eq!(sent, usize::from(card_due < 3), "{name}: only the card is reminded of");
        assert_eq!(sent + waiting::run_due(&env.state, Utc::now() + Hours::hours(5)).await, 1, "{name}");
        let msgs = messages(&env, &bot).await;
        assert_eq!(reminders(&msgs), 1, "{name}");
        let r = msgs.iter().find(|m| meta(m)["kind"] == "waiting_reminder").unwrap();
        assert!(r.text.contains("Use the office printer?"), "{}", r.text);
        assert_eq!(reasons_for(&mut events, &reply), [json!(waiting::REASON_REPLACED)], "{name}");
        let left: Vec<Value> = waiting_list(&env).await.into_iter().filter(|i| i["kwant_id"] == bot.as_str()).collect();
        assert_eq!(left.len(), 1, "{left:?}");
        assert_eq!(left[0]["id"], card.as_str());
    }
}

/// one-nudge-per-message: a card only stands in for its own bot's question in its own chat, and
/// never for a `Blocked: …` line, which Needs you lists.
#[tokio::test]
async fn a_card_leaves_blocked_lines_other_bots_and_other_chats_alone() {
    let env = setup().await;
    let (a, b) = (add_bot(&env, "Lead11").await, add_bot(&env, "Mate11").await);
    let (s, c) = call(&env.app, "POST", "/api/channels", Some(json!({"name": "desk", "lead_kwant_id": a, "member_kwants": [b]})), None).await;
    assert!(s.is_success(), "{s} {c}");
    let channel = c["id"].as_str().unwrap();
    // Lead11's card is in the channel; its own reply asked in its direct chat, Mate11's in the channel
    waits(&env, &a, (Some(channel), None), "Ship tonight?", true, 1).await;
    let elsewhere = waits(&env, &a, (None, Some(&a)), "Which week should I chart?", false, 1).await;
    let mate = waits(&env, &b, (Some(channel), None), "Which font should I use?", false, 1).await;
    // Mate11 is blocked in its direct chat, with a card there
    waits(&env, &b, (None, Some(&b)), "Use the blue one?", true, 1).await;
    let blocked = waits(&env, &b, (None, Some(&b)), "Blocked: the drive isn't mounted. Plug it in.", false, 1).await;

    let mut events = env.state.event_sender.subscribe();
    assert_eq!(waiting::run_due(&env.state, Utc::now() + Hours::hours(2)).await, 5);
    assert_eq!(waiting_list(&env).await.len(), 5);
    for id in [&elsewhere, &mate, &blocked] {
        assert!(env.state.db.get_waiting(id).await.unwrap().is_some_and(|w| w.status == "reminded"));
    }
    assert!(reasons_for(&mut events, &blocked).is_empty());
    assert!(away_rows(&env, &b).await.iter().any(|r| r["id"] == blocked.as_str()));
}

/// one-nudge-per-message: a card stands in only while it still waits itself. An older kwnt ended the
/// card's wait when the person wrote to another bot in the chat, and left the card open: what its bot
/// asks next still gets its one reminder.
#[tokio::test]
async fn a_card_whose_wait_ended_does_not_silence_the_next_question() {
    let env = setup().await;
    let (a, _, channel) = desk(&env, "press", ("Lead12", "Mate12")).await;
    let here = (Some(channel.as_str()), None);
    let card = waits(&env, &a, here, "Use the office printer?", true, 1).await;
    let card = env.state.db.close_waiting_item(&card).await.unwrap().unwrap();
    let question = env.state.db.get_question(card.question_id.as_deref().unwrap()).await.unwrap().unwrap();
    assert_eq!(question.status, "open");

    let asked = waits(&env, &a, here, "Which week should I chart?", false, 1).await;
    let mut events = env.state.event_sender.subscribe();
    assert_eq!(waiting::run_due(&env.state, Utc::now() + Hours::hours(2)).await, 1);
    assert_eq!(waiting::run_due(&env.state, Utc::now() + Hours::hours(9)).await, 0, "one reminder, once");
    let msgs = messages(&env, &channel).await;
    assert_eq!(reminders(&msgs), 1);
    let r = msgs.iter().find(|m| meta(m)["kind"] == "waiting_reminder").unwrap();
    assert!(r.text.contains("Which week should I chart?"), "{}", r.text);
    assert!(reasons_for(&mut events, &asked).is_empty(), "it wasn't closed as replaced");
    assert_eq!(env.state.db.get_waiting(&asked).await.unwrap().unwrap().status, "reminded");
}

/// A channel with bots named `names`, the first its lead: `(lead, mate, channel)`.
async fn desk(env: &Env, channel: &str, names: (&str, &str)) -> (String, String, String) {
    let (a, b) = (add_bot(env, names.0).await, add_bot(env, names.1).await);
    let (s, c) = call(&env.app, "POST", "/api/channels", Some(json!({"name": channel, "lead_kwant_id": a, "member_kwants": [b]})), None).await;
    assert!(s.is_success(), "{s} {c}");
    (a, b, c["id"].as_str().unwrap().to_string())
}

/// The person writes `prompt` in `place` (`channel_id` or `thread_id`) and the turn runs to its end.
async fn say_in(env: &Env, place: (&str, &str), prompt: &str) {
    let mut send = json!({"prompt": prompt, "sender_id": "user"});
    send[place.0] = json!(place.1);
    let (s, v) = call(&env.app, "POST", "/api/chat/send", Some(send), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    settle(env).await;
}

/// The question behind waiting item `id`.
async fn question_of(env: &Env, id: &str) -> kwnt::db::questions::Question {
    let qid = env.state.db.get_waiting(id).await.unwrap().unwrap().question_id.unwrap();
    env.state.db.get_question(&qid).await.unwrap().unwrap()
}

/// an-open-card-keeps-its-reminder: the person writes something else where a card waits. The card stays
/// open and keeps its one reminder, a day after that message. What the bot asked without a card ends.
#[tokio::test]
async fn an_open_card_keeps_its_one_reminder_when_the_person_writes_something_else() {
    let env = setup().await;
    let (a, b, channel) = desk(&env, "paper", ("Lead21", "Mate21")).await;
    let here = (Some(channel.as_str()), None);
    let card = waits(&env, &a, here, "Use the office printer?", true, 1).await;
    let plain = waits(&env, &b, here, "Which font should I use?", false, 1).await;
    let mut events = env.state.event_sender.subscribe();
    say_in(&env, ("channel_id", &channel), "@Mate21 tidy the paper tray").await;
    assert_eq!(question_of(&env, &card).await.status, "open", "the message was for another bot");
    assert!(reasons_for(&mut events, &card).is_empty(), "the card still waits");
    assert_eq!(env.state.db.get_waiting(&plain).await.unwrap().unwrap().status, "closed");

    assert_eq!(waiting::run_due(&env.state, Utc::now() + Hours::hours(23)).await, 0, "a day after they wrote, not after the card");
    assert_eq!(waiting::run_due(&env.state, tomorrow()).await, 1);
    // Written past again: it was reminded of, and never is a second time
    say_in(&env, ("channel_id", &channel), "@Mate21 and the ink").await;
    assert_eq!(waiting::run_due(&env.state, tomorrow() + Hours::hours(48)).await, 0, "one reminder, once");
    let texts = reminder_texts(&env, &channel).await;
    assert!(texts.len() == 1 && texts[0].contains("Use the office printer?"), "{texts:?}");
}

/// an-open-card-keeps-its-reminder: of two cards in one chat, the answered one is done and the other
/// keeps its reminder, when the person wrote something else first.
#[tokio::test]
async fn of_two_cards_only_the_open_one_keeps_its_reminder() {
    let env = setup().await;
    let (a, _, channel) = desk(&env, "cards", ("Lead22", "Mate22")).await;
    let here = (Some(channel.as_str()), None);
    let done = waits(&env, &a, here, "Use the office printer?", true, 1).await;
    waits(&env, &a, here, "Order more ink?", true, 1).await;
    say_in(&env, ("channel_id", &channel), "@Mate22 tidy the paper tray").await;
    let q = question_of(&env, &done).await;
    let mut events = env.state.event_sender.subscribe();
    let (s, v) = call(&env.app, "POST", &format!("/api/questions/{}/answer", q.id), Some(json!({"choice": 0})), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    settle(&env).await;
    assert_eq!(reasons_for(&mut events, &done), [json!(waiting::REASON_ANSWERED)]);
    assert_eq!(waiting::run_due(&env.state, tomorrow()).await, 1);
    let texts = reminder_texts(&env, &channel).await;
    assert!(texts.len() == 1 && texts[0].contains("Order more ink?"), "{texts:?}");
}

/// an-open-card-keeps-its-reminder: an answer the person types, or taps in Telegram, closes the card
/// and its entry: no reminder.
#[tokio::test]
async fn a_card_answered_by_typing_or_in_telegram_sends_no_reminder() {
    let env = setup().await;
    for (name, typed) in [("Typed23", true), ("Phone24", false)] {
        let bot = add_bot(&env, name).await;
        let card = waits(&env, &bot, (None, Some(&bot)), "Use the office printer?", true, 1).await;
        let q = question_of(&env, &card).await;
        let mut events = env.state.event_sender.subscribe();
        if typed {
            say_to(&env, &bot, "Yes").await;
        } else {
            assert!(kwnt::server::questions::answer_via(&env.state, &q.id, "Yes", Some("telegram")).await.is_some());
            settle(&env).await;
        }
        assert_eq!(question_of(&env, &card).await.status, "answered", "{name}");
        assert_eq!(reasons_for(&mut events, &card), [json!(waiting::REASON_ANSWERED)], "{name}");
        assert_eq!(waiting::run_due(&env.state, tomorrow()).await, 0, "{name}");
        assert!(reminder_texts(&env, &bot).await.is_empty(), "{name}");
    }
}

/// an-open-card-keeps-its-reminder: the same in a conversation of its own, where what the person
/// types goes to the bot and never answers its card.
#[tokio::test]
async fn an_open_card_in_a_thread_keeps_its_reminder() {
    let env = setup().await;
    let bot = add_bot(&env, "Side25").await;
    let thread = env.state.db.create_thread(&bot, "Printers", "chat", None, "user").await.unwrap().id;
    let place = QuestionPlace { kwant_id: bot.clone(), thread_id: Some(thread.clone()), ..Default::default() };
    let q = env.state.db.create_question(&place, "Use the office printer?", &["Yes".into(), "No".into()]).await.unwrap();
    let item = NewWaitingItem {
        kwant_id: bot,
        channel_id: None,
        direct_kwant_id: None,
        thread_id: Some(thread.clone()),
        question_id: Some(q.id),
        message_id: None,
        question: q.question,
        due_at: Some(Utc::now() + Hours::hours(1)),
    };
    let card = env.state.db.add_waiting(&item).await.unwrap().unwrap().id;
    say_in(&env, ("thread_id", &thread), "Is there any ink left?").await;
    assert_eq!(question_of(&env, &card).await.status, "open");
    assert_eq!(waiting::run_due(&env.state, Utc::now() + Hours::hours(23)).await, 0);
    assert_eq!(waiting::run_due(&env.state, tomorrow()).await, 1);
}

/// The texts of the reminders in `bot`'s direct chat, oldest first.
async fn reminder_texts(env: &Env, bot: &str) -> Vec<String> {
    messages(env, bot).await.into_iter().filter(|m| meta(m)["kind"] == "waiting_reminder").map(|m| m.text).collect()
}

/// later-question-gets-its-reminder: a card was reminded of and stays unanswered. What its bot asks
/// after that in a reply still gets its own reminder, once, and isn't closed as replaced.
#[tokio::test]
async fn a_card_already_reminded_of_does_not_silence_a_later_question() {
    let env = setup().await;
    let bot = add_bot(&env, "Later13").await;
    let here = (None, Some(bot.as_str()));
    // Due already and sent at the real now, so before the later question's `created_at`
    let card = waits(&env, &bot, here, "Use the office printer?", true, -1).await;
    assert_eq!(waiting::run_due(&env.state, Utc::now()).await, 1);

    let asked = waits(&env, &bot, here, "Which week should I chart?", false, 1).await;
    let (c, a) = (env.state.db.get_waiting(&card).await.unwrap().unwrap(), env.state.db.get_waiting(&asked).await.unwrap().unwrap());
    assert!(c.status == "reminded" && c.reminded_at.unwrap() < a.created_at, "{c:?} {a:?}");
    let mut events = env.state.event_sender.subscribe();
    assert_eq!(waiting::run_due(&env.state, Utc::now() + Hours::hours(2)).await, 1, "the later question's own reminder");
    assert_eq!(waiting::run_due(&env.state, Utc::now() + Hours::hours(9)).await, 0, "one reminder, once");
    let texts = reminder_texts(&env, &bot).await;
    assert_eq!(texts.len(), 2, "{texts:?}");
    assert!(texts[0].contains("Use the office printer?") && texts[1].contains("Which week should I chart?"), "{texts:?}");
    assert!(reasons_for(&mut events, &asked).is_empty(), "it wasn't closed as replaced");
    assert_eq!(env.state.db.get_waiting(&asked).await.unwrap().unwrap().status, "reminded");
}

/// later-question-gets-its-reminder: a reply and a card that come due in the same round, in either
/// order, still send one reminder, the card's (both are marked reminded before the first is sent).
#[tokio::test]
async fn a_reply_and_a_card_due_in_the_same_round_send_one_reminder() {
    let env = setup().await;
    for (name, reply_due, card_due) in [("Round14", 1, 2), ("Round15", 2, 1)] {
        let bot = add_bot(&env, name).await;
        let here = (None, Some(bot.as_str()));
        let reply = waits(&env, &bot, here, "Which printer should I use?", false, reply_due).await;
        waits(&env, &bot, here, "Use the office printer?", true, card_due).await;
        let mut events = env.state.event_sender.subscribe();
        assert_eq!(waiting::run_due(&env.state, Utc::now() + Hours::hours(3)).await, 1, "{name}");
        assert_eq!(waiting::run_due(&env.state, Utc::now() + Hours::hours(9)).await, 0, "{name}");
        let texts = reminder_texts(&env, &bot).await;
        assert!(texts.len() == 1 && texts[0].contains("Use the office printer?"), "{name}: {texts:?}");
        assert_eq!(reasons_for(&mut events, &reply), [json!(waiting::REASON_REPLACED)], "{name}");
    }
}

/// later-question-gets-its-reminder: reminders were off for a while, so an open card lost its time
/// and is never reminded of. What its bot asks once they are on again gets its reminder.
#[tokio::test]
async fn a_card_that_lost_its_reminder_does_not_silence_a_later_question() {
    let env = setup().await;
    let bot = add_bot(&env, "Later16").await;
    let here = (None, Some(bot.as_str()));
    let card = waits(&env, &bot, here, "Use the office printer?", true, 1).await;
    let (s, v) = call(&env.app, "POST", "/api/settings", Some(json!({"waiting_follow_up_hours": 0})), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(waiting::run_due(&env.state, Utc::now()).await, 0);
    let (s, v) = call(&env.app, "POST", "/api/settings", Some(json!({"waiting_follow_up_hours": 24})), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let card = env.state.db.get_waiting(&card).await.unwrap().unwrap();
    assert!(card.status == "open" && card.due_at.is_none(), "{card:?}");

    let asked = waits(&env, &bot, here, "Which week should I chart?", false, 1).await;
    let mut events = env.state.event_sender.subscribe();
    assert_eq!(waiting::run_due(&env.state, Utc::now() + Hours::hours(2)).await, 1);
    assert_eq!(waiting::run_due(&env.state, Utc::now() + Hours::hours(9)).await, 0, "one reminder, once");
    let texts = reminder_texts(&env, &bot).await;
    assert!(texts.len() == 1 && texts[0].contains("Which week should I chart?"), "{texts:?}");
    assert!(reasons_for(&mut events, &asked).is_empty(), "it wasn't closed as replaced");
}

/// `bot` asks `text` at the end of a routine's run in `chat` (a channel, else its direct chat), so
/// the person has not written there.
async fn routine_asks(env: &Env, (bot, name): (&str, &str), channel: Option<&str>, text: &str) {
    behave(name, text);
    let routine = json!({"kwant_id": bot, "channel_id": channel, "name": "Daily", "instructions": "Do today's work.",
        "schedule": {"type": "daily", "time": "03:00", "tz": "UTC"}});
    let (s, r) = call(&env.app, "POST", "/api/routines", Some(routine), None).await;
    assert_eq!(s, StatusCode::CREATED, "{r}");
    let id = r["id"].as_str().unwrap();
    let (s, run) = call(&env.app, "POST", &format!("/api/routines/{id}/run"), None, None).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{run}");
    for _ in 0..400 {
        let runs = env.state.db.list_routine_runs(id, 1).await.unwrap();
        if runs.first().is_some_and(|r| r.status != "running") {
            settle(env).await;
            let said = messages(env, channel.unwrap_or(bot)).await;
            assert!(said.iter().any(|m| m.sender_role == "kwant" && m.text.contains(text)), "{runs:?} {said:?}");
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the routine's run never ended");
}

/// a-new-question-replaces-the-reminded-one: the person was reminded of a bot's question and didn't
/// answer. A different one from the bot takes its place, live and in the list, and gets its own
/// reminder, once.
#[tokio::test]
async fn a_different_question_replaces_the_one_already_reminded_of() {
    let env = setup().await;
    let bot = add_bot(&env, "Daily17").await;
    let first = waits(&env, &bot, (None, Some(&bot)), "Which printer should I use?", false, -1).await;
    assert_eq!(waiting::run_due(&env.state, Utc::now()).await, 1);

    let mut events = env.state.event_sender.subscribe();
    routine_asks(&env, (&bot, "Daily17"), None, "Which week should I chart?").await;
    let items = waiting_list(&env).await;
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["text"], "Which week should I chart?");
    assert!(!items[0]["follow_up_at"].is_null() && items[0]["reminded_at"].is_null(), "{items:?}");
    assert_eq!(reasons_for(&mut events, &first), [json!(waiting::REASON_REPLACED)]);
    assert_eq!(env.state.db.get_waiting(&first).await.unwrap().unwrap().status, "closed");

    assert_eq!(waiting::run_due(&env.state, Utc::now()).await, 0, "not before its own time");
    assert_eq!(waiting::run_due(&env.state, tomorrow()).await, 1);
    assert_eq!(waiting::run_due(&env.state, tomorrow() + Hours::hours(48)).await, 0, "one reminder, once");
    let texts = reminder_texts(&env, &bot).await;
    assert_eq!(texts.len(), 2, "{texts:?}");
    assert!(texts[0].contains("Which printer should I use?") && texts[1].contains("Which week should I chart?"), "{texts:?}");
}

/// a-new-question-replaces-the-reminded-one: a bot that goes back and forth between two questions
/// brings one reminder for each, until the person writes.
#[tokio::test]
async fn going_back_to_an_earlier_question_brings_no_second_reminder() {
    let env = setup().await;
    let bot = add_bot(&env, "Daily18").await;
    waits(&env, &bot, (None, Some(&bot)), "Which printer should I use?", false, -1).await;
    assert_eq!(waiting::run_due(&env.state, Utc::now()).await, 1);
    waits(&env, &bot, (None, Some(&bot)), "Which week should I chart?", false, -1).await;
    assert_eq!(waiting::run_due(&env.state, Utc::now()).await, 1);

    routine_asks(&env, (&bot, "Daily18"), None, "Which printer should I use?").await;
    assert_eq!(waiting::run_due(&env.state, tomorrow()).await, 0);
    assert_eq!(reminder_texts(&env, &bot).await.len(), 2);
    let items = waiting_list(&env).await;
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["text"], "Which week should I chart?");
}

/// a-new-question-replaces-the-reminded-one: the same question again, word for word or with another
/// date, changes nothing and brings no reminder.
#[tokio::test]
async fn the_same_question_again_brings_no_second_reminder() {
    let env = setup().await;
    let bot = add_bot(&env, "Daily19").await;
    let first = waits(&env, &bot, (None, Some(&bot)), "Post the draft for Dec 23?", false, -1).await;
    assert_eq!(waiting::run_due(&env.state, Utc::now()).await, 1);
    for again in ["Post the draft for Dec 23?", "Post the draft for Dec 24?"] {
        routine_asks(&env, (&bot, "Daily19"), None, again).await;
        let items = waiting_list(&env).await;
        assert_eq!(items.len(), 1, "{again}: {items:?}");
        assert_eq!((items[0]["id"].as_str(), items[0]["text"].as_str()), (Some(first.as_str()), Some("Post the draft for Dec 23?")), "{again}");
        assert_eq!(waiting::run_due(&env.state, tomorrow()).await, 0, "{again}");
    }
    assert_eq!(reminder_texts(&env, &bot).await.len(), 1);
}

/// a-new-question-replaces-the-reminded-one: a question whose reminder is still to come keeps its
/// text and its time, whatever its bot asks next.
#[tokio::test]
async fn a_question_not_yet_reminded_of_is_not_replaced() {
    let env = setup().await;
    let bot = add_bot(&env, "Daily20").await;
    let first = waits(&env, &bot, (None, Some(&bot)), "Which printer should I use?", false, 1).await;
    let before = env.state.db.get_waiting(&first).await.unwrap();
    routine_asks(&env, (&bot, "Daily20"), None, "Which week should I chart?").await;
    assert_eq!(env.state.db.get_waiting(&first).await.unwrap(), before);
    assert_eq!(waiting_list(&env).await.len(), 1);
    assert_eq!(waiting::run_due(&env.state, tomorrow()).await, 1);
    let texts = reminder_texts(&env, &bot).await;
    assert!(texts.len() == 1 && texts[0].contains("Which printer should I use?"), "{texts:?}");
}

/// a-new-question-replaces-the-reminded-one: what a bot asks in a channel leaves alone what the
/// person was reminded of there by another bot, in a thread of that channel and in its direct chat.
#[tokio::test]
async fn a_new_question_leaves_other_bots_chats_and_threads_alone() {
    let env = setup().await;
    let (a, b) = (add_bot(&env, "Lead21").await, add_bot(&env, "Mate21").await);
    let (s, c) = call(&env.app, "POST", "/api/channels", Some(json!({"name": "studio", "lead_kwant_id": a, "member_kwants": [b]})), None).await;
    assert!(s.is_success(), "{s} {c}");
    let channel = c["id"].as_str().unwrap();
    let mate = waits(&env, &b, (Some(channel), None), "Which font should I use?", false, -1).await;
    let direct = waits(&env, &a, (None, Some(&a)), "Which color should I use?", false, -1).await;
    let in_thread = NewWaitingItem {
        kwant_id: a.clone(),
        channel_id: Some(channel.into()),
        direct_kwant_id: None,
        thread_id: Some("t21".into()),
        question_id: None,
        message_id: None,
        question: "Which size should I use?".into(),
        due_at: Some(Utc::now() - Hours::hours(1)),
    };
    let thread = env.state.db.add_waiting(&in_thread).await.unwrap().expect("a new item").id;
    assert_eq!(waiting::run_due(&env.state, Utc::now()).await, 3);

    let mut events = env.state.event_sender.subscribe();
    routine_asks(&env, (&a, "Lead21"), Some(channel), "Which week should I chart?").await;
    let texts: Vec<String> = waiting_list(&env).await.iter().map(|i| i["text"].as_str().unwrap().to_string()).collect();
    assert_eq!(texts.len(), 4, "{texts:?}");
    assert!(texts.iter().any(|t| t == "Which week should I chart?"), "{texts:?}");
    for id in [&mate, &direct, &thread] {
        assert_eq!(env.state.db.get_waiting(id).await.unwrap().unwrap().status, "reminded");
    }
    assert!(reasons_for(&mut events, &mate).is_empty());
}

/// a-new-question-replaces-the-reminded-one: the person was reminded of a `Blocked: …` line, which
/// Needs you lists. What its bot asks next is not listed there, so it doesn't take the row away;
/// a new `Blocked: …` line takes its place.
#[tokio::test]
async fn a_blocked_line_stays_in_needs_you_when_its_bot_asks_something_else() {
    let env = setup().await;
    let bot = add_bot(&env, "Daily22").await;
    let password = "Blocked: I need the shop's password. Send it and I'll go on.";
    let blocked = waits(&env, &bot, (None, Some(&bot)), password, false, -1).await;
    assert_eq!(waiting::run_due(&env.state, Utc::now()).await, 1);

    let mut events = env.state.event_sender.subscribe();
    routine_asks(&env, (&bot, "Daily22"), None, "Which week should I chart?").await;
    let rows = away_rows(&env, &bot).await;
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!((rows[0]["id"].as_str(), rows[0]["title"].as_str()), (Some(blocked.as_str()), Some(password)));
    assert_eq!(waiting_list(&env).await.len(), 1);
    assert!(reasons_for(&mut events, &blocked).is_empty());
    assert_eq!(waiting::run_due(&env.state, tomorrow()).await, 0, "no second reminder");

    let drive = "Blocked: the backup drive isn't mounted. Plug it in and tell me to try again.";
    routine_asks(&env, (&bot, "Daily22"), None, drive).await;
    let rows = away_rows(&env, &bot).await;
    assert_eq!(rows.iter().map(|r| r["title"].as_str()).collect::<Vec<_>>(), [Some(drive)], "{rows:?}");
    assert_eq!(reasons_for(&mut events, &blocked), [json!(waiting::REASON_REPLACED)]);
}
