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
//! - The card says which send its line shows (`send_id`, the newest row), and Today keeps a card
//!   whose send hasn't ended in `sending`. An Undo of a send the card no longer offers makes no
//!   new draft (G1o's server half).
//! - A card whose send ended without going out stays open, so "Try again" works: it ends when the
//!   send goes out, with Done, with Never, or when the Moment is over (rev 7). `remember` on an
//!   edit keeps the one address the person typed as that person's email, or writes nothing.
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
use kwnt::db::life_sends::{Approve, Claim, LifeSendRow};
use kwnt::db::spaces::SpaceId;
use kwnt::life::composio as lc;
use kwnt::life::deps::{Ask, Deps, GenItem, GenShape, LifeReader, NotYet, ReadError, ReadOutput, ReadRequest, Started};
use kwnt::life::moments::Event;
use kwnt::life::playbook::validate;
use kwnt::life::runner::{self, AfterYes, Prepared};
use kwnt::life::send_worker;
use kwnt::mcp::composio::ComposioApi;
use kwnt::sandbox::credentials::CredentialStore;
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

// ---- the card carries its draft, and Today keeps it until its send ends (G1o, server half) ----

async fn get(s: &S, uri: &str) -> Value {
    let (st, v) = call(&s.env.app, "GET", uri, None).await;
    assert_eq!(st, StatusCode::OK, "{uri}: {v}");
    v
}

async fn today(s: &S) -> Value {
    get(s, "/api/life/today").await
}

async fn details(s: &S, moment: &str) -> Value {
    get(s, &format!("/api/life/moments/{moment}")).await
}

/// The Moment ids of one of Today's lists, in its order. A list that isn't there fails here.
fn ids(today: &Value, list: &str) -> Vec<String> {
    let rows = today[list].as_array().unwrap_or_else(|| panic!("Today has no {list:?} list: {today}"));
    rows.iter().map(|c| c["moment_id"].as_str().unwrap().to_string()).collect()
}

fn line(card: &Value, key: &str) -> Value {
    let lines = card["lines"].as_array().unwrap_or_else(|| panic!("no lines: {card}"));
    lines.iter().find(|l| l["step"] == key).cloned().unwrap_or_else(|| panic!("no line {key}: {card}"))
}

/// A person's prepared birthday card with a drafted wish: `(person id, Moment id, the draft)`.
async fn drafted(s: &S, name: &str) -> (String, String, LifeSendRow) {
    let (who, moment) = person(s, name, Some(&format!("{}@example.com", name.to_lowercase()))).await;
    prepared(s, &moment).await;
    let draft = newest(s, &moment, "wish").await.expect("a draft for the wish");
    assert_eq!(draft.state, "draft");
    (who, moment, draft)
}

/// The Send tap through the route, which also starts the steps after the yes.
async fn tapped(s: &S, moment: &str, draft: &LifeSendRow) {
    let (st, v) = approve(s, moment, &draft.id, &draft.hash).await;
    assert_eq!((st, &v["state"]), (StatusCode::OK, &json!("held")), "{v}");
}

/// The send tap is held, the card changes and is prepared again with nothing to send, all before
/// the steps after the yes reached the wish. The card is `ready` and its old send still `held`.
async fn held_but_no_longer_offered(s: &S) -> (String, LifeSendRow) {
    let (who, anna, draft) = drafted(s, "Anna").await;
    let (now, db) = (Utc::now(), &s.env.state.db);
    let out = db.life_send_approve(&home(), &draft.id, &draft.hash, version(s, &anna).await, now - Duration::hours(1), now).await.unwrap();
    assert!(matches!(out, Approve::Held { .. }), "{out:?}");
    db.life_apply(&home(), &anna, Event::FactChanged).await.unwrap().expect("a yes'd card takes a changed fact");
    set_email(s, &who, None).await;
    change(s, &anna).await;
    prepared(s, &anna).await;
    let wish = step(s, &anna, "wish").await;
    let result: Value = serde_json::from_str(wish.result.as_deref().unwrap()).unwrap();
    assert_eq!((wish.state.as_str(), &result["nothing_to_send"]), ("ready", &json!(true)), "{result}");
    assert_eq!(send_states(s).await, ["held"]);
    (anna, draft)
}

#[tokio::test]
async fn ready_card_carries_its_draft() {
    let s = on().await;
    let (_, anna, draft) = drafted(&s, "Anna").await;
    let v = today(&s).await;
    assert_eq!(ids(&v, "ready"), [anna.as_str()]);
    assert_eq!(line(&v["ready"][0], "wish")["send_id"], json!(draft.id), "{v}");
    assert_eq!(line(&details(&s, &anna).await, "wish")["send_id"], json!(draft.id));
    // That id is all the screen needs to read the draft
    let id = line(&v["ready"][0], "wish")["send_id"].as_str().unwrap().to_string();
    let shown = get(&s, &format!("/api/life/sends/{id}")).await;
    assert_eq!((&shown["state"], &shown["hash"]), (&json!("draft"), &json!(draft.hash)), "{shown}");
    // Only the send step's line has one
    for l in v["ready"][0]["lines"].as_array().unwrap().iter().filter(|l| l["step"] != "wish") {
        assert!(l.get("send_id").is_none(), "{l}");
    }

    // Prepared again: the new draft's id, though the older row is still there
    change(&s, &anna).await;
    prepared(&s, &anna).await;
    let new = newest(&s, &anna, "wish").await.unwrap();
    assert_ne!(new.id, draft.id);
    assert_eq!(line(&details(&s, &anna).await, "wish")["send_id"], json!(new.id));
}

#[tokio::test]
async fn approved_card_stays_in_today_as_sending() {
    let s = on().await;
    let (_, anna, draft) = drafted(&s, "Anna").await;
    let v = today(&s).await;
    assert_eq!((&v["hello"]["ready"], ids(&v, "ready"), ids(&v, "coming")), (&json!(1), vec![anna.clone()], vec![anna.clone()]), "{v}");
    assert_eq!(ids(&v, "sending"), Vec::<String>::new(), "a draft that wasn't tapped isn't being sent");

    tapped(&s, &anna, &draft).await;
    let v = today(&s).await;
    assert_eq!((&v["hello"]["ready"], ids(&v, "ready")), (&json!(0), vec![]), "{v}");
    assert_eq!(ids(&v, "sending"), [anna.as_str()]);
    let card = &v["sending"][0];
    assert_eq!((&card["state"], &line(card, "wish")["send_id"]), (&json!("doing"), &json!(draft.id)), "{card}");
    assert_eq!(ids(&v, "coming"), Vec::<String>::new(), "a card stands in one of the two, not both");
    assert_eq!(executes(&s.fake), 0);
}

#[tokio::test]
async fn sending_shows_the_newest_change_first() {
    let s = on().await;
    let (_, anna, first) = drafted(&s, "Anna").await;
    let (_, ben, second) = drafted(&s, "Ben").await;
    tapped(&s, &anna, &first).await;
    tapped(&s, &ben, &second).await;
    assert_eq!(ids(&today(&s).await, "sending"), [ben.clone(), anna.clone()]);
    sqlx::query("UPDATE life_moments SET updated_at = ? WHERE id = ?").bind(Utc::now() + Duration::minutes(1)).bind(&anna).execute(&s.pool).await.unwrap();
    assert_eq!(ids(&today(&s).await, "sending"), [anna, ben]);
}

#[tokio::test]
async fn undo_gives_the_card_its_new_draft() {
    let s = on().await;
    let (_, anna, draft) = drafted(&s, "Anna").await;
    tapped(&s, &anna, &draft).await;
    let (st, v) = call(&s.env.app, "POST", &format!("/api/life/sends/{}/undo", draft.id), None).await;
    assert_eq!((st, &v["state"]), (StatusCode::OK, &json!("cancelled")), "{v}");
    let new = v["draft_id"].as_str().expect("the new draft's id").to_string();
    assert_ne!(new, draft.id);
    let v = today(&s).await;
    assert_eq!(ids(&v, "sending"), [anna.as_str()], "the new draft still waits for its tap: {v}");
    assert_eq!(line(&v["sending"][0], "wish")["send_id"], json!(new), "{v}");
    assert_eq!(get(&s, &format!("/api/life/sends/{new}")).await["state"], "draft");
}

#[tokio::test]
async fn sent_card_leaves_both_lists() {
    let s = on().await;
    let (_, anna, draft) = drafted(&s, "Anna").await;
    tapped(&s, &anna, &draft).await;
    for state in ["sending", "sent"] {
        assert_eq!(ids(&today(&s).await, "sending"), [anna.as_str()], "until it is sent");
        sqlx::query("UPDATE life_sends SET state = ? WHERE id = ?").bind(state).bind(&draft.id).execute(&s.pool).await.unwrap();
    }
    let v = today(&s).await;
    assert_eq!((ids(&v, "ready"), ids(&v, "sending")), (vec![], vec![]), "{v}");
    assert_eq!(ids(&v, "coming"), [anna.as_str()], "back in Coming up, as before");
    assert!(line(&details(&s, &anna).await, "wish").get("send_id").is_none(), "what went out has a receipt, not a Send");
}

/// `send_id` goes away with the offer to send. The rows are moved by hand, so the draft is still
/// live under each card: only the card's own state hides it.
#[tokio::test]
async fn card_that_offers_no_send_has_no_send_id() {
    let s = on().await;
    let (_, anna, draft) = drafted(&s, "Anna").await;
    assert_eq!(line(&details(&s, &anna).await, "wish")["send_id"], json!(draft.id));
    for state in ["done", "gone", "never", "snoozed"] {
        sqlx::query("UPDATE life_moments SET state = ? WHERE id = ?").bind(state).bind(&anna).execute(&s.pool).await.unwrap();
        let card = details(&s, &anna).await;
        assert_eq!(card["state"], state, "{card}");
        assert!(line(&card, "wish").get("send_id").is_none(), "{state}: {card}");
        assert_eq!(ids(&today(&s).await, "sending"), Vec::<String>::new(), "{state}");
    }
    assert_eq!(send_row(&s, &draft.id).await.state, "draft");

    // Left out
    let (_, ben, _) = drafted(&s, "Ben").await;
    s.env.state.db.life_leave_out(&home(), &ben, &[("wish", "ask")], Utc::now()).await.unwrap();
    assert!(line(&details(&s, &ben).await, "wish").get("send_id").is_none());
    // Nothing to send any more, though an older row is there
    let (cleo_id, cleo, _) = drafted(&s, "Cleo").await;
    set_email(&s, &cleo_id, None).await;
    change(&s, &cleo).await;
    prepared(&s, &cleo).await;
    assert!(newest(&s, &cleo, "wish").await.is_some());
    assert!(line(&details(&s, &cleo).await, "wish").get("send_id").is_none());
}

#[tokio::test]
async fn sending_stays_in_its_space_and_shows_no_address() {
    let s = on().await;
    let (st, v) = call(&s.env.app, "POST", "/api/spaces", Some(json!({"name": "Work"}))).await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    let work = v["id"].as_str().unwrap().to_string();
    let (st, v) = call(&s.env.app, "PUT", &format!("/api/spaces/{work}/life"), Some(json!({"on": true}))).await;
    assert_eq!(st, StatusCode::OK, "{v}");

    let (_, anna, draft) = drafted(&s, "Anna").await;
    // A newer row for the same Moment and step, but another space's
    sqlx::query(
        "INSERT INTO life_sends (id, space_id, moment_id, step_key, kind, source_id, payload, hash, recipients, state, expires_at, created_at, updated_at) \
         SELECT 'lsend_work', ?, moment_id, step_key, kind, source_id, payload, hash, recipients, 'cancelled', expires_at, ?, ? FROM life_sends WHERE id = ?",
    )
    .bind(&work)
    .bind(Utc::now() + Duration::minutes(1))
    .bind(Utc::now())
    .bind(&draft.id)
    .execute(&s.pool)
    .await
    .unwrap();
    let ready = today(&s).await["ready"][0].clone();
    assert_eq!(line(&ready, "wish")["send_id"], json!(draft.id), "{ready}");
    tapped(&s, &anna, &draft).await;
    let v = today(&s).await;
    assert_eq!(ids(&v, "sending"), [anna.as_str()]);
    assert_eq!(line(&v["sending"][0], "wish")["send_id"], json!(draft.id), "{v}");
    for card in [&ready, &v["sending"][0]] {
        assert!(!card.to_string().contains("example.com"), "no address on the card: {card}");
    }
    let other = get(&s, &format!("/api/life/today?space={work}")).await;
    for list in ["ready", "sending", "coming"] {
        assert_eq!(ids(&other, list), Vec::<String>::new(), "{other}");
    }
}

/// Undo of a send whose step has nothing to send now: it doesn't go out, and its old address and
/// text don't come back as a draft (F7).
#[tokio::test]
async fn undo_brings_no_draft_back_when_the_step_offers_none() {
    let s = on().await;
    let (anna, draft) = held_but_no_longer_offered(&s).await;
    let (st, v) = call(&s.env.app, "POST", &format!("/api/life/sends/{}/undo", draft.id), None).await;
    assert_eq!((st, &v), (StatusCode::OK, &json!({"state": "cancelled", "draft_id": null})));
    assert_eq!(send_states(&s).await, ["cancelled"]);
    assert_eq!(s.env.state.db.life_moment(&home(), &anna).await.unwrap().unwrap().state, "ready", "the card still waits for its yes");
    let (st, v) = accept(&s, &anna, &[]).await;
    assert_eq!(st, StatusCode::OK, "nothing to send is a plain yes: {v}");
    assert_eq!(executes(&s.fake), 0);
}

/// The same when the worker finds the card changed.
#[tokio::test]
async fn changed_card_brings_no_draft_back_when_the_step_offers_none() {
    let s = on().await;
    let (_, draft) = held_but_no_longer_offered(&s).await;
    let out = s.env.state.db.life_send_claim(HOME, &draft.id, Utc::now() + Duration::seconds(11)).await.unwrap();
    assert!(matches!(out, Claim::Cancelled { .. }), "{out:?}");
    assert_eq!(send_states(&s).await, ["cancelled"]);
    assert_eq!(executes(&s.fake), 0);
}

/// The plain yes came before that Undo, so the card is already `doing` and waits for the send.
/// With no draft left to tap, the Undo is what finishes it.
#[tokio::test]
async fn undo_with_no_draft_finishes_a_card_that_waited_for_it() {
    let s = on().await;
    let (anna, draft) = held_but_no_longer_offered(&s).await;
    let (st, v) = accept(&s, &anna, &[]).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!((v["state"].as_str(), step(&s, &anna, "wish").await.state.as_str()), (Some("doing"), "doing"), "{v}");
    let (st, v) = call(&s.env.app, "POST", &format!("/api/life/sends/{}/undo", draft.id), None).await;
    assert_eq!((st, &v), (StatusCode::OK, &json!({"state": "cancelled", "draft_id": null})));
    assert_eq!(send_states(&s).await, ["cancelled"]);
    assert_eq!(s.env.state.db.life_moment(&home(), &anna).await.unwrap().unwrap().state, "done");
    assert_eq!(executes(&s.fake), 0);
}

/// A wish with no email has no `life_sends` row: its line is exactly what it was before.
#[tokio::test]
async fn line_without_a_send_is_unchanged() {
    let s = on().await;
    let (_, ben) = person(&s, "Ben", None).await;
    prepared(&s, &ben).await;
    let card = details(&s, &ben).await;
    assert_eq!(
        line(&card, "wish"),
        json!({
            "step": "wish", "state": "ready", "mode": "ask", "draft": true, "text": "Birthday message",
            "parts": ["Birthday message", {"pill": "asks you first", "tone": "ask"}], "facts": [], "line_icon": "mail",
            "block": {"kind": "draft", "text": "Happy birthday! Have a lovely day.", "sent": false},
        })
    );
    assert!(!card.to_string().contains("send_id"), "{card}");
}

// ---- a send that didn't go out keeps the card open (rev 7) ----

/// [`on`] with Life's own Composio key, so the worker really calls the fake.
async fn sending_on() -> S {
    let s = on().await;
    s.env.state.db.set_setting(lc::INSTALL_SETTING, "0a1b2c3d").await.unwrap();
    let store: &dyn CredentialStore = s.env.state.credentials.as_ref();
    store.save(kwnt::life::VAULT_OWNER, lc::KEY_ORIGIN, lc::KEY_NAME, "ak_LifeOwnProjectKey0123456789").await.unwrap();
    s
}

/// One beat of the worker, once a hold that starts now is due.
async fn worker_sends(s: &S) {
    send_worker::tick(&s.env.state, Utc::now() + Duration::seconds(11), std::time::Duration::from_secs(5)).await;
}

/// What Gmail answers the next sends.
fn gmail_answers(s: &S, status: u16) {
    let body = json!({"error": {"message": "Invalid To header"}, "successful": false});
    s.fake.lock().unwrap().direct.insert("GMAIL_SEND_EMAIL".into(), (status, body));
}

async fn state_of(s: &S, moment: &str) -> String {
    s.env.state.db.life_moment(&home(), moment).await.unwrap().unwrap().state
}

/// A card whose send was refused with a 4xx: `(person id, Moment id, the failed send)`.
async fn refused_send(s: &S, name: &str) -> (String, String, LifeSendRow) {
    let (who, moment, draft) = drafted(s, name).await;
    tapped(s, &moment, &draft).await;
    gmail_answers(s, 400);
    worker_sends(s).await;
    let row = send_row(s, &draft.id).await;
    assert_eq!(row.state, "failed");
    s.fake.lock().unwrap().direct.clear();
    (who, moment, row)
}

/// The card with the ended send `old` is still open, and Try again, Send and the worker send it
/// exactly once.
async fn try_again_sends_once(s: &S, moment: &str, old: &LifeSendRow) {
    assert_eq!(state_of(s, moment).await, "doing", "a send that didn't go out isn't done");
    let v = today(s).await;
    assert_eq!(ids(&v, "sending"), [moment], "{v}");
    assert_eq!(line(&v["sending"][0], "wish")["send_id"], json!(old.id), "{v}");

    s.fake.lock().unwrap().direct.clear();
    let before = executes(&s.fake);
    worker_sends(s).await;
    assert_eq!(executes(&s.fake), before, "nothing goes out again without a tap");

    let (st, v) = call(&s.env.app, "POST", &format!("/api/life/sends/{}/again", old.id), None).await;
    assert_eq!((st, &v["state"]), (StatusCode::OK, &json!("draft")), "{v}");
    let new = v["draft_id"].as_str().unwrap().to_string();
    assert_ne!(new, old.id);
    assert_eq!(step(s, moment, "wish").await.state, "ready");
    worker_sends(s).await;
    assert_eq!(executes(&s.fake), before, "a new draft waits for its own tap");

    let draft = send_row(s, &new).await;
    tapped(s, moment, &draft).await;
    worker_sends(s).await;
    worker_sends(s).await;
    assert_eq!(executes(&s.fake), before + 1, "one tap, one send");
    assert_eq!((send_row(s, &new).await.state.as_str(), send_row(s, &old.id).await.state), ("sent", old.state.clone()));
    assert_eq!(state_of(s, moment).await, "done");
}

#[tokio::test]
async fn refused_send_can_be_tried_again() {
    let s = sending_on().await;
    let (_, anna, old) = refused_send(&s, "Anna").await;
    try_again_sends_once(&s, &anna, &old).await;
}

#[tokio::test]
async fn unknown_send_can_be_tried_again() {
    let s = sending_on().await;
    let (_, anna, draft) = drafted(&s, "Anna").await;
    tapped(&s, &anna, &draft).await;
    gmail_answers(&s, 502);
    worker_sends(&s).await;
    let old = send_row(&s, &draft.id).await;
    assert_eq!(old.state, "unknown");
    try_again_sends_once(&s, &anna, &old).await;
}

#[tokio::test]
async fn stale_hold_can_be_tried_again() {
    let s = sending_on().await;
    let (_, anna, draft) = drafted(&s, "Anna").await;
    tapped(&s, &anna, &draft).await;
    let send_at = send_row(&s, &draft.id).await.send_at.unwrap();
    send_worker::tick(&s.env.state, send_at + Duration::seconds(61), std::time::Duration::from_secs(5)).await;
    let old = send_row(&s, &draft.id).await;
    assert_eq!((old.state.as_str(), executes(&s.fake)), ("expired", 0));
    try_again_sends_once(&s, &anna, &old).await;
}

#[tokio::test]
async fn draft_that_expired_after_an_undo_can_be_tried_again() {
    let s = sending_on().await;
    let (_, anna, draft) = drafted(&s, "Anna").await;
    tapped(&s, &anna, &draft).await;
    let (st, v) = call(&s.env.app, "POST", &format!("/api/life/sends/{}/undo", draft.id), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let new = v["draft_id"].as_str().unwrap().to_string();
    send_worker::sweep_drafts(&s.env.state, Utc::now() + Duration::hours(25)).await;
    let old = send_row(&s, &new).await;
    assert_eq!((old.state.as_str(), executes(&s.fake)), ("expired", 0));
    try_again_sends_once(&s, &anna, &old).await;
}

#[tokio::test]
async fn done_closes_a_card_whose_send_failed() {
    let s = sending_on().await;
    let (_, anna, old) = refused_send(&s, "Anna").await;
    assert_eq!(state_of(&s, &anna).await, "doing");
    // The second press answers the same card
    for press in 1..=2 {
        let (st, v) = call(&s.env.app, "POST", &format!("/api/life/moments/{anna}/done"), None).await;
        assert_eq!((st, &v["state"]), (StatusCode::OK, &json!("done")), "press {press}: {v}");
    }
    assert_eq!(state_of(&s, &anna).await, "done");
    assert_eq!(ids(&today(&s).await, "sending"), Vec::<String>::new());
    again_is_refused(&s, &old.id).await;
}

/// Done stops a send that is still held, and a card kwant is still preparing, or that is closed
/// another way, can't take it.
#[tokio::test]
async fn done_stops_a_held_send_and_refuses_other_cards() {
    let s = sending_on().await;
    let (_, anna, draft) = drafted(&s, "Anna").await;
    let (_, ben, _) = drafted(&s, "Ben").await;
    tapped(&s, &anna, &draft).await;
    let (st, v) = call(&s.env.app, "POST", &format!("/api/life/moments/{anna}/done"), None).await;
    assert_eq!((st, &v["state"]), (StatusCode::OK, &json!("done")), "{v}");
    assert_eq!(send_row(&s, &draft.id).await.state, "cancelled");
    worker_sends(&s).await;
    assert_eq!(executes(&s.fake), 0);

    for state in ["preparing", "never", "gone"] {
        sqlx::query("UPDATE life_moments SET state = ? WHERE id = ?").bind(state).bind(&ben).execute(&s.pool).await.unwrap();
        let (st, v) = call(&s.env.app, "POST", &format!("/api/life/moments/{ben}/done"), None).await;
        assert_eq!((st, &v["code"]), (StatusCode::CONFLICT, &json!("state")), "{state}: {v}");
        assert_eq!(state_of(&s, &ben).await, state);
    }
    let (st, v) = call(&s.env.app, "POST", "/api/life/moments/lmom_nobody/done", None).await;
    assert_eq!((st, &v["code"]), (StatusCode::NOT_FOUND, &json!("not_found")), "{v}");
}

#[tokio::test]
async fn never_closes_a_card_whose_send_failed() {
    let s = sending_on().await;
    let (_, anna, old) = refused_send(&s, "Anna").await;
    assert_eq!(state_of(&s, &anna).await, "doing");
    let (st, v) = call(&s.env.app, "POST", &format!("/api/life/moments/{anna}/not-now"), Some(json!({"until": "never_kind"}))).await;
    assert_eq!((st, &v["state"]), (StatusCode::OK, &json!("never")), "{v}");
    assert_eq!(ids(&today(&s).await, "sending"), Vec::<String>::new());
    again_is_refused(&s, &old.id).await;
}

#[tokio::test]
async fn the_end_closes_a_card_whose_send_failed() {
    let s = sending_on().await;
    let now = Utc::now();
    let (_, anna, first) = drafted(&s, "Anna").await;
    let (_, ben, second) = drafted(&s, "Ben").await;
    gmail_answers(&s, 400);
    tapped(&s, &anna, &first).await;
    tapped(&s, &ben, &second).await;
    worker_sends(&s).await;
    // With an end, and without one (a birthday is over a day after its start)
    for (moment, old, not_yet, over) in [
        (&anna, &first, (now - Duration::hours(3), Some(now + Duration::hours(1))), (now - Duration::hours(3), Some(now - Duration::minutes(1)))),
        (&ben, &second, (now - Duration::hours(23), None), (now - Duration::hours(25), None)),
    ] {
        assert_eq!(send_row(&s, &old.id).await.state, "failed");
        for ((starts, ends), want) in [(not_yet, "doing"), (over, "gone")] {
            sqlx::query("UPDATE life_moments SET starts_at = ?, ends_at = ? WHERE id = ?")
                .bind(starts)
                .bind(ends)
                .bind(moment)
                .execute(&s.pool)
                .await
                .unwrap();
            send_worker::sweep_drafts(&s.env.state, now).await;
            assert_eq!(state_of(&s, moment).await, want, "starts {starts}, ends {ends:?}");
        }
        again_is_refused(&s, &old.id).await;
    }
}

/// The sweep ends only cards that wait for Try again: a live draft, a card that waits for its
/// yes and one that went out are left alone, though the Moment is over.
#[tokio::test]
async fn the_end_leaves_other_cards_alone() {
    let s = sending_on().await;
    let (_, ready, _) = drafted(&s, "Ready").await;
    let (_, held, waiting) = drafted(&s, "Held").await;
    let (_, sent, draft) = drafted(&s, "Sent").await;
    tapped(&s, &held, &waiting).await;
    tapped(&s, &sent, &draft).await;
    sqlx::query("UPDATE life_sends SET state = 'sending' WHERE id = ?").bind(&draft.id).execute(&s.pool).await.unwrap();
    sqlx::query("UPDATE life_sends SET state = 'sent' WHERE id = ?").bind(&draft.id).execute(&s.pool).await.unwrap();
    sqlx::query("UPDATE life_moments SET starts_at = ?, ends_at = NULL").bind(Utc::now() - Duration::days(3)).execute(&s.pool).await.unwrap();
    send_worker::sweep_drafts(&s.env.state, Utc::now()).await;
    for (moment, want) in [(&ready, "ready"), (&held, "doing"), (&sent, "doing")] {
        assert_eq!(state_of(&s, moment).await, want);
    }
}

/// No playbook has two send steps today, so the second one is written by hand.
#[tokio::test]
async fn card_waits_for_the_failed_one_of_two_sends() {
    let s = sending_on().await;
    let (_, anna, draft) = drafted(&s, "Anna").await;
    sqlx::query(
        "INSERT INTO life_steps (id, space_id, moment_id, step_key, mode, state, error, updated_at) VALUES ('lstep_extra', ?, ?, 'extra', 'ask', 'failed', 'Not sent.', ?)",
    )
    .bind(HOME)
    .bind(&anna)
    .bind(Utc::now())
    .execute(&s.pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO life_sends (id, space_id, moment_id, step_key, kind, source_id, payload, hash, recipients, state, expires_at, created_at, updated_at) \
         SELECT 'lsend_extra', space_id, moment_id, 'extra', kind, source_id, payload, hash, recipients, 'failed', expires_at, created_at, updated_at \
         FROM life_sends WHERE id = ?",
    )
    .bind(&draft.id)
    .execute(&s.pool)
    .await
    .unwrap();
    tapped(&s, &anna, &draft).await;
    worker_sends(&s).await;
    assert_eq!((send_row(&s, &draft.id).await.state.as_str(), executes(&s.fake)), ("sent", 1));
    assert_eq!(state_of(&s, &anna).await, "doing", "one of the two didn't go out");
    let (st, v) = call(&s.env.app, "POST", "/api/life/sends/lsend_extra/again", None).await;
    assert_eq!((st, &v["state"]), (StatusCode::OK, &json!("draft")), "{v}");
}

#[tokio::test]
async fn send_that_went_out_ends_the_card() {
    let s = sending_on().await;
    let (_, anna, draft) = drafted(&s, "Anna").await;
    tapped(&s, &anna, &draft).await;
    worker_sends(&s).await;
    assert_eq!((send_row(&s, &draft.id).await.state.as_str(), executes(&s.fake)), ("sent", 1));
    assert_eq!(state_of(&s, &anna).await, "done");
    let (st, v) = call(&s.env.app, "POST", &format!("/api/life/sends/{}/again", draft.id), None).await;
    assert_eq!(st, StatusCode::CONFLICT, "{v}");
}

// ---- `remember`: the typed address becomes the person's email ----

async fn edit(s: &S, id: &str, body: Value) -> (StatusCode, Value) {
    call(&s.env.app, "PATCH", &format!("/api/life/sends/{id}"), Some(body)).await
}

async fn email_of(s: &S, person: &str) -> Option<String> {
    sqlx::query_scalar("SELECT email FROM life_people WHERE id = ?").bind(person).fetch_one(&s.pool).await.unwrap()
}

/// The edit is 422 `remember`, and the draft is exactly what it was.
async fn remember_is_refused(s: &S, id: &str, body: Value) {
    let before = send_row(s, id).await;
    let (st, v) = edit(s, id, body).await;
    assert_eq!((st, &v["code"]), (StatusCode::UNPROCESSABLE_ENTITY, &json!("remember")), "{v}");
    let after = send_row(s, id).await;
    assert_eq!((&after.payload, &after.hash, &after.recipients), (&before.payload, &before.hash, &before.recipients));
    assert_eq!((after.expires_at, after.updated_at), (before.expires_at, before.updated_at));
}

#[tokio::test]
async fn remember_keeps_the_typed_address_for_the_person() {
    let s = on().await;
    let (who, anna, draft) = drafted(&s, "Anna").await;
    assert_eq!(get(&s, &format!("/api/life/sends/{}", draft.id)).await["remember_for"], json!("Anna"));
    // The canonical address is kept, not the typed bytes
    let (st, v) = edit(&s, &draft.id, json!({"to": ["Anna.New@Example.com"], "remember": true})).await;
    assert_eq!((st, &v["to"]), (StatusCode::OK, &json!(["anna.new@example.com"])), "{v}");
    assert_eq!(email_of(&s, &who).await.as_deref(), Some("anna.new@example.com"));
    // The next wish goes to it
    change(&s, &anna).await;
    prepared(&s, &anna).await;
    let next = newest(&s, &anna, "wish").await.unwrap();
    assert_ne!(next.id, draft.id);
    let payload: Value = serde_json::from_str(&next.payload).unwrap();
    assert_eq!(payload["to"], json!(["anna.new@example.com"]));
}

#[tokio::test]
async fn edit_without_remember_changes_only_the_draft() {
    let s = on().await;
    let (who, _, draft) = drafted(&s, "Anna").await;
    let (st, v) = edit(&s, &draft.id, json!({"to": ["once@example.com"]})).await;
    assert_eq!((st, &v["to"]), (StatusCode::OK, &json!(["once@example.com"])), "{v}");
    assert_eq!(email_of(&s, &who).await.as_deref(), Some("anna@example.com"));
}

#[tokio::test]
async fn remember_false_changes_only_the_draft() {
    let s = on().await;
    let (who, _, draft) = drafted(&s, "Anna").await;
    let (st, v) = edit(&s, &draft.id, json!({"to": ["once@example.com"], "remember": false})).await;
    assert_eq!((st, &v["to"]), (StatusCode::OK, &json!(["once@example.com"])), "{v}");
    assert_eq!(email_of(&s, &who).await.as_deref(), Some("anna@example.com"));
}

#[tokio::test]
async fn remember_needs_exactly_one_typed_address() {
    let s = on().await;
    let (who, _, draft) = drafted(&s, "Anna").await;
    for body in [
        json!({"to": ["one@example.com", "two@example.com"], "remember": true}),
        json!({"to": ["anna@example.com"], "remember": true}),
        json!({"to": ["anna@example.com", "one@example.com"], "remember": true}),
        json!({"subject": "Hello", "remember": true}),
    ] {
        remember_is_refused(&s, &draft.id, body).await;
        assert_eq!(email_of(&s, &who).await.as_deref(), Some("anna@example.com"));
    }
}

#[tokio::test]
async fn remember_needs_a_person() {
    let s = on().await;
    clashing_dentist(&s).await;
    prepared(&s, DENTIST).await;
    let draft = newest(&s, DENTIST, "reschedule").await.expect("a reply draft");
    let shown = get(&s, &format!("/api/life/sends/{}", draft.id)).await;
    assert!(shown.get("remember_for").is_none(), "{shown}");
    remember_is_refused(&s, &draft.id, json!({"to": ["me@example.com"], "remember": true})).await;
}

/// Even a signal that names another space's person doesn't reach them.
#[tokio::test]
async fn remember_never_touches_a_person_of_another_space() {
    let s = on().await;
    let (st, v) = call(&s.env.app, "POST", "/api/spaces", Some(json!({"name": "Work"}))).await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    let work = v["id"].as_str().unwrap().to_string();
    clashing_dentist(&s).await;
    prepared(&s, DENTIST).await;
    let draft = newest(&s, DENTIST, "reschedule").await.expect("a reply draft");
    sqlx::query("INSERT INTO life_people (id, space_id, name, email, origin, created_at, updated_at) VALUES ('lpp_work', ?, 'Mia', 'mia@example.com', 'person', ?, ?)")
        .bind(&work)
        .bind(Utc::now())
        .bind(Utc::now())
        .execute(&s.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE life_signals SET strong_key = 'people:lpp_work#2027' WHERE id = 'lsig_dentist'").execute(&s.pool).await.unwrap();
    let shown = get(&s, &format!("/api/life/sends/{}", draft.id)).await;
    assert!(shown.get("remember_for").is_none(), "{shown}");
    remember_is_refused(&s, &draft.id, json!({"to": ["new@example.com"], "remember": true})).await;
    assert_eq!(email_of(&s, "lpp_work").await.as_deref(), Some("mia@example.com"));
}
