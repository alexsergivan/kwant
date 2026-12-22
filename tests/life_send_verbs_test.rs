//! kwant Life's two send verbs (onboarding spec §5.7, slice G1n): `email.send` and
//! `calendar.invite` are playbook steps only as `ask`, a playbook has at most one of them, and
//! they never send anything themselves. Preparing the card writes a draft through G1m's door
//! (`life_send_draft`); only the person's Send tap holds it, and only the send worker sends it.
//!
//! - The validator (Life spec §3.3 rule 5, S6): auto is refused, ask is allowed, every other
//!   send/pay/buy/book verb is still refused.
//! - The birthday wish goes to the person's own typed email, and only when there is one.
//! - The appointment's reschedule reply goes to the thread's Reply-To.
//! - The plain accept refuses a card that still keeps its send step (409 `tap_send`).
//! - Preparing a card again never leaves a draft the card doesn't show: a step that goes away,
//!   or has nothing to send now, ends its draft, stops holding up the plain accept, and "Try
//!   again" can't bring its old address or text back (QA round 1, B1 and F1).
//! - `run_outward` never calls the send door; a Send tap leaves the step waiting with no
//!   Composio call at all (the fake in `tests/life_fake` counts every call).
//!
//! Addresses are made up (`example.com`). Nothing reaches the network beyond 127.0.0.1.

mod common;
mod life_fake;

use async_trait::async_trait;
use axum::http::StatusCode;
use chrono::{Duration, Utc};
use common::*;
use kwnt::db::life_mail_threads::ReplyAddr;
use kwnt::db::life_sends::LifeSendRow;
use kwnt::db::spaces::SpaceId;
use kwnt::life::deps::{Ask, Deps, GenItem, GenShape, LifeReader, NotYet, ReadError, ReadOutput, ReadRequest, Started};
use kwnt::life::moments::Event;
use kwnt::life::playbook::validate;
use kwnt::life::runner::{self, AfterYes, Prepared};
use kwnt::mcp::composio::ComposioApi;
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::sync::Arc;

const HOME: &str = "spc_default";
const GMAIL: &str = "lsrc_gmail";

fn home() -> SpaceId {
    SpaceId::default_space()
}

// ---- the validator (Life spec §3.3 rule 5, S6) ----

/// A small valid trip playbook to add one step to.
fn base() -> Value {
    json!({
        "format": "life-playbook/1",
        "kind": "trip",
        "version": 1,
        "title": "{dest.city}, {dates}",
        "notice": { "lead_days": 45, "ready_by_days": 10, "requires": ["dest.city", "start"] },
        "steps": [
            { "key": "flights", "mode": "auto", "do": "facts.show", "uses": ["flight.*"] },
            { "key": "ooo",     "mode": "ask",  "do": "draft.text", "template": "out_of_office" }
        ],
        "card": { "icon": "✈️", "lines": ["flights", "ooo"] }
    })
}

fn with(steps: &[Value]) -> Value {
    let mut v = base();
    v["steps"].as_array_mut().unwrap().extend(steps.iter().cloned());
    v
}

fn messages(v: &Value) -> Vec<String> {
    match validate(v) {
        Ok(_) => Vec::new(),
        Err(problems) => problems.into_iter().map(|p| p.message).collect(),
    }
}

fn wish(mode: &str) -> Value {
    json!({ "key": "wish", "mode": mode, "do": "email.send", "to": "person.email", "template": "card_message" })
}

fn invite(mode: &str) -> Value {
    json!({ "key": "invite", "mode": mode, "do": "calendar.invite", "guests": "people", "if": "people_count >= 2" })
}

/// The control every refusal test starts from: one send step as `ask` is a valid playbook.
fn send_ask_is_valid() {
    for s in [wish("ask"), invite("ask")] {
        let v = with(std::slice::from_ref(&s));
        assert_eq!(messages(&v), Vec::<String>::new(), "an ask send step is valid: {s}");
    }
}

#[test]
fn email_send_auto_is_refused() {
    send_ask_is_valid();
    assert_eq!(
        messages(&with(&[wish("auto")])),
        vec!["step \"wish\": \"email.send\" only goes out after the person taps Send, so it must be \"ask\"".to_string()]
    );
    assert_eq!(
        messages(&with(&[invite("auto")])),
        vec!["step \"invite\": \"calendar.invite\" only goes out after the person taps Send, so it must be \"ask\"".to_string()]
    );
}

#[test]
fn email_send_ask_is_allowed() {
    let p = validate(&with(&[wish("ask")])).unwrap_or_else(|e| panic!("{e:?}"));
    let step = p.steps.iter().find(|s| s.key == "wish").unwrap();
    assert_eq!(step.verb.name(), "email.send");
    assert!(step.verb.sends());
    assert_eq!(p.send_step_keys(), vec!["wish".to_string()]);
    let after = p.after_yes(&[]);
    assert_eq!(after.sends, 1, "{after:?}");

    let p = validate(&with(&[invite("ask")])).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(p.send_step_keys(), vec!["invite".to_string()]);
    // The reply to a mail thread, and the settings each verb takes
    let reply = json!({ "key": "reply", "mode": "ask", "do": "email.send", "to": "thread", "template": "reschedule" });
    assert_eq!(messages(&with(&[reply])), Vec::<String>::new());
    let bad_to = json!({ "key": "reply", "mode": "ask", "do": "email.send", "to": "boss@example.com", "template": "reschedule" });
    assert_eq!(
        messages(&with(&[bad_to])),
        vec!["step \"reply\": \"email.send\" needs \"to\": one of person.email, thread.".to_string()]
    );
}

#[test]
fn sms_send_still_refused() {
    send_ask_is_valid();
    for verb in ["sms.send", "whatsapp.send", "Email.Send", "email.sender", "email.send.all", "send.email", "calendar.invite.all", "mail.send", "send"] {
        let s = json!({ "key": "wish", "mode": "ask", "do": verb, "to": "person.email", "template": "card_message" });
        let got = messages(&with(&[s]));
        assert_eq!(got.first().map(String::as_str), Some(format!("step \"wish\": \"{verb}\" is not a kwant Life step").as_str()), "{verb}: {got:?}");
        assert_eq!(got.len(), 1, "{verb}: {got:?}");
    }
    // A playbook still can't say it sends on its own
    let mut v = with(&[wish("ask")]);
    v["sends"] = json!(true);
    assert!(!messages(&v).is_empty(), "\"sends\" stays a refused key");
}

#[test]
fn pay_buy_book_still_refused() {
    send_ask_is_valid();
    for verb in ["payment.pay", "pay", "flight.book", "book", "shop.buy", "order.place", "gift.purchase", "bank.transfer", "calendar.invite.pay", "email.send.pay"] {
        let s = json!({ "key": "wish", "mode": "ask", "do": verb });
        assert_eq!(messages(&with(&[s])), vec![format!("step \"wish\": \"{verb}\" is not a kwant Life step")], "{verb}");
    }
    let mut v = with(&[wish("ask")]);
    v["spends"] = json!(1);
    assert!(!messages(&v).is_empty(), "\"spends\" stays a refused key");
}

#[test]
fn one_send_step_per_playbook() {
    send_ask_is_valid();
    assert_eq!(
        messages(&with(&[wish("ask"), invite("ask")])),
        vec!["step \"invite\": a playbook has at most one step that sends, and \"wish\" already does".to_string()]
    );
    let again = json!({ "key": "again", "mode": "ask", "do": "email.send", "to": "thread", "template": "reschedule" });
    assert_eq!(
        messages(&with(&[wish("ask"), again])),
        vec!["step \"again\": a playbook has at most one step that sends, and \"wish\" already does".to_string()]
    );
    // The built-ins: one each at most, and the three that have one
    for (kind, want) in [("trip", vec!["invite"]), ("birthday_theirs", vec!["wish"]), ("appointment", vec!["reschedule"]), ("birthday_mine", vec![])] {
        let keys = kwnt::life::playbook::send_step_keys(kind, kind);
        assert_eq!(keys, want.iter().map(|s| s.to_string()).collect::<Vec<_>>(), "{kind}");
    }
}

// ---- a server with Life on, a Gmail source and a fake Composio ----

/// The reader: one idea item for a note or a draft, one idea for a list.
struct Reader;

#[async_trait]
impl LifeReader for Reader {
    async fn read(&self, req: &ReadRequest) -> Result<ReadOutput, ReadError> {
        let Ask::Gen { shape, template } = &req.ask else { return Ok(ReadOutput::Signals(vec![])) };
        let text = match (shape, template.as_str()) {
            (GenShape::List, _) => "A plant for the balcony",
            (_, "card_message") => "Happy birthday! Have a lovely day.",
            (_, "reschedule") => "Could we move the appointment to another day?",
            _ => "A short note.",
        };
        Ok(ReadOutput::Items(vec![GenItem { text: text.into(), quote: None, idea: true }]))
    }
}

/// A reader that can't be reached: no step gets a text.
struct Offline;

#[async_trait]
impl LifeReader for Offline {
    async fn read(&self, _req: &ReadRequest) -> Result<ReadOutput, ReadError> {
        Err(ReadError::Unavailable)
    }
}

fn deps() -> Deps {
    deps_with(Arc::new(Reader))
}

fn deps_with(reader: Arc<dyn LifeReader>) -> Deps {
    Deps { data: Arc::new(NotYet), reader, pockets: Arc::new(NotYet) }
}

struct S {
    env: Env,
    pool: SqlitePool,
    fake: life_fake::Shared,
}

async fn on() -> S {
    let (url, fake) = life_fake::start().await;
    let env = setup_with(|s| s.composio_api = Arc::new(ComposioApi::new(&url))).await;
    let (s, v) = call(&env.app, "PUT", &format!("/api/spaces/{HOME}/life"), Some(json!({"on": true}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let pool = SqlitePool::connect(&format!("sqlite://{}", env.tmp.path().join("data").join("kwnt.db").display())).await.unwrap();
    let config = json!({"toolkit": "gmail", "user": "kwant-life-x", "key_source": "vault", "account_id": "ca_gmail", "people": false});
    sqlx::query("INSERT INTO life_sources (id, space_id, kind, label, config, enabled, created_at) VALUES (?, ?, 'composio_gmail', 'Gmail', ?, 1, ?)")
        .bind(GMAIL)
        .bind(HOME)
        .bind(config.to_string())
        .bind(Utc::now())
        .execute(&pool)
        .await
        .unwrap();
    S { env, pool, fake }
}

fn executes(fake: &life_fake::Shared) -> usize {
    life_fake::hits(fake).iter().filter(|s| s.path.starts_with("/api/v3.1/tools/execute/") || s.path.ends_with("/execute")).count()
}

/// Adds a person with a birthday in 10 days through the People route: `(person id, Moment id)`.
async fn person(s: &S, name: &str, email: Option<&str>) -> (String, String) {
    let day = (Utc::now().date_naive() + Duration::days(10)).format("%m-%d").to_string();
    let mut body = json!({"name": name, "relation": "friend", "birthday": day});
    if let Some(e) = email {
        body["email"] = json!(e);
    }
    let (st, v) = call(&s.env.app, "POST", "/api/life/people", Some(body)).await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    let id = v["id"].as_str().unwrap().to_string();
    let moment: Option<String> = sqlx::query_scalar("SELECT moment_id FROM life_signals WHERE strong_key LIKE ? ORDER BY created_at DESC LIMIT 1")
        .bind(format!("people:{id}#%"))
        .fetch_one(&s.pool)
        .await
        .unwrap();
    let moment = moment.expect("a birthday Moment");
    let kind: String = sqlx::query_scalar("SELECT kind FROM life_moments WHERE id = ?").bind(&moment).fetch_one(&s.pool).await.unwrap();
    assert_eq!(kind, "birthday_theirs");
    (id, moment)
}

async fn prepared(s: &S, moment: &str) {
    prepared_with(s, moment, deps()).await;
}

async fn prepared_with(s: &S, moment: &str, deps: Deps) {
    let out = runner::prepare(&s.env.state.db, &deps, &home(), moment, Utc::now()).await.unwrap();
    assert!(matches!(out, Prepared::Ready { .. }), "{out:?}");
}

/// The ready card goes back to preparing, as a Change does.
async fn change(s: &S, moment: &str) {
    s.env.state.db.life_apply(&home(), moment, Event::Change).await.unwrap().expect("a ready card takes a Change");
}

/// Changes (or, with `None`, removes) the person's email through the People route.
async fn set_email(s: &S, person: &str, email: Option<&str>) {
    let (st, v) = call(&s.env.app, "PATCH", &format!("/api/life/people/{person}"), Some(json!({ "email": email }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
}

async fn send_row(s: &S, id: &str) -> LifeSendRow {
    s.env.state.db.life_send(HOME, id).await.unwrap().unwrap()
}

/// Every send row the space has, oldest first.
async fn send_states(s: &S) -> Vec<String> {
    sqlx::query_scalar("SELECT state FROM life_sends ORDER BY rowid").fetch_all(&s.pool).await.unwrap()
}

/// The Send tap on `id`, for the text with `hash`.
async fn approve(s: &S, moment: &str, id: &str, hash: &str) -> (StatusCode, Value) {
    let ver = version(s, moment).await.to_string();
    call_with(&s.env.app, "POST", &format!("/api/life/sends/{id}/approve"), Some(json!({ "hash": hash })), &[("x-life-version", &ver)]).await
}

/// "Try again" on `id` is refused as "nothing to send here", and writes nothing.
async fn again_is_refused(s: &S, id: &str) {
    let before = send_states(s).await;
    let (st, v) = call(&s.env.app, "POST", &format!("/api/life/sends/{id}/again"), None).await;
    assert_eq!((st, &v["code"]), (StatusCode::CONFLICT, &json!("state")), "{v}");
    assert_eq!(send_states(s).await, before, "a refused again writes no row");
}

async fn step(s: &S, moment: &str, key: &str) -> kwnt::db::life_runner::LifeStep {
    let steps = s.env.state.db.life_steps(&home(), moment).await.unwrap();
    steps.iter().find(|x| x.step_key == key).cloned().unwrap_or_else(|| panic!("no step {key}: {steps:?}"))
}

async fn newest(s: &S, moment: &str, key: &str) -> Option<LifeSendRow> {
    s.env.state.db.life_send_newest(&home(), moment, key).await.unwrap()
}

async fn version(s: &S, moment: &str) -> i64 {
    s.env.state.db.life_moment(&home(), moment).await.unwrap().unwrap().version
}

async fn accept(s: &S, moment: &str, left_out: &[&str]) -> (StatusCode, Value) {
    let v = version(s, moment).await;
    call(&s.env.app, "POST", &format!("/api/life/moments/{moment}/accept"), Some(json!({"version": v, "left_out": left_out}))).await
}

// ---- the birthday wish ----

#[tokio::test]
async fn birthday_send_needs_person_email() {
    let s = on().await;
    // With the person's own typed email: a draft to that address, through Gmail
    let (_, anna) = person(&s, "Anna", Some("Anna@Example.com")).await;
    prepared(&s, &anna).await;
    let wish = step(&s, &anna, "wish").await;
    assert_eq!(wish.state, "ready");
    let row = newest(&s, &anna, "wish").await.expect("a draft for the wish");
    assert_eq!((row.state.as_str(), row.kind.as_str(), row.source_id.as_deref()), ("draft", "email.new", Some(GMAIL)));
    let payload: Value = serde_json::from_str(&row.payload).unwrap();
    assert_eq!(payload["to"], json!(["anna@example.com"]), "{payload}");
    assert_eq!(payload["cc"], json!([]));
    assert_eq!(payload["account_id"], json!("ca_gmail"));
    assert_eq!(payload["body"], json!("Happy birthday! Have a lovely day."));
    let recipients: Value = serde_json::from_str(&row.recipients).unwrap();
    assert_eq!(recipients, json!([{"addr": "anna@example.com", "origin": "people", "new_to_you": false}]));
    let shown: Value = serde_json::from_str(wish.result.as_deref().unwrap()).unwrap();
    assert_eq!((shown["type"].as_str(), shown["send_id"].as_str()), (Some("send"), Some(row.id.as_str())), "{shown}");

    // Without one: no draft, the wish stays on the card with a line to add the email
    let (ben_id, ben) = person(&s, "Ben", None).await;
    prepared(&s, &ben).await;
    assert!(newest(&s, &ben, "wish").await.is_none(), "no email, no draft");
    let wish = step(&s, &ben, "wish").await;
    let shown: Value = serde_json::from_str(wish.result.as_deref().unwrap()).unwrap();
    assert_eq!(shown["sent"], json!(false), "{shown}");
    assert_eq!(shown["offer"]["add_email"]["person_id"], json!(ben_id), "{shown}");
    // A card with nothing to send is a plain yes
    let (st, v) = accept(&s, &ben, &[]).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(executes(&s.fake), 0);
}

#[tokio::test]
async fn accept_route_refuses_card_with_kept_send_step() {
    let s = on().await;
    let (_, anna) = person(&s, "Anna", Some("anna@example.com")).await;
    prepared(&s, &anna).await;
    let draft = newest(&s, &anna, "wish").await.expect("a draft for the wish");
    let (st, v) = accept(&s, &anna, &[]).await;
    assert_eq!((st, &v["code"]), (StatusCode::CONFLICT, &json!("tap_send")), "{v}");
    assert_eq!(s.env.state.db.life_moment(&home(), &anna).await.unwrap().unwrap().state, "ready");
    // Leaving the wish out is a plain yes, and its draft ends with it (the card doesn't wait on it)
    let (st, v) = accept(&s, &anna, &["wish"]).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let row = s.env.state.db.life_send(HOME, &draft.id).await.unwrap().unwrap();
    assert_eq!((row.state.as_str(), row.result.as_deref()), ("cancelled", Some("Left out")));
    assert_eq!(step(&s, &anna, "wish").await.state, "left_out");
    assert_eq!(executes(&s.fake), 0);
}

#[tokio::test]
async fn run_outward_never_calls_run_send() {
    // The runner's outward arm has a send arm, and it reaches no send door
    let text = std::fs::read_to_string(format!("{}/src/life/runner.rs", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let start = text.find("fn run_outward(").expect("fn run_outward");
    let rest = &text[start..];
    let body = &rest[..rest[1..].find("\n}\n").map_or(rest.len(), |e| e + 1)];
    assert!(body.contains("Verb::EmailSend") && body.contains("Verb::CalendarInvite"), "run_outward has a send arm");
    for word in ["run_send", "run_approved", "send_worker", "execute", "composio"] {
        assert!(!body.contains(word), "run_outward mentions {word}");
    }

    // The Send tap holds the draft; the runner leaves the step waiting; nothing reaches Composio
    let s = on().await;
    let (_, anna) = person(&s, "Anna", Some("anna@example.com")).await;
    prepared(&s, &anna).await;
    let draft = newest(&s, &anna, "wish").await.expect("a draft for the wish");
    let (st, v) = call(&s.env.app, "GET", &format!("/api/life/sends/{}", draft.id), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let hash = v["hash"].as_str().unwrap().to_string();
    let ver = version(&s, &anna).await.to_string();
    let (st, v) = call_with(&s.env.app, "POST", &format!("/api/life/sends/{}/approve", draft.id), Some(json!({"hash": hash})), &[("x-life-version", &ver)]).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let out = runner::after_yes(&s.env.state.db, &deps(), &home(), &anna, Utc::now()).await.unwrap();
    assert_eq!(out, AfterYes::Done { done: 0, failed: 0, waiting: 1 });
    assert_eq!(step(&s, &anna, "wish").await.state, "doing");
    assert_eq!(s.env.state.db.life_moment(&home(), &anna).await.unwrap().unwrap().state, "doing");
    assert_eq!(newest(&s, &anna, "wish").await.unwrap().state, "held");
    assert_eq!(executes(&s.fake), 0, "{:?}", life_fake::hits(&s.fake));
}

// ---- the reschedule reply ----

const DENTIST: &str = "lmom_dentist";

/// A dentist appointment that clashes with a team call, made from the clinic's mail.
async fn clashing_dentist(s: &S) {
    let start = Utc::now() + Duration::hours(20);
    let appt = DENTIST;
    for (id, title, from, to) in [
        (appt, "Dentist", start, start + Duration::minutes(45)),
        ("lmom_call", "Team call", start + Duration::minutes(15), start + Duration::hours(1)),
    ] {
        sqlx::query(
            "INSERT INTO life_moments (id, space_id, kind, dedupe_key, title, starts_at, ends_at, tz, state, state_at, \
             playbook, playbook_version, created_at, updated_at) VALUES (?, ?, 'appointment', ?, ?, ?, ?, 'UTC', 'noticed', ?, 'appointment', 1, ?, ?)",
        )
        .bind(id)
        .bind(HOME)
        .bind(id)
        .bind(title)
        .bind(from)
        .bind(to)
        .bind(Utc::now())
        .bind(Utc::now())
        .bind(Utc::now())
        .execute(&s.pool)
        .await
        .unwrap();
    }
    // The clinic's mail made the Moment: From the front desk, Reply-To the bookings address
    sqlx::query(
        "INSERT INTO life_signals (id, space_id, source_id, source_ref, kind, strong_key, fields, source_label, parsed_by, observed_at, moment_id, created_at) \
         VALUES ('lsig_dentist', ?, ?, '<m1@clinic.example.com>', 'appointment', NULL, '{}', 'your email from the clinic', 'jsonld', ?, ?, ?)",
    )
    .bind(HOME)
    .bind(GMAIL)
    .bind(Utc::now())
    .bind(appt)
    .bind(Utc::now())
    .execute(&s.pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO life_facts (id, space_id, moment_id, key, value, signal_id, quote, uncertain, confirmed) \
         VALUES ('lfact_dentist', ?, ?, 'event.title', 'Dentist', 'lsig_dentist', 'Your dentist appointment', 0, 0)",
    )
    .bind(HOME)
    .bind(appt)
    .execute(&s.pool)
    .await
    .unwrap();
    let addrs = [
        ReplyAddr { addr: "desk@clinic.example.com".into(), via: "from".into(), new_to_you: false },
        ReplyAddr { addr: "booking@clinic.example.com".into(), via: "reply_to".into(), new_to_you: false },
    ];
    s.env.state.db.life_mail_thread_put(HOME, GMAIL, "lsig_dentist", "thr_1", Some("<m1@clinic.example.com>"), &addrs).await.unwrap();
}

#[tokio::test]
async fn reschedule_reply_goes_to_thread_reply_to() {
    let s = on().await;
    clashing_dentist(&s).await;
    let appt = DENTIST;
    prepared(&s, appt).await;
    let reschedule = step(&s, appt, "reschedule").await;
    assert_eq!(reschedule.state, "ready");
    let row = newest(&s, appt, "reschedule").await.expect("a reply draft");
    assert_eq!((row.state.as_str(), row.kind.as_str(), row.source_id.as_deref()), ("draft", "email.reply", Some(GMAIL)));
    let payload: Value = serde_json::from_str(&row.payload).unwrap();
    assert_eq!(payload["to"], json!(["booking@clinic.example.com"]), "{payload}");
    assert_eq!(payload["thread_id"], json!("thr_1"));
    assert_eq!(payload["in_reply_to"], json!("<m1@clinic.example.com>"));
    assert_eq!(payload["body"], json!("Could we move the appointment to another day?"));
    let recipients: Value = serde_json::from_str(&row.recipients).unwrap();
    assert_eq!(recipients, json!([{"addr": "booking@clinic.example.com", "origin": "thread", "new_to_you": false}]));
    let (st, v) = accept(&s, appt, &[]).await;
    assert_eq!((st, &v["code"]), (StatusCode::CONFLICT, &json!("tap_send")), "{v}");
    assert_eq!(executes(&s.fake), 0);
}

// ---- the card is prepared again (QA round 1: B1, F1) ----

#[tokio::test]
async fn dropped_step_ends_its_draft() {
    let s = on().await;
    clashing_dentist(&s).await;
    prepared(&s, DENTIST).await;
    let old = newest(&s, DENTIST, "reschedule").await.expect("a reply draft");
    assert_eq!(old.state, "draft");

    // The call goes away, so there is no clash and no reschedule step
    sqlx::query("DELETE FROM life_moments WHERE id = 'lmom_call'").execute(&s.pool).await.unwrap();
    change(&s, DENTIST).await;
    prepared(&s, DENTIST).await;
    let steps = s.env.state.db.life_steps(&home(), DENTIST).await.unwrap();
    assert!(steps.iter().all(|x| x.step_key != "reschedule"), "{steps:?}");
    let row = send_row(&s, &old.id).await;
    assert_eq!((row.state.as_str(), row.result.as_deref()), ("cancelled", Some("Not sent: there is nothing to send any more.")));

    let (st, v) = approve(&s, DENTIST, &old.id, &old.hash).await;
    assert_eq!(st, StatusCode::CONFLICT, "{v}");
    again_is_refused(&s, &old.id).await;
    let (st, v) = accept(&s, DENTIST, &[]).await;
    assert_eq!(st, StatusCode::OK, "nothing to send any more is a plain yes: {v}");
    assert_eq!(executes(&s.fake), 0);
}

#[tokio::test]
async fn removed_email_ends_the_draft() {
    let s = on().await;
    let (anna_id, anna) = person(&s, "Anna", Some("anna@example.com")).await;
    prepared(&s, &anna).await;
    let old = newest(&s, &anna, "wish").await.expect("a draft for the wish");

    set_email(&s, &anna_id, None).await;
    change(&s, &anna).await;
    prepared(&s, &anna).await;
    let row = send_row(&s, &old.id).await;
    assert_eq!((row.state.as_str(), row.result.as_deref()), ("cancelled", Some("Not sent: there is nothing to send any more.")));
    // The wish stays on the card, with the offer to add an email
    let wish = step(&s, &anna, "wish").await;
    let shown: Value = serde_json::from_str(wish.result.as_deref().unwrap()).unwrap();
    assert_eq!((wish.state.as_str(), &shown["offer"]["add_email"]["person_id"]), ("ready", &json!(anna_id)), "{shown}");

    let (st, v) = approve(&s, &anna, &old.id, &old.hash).await;
    assert_eq!(st, StatusCode::CONFLICT, "the removed address can't be sent to: {v}");
    again_is_refused(&s, &old.id).await;
    let (st, v) = accept(&s, &anna, &[]).await;
    assert_eq!(st, StatusCode::OK, "nothing to send any more is a plain yes: {v}");
    assert_eq!(executes(&s.fake), 0);
}

/// The old draft had already expired, so there is no live row to end: the step still says it has
/// nothing to send.
#[tokio::test]
async fn removed_email_after_the_draft_expired_is_a_plain_yes() {
    let s = on().await;
    let (anna_id, anna) = person(&s, "Anna", Some("anna@example.com")).await;
    prepared(&s, &anna).await;
    let old = newest(&s, &anna, "wish").await.expect("a draft for the wish");
    s.env.state.db.life_send_expire_drafts(Utc::now() + Duration::hours(25)).await.unwrap();
    assert_eq!(send_row(&s, &old.id).await.state, "expired");
    // Expired alone still waits: the person kept the wish and hasn't sent it
    let (st, v) = accept(&s, &anna, &[]).await;
    assert_eq!((st, &v["code"]), (StatusCode::CONFLICT, &json!("tap_send")), "{v}");

    set_email(&s, &anna_id, None).await;
    change(&s, &anna).await;
    prepared(&s, &anna).await;
    again_is_refused(&s, &old.id).await;
    let (st, v) = accept(&s, &anna, &[]).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(executes(&s.fake), 0);
}

/// The text couldn't be written this time: the older text isn't left behind to be sent. The next
/// pass that can write it makes a new draft, and the card waits for its Send again.
#[tokio::test]
async fn failed_text_ends_the_draft_until_the_next_one() {
    let s = on().await;
    let (_, anna) = person(&s, "Anna", Some("anna@example.com")).await;
    prepared(&s, &anna).await;
    let old = newest(&s, &anna, "wish").await.expect("a draft for the wish");
    change(&s, &anna).await;
    prepared_with(&s, &anna, deps_with(Arc::new(Offline))).await;
    assert_eq!(step(&s, &anna, "wish").await.state, "failed");
    assert_eq!(send_row(&s, &old.id).await.state, "cancelled");
    again_is_refused(&s, &old.id).await;

    change(&s, &anna).await;
    let out = runner::prepare_started(&s.env.state.db, &deps(), &home(), &anna, Utc::now(), Started::Person).await.unwrap();
    assert!(matches!(out, Prepared::Ready { .. }), "{out:?}");
    assert_eq!(step(&s, &anna, "wish").await.state, "ready");
    assert_eq!(send_states(&s).await, ["cancelled", "draft"]);
    let (st, v) = accept(&s, &anna, &[]).await;
    assert_eq!((st, &v["code"]), (StatusCode::CONFLICT, &json!("tap_send")), "{v}");
    assert_eq!(executes(&s.fake), 0);
}

#[tokio::test]
async fn again_refuses_a_left_out_step() {
    let s = on().await;
    let (_, anna) = person(&s, "Anna", Some("anna@example.com")).await;
    prepared(&s, &anna).await;
    let old = newest(&s, &anna, "wish").await.expect("a draft for the wish");
    // Left out while the card stays ready (the accept route would finish the Moment)
    s.env.state.db.life_leave_out(&home(), &anna, &[("wish", "ask")], Utc::now()).await.unwrap();
    assert_eq!(send_row(&s, &old.id).await.state, "cancelled");
    again_is_refused(&s, &old.id).await;
    assert_eq!(step(&s, &anna, "wish").await.state, "left_out");
    // Already left out, so the plain accept doesn't ask for it again
    let (st, v) = accept(&s, &anna, &[]).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(executes(&s.fake), 0);
}

#[tokio::test]
async fn changed_email_needs_a_new_tap() {
    let s = on().await;
    let (anna_id, anna) = person(&s, "Anna", Some("anna@example.com")).await;
    prepared(&s, &anna).await;
    let old = newest(&s, &anna, "wish").await.expect("a draft for the wish");
    set_email(&s, &anna_id, Some("new@example.com")).await;
    change(&s, &anna).await;
    prepared(&s, &anna).await;
    let new = newest(&s, &anna, "wish").await.unwrap();
    assert_ne!(new.id, old.id);
    let payload: Value = serde_json::from_str(&new.payload).unwrap();
    assert_eq!(payload["to"], json!(["new@example.com"]), "{payload}");
    // Neither the old draft nor the old text's hash works any more
    let (st, v) = approve(&s, &anna, &old.id, &old.hash).await;
    assert_eq!(st, StatusCode::CONFLICT, "{v}");
    let (st, v) = approve(&s, &anna, &new.id, &old.hash).await;
    assert_eq!((st, &v["code"]), (StatusCode::CONFLICT, &json!("changed")), "{v}");
    let (st, v) = accept(&s, &anna, &[]).await;
    assert_eq!((st, &v["code"]), (StatusCode::CONFLICT, &json!("tap_send")), "{v}");
    let (st, v) = approve(&s, &anna, &new.id, &new.hash).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(send_states(&s).await, ["cancelled", "held"]);
    assert_eq!(executes(&s.fake), 0);
}

#[tokio::test]
async fn preparing_again_never_holds_or_sends() {
    let s = on().await;
    let (_, anna) = person(&s, "Anna", Some("anna@example.com")).await;
    prepared(&s, &anna).await;
    for _ in 0..3 {
        change(&s, &anna).await;
        prepared(&s, &anna).await;
    }
    let (st, v) = accept(&s, &anna, &[]).await;
    assert_eq!((st, &v["code"]), (StatusCode::CONFLICT, &json!("tap_send")), "{v}");
    assert_eq!(send_states(&s).await, ["cancelled", "cancelled", "cancelled", "draft"]);
    assert_eq!(executes(&s.fake), 0);
}
