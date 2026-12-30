//! kwant Life sources (S4, spec §2 and the Lin review's R4): a calendar link is fetched only from
//! the public internet, a booking mail whose DMARC failed gives only uncertain facts, and a
//! newsletter or a personal mail never reaches the reader. No network and no real model: the
//! reader is a stub that counts its calls.

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use chrono::{DateTime, TimeZone, Utc};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{life_sources::LifeSourceRow, spaces::SpaceId, Database},
    documents::reader::{CallError, Page, Reply},
    life::{
        reader::{reader_with, LifeReader, ModelCall, Started},
        sources::{self, fetch, mail, mail::Way},
    },
    router::LayaRouter,
    sandbox::credentials::CredentialStore,
    server::{create_router, AppState},
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use tempfile::{tempdir, TempDir};
use tower::ServiceExt;

const TAP_JSONLD: &str = include_str!("fixtures/life/inbox/02-flytap-jsonld.eml");
const BOOKING_PLAIN: &str = include_str!("fixtures/life/inbox/03-booking-plain.eml");
const NEWSLETTER: &str = include_str!("fixtures/life/inbox/04-newsletter.eml");
const PERSONAL: &str = include_str!("fixtures/life/inbox/05-personal.eml");

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 14, 12, 0, 0).unwrap()
}

struct Env {
    state: AppState,
    app: Router,
    _tmp: TempDir,
}

async fn env() -> Env {
    let tmp = tempdir().unwrap();
    let data = tmp.path().join("data");
    let db = Database::init(&data).await.unwrap();
    let config = Config { data_dir: data.clone(), browser_cdp_url: Some("http://127.0.0.1:9".into()), ..Config::default() };
    let state = AppState::new(config.clone(), db, ToolRunner::new(data.join("workspace")), PermissionBroker::new(), LayaRouter::new(config.laya_url.clone()));
    state.spend.set(Some(now()));
    let app = create_router(state.clone());
    Env { state, app, _tmp: tmp }
}

async fn call(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(uri)
                .header("content-type", "application/json")
                .body(body.map(|v| Body::from(v.to_string())).unwrap_or_else(Body::empty))
                .unwrap(),
        )
        .await
        .unwrap();
    let s = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (s, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

/// A mailbox source row, as `sources::add` writes it (no IMAP server is reached in these tests).
async fn mailbox(state: &AppState) -> String {
    let row = LifeSourceRow {
        id: "lsrc_test_mailbox".into(),
        space_id: SpaceId::default_space().as_str().to_string(),
        kind: "mailbox".into(),
        label: "ana@mail.example · mail".into(),
        config: "{}".into(),
        enabled: true,
        etag: None,
        last_sync_at: None,
        last_status: None,
        last_error: None,
        created_at: now(),
    };
    state.db.life_source_add(&row).await.unwrap();
    row.id
}

/// A Authentication-Results header from the mailbox's own server, on top of a fixture.
fn with_dmarc(eml: &str, result: &str, domain: &str) -> Vec<u8> {
    format!("Authentication-Results: mx.google.com;\n       dmarc={result} (p=REJECT) header.from={domain}\n{eml}").into_bytes()
}

fn trusted() -> Vec<String> {
    vec!["mx.google.com".to_string()]
}

// ---- A model call that counts ----

struct StubCall {
    answer: String,
    sent: Mutex<Vec<String>>,
}

impl StubCall {
    fn new(answer: impl Into<String>) -> Arc<Self> {
        Arc::new(Self { answer: answer.into(), sent: Mutex::default() })
    }
    fn calls(&self) -> usize {
        self.sent.lock().unwrap().len()
    }
}

#[async_trait::async_trait]
impl ModelCall for StubCall {
    async fn call(&self, _system: &str, prompt: &str, _pages: &[Page]) -> Result<Reply, CallError> {
        self.sent.lock().unwrap().push(prompt.to_string());
        Ok(Reply { text: self.answer.clone(), usage: Default::default(), cost_usd: None, ai_state: None, model: "stub".into() })
    }
}

/// The reader's answer for the TP 1234 text: every quote is in the mail.
fn flight_answer() -> String {
    json!({"signals": [{"kind": "flight", "fields": {
        "from": {"value": "Lisbon", "quote": "from Lisbon"},
        "to": {"value": "Berlin", "quote": "to Berlin"},
        "depart_at": {"value": "2027-01-10T09:30", "quote": "departs on 2027-01-10 at 09:30"},
        "booking_ref": {"value": "QX7PLM", "quote": "Booking reference QX7PLM"},
    }}]})
    .to_string()
}

fn stub_reader(e: &Env) -> (Arc<StubCall>, Arc<dyn LifeReader>) {
    let stub = StubCall::new(flight_answer());
    let reader = reader_with(&e.state, stub.clone());
    (stub, reader)
}

async fn facts_of(e: &Env, out: &mail::MailOutcome) -> Vec<kwnt::db::life::LifeFact> {
    let moment = out.ingested.first().and_then(|i| i.moment_id.clone()).expect("a Moment");
    e.state.db.life_facts(&SpaceId::default_space(), &moment).await.unwrap()
}

// ---- 1. A loopback calendar link is refused ----

#[tokio::test]
async fn a_loopback_calendar_link_is_refused_before_anything_is_saved() {
    let e = env().await;
    // Every bot asks before commands, so the password store takes a link without a question
    e.state.db.set_space_approvals(&SpaceId::default_space(), "ask").await.unwrap();
    for url in [
        "https://127.0.0.1/x.ics",
        "webcal://127.0.0.1:8799/x.ics",
        "https://localhost/calendar.ics",
        "https://[::1]/x.ics",
        "https://10.0.0.5/x.ics",
        "https://169.254.169.254/latest/meta-data.ics",
        "http://127.0.0.1:8799/x",
    ] {
        let (s, v) = call(&e.app, "POST", "/api/life/sources", Some(json!({"kind": "ics", "url": url}))).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{url}: {v}");
        assert_eq!(v["error"], "url_refused", "{url}: {v}");
        assert!(!v["message"].as_str().unwrap_or("").contains("127.0.0.1:8799/x"), "the message never repeats the link: {v}");
        assert!(fetch::fetch(url, None).await.is_err(), "{url} is never fetched");
    }
    // A contacts link the same way
    let (s, v) = call(&e.app, "POST", "/api/life/sources", Some(json!({"kind": "vcard", "url": "https://127.0.0.1/contacts.vcf"}))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");

    // Nothing was saved: no source, no secret
    let (s, v) = call(&e.app, "GET", "/api/life/sources", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["sources"].as_array().map(Vec::len), Some(0), "{v}");
    let store: &dyn CredentialStore = e.state.credentials.as_ref();
    assert!(store.list(sources::VAULT_OWNER).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_link_with_a_password_in_it_or_an_unknown_kind_is_refused() {
    let e = env().await;
    let (s, v) = call(&e.app, "POST", "/api/life/sources", Some(json!({"kind": "ics", "url": "https://ana:secret@calendar.example/x.ics"}))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert!(!v.to_string().contains("secret"), "{v}");
    let (s, v) = call(&e.app, "POST", "/api/life/sources", Some(json!({"kind": "telepathy"}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "bad_kind");
}

/// What the vault holds for Life.
async fn secrets(e: &Env) -> usize {
    let store: &dyn CredentialStore = e.state.credentials.as_ref();
    store.list(sources::VAULT_OWNER).await.unwrap().len()
}

#[tokio::test]
async fn a_link_or_a_mailbox_waits_for_the_persons_yes() {
    let e = env().await;
    let uri = "/api/life/sources";
    // Only this computer's own address: a lookup or a fetch would answer 422 instead
    let calendar = json!({"kind": "ics", "url": "https://127.0.0.1/private-DUMMY.ics"});
    let contacts = json!({"kind": "vcard", "url": "https://127.0.0.1/private-DUMMY.vcf"});
    let mailbox = json!({"kind": "mailbox", "mailbox": {"host": "imap.mail.example", "username": "ana@mail.example"}, "password": "private-DUMMY"});
    for body in [&calendar, &contacts, &mailbox] {
        let (s, v) = call(&e.app, "POST", uri, Some(body.clone())).await;
        assert_eq!(s, StatusCode::CONFLICT, "{}: {v}", body["kind"]);
        assert!(v["error"].as_str().is_some_and(|x| x.contains("Ask only when risky")), "a plain sentence: {v}");
        assert_eq!((&v["needs_bitwarden"], &v["can_accept"]), (&json!(true), &json!(true)), "{v}");
        assert!(!v.to_string().contains("DUMMY"), "{v}");
    }
    assert_eq!(secrets(&e).await, 0);

    // The yes goes with the next save, and is asked once
    let mut yes = mailbox.clone();
    yes["accept_risk"] = json!(true);
    let (s, v) = call(&e.app, "POST", uri, Some(yes)).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert!(!v.to_string().contains("DUMMY"), "{v}");
    assert_eq!(secrets(&e).await, 1);
    let (s, v) = call(&e.app, "POST", uri, Some(calendar)).await;
    assert_eq!((s, v["error"].as_str()), (StatusCode::UNPROCESSABLE_ENTITY, Some("url_refused")), "{v}");
}

#[tokio::test]
async fn a_source_without_a_secret_asks_nothing() {
    let e = env().await;
    let uri = "/api/life/sources";
    let (s, v) = call(&e.app, "POST", uri, Some(json!({"kind": "letters"}))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    for body in [
        // A contacts file, as the page sends it
        json!({"kind": "vcard", "text": "BEGIN:VCARD\nEND:VCARD", "name": "contacts.vcf"}),
        // Refused by their shape: no question first
        json!({"kind": "ics", "url": "http://calendar.example/x.ics"}),
        json!({"kind": "ics"}),
        json!({"kind": "mailbox", "mailbox": {"host": "imap.mail.example", "username": "ana@mail.example"}}),
        json!({"kind": "mailbox", "password": "private-DUMMY"}),
    ] {
        let (s, v) = call(&e.app, "POST", uri, Some(body.clone())).await;
        assert_ne!(s, StatusCode::CONFLICT, "{body}: {v}");
        assert!(v["needs_bitwarden"].is_null(), "{body}: {v}");
    }
    assert_eq!(secrets(&e).await, 0);
}

// ---- 2. A DMARC fail makes facts uncertain ----

#[tokio::test]
async fn a_dmarc_fail_makes_every_booking_fact_uncertain() {
    let e = env().await;
    let src = mailbox(&e.state).await;
    let (stub, reader) = stub_reader(&e);
    let space = SpaceId::default_space();

    // Booking JSON-LD from flytap.com, but its own server says DMARC failed
    let raw = with_dmarc(TAP_JSONLD, "fail", "flytap.com");
    let out = mail::ingest(&e.state, &space, &src, &raw, &trusted(), reader.as_ref(), Started::Background).await.unwrap();
    assert_eq!(out.way, Way::JsonLd);
    let facts = facts_of(&e, &out).await;
    assert!(!facts.is_empty());
    assert!(facts.iter().all(|f| f.uncertain && !f.confirmed), "{facts:?}");

    // Read by the reader (no JSON-LD), DMARC failed: uncertain too
    let raw = with_dmarc(BOOKING_PLAIN, "fail", "booking.com");
    let out = mail::ingest(&e.state, &space, &src, &raw, &trusted(), reader.as_ref(), Started::Background).await.unwrap();
    assert_eq!(out.way, Way::Reader);
    assert_eq!(stub.calls(), 1);
    let facts = facts_of(&e, &out).await;
    assert!(!facts.is_empty());
    assert!(facts.iter().all(|f| f.uncertain), "{facts:?}");
}

#[tokio::test]
async fn a_dmarc_pass_from_the_trusted_server_keeps_facts_certain() {
    let e = env().await;
    let src = mailbox(&e.state).await;
    let (_stub, reader) = stub_reader(&e);
    let space = SpaceId::default_space();

    let raw = with_dmarc(TAP_JSONLD, "pass", "flytap.com");
    let out = mail::ingest(&e.state, &space, &src, &raw, &trusted(), reader.as_ref(), Started::Background).await.unwrap();
    let facts = facts_of(&e, &out).await;
    assert!(facts.iter().any(|f| f.key.contains("departureTime")), "{facts:?}");
    assert!(facts.iter().all(|f| !f.uncertain), "{facts:?}");

    // The same pass written by a server the mailbox doesn't trust counts for nothing
    let e = env().await;
    let src = mailbox(&e.state).await;
    let (_stub, reader) = stub_reader(&e);
    let out = mail::ingest(&e.state, &space, &src, &raw, &[], reader.as_ref(), Started::Background).await.unwrap();
    let facts = facts_of(&e, &out).await;
    assert!(facts.iter().all(|f| f.uncertain), "{facts:?}");
}

// ---- 3. A newsletter never reaches the reader ----

#[tokio::test]
async fn a_newsletter_never_reaches_the_reader() {
    let e = env().await;
    let src = mailbox(&e.state).await;
    let (stub, reader) = stub_reader(&e);
    let space = SpaceId::default_space();

    // From an airline the reader would read, with the same flight text, but bulk
    let raw = with_dmarc(NEWSLETTER, "pass", "flytap.com");
    let out = mail::ingest(&e.state, &space, &src, &raw, &trusted(), reader.as_ref(), Started::Background).await.unwrap();
    assert!(matches!(out.way, Way::Skipped(_)), "{:?}", out.way);
    assert!(out.ingested.is_empty());
    assert_eq!(stub.calls(), 0, "a newsletter never reaches the reader");

    // A personal mail about a flight isn't a booking sender's: not read either
    let out = mail::ingest(&e.state, &space, &src, PERSONAL.as_bytes(), &trusted(), reader.as_ref(), Started::Background).await.unwrap();
    assert!(matches!(out.way, Way::Skipped(_)), "{:?}", out.way);
    assert_eq!(stub.calls(), 0, "a personal mail never reaches the reader");

    // The control: a booking sender's mail is read once
    let raw = with_dmarc(BOOKING_PLAIN, "pass", "booking.com");
    let out = mail::ingest(&e.state, &space, &src, &raw, &trusted(), reader.as_ref(), Started::Background).await.unwrap();
    assert_eq!(out.way, Way::Reader);
    assert_eq!(stub.calls(), 1);
    assert!(!stub.sent.lock().unwrap()[0].contains("Book now"), "only that mail's text was sent");

    // ... and only once: the next sync sees it again but doesn't read it again
    let out = mail::ingest(&e.state, &space, &src, &raw, &trusted(), reader.as_ref(), Started::Background).await.unwrap();
    assert!(matches!(out.way, Way::Skipped(_)), "{:?}", out.way);
    assert_eq!(stub.calls(), 1);
}

// ---- Tell ----

#[tokio::test]
async fn what_the_person_tells_is_confirmed() {
    let e = env().await;
    let (stub, reader) = stub_reader(&e);
    let space = SpaceId::default_space();
    let text = "My flight TP 1234 from Lisbon to Berlin departs on 2027-01-10 at 09:30. Booking reference QX7PLM.";
    let found = sources::tell(&e.state, &space, text, reader.as_ref()).await.unwrap();
    assert_eq!(stub.calls(), 1);
    assert_eq!(found.len(), 1);
    let moment = found[0].moment_id.clone().expect("a Moment");
    let facts = e.state.db.life_facts(&space, &moment).await.unwrap();
    assert!(!facts.is_empty());
    assert!(facts.iter().all(|f| f.confirmed && !f.uncertain), "{facts:?}");

    // Empty or too long: nothing is read
    assert!(sources::tell(&e.state, &space, "   ", reader.as_ref()).await.is_err());
    assert!(sources::tell(&e.state, &space, &"x".repeat(sources::MAX_TELL_CHARS + 1), reader.as_ref()).await.is_err());
    assert_eq!(stub.calls(), 1);
}
