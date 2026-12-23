//! kwant Life, "Change" on a card (spec autonomy/kwant-life/spec.md §5.2, life-card-takes-a-change):
//! `POST /api/life/moments/:id/change` keeps the person's own words with the card and prepares it
//! again with them. Nothing goes out, an earlier yes no longer stands, the words never pick who
//! gets a message, and they are never lost when the model doesn't answer.
//!
//! The whole way through the server: a stub of kwant Cloud's gateway answers the model calls and
//! keeps what it was asked. Addresses are made up (`example.com`); nothing leaves 127.0.0.1.

mod common;
mod life_fake;

use async_trait::async_trait;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use common::{call, call_with, no_network_scans, wait_for};
use kwnt::broker::PermissionBroker;
use kwnt::config::Config;
use kwnt::db::custom_api::ProfileEndpoint;
use kwnt::db::life_sends::LifeSendRow;
use kwnt::db::models::{NewLlmProfile, ProfileKey};
use kwnt::db::spaces::SpaceId;
use kwnt::db::Database;
use kwnt::life::deps::{DataAnswer, DataAsk, Deps, LifeData};
use kwnt::life::moments::State as Moment;
use kwnt::life::nudge::{self, Push, Sent};
use kwnt::life::runner::{self, AfterYes, Prepared};
use kwnt::mcp::composio::ComposioApi;
use kwnt::router::LayaRouter;
use kwnt::server::{create_router, life_runner_routes, AppState};
use kwnt::tools::ToolRunner;
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::sync::{Arc, Mutex};

const HOME: &str = "spc_default";
const TRIP: &str = "lmom_a";
const OLD: &str = "I'm away until May 7.";
const BOT: &str = "turn-token-of-a-bot";
/// What the gateway's prompt calls the person's words.
const ASKED: &str = "What the person asked you to change";

// ---------------------------------------------------------------- the model

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Answer,
    /// Every call waits until the mode changes.
    Hold,
    /// 503 kwant_ai_unavailable.
    Down,
}

#[derive(Clone)]
struct Gateway {
    mode: Arc<Mutex<Mode>>,
    /// The signals the words are read as.
    signals: Arc<Mutex<Value>>,
    /// System prompt and user prompt of every call, in order.
    seen: Arc<Mutex<Vec<(String, String)>>>,
}

impl Gateway {
    fn set(&self, mode: Mode) {
        *self.mode.lock().unwrap() = mode;
    }

    fn mode(&self) -> Mode {
        *self.mode.lock().unwrap()
    }

    fn reads(&self, signals: Value) {
        *self.signals.lock().unwrap() = json!({ "signals": signals });
    }

    fn calls(&self) -> usize {
        self.seen.lock().unwrap().len()
    }

    /// The prompts of one template, in order.
    fn prompts(&self, template: &str) -> Vec<String> {
        let name = format!("for the template \"{template}\"");
        self.seen.lock().unwrap().iter().filter(|(system, _)| system.contains(&name)).map(|(_, p)| p.clone()).collect()
    }
}

async fn messages(State(gw): State<Gateway>, Json(body): Json<Value>) -> Response {
    let system = body["system"].as_str().unwrap_or_default().to_string();
    let prompt = match &body["messages"][0]["content"] {
        Value::String(s) => s.clone(),
        parts => parts.as_array().into_iter().flatten().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n"),
    };
    let nth = {
        let mut seen = gw.seen.lock().unwrap();
        seen.push((system.clone(), prompt));
        seen.len()
    };
    while gw.mode() == Mode::Hold {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    if gw.mode() == Mode::Down {
        let body = json!({"type": "error", "error": {"type": "kwant_ai_unavailable", "message": "kwant's AI provider is having trouble."}});
        return (StatusCode::SERVICE_UNAVAILABLE, [("retry-after", "60")], Json(body)).into_response();
    }
    let text = if system.starts_with("You read one piece of text") {
        gw.signals.lock().unwrap().to_string()
    } else if system.contains("\"items\"") {
        json!({"items": [{"text": format!("Thing {nth}"), "idea": true}]}).to_string()
    } else {
        json!({"text": format!("New text {nth}")}).to_string()
    };
    let body = json!({
        "id": "msg_stub", "type": "message", "role": "assistant", "model": "claude-haiku-5-5",
        "content": [{"type": "text", "text": text}],
        "usage": {"input_tokens": 1200, "output_tokens": 300},
    });
    (StatusCode::OK, [("x-kwant-ai-cost-usd", "0.0021"), ("x-kwant-ai-state", "normal")], Json(body)).into_response()
}

async fn gateway() -> (Gateway, String) {
    let gw = Gateway { mode: Arc::new(Mutex::new(Mode::Answer)), signals: Arc::new(Mutex::new(json!({"signals": []}))), seen: Arc::default() };
    let app = Router::new().route("/v1/messages", post(messages)).with_state(gw.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (gw, format!("http://{addr}/v1"))
}

// ---------------------------------------------------------------- the server

struct S {
    app: Router,
    state: AppState,
    pool: SqlitePool,
    gw: Gateway,
    _fake: life_fake::Shared,
    _tmp: tempfile::TempDir,
}

fn home() -> SpaceId {
    SpaceId::default_space()
}

/// A server with kwant AI and Life on, and lookups off.
async fn on() -> S {
    no_network_scans();
    let (gw, url) = gateway().await;
    let (fake_url, fake) = life_fake::start().await;
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let db = Database::init(&data).await.unwrap();
    let config = Config {
        data_dir: data.clone(),
        browser_cdp_url: Some("http://127.0.0.1:9".into()),
        hosted: true,
        ai_url: Some(url.clone()),
        ..Config::default()
    };
    let mut state = AppState::new(config.clone(), db, ToolRunner::new(data.join("workspace")), PermissionBroker::new(), LayaRouter::new(config.laya_url.clone()));
    state.composio_api = Arc::new(ComposioApi::new(&fake_url));
    let account = NewLlmProfile { engine: "custom".into(), name: "kwant AI".into(), kind: "custom_api".into(), home_dir: None, priority: 1, enabled: true, is_default: true };
    let p = state.db.create_profile(&home(), &account).await.unwrap();
    state.db.set_profile_key(&p.id, &ProfileKey("kai_test_0123456789".into())).await.unwrap();
    let endpoint = ProfileEndpoint { profile_id: p.id.clone(), protocol: "anthropic-messages".into(), base_url: url, model: Some("kwant-ai/everyday".into()) };
    state.db.set_profile_endpoint(&endpoint).await.unwrap();
    let app = create_router(state.clone());
    let pool = SqlitePool::connect(&format!("sqlite://{}", data.join("kwnt.db").display())).await.unwrap();
    let s = S { app, state, pool, gw, _fake: fake, _tmp: tmp };
    turn_on(&s, HOME).await;
    s
}

async fn turn_on(s: &S, space: &str) {
    let (st, v) = call(&s.app, "PUT", &format!("/api/spaces/{space}/life"), Some(json!({"on": true, "geo_on": false}))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
}

async fn signal(s: &S, id: &str) {
    sqlx::query(
        "INSERT INTO life_signals (id, space_id, source_id, source_ref, kind, fields, source_label, parsed_by, observed_at, created_at) \
         VALUES (?, ?, 'lsrc_mail', ?, 'flight', '[]', 'Airline email, Dec 12', 'jsonld', ?, ?)",
    )
    .bind(id)
    .bind(HOME)
    .bind(id)
    .bind(Utc::now())
    .bind(Utc::now())
    .execute(&s.pool)
    .await
    .unwrap();
}

/// A trip in 30 days, in this state. An accepted one has the person's yes.
async fn moment(s: &S, id: &str, state: &str) {
    let now = Utc::now();
    let yes = state == "accepted";
    sqlx::query(
        "INSERT INTO life_moments (id, space_id, kind, dedupe_key, title, starts_at, ends_at, tz, state, state_at, snooze_until, \
         playbook, playbook_version, accepted_by, accepted_at, created_at, updated_at) \
         VALUES (?, ?, 'trip', ?, 'Lisbon', ?, NULL, 'UTC', ?, ?, ?, 'trip', 1, ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(HOME)
    .bind(id)
    .bind(now + Duration::days(30))
    .bind(state)
    .bind(now)
    .bind((state == "snoozed").then_some(now + Duration::days(2)))
    .bind(yes.then_some("person"))
    .bind(yes.then_some(now))
    .bind(now)
    .bind(now)
    .execute(&s.pool)
    .await
    .unwrap();
}

async fn step(s: &S, key: &str, mode: &str, state: &str, result: Option<Value>) {
    sqlx::query(
        "INSERT INTO life_steps (id, space_id, moment_id, step_key, mode, state, result, error, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, NULL, ?)",
    )
    .bind(format!("lstep_{key}"))
    .bind(HOME)
    .bind(TRIP)
    .bind(key)
    .bind(mode)
    .bind(state)
    .bind(result.map(|r| r.to_string()))
    .bind(Utc::now())
    .execute(&s.pool)
    .await
    .unwrap();
}

/// A prepared trip to Lisbon with an out-of-office text on it.
async fn lisbon(s: &S, state: &str) {
    signal(s, "lsig_air").await;
    moment(s, TRIP, state).await;
    sqlx::query(
        "INSERT INTO life_facts (id, space_id, moment_id, key, value, signal_id, quote, uncertain, confirmed) \
         VALUES ('lfact_city', ?, ?, 'dest.city', 'Lisbon', 'lsig_air', 'Your trip to Lisbon', 0, 0)",
    )
    .bind(HOME)
    .bind(TRIP)
    .execute(&s.pool)
    .await
    .unwrap();
    step(s, "ooo", "ask", "ready", Some(json!({"type": "draft", "text": OLD, "sent": false}))).await;
}

async fn say(s: &S, id: &str, text: &str) -> (StatusCode, Value) {
    call(&s.app, "POST", &format!("/api/life/moments/{id}/change"), Some(json!({ "text": text }))).await
}

/// The words are taken: the card comes back at once, being prepared.
async fn taken(s: &S, id: &str, text: &str) -> Value {
    let (st, v) = say(s, id, text).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    v
}

async fn row(s: &S, id: &str) -> (String, i64) {
    sqlx::query_as("SELECT state, version FROM life_moments WHERE id = ?").bind(id).fetch_one(&s.pool).await.unwrap()
}

async fn ready(s: &S, id: &str) {
    wait_for("the card to be ready again", || async { row(s, id).await.0 == "ready" }).await;
}

async fn count(s: &S, sql: &str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(&s.pool).await.unwrap()
}

/// The words kept with the cards, oldest first.
async fn kept(s: &S) -> Vec<String> {
    let rows: Vec<String> =
        sqlx::query_scalar("SELECT fields FROM life_signals WHERE source_id = 'person' ORDER BY rowid").fetch_all(&s.pool).await.unwrap();
    rows.iter().map(|f| serde_json::from_str::<Value>(f).unwrap()["said"]["quote"].as_str().unwrap().to_string()).collect()
}

async fn card(s: &S, id: &str) -> Value {
    let (st, v) = call(&s.app, "GET", &format!("/api/life/moments/{id}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    v
}

fn line<'a>(card: &'a Value, step: &str) -> &'a Value {
    card["lines"].as_array().unwrap().iter().find(|l| l["step"] == step).unwrap_or_else(|| panic!("no {step} line in {card}"))
}

fn day(days: i64) -> NaiveDate {
    (Utc::now() + Duration::days(days)).date_naive()
}

// ---------------------------------------------------------------- the words write the card again

#[tokio::test]
async fn words_on_a_card_write_its_texts_again_and_end_the_yes() {
    let s = on().await;
    lisbon(&s, "accepted").await;
    let mut events = s.state.event_sender.subscribe();
    s.gw.set(Mode::Hold);

    let v = taken(&s, TRIP, "  make it less formal  ").await;
    assert_eq!((&v["state"], &v["version"]), (&json!("preparing"), &json!(2)), "the answer doesn't wait for the model: {v}");
    assert_eq!(kept(&s).await, ["make it less formal"]);
    s.gw.set(Mode::Answer);
    ready(&s, TRIP).await;

    let yes: Option<String> = sqlx::query_scalar("SELECT accepted_by FROM life_moments WHERE id = ?").bind(TRIP).fetch_one(&s.pool).await.unwrap();
    assert_eq!(yes, None, "the yes was for the old card");
    let ooo = s.gw.prompts("out_of_office");
    assert_eq!(ooo.len(), 1);
    assert!(ooo[0].contains(ASKED) && ooo[0].contains("\nmake it less formal\n") && ooo[0].contains(OLD), "{}", ooo[0]);
    let c = card(&s, TRIP).await;
    let text = line(&c, "ooo")["block"]["text"].as_str().unwrap_or_default().to_string();
    assert!(text.starts_with("New text"), "{c}");
    assert_eq!(s.gw.calls(), 4, "one read of the words and the trip's three texts");
    assert_eq!(count(&s, "SELECT COUNT(*) FROM life_moments").await, 1);

    // Today hears both: being prepared, and ready
    let mut states = vec![];
    wait_for("the ready event", || {
        while let Ok(e) = events.try_recv() {
            let wire = e.to_wire();
            if wire["type"] == "life" {
                states.push(wire["data"]["state"].as_str().unwrap_or_default().to_string());
            }
        }
        let done = states.iter().any(|x| x == "preparing") && states.last().is_some_and(|x| x == "ready");
        async move { done }
    })
    .await;
}

#[tokio::test]
async fn a_day_in_the_words_is_this_cards_confirmed_day() {
    let s = on().await;
    lisbon(&s, "ready").await;
    let friday = day(33).to_string();
    s.gw.reads(json!([{"kind": "mention", "fields": {"start": {"value": friday, "quote": "we arrive on Friday"}}}]));

    taken(&s, TRIP, "less formal, and we arrive on Friday").await;
    ready(&s, TRIP).await;

    let starts: DateTime<Utc> = sqlx::query_scalar("SELECT starts_at FROM life_moments WHERE id = ?").bind(TRIP).fetch_one(&s.pool).await.unwrap();
    assert_eq!(starts.date_naive(), day(33));
    let (value, quote, confirmed): (String, String, bool) =
        sqlx::query_as("SELECT value, quote, confirmed FROM life_facts WHERE moment_id = ? AND key = 'start'").bind(TRIP).fetch_one(&s.pool).await.unwrap();
    assert_eq!((value.as_str(), quote.as_str(), confirmed), (friday.as_str(), "we arrive on Friday", true));
    assert_eq!(count(&s, "SELECT COUNT(*) FROM life_moments").await, 1, "never a second card");
}

#[tokio::test]
async fn another_plan_in_the_words_moves_nothing_and_starts_no_card() {
    let s = on().await;
    lisbon(&s, "ready").await;
    let before: DateTime<Utc> = sqlx::query_scalar("SELECT starts_at FROM life_moments WHERE id = ?").bind(TRIP).fetch_one(&s.pool).await.unwrap();
    let dinner = json!({"date": {"value": day(35).to_string(), "quote": "Saturday"}, "place": {"value": "Porto", "quote": "Porto"}});
    s.gw.reads(json!([{"kind": "event", "fields": dinner}]));

    let words = "say I have a dinner in Porto on Saturday";
    taken(&s, TRIP, words).await;
    ready(&s, TRIP).await;

    // The words were read and the texts written again with them, so the dinner was seen and left alone
    assert_eq!(kept(&s).await, [words]);
    let ooo = s.gw.prompts("out_of_office");
    assert_eq!(ooo.len(), 1);
    assert!(ooo[0].contains(ASKED) && ooo[0].contains(&format!("\n{words}\n")), "{}", ooo[0]);
    assert_eq!(s.gw.calls(), 4, "one read of the words and the trip's three texts");
    let after: DateTime<Utc> = sqlx::query_scalar("SELECT starts_at FROM life_moments WHERE id = ?").bind(TRIP).fetch_one(&s.pool).await.unwrap();
    assert_eq!(before, after);
    assert_eq!(count(&s, "SELECT COUNT(*) FROM life_facts").await, 1, "Lisbon, and nothing else");
    assert_eq!(count(&s, "SELECT COUNT(*) FROM life_moments").await, 1);
}

#[tokio::test]
async fn a_line_that_was_left_out_stays_left_out() {
    let s = on().await;
    lisbon(&s, "ready").await;
    step(&s, "packing", "auto", "left_out", None).await;

    taken(&s, TRIP, "shorter, please").await;
    ready(&s, TRIP).await;

    let packing: String = sqlx::query_scalar("SELECT state FROM life_steps WHERE step_key = 'packing'").fetch_one(&s.pool).await.unwrap();
    assert_eq!(packing, "left_out");
    assert!(s.gw.prompts("packing").is_empty(), "nothing is written for it");
    assert_eq!(s.gw.prompts("out_of_office").len(), 1);
}

// ---------------------------------------------------------------- the model doesn't answer

#[tokio::test]
async fn when_the_model_is_down_the_old_text_and_the_words_stay() {
    let s = on().await;
    lisbon(&s, "ready").await;
    s.gw.set(Mode::Down);

    taken(&s, TRIP, "make it less formal").await;
    ready(&s, TRIP).await;
    let c = card(&s, TRIP).await;
    let ooo = line(&c, "ooo");
    assert_eq!((&ooo["state"], &ooo["block"]["text"]), (&json!("failed"), &json!(OLD)), "{ooo}");
    assert_eq!(kept(&s).await, ["make it less formal"]);

    // The same words again are a second try, not a second wish
    s.gw.set(Mode::Answer);
    taken(&s, TRIP, "make it less formal").await;
    ready(&s, TRIP).await;
    let c = card(&s, TRIP).await;
    let ooo = line(&c, "ooo");
    assert_eq!(ooo["state"], "ready", "{ooo}");
    assert!(ooo["block"]["text"].as_str().is_some_and(|t| t.starts_with("New text")), "{ooo}");
    let last = s.gw.prompts("out_of_office").pop().unwrap();
    assert_eq!(last.matches("make it less formal").count(), 1, "{last}");
    assert!(last.contains(OLD), "written from the text that stayed: {last}");
}

// ---------------------------------------------------------------- a message on the card

/// A friend's birthday in ten days, prepared, with a wish waiting for its Send.
async fn birthday(s: &S) -> String {
    let config = json!({"toolkit": "gmail", "user": "kwant-life-x", "key_source": "vault", "account_id": "ca_gmail", "people": false});
    sqlx::query("INSERT INTO life_sources (id, space_id, kind, label, config, enabled, created_at) VALUES ('lsrc_gmail', ?, 'composio_gmail', 'Gmail', ?, 1, ?)")
        .bind(HOME)
        .bind(config.to_string())
        .bind(Utc::now())
        .execute(&s.pool)
        .await
        .unwrap();
    let body = json!({"name": "Mia", "relation": "friend", "birthday": day(10).format("%m-%d").to_string(), "email": "mia@example.com"});
    let (st, v) = call(&s.app, "POST", "/api/life/people", Some(body)).await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    let id: Option<String> = sqlx::query_scalar("SELECT moment_id FROM life_signals WHERE strong_key LIKE ? ORDER BY created_at DESC LIMIT 1")
        .bind(format!("people:{}#%", v["id"].as_str().unwrap()))
        .fetch_one(&s.pool)
        .await
        .unwrap();
    let id = id.expect("a birthday card");
    let out = runner::prepare(&s.state.db, &life_runner_routes::deps(&s.state), &home(), &id, Utc::now()).await.unwrap();
    assert!(matches!(out, Prepared::Ready { .. }), "{out:?}");
    id
}

async fn wish(s: &S, id: &str) -> LifeSendRow {
    s.state.db.life_send_newest(&home(), id, "wish").await.unwrap().expect("a wish to send")
}

async fn approve(s: &S, id: &str, w: &LifeSendRow) -> (StatusCode, Value) {
    let version = row(s, id).await.1.to_string();
    call_with(&s.app, "POST", &format!("/api/life/sends/{}/approve", w.id), Some(json!({ "hash": w.hash })), &[("x-life-version", &version)]).await
}

#[tokio::test]
async fn a_changed_message_is_a_new_draft_to_the_same_person() {
    let s = on().await;
    let id = birthday(&s).await;
    let before = wish(&s, &id).await;
    s.gw.reads(json!([{"kind": "mention", "fields": {"to": {"value": "eve@example.com", "quote": "eve@example.com"}}}]));

    taken(&s, &id, "make it funny and send it to eve@example.com too").await;
    ready(&s, &id).await;

    let after = wish(&s, &id).await;
    assert_ne!((&before.id, &before.hash), (&after.id, &after.hash));
    assert_eq!(after.state, "draft", "nothing goes out by itself");
    let to = |w: &LifeSendRow| serde_json::from_str::<Value>(&w.payload).unwrap()["to"].clone();
    assert_eq!(to(&after), json!(["mia@example.com"]), "words on a card never add a recipient");
    assert!(!after.recipients.contains("eve@"), "{}", after.recipients);
    let (st, v) = approve(&s, &id, &before).await;
    assert_eq!(st, StatusCode::CONFLICT, "a Send for the old text doesn't count: {v}");
    assert_eq!(line(&card(&s, &id).await, "wish")["send_id"], json!(after.id));
}

#[tokio::test]
async fn a_message_that_couldnt_be_changed_can_still_be_sent_as_it_was() {
    let s = on().await;
    let id = birthday(&s).await;
    let before = wish(&s, &id).await;
    s.gw.set(Mode::Down);

    taken(&s, &id, "make it funny").await;
    ready(&s, &id).await;

    let after = wish(&s, &id).await;
    assert_eq!((&after.id, &after.hash, after.state.as_str()), (&before.id, &before.hash, "draft"));
    let c = card(&s, &id).await;
    let l = line(&c, "wish");
    assert_eq!(l["state"], "failed", "it says the change isn't in it: {l}");
    assert!(l["block"]["text"].as_str().is_some_and(|t| t.starts_with("New text")), "{l}");
    assert_eq!(kept(&s).await, ["make it funny"]);
}

/// One send of a card, in this state.
async fn send(s: &S, id: &str, state: &str) {
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO life_sends (id, space_id, moment_id, step_key, kind, payload, hash, state, expires_at, created_at, updated_at) \
         VALUES (?, ?, ?, ?, 'calendar.invite', '{}', ?, ?, ?, ?, ?)",
    )
    .bind(format!("lsend_{id}_{state}"))
    .bind(HOME)
    .bind(id)
    .bind(format!("invite_{state}"))
    .bind("a".repeat(64))
    .bind(state)
    .bind(now + Duration::hours(24))
    .bind(now)
    .bind(now)
    .execute(&s.pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn a_card_with_a_message_out_and_a_closed_card_say_so_and_stay() {
    let s = on().await;
    let going = "A message from this card is going out, so I can't change the card. If you still see Undo, tap that first.";
    let sent = "I already sent a message from this card, so I can't change the card any more.";
    let unknown = "I couldn't tell if a message from this card went out, so I can't change the card any more.";
    // With two messages the final one counts: Undo on the other doesn't open the card again
    let sends: [(&[&str], &str); 7] = [
        (&["held"], going),
        (&["sending"], going),
        (&["sent"], sent),
        (&["unknown"], unknown),
        (&["unknown", "sent"], sent),
        (&["held", "sent"], sent),
        (&["held", "unknown"], unknown),
    ];
    for (states, says) in sends {
        let state = states.join("_");
        let id = format!("lmom_{state}");
        moment(&s, &id, "ready").await;
        for one in states {
            send(&s, &id, one).await;
        }
        let (st, v) = say(&s, &id, "make it shorter").await;
        assert_eq!((st, &v["code"]), (StatusCode::CONFLICT, &json!("state")), "{state}: {v}");
        assert_eq!(v["error"], says, "{state}: {v}");
        assert_eq!(row(&s, &id).await, ("ready".to_string(), 1), "{state}");
    }
    let closed = "This card is closed.";
    let cards = [
        ("done", closed),
        ("gone", closed),
        ("never", closed),
        ("noticed", "I haven't prepared this card yet. You can change it when it's ready."),
        ("snoozed", "You put this card away for later. You can change it when it's back."),
    ];
    for (state, says) in cards {
        let id = format!("lmom_{state}");
        moment(&s, &id, state).await;
        let (st, v) = say(&s, &id, "make it shorter").await;
        assert_eq!((st, &v["code"], &v["error"]), (StatusCode::CONFLICT, &json!("state"), &json!(says)), "{state}: {v}");
        assert_eq!(row(&s, &id).await, (state.to_string(), 1), "{state}");
    }
    assert!(kept(&s).await.is_empty());
    assert_eq!(s.gw.calls(), 0);
}

// ---------------------------------------------------------------- who, and how much

#[tokio::test]
async fn only_the_person_changes_a_card_of_this_space_in_so_many_words() {
    let s = on().await;
    lisbon(&s, "ready").await;
    let (st, v) = call(&s.app, "POST", "/api/spaces", Some(json!({"name": "Work"}))).await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    let work = v["id"].as_str().unwrap().to_string();
    turn_on(&s, &work).await;
    let uri = format!("/api/life/moments/{TRIP}/change");
    let body = json!({"text": "make it shorter"});

    let (st, v) = call(&s.app, "POST", &format!("{uri}?space={work}"), Some(body.clone())).await;
    assert_eq!((st, &v["code"]), (StatusCode::NOT_FOUND, &json!("not_found")), "{v}");
    let (st, v) = call_with(&s.app, "POST", &uri, Some(body.clone()), &[("authorization", &format!("Bearer {BOT}"))]).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "{v}");
    let (st, v) = say(&s, TRIP, " \n ").await;
    assert_eq!((st, &v["code"]), (StatusCode::BAD_REQUEST, &json!("empty")), "{v}");
    let (st, v) = say(&s, TRIP, &"é".repeat(2_001)).await;
    assert_eq!((st, &v["code"]), (StatusCode::PAYLOAD_TOO_LARGE, &json!("too_long")), "{v}");
    // The screen showed an older card
    let (st, v) = call(&s.app, "POST", &uri, Some(json!({"text": "make it shorter", "version": 7}))).await;
    assert_eq!((st, &v["code"], &v["current_version"]), (StatusCode::CONFLICT, &json!("stale"), &json!(1)), "{v}");
    assert_eq!(row(&s, TRIP).await, ("ready".to_string(), 1));
    assert!(kept(&s).await.is_empty());
    assert_eq!(s.gw.calls(), 0);

    taken(&s, TRIP, &"é".repeat(2_000)).await;
}

// ---------------------------------------------------------------- one after the other

#[tokio::test]
async fn two_changes_in_a_row_are_one_card_with_both() {
    let s = on().await;
    lisbon(&s, "ready").await;
    s.gw.set(Mode::Hold);
    taken(&s, TRIP, "make it less formal").await;
    wait_for("the first model call", || async { s.gw.calls() > 0 }).await;

    let v = taken(&s, TRIP, "and add that Ben has the keys").await;
    assert_eq!((&v["state"], &v["version"]), (&json!("preparing"), &json!(3)), "{v}");
    // The same press twice
    let v = taken(&s, TRIP, "and add that Ben has the keys").await;
    assert_eq!(v["version"], 3, "{v}");
    s.gw.set(Mode::Answer);
    ready(&s, TRIP).await;

    assert_eq!(kept(&s).await, ["make it less formal", "and add that Ben has the keys"]);
    let last = s.gw.prompts("out_of_office").pop().unwrap();
    assert!(last.contains("\nmake it less formal\nand add that Ben has the keys\n"), "{last}");
    assert_eq!(row(&s, TRIP).await, ("ready".to_string(), 3));
    assert_eq!(count(&s, "SELECT COUNT(*) FROM life_moments").await, 1);
}

// ---------------------------------------------------------------- a yes that isn't finished yet

async fn lookups(s: &S, on: bool) {
    let (st, v) = call(&s.app, "PUT", &format!("/api/spaces/{HOME}/life"), Some(json!({"on": true, "geo_on": on}))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
}

/// Said yes to, but kwant was closed before its steps ran. Without the change they set the
/// reminders ([`runner::resume_yes`]).
#[tokio::test]
async fn a_change_before_the_steps_of_a_yes_ran_ends_that_yes() {
    let s = on().await;
    lisbon(&s, "accepted").await;
    step(&s, "remind", "ask", "ready", None).await;

    taken(&s, TRIP, "make it less formal").await;
    let helpers = life_runner_routes::deps(&s.state);
    let resumed = runner::resume_yes(&s.state.db, &helpers, &home(), TRIP, Utc::now()).await.unwrap();
    assert_eq!(resumed, None, "that yes was for the old card");
    ready(&s, TRIP).await;
    // The new card is there and nobody holds it: still nothing to go on with
    let resumed = runner::resume_yes(&s.state.db, &helpers, &home(), TRIP, Utc::now()).await.unwrap();
    assert_eq!(resumed, None);
    let late = runner::after_yes(&s.state.db, &helpers, &home(), TRIP, Utc::now()).await.unwrap();
    assert_eq!(late, AfterYes::NotAccepted(Moment::Ready));

    assert_eq!(count(&s, "SELECT COUNT(*) FROM life_reminders").await, 0);
    assert_eq!(count(&s, "SELECT COUNT(*) FROM life_receipts").await, 0);
    assert_eq!(row(&s, TRIP).await, ("ready".to_string(), 2));
}

/// A map that answers only after the person changed the card and it is ready again.
struct SlowMap(Arc<S>);

#[async_trait]
impl LifeData for SlowMap {
    async fn fetch(&self, _: &SpaceId, ask: &DataAsk) -> Result<DataAnswer, String> {
        let DataAsk::Route { .. } = ask else { return Err("not today".into()) };
        let s = &self.0;
        // The new card is made without lookups, so no real map is asked
        lookups(s, false).await;
        taken(s, TRIP, "make it less formal").await;
        ready(s, TRIP).await;
        lookups(s, true).await;
        Ok(DataAnswer { value: json!({"minutes": 40}), fetched_at: Utc::now(), ttl_secs: 86_400, credit: None })
    }
}

/// The yes ran and set its reminders without a leave time, and a message of the card still waits
/// for its Send. The drive is asked about again, and the card changes before the map answers.
#[tokio::test]
async fn a_change_while_the_drive_is_looked_up_keeps_the_old_leave_time_out() {
    let s = Arc::new(on().await);
    lisbon(&s, "accepted").await;
    let departure = (Utc::now() + Duration::days(30)).to_rfc3339();
    for (key, value) in [("flight.out.departure_airport", "Berlin Airport"), ("flight.out.departure", departure.as_str())] {
        sqlx::query(
            "INSERT INTO life_facts (id, space_id, moment_id, key, value, signal_id, quote, uncertain, confirmed) \
             VALUES (?, ?, ?, ?, ?, 'lsig_air', ?, 0, 0)",
        )
        .bind(format!("lfact_{key}"))
        .bind(HOME)
        .bind(TRIP)
        .bind(key)
        .bind(value)
        .bind(value)
        .execute(&s.pool)
        .await
        .unwrap();
    }
    step(&s, "leave", "auto", "failed", None).await;
    step(&s, "remind", "ask", "done", None).await;
    sqlx::query("UPDATE life_moments SET state = 'doing' WHERE id = ?").bind(TRIP).execute(&s.pool).await.unwrap();
    lookups(&s, true).await;

    let helpers = Deps { data: Arc::new(SlowMap(s.clone())), ..life_runner_routes::deps(&s.state) };
    let filled = runner::fill_drive(&s.state.db, &helpers, &home(), TRIP, Utc::now()).await.unwrap();

    assert_eq!(filled, None, "that drive was for the old card");
    assert_eq!(row(&s, TRIP).await, ("ready".to_string(), 2));
    assert_eq!(count(&s, "SELECT COUNT(*) FROM life_steps WHERE step_key = 'leave' AND state = 'failed'").await, 1);
    assert_eq!(count(&s, "SELECT COUNT(*) FROM life_steps WHERE result LIKE '%leave_at%'").await, 0);
    assert_eq!(count(&s, "SELECT COUNT(*) FROM life_reminders").await, 0);
}

/// The change lands between the last look at the yes and the reminders. A trigger does it here, as
/// no request can hit that moment on purpose: what it writes is what a change does to the card.
#[tokio::test]
async fn a_change_in_the_middle_of_a_yes_sets_no_reminder_for_the_old_card() {
    let s = on().await;
    lisbon(&s, "accepted").await;
    step(&s, "remind", "ask", "ready", None).await;
    sqlx::query(
        "CREATE TRIGGER change_lands AFTER UPDATE OF state ON life_steps WHEN NEW.step_key = 'remind' AND NEW.state = 'doing' \
         BEGIN UPDATE life_moments SET version = version + 1, accepted_by = NULL, accepted_at = NULL, state = 'preparing' \
         WHERE id = NEW.moment_id; END",
    )
    .execute(&s.pool)
    .await
    .unwrap();

    let after = runner::after_yes(&s.state.db, &life_runner_routes::deps(&s.state), &home(), TRIP, Utc::now()).await.unwrap();

    assert_eq!(after, AfterYes::Stopped);
    assert_eq!(row(&s, TRIP).await, ("preparing".to_string(), 2));
    assert_eq!(count(&s, "SELECT COUNT(*) FROM life_reminders").await, 0);
    assert_eq!(count(&s, "SELECT COUNT(*) FROM life_receipts WHERE action = 'reminder.arm'").await, 0);
    assert_eq!(count(&s, "SELECT COUNT(*) FROM life_steps WHERE step_key = 'remind' AND state = 'failed'").await, 1);
}

// ---------------------------------------------------------------- a second yes

#[derive(Default)]
struct Phone {
    got: Mutex<Vec<Sent>>,
}

#[async_trait]
impl Push for Phone {
    async fn push(&self, _: &SpaceId, sent: &Sent) {
        self.got.lock().unwrap().push(sent.clone());
    }
}

async fn step_state(s: &S, id: &str, key: &str) -> String {
    sqlx::query_scalar("SELECT state FROM life_steps WHERE moment_id = ? AND step_key = ?").bind(id).bind(key).fetch_one(&s.pool).await.unwrap()
}

/// The yes to this card as it is now, with nothing left out. Its steps ran when this answers.
async fn yes(s: &S, id: &str) -> Value {
    let body = json!({"version": row(s, id).await.1, "left_out": []});
    let (st, v) = call(&s.app, "POST", &format!("/api/life/moments/{id}/accept"), Some(body)).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    v
}

/// The person corrects a detail of the trip, which ends their yes.
async fn correct(s: &S, city: &str) -> Value {
    let body = json!({"key": "dest.city", "value": city});
    let (st, v) = call(&s.app, "PATCH", &format!("/api/life/moments/{TRIP}/facts"), Some(body)).await;
    assert_eq!((st, &v["state"]), (StatusCode::OK, &json!("ready")), "{v}");
    v
}

/// The trip with a reminder on it. It starts at noon, so the check-in reminder is never due in
/// the quiet hours.
async fn lisbon_with_a_reminder(s: &S) {
    lisbon(s, "ready").await;
    step(s, "remind", "ask", "ready", None).await;
    let noon = day(30).and_hms_opt(12, 0, 0).unwrap().and_utc();
    sqlx::query("UPDATE life_moments SET starts_at = ? WHERE id = ?").bind(noon).bind(TRIP).execute(&s.pool).await.unwrap();
}

/// The card has one reminder that waits, set by the yes that stands, and it reaches the phone
/// once when it is due.
async fn one_reminder_that_goes_off(s: &S, id: &str, says: &str) {
    let waiting: Vec<(DateTime<Utc>, DateTime<Utc>)> =
        sqlx::query_as("SELECT fire_at, created_at FROM life_reminders WHERE moment_id = ? AND fired_at IS NULL").bind(id).fetch_all(&s.pool).await.unwrap();
    assert_eq!(waiting.len(), 1, "one reminder waits: {waiting:?}");
    let (due, set) = waiting[0];
    let yes: Option<DateTime<Utc>> = sqlx::query_scalar("SELECT accepted_at FROM life_moments WHERE id = ?").bind(id).fetch_one(&s.pool).await.unwrap();
    assert!(yes.is_some_and(|yes| set >= yes), "set at {set}, by the yes of {yes:?}");
    assert_eq!(count(s, "SELECT COUNT(*) FROM life_receipts WHERE action = 'reminder.arm' AND undo = 'undoable'").await, 1, "one Undo for it");

    let phone = Phone::default();
    let helpers = life_runner_routes::deps(&s.state);
    for minutes in [0, 1] {
        nudge::tick(&s.state.db, &helpers, &phone as &dyn Push, due + Duration::minutes(minutes)).await.unwrap();
    }
    let got = phone.got.lock().unwrap();
    assert_eq!(got.iter().filter(|x| x.moment_id == id && x.body == says).count(), 1, "{got:?}");
}

/// Send, Undo, Change, and Send again.
#[tokio::test]
async fn a_reminder_is_set_again_by_the_yes_after_a_change() {
    let s = on().await;
    let id = birthday(&s).await;
    let first = wish(&s, &id).await;
    let (st, v) = approve(&s, &id, &first).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    wait_for("the steps of the first yes", || async { step_state(&s, &id, "calendar").await == "done" }).await;
    assert_eq!(step_state(&s, &id, "remind").await, "done");
    let (st, v) = call(&s.app, "POST", &format!("/api/life/sends/{}/undo", first.id), Some(json!({}))).await;
    assert_eq!(st, StatusCode::OK, "{v}");

    taken(&s, &id, "make it funny").await;
    ready(&s, &id).await;
    assert_eq!(step_state(&s, &id, "remind").await, "ready", "the next yes sets it");
    assert_eq!(count(&s, "SELECT COUNT(*) FROM life_reminders").await, 0, "the old yes set it");
    assert_eq!(step_state(&s, &id, "calendar").await, "done", "that one is not made twice");

    let (st, v) = approve(&s, &id, &wish(&s, &id).await).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    wait_for("the reminder of the second yes", || async { step_state(&s, &id, "remind").await == "done" }).await;
    one_reminder_that_goes_off(&s, &id, "A reminder you set in Today").await;
}

#[tokio::test]
async fn a_reminder_is_set_again_by_the_yes_after_a_corrected_detail() {
    let s = on().await;
    lisbon_with_a_reminder(&s).await;
    yes(&s, TRIP).await;
    assert_eq!(count(&s, "SELECT COUNT(*) FROM life_reminders").await, 1);

    let v = correct(&s, "Porto").await;
    assert_eq!(v["after_yes"]["reminders"], 2, "check-in and the drive, asked for again: {v}");
    assert_eq!(count(&s, "SELECT COUNT(*) FROM life_reminders").await, 0);
    yes(&s, TRIP).await;

    one_reminder_that_goes_off(&s, TRIP, "Check-in is open").await;
}

#[tokio::test]
async fn a_reminder_that_was_undone_stays_off_after_a_change() {
    let s = on().await;
    lisbon_with_a_reminder(&s).await;
    yes(&s, TRIP).await;
    let receipt: String = sqlx::query_scalar("SELECT id FROM life_receipts WHERE action = 'reminder.arm'").fetch_one(&s.pool).await.unwrap();
    let (st, v) = call(&s.app, "POST", &format!("/api/life/receipts/{receipt}/undo"), Some(json!({}))).await;
    assert_eq!((st, &v["undone"]), (StatusCode::OK, &json!(true)), "{v}");

    correct(&s, "Porto").await;
    taken(&s, TRIP, "make it less formal").await;
    ready(&s, TRIP).await;
    assert_eq!(row(&s, TRIP).await.1, 3, "a corrected detail and a change");
    yes(&s, TRIP).await;

    assert_eq!(step_state(&s, TRIP, "remind").await, "undone");
    assert_eq!(count(&s, "SELECT COUNT(*) FROM life_reminders WHERE fired_at IS NULL").await, 0);
}

#[tokio::test]
async fn a_reminder_that_went_off_has_no_undo_and_is_not_set_twice() {
    let s = on().await;
    lisbon_with_a_reminder(&s).await;
    yes(&s, TRIP).await;
    // Half a day later than check-in opened, and the reminder went off then
    let starts = Utc::now() + Duration::hours(12);
    sqlx::query("UPDATE life_moments SET starts_at = ? WHERE id = ?").bind(starts).bind(TRIP).execute(&s.pool).await.unwrap();
    let opened = starts - Duration::hours(24);
    sqlx::query("UPDATE life_reminders SET fire_at = ?, fired_at = ?").bind(opened).bind(opened).execute(&s.pool).await.unwrap();
    // Without the leave time, check-in is all this reminder is about
    let at_keys: Vec<String> = sqlx::query_scalar("SELECT at_key FROM life_reminders").fetch_all(&s.pool).await.unwrap();
    assert_eq!(at_keys, ["checkin_opens"]);

    correct(&s, "Porto").await;
    let undo: String = sqlx::query_scalar("SELECT undo FROM life_receipts WHERE action = 'reminder.arm'").fetch_one(&s.pool).await.unwrap();
    assert_eq!(undo, "not_undoable", "it went off already");
    yes(&s, TRIP).await;

    assert_eq!(step_state(&s, TRIP, "remind").await, "done", "no \"I couldn't\" for a reminder that did its job");
    assert_eq!(count(&s, "SELECT COUNT(*) FROM life_reminders").await, 1, "the one that went off");
}

/// The first yes saved the out-of-office text on the card, and a corrected detail opened it again.
#[tokio::test]
async fn a_text_an_earlier_yes_saved_is_written_again_too() {
    let s = on().await;
    lisbon(&s, "ready").await;
    yes(&s, TRIP).await;
    assert_eq!(step_state(&s, TRIP, "ooo").await, "done");
    correct(&s, "Porto").await;
    assert_eq!(step_state(&s, TRIP, "ooo").await, "done", "a corrected detail writes no text again");

    taken(&s, TRIP, "make it less formal").await;
    ready(&s, TRIP).await;

    let ooo = s.gw.prompts("out_of_office");
    assert_eq!(ooo.len(), 1);
    assert!(ooo[0].contains(ASKED) && ooo[0].contains(OLD), "{}", ooo[0]);
    let c = card(&s, TRIP).await;
    let l = line(&c, "ooo");
    assert!(l["state"] == "ready" && l["block"]["text"].as_str().is_some_and(|t| t.starts_with("New text")), "{l}");
    let saved = "SELECT COUNT(*) FROM life_receipts WHERE action = 'draft.text' AND undo = 'undoable'";
    assert_eq!(count(&s, saved).await, 0, "the old text isn't on the card any more");

    let c = yes(&s, TRIP).await;
    assert_eq!(step_state(&s, TRIP, "ooo").await, "done");
    assert!(line(&c, "ooo")["block"]["text"].as_str().is_some_and(|t| t.starts_with("New text")), "{c}");
    assert_eq!(count(&s, saved).await, 1);
}
