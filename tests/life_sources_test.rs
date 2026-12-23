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

/// A calendar link or a mailbox that moved here from another kwant waits for its secret: entering
/// it again turns that source on, and no second one appears.
#[tokio::test]
async fn a_moved_link_or_mailbox_entered_again_is_the_same_source() {
    let e = env().await;
    let space = SpaceId::default_space();
    // A public address, so nothing is looked up; adding fetches nothing
    let link = "https://1.1.1.1/feeds/token1234.ics";
    let imap = json!({"host": "imap.example.com", "username": "ana@example.com"});
    let moved = |id: &str, kind: &str, config: Value| LifeSourceRow {
        id: id.into(),
        space_id: space.as_str().to_string(),
        kind: kind.into(),
        label: format!("My {kind}"),
        config: config.to_string(),
        enabled: false,
        etag: None,
        last_sync_at: None,
        last_status: Some("reconnect".into()),
        last_error: None,
        created_at: now(),
    };
    let hint = fetch::hint(link);
    e.state.db.life_source_add(&moved("src-link", "ics", json!({"origin": "https://1.1.1.1", "host": "1.1.1.1", "hint": hint}))).await.unwrap();
    e.state.db.life_source_add(&moved("src-mail", "mailbox", json!({"imap": imap, "trusted_servers": []}))).await.unwrap();

    for (id, body) in [
        ("src-link", json!({"kind": "ics", "url": link})),
        ("src-mail", json!({"kind": "mailbox", "mailbox": imap, "password": "DUMMY-PW"})),
    ] {
        let (s, v) = call(&e.app, "POST", "/api/life/sources", Some(body)).await;
        assert_eq!((s, v["id"].as_str()), (StatusCode::CREATED, Some(id)), "{v}");
        let row = e.state.db.life_source(space.as_str(), id).await.unwrap().unwrap();
        assert!(row.enabled && row.last_status.is_none(), "{row:?}");
        assert!(row.label.starts_with("My "), "it keeps its name: {}", row.label);
        assert!(!row.config.contains("DUMMY-PW") && !row.config.contains("token1234"), "{}", row.config);
        assert!(sources::secret_of(&e.state, id).await.unwrap().is_some(), "{id}: its secret is in the vault");
    }
    assert_eq!(e.state.db.life_sources(space.as_str()).await.unwrap().len(), 2);
    let (s, v) = call(&e.app, "POST", "/api/life/sources", Some(json!({"kind": "ics", "url": link}))).await;
    assert_eq!((s, v["error"].as_str()), (StatusCode::CONFLICT, Some("already_added")), "{v}");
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

// ---- Life onboarding G1c (onboarding spec §4): the kind CHECK rebuild ----

/// `life_sources` exactly as main made it before G1c: the old kind CHECK.
const LIFE_SOURCES_BEFORE_G1C: &str = "CREATE TABLE life_sources ( \
       id TEXT PRIMARY KEY, space_id TEXT NOT NULL, \
       kind TEXT NOT NULL CHECK (kind IN ('ics','vcard','mailbox','bot_email','composio_gmail','composio_calendar','letters','chat')), \
       label TEXT NOT NULL, config TEXT NOT NULL, \
       enabled INTEGER NOT NULL DEFAULT 1, etag TEXT, last_sync_at TIMESTAMP, \
       last_status TEXT, last_error TEXT, created_at TIMESTAMP NOT NULL)";

/// The kinds G1c adds to the CHECK.
const NEW_KINDS: [&str; 7] =
    ["composio_notion", "composio_outlook_mail", "composio_outlook_calendar", "notion_token", "people", "composio_gmail", "composio_calendar"];
/// The new kinds G1f reads, adds and syncs (Gmail and Google Calendar): `life_composio_google_test`.
const G1F_KINDS: [&str; 2] = ["composio_gmail", "composio_calendar"];

/// The new kinds no slice reads yet.
fn idle_kinds() -> impl Iterator<Item = &'static str> {
    NEW_KINDS.into_iter().filter(|k| !G1F_KINDS.contains(k))
}

async fn raw_pool(data: &std::path::Path) -> sqlx::SqlitePool {
    let url = format!("sqlite://{}", data.join("kwnt.db").display());
    sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect(&url).await.unwrap()
}

/// Every row of `life_sources` as SQLite stores it: rowid, then each column's `quote()` (which
/// tells 1 from '1', NULL from '' and shows a BLOB's bytes), in rowid order.
async fn stored_sources(p: &sqlx::SqlitePool) -> (Vec<String>, Vec<Vec<String>>) {
    let cols: Vec<(String,)> = sqlx::query_as("SELECT name FROM pragma_table_info('life_sources') ORDER BY cid").fetch_all(p).await.unwrap();
    let cols: Vec<String> = cols.into_iter().map(|(c,)| c).collect();
    let select = cols.iter().map(|c| format!("quote(\"{c}\")")).collect::<Vec<_>>().join(", ");
    let rows: Vec<sqlx::sqlite::SqliteRow> =
        sqlx::query(&format!("SELECT quote(rowid), {select} FROM life_sources ORDER BY rowid")).fetch_all(p).await.unwrap();
    use sqlx::Row;
    let rows = rows.iter().map(|r| (0..=cols.len()).map(|i| r.get::<String, _>(i)).collect()).collect();
    (cols, rows)
}

#[tokio::test]
async fn life_sources_rebuild_keeps_old_rows_byte_equal() {
    let tmp = tempdir().unwrap();
    let data = tmp.path().join("data");
    drop(Database::init(&data).await.unwrap());

    // The database as a kwant from before G1c left it: the old CHECK, no marker, and rows of
    // every old kind with every column used (NULLs, text that looks like a number, a number
    // stored as text, quotes and non-ASCII), added out of id order, with a gap in the rowids
    let p = raw_pool(&data).await;
    sqlx::query("DROP TABLE life_sources").execute(&p).await.unwrap();
    sqlx::query(LIFE_SOURCES_BEFORE_G1C).execute(&p).await.unwrap();
    sqlx::query("DELETE FROM settings WHERE key = 'life_sources_kinds_v2'").execute(&p).await.unwrap();
    let t = "2026-12-14T12:00:00+00:00";
    for (id, kind, label, config, enabled, etag, synced, status, error) in [
        ("src-z", "ics", "Google Calendar · …a3f9", r#"{"origin":"https://calendar.google.com","hint":"…a3f9"}"#, "1", Some("W/\"e1\""), Some(t), Some("ok"), None),
        ("src-a", "vcard", "Kontakte · Šrečko \"Ž\"", r#"{"origin":"https://dav.example","hint":"…77"}"#, "0", None, None, None, None),
        ("src-gone", "letters", "Your letters", "{}", "1", None, None, None, None),
        ("src-m", "mailbox", "ana@example.com · mail", r#"{"imap":{"host":"imap.example.com","port":993}}"#, "1", None, Some(t), Some("error"), Some("The mail server said no.")),
        ("src-c", "chat", "You", "{}", "1", None, None, None, None),
        ("src-b", "bot_email", "Bot email", "{}", "1", Some("42"), None, Some("waiting"), None),
        ("src-g", "composio_gmail", "Gmail", r#"{"toolkit":"gmail"}"#, "1", None, Some("2026-12-14 12:00:00"), Some("reconnect"), None),
        ("src-k", "composio_calendar", "Google Calendar", r#"{"toolkit":"googlecalendar"}"#, "1", None, None, None, None),
    ] {
        sqlx::query(
            "INSERT INTO life_sources (id, space_id, kind, label, config, enabled, etag, last_sync_at, last_status, last_error, created_at) \
             VALUES (?, 'default', ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(id).bind(kind).bind(label).bind(config).bind(enabled.parse::<i64>().unwrap()).bind(etag).bind(synced).bind(status).bind(error).bind(t)
        .execute(&p)
        .await
        .unwrap_or_else(|e| panic!("{id}: {e}"));
    }
    // A number kept as text stays text
    sqlx::query("UPDATE life_sources SET last_error = '007' WHERE id = 'src-c'").execute(&p).await.unwrap();
    sqlx::query("DELETE FROM life_sources WHERE id = 'src-gone'").execute(&p).await.unwrap();
    assert!(
        sqlx::query("INSERT INTO life_sources (id, space_id, kind, label, config, created_at) VALUES ('x', 'default', 'people', 'People', '{}', ?)")
            .bind(t)
            .execute(&p)
            .await
            .is_err(),
        "the old CHECK refuses a new kind"
    );
    let before = stored_sources(&p).await;
    p.close().await;

    // The next start rebuilds the table once
    drop(Database::init(&data).await.unwrap());
    let p = raw_pool(&data).await;
    let after = stored_sources(&p).await;
    assert_eq!(after.0, before.0, "the same columns, in the same order");
    assert_eq!(after.1, before.1, "every old row is byte-equal, rowid included");
    let (sql,): (String,) = sqlx::query_as("SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'life_sources'").fetch_one(&p).await.unwrap();
    for kind in NEW_KINDS {
        assert!(sql.contains(&format!("'{kind}'")), "the CHECK takes {kind}: {sql}");
    }
    let (marker,): (String,) = sqlx::query_as("SELECT value FROM settings WHERE key = 'life_sources_kinds_v2'").fetch_one(&p).await.unwrap();
    assert_eq!(marker, "1");
    let (leftover,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM sqlite_master WHERE name = 'life_sources_v2'").fetch_one(&p).await.unwrap();
    assert_eq!(leftover, 0, "no half-built table is left");
    for (i, kind) in NEW_KINDS.iter().enumerate() {
        sqlx::query("INSERT INTO life_sources (id, space_id, kind, label, config, created_at) VALUES (?, 'default', ?, ?, '{}', ?)")
            .bind(format!("new-{i}"))
            .bind(kind)
            .bind(kind)
            .bind(t)
            .execute(&p)
            .await
            .unwrap_or_else(|e| panic!("{kind}: {e}"));
    }
    assert!(
        sqlx::query("INSERT INTO life_sources (id, space_id, kind, label, config, created_at) VALUES ('y', 'default', 'composio_contacts', 'x', '{}', ?)")
            .bind(t)
            .execute(&p)
            .await
            .is_err(),
        "a kind the spec dropped is still refused"
    );
    let with_new = stored_sources(&p).await;
    p.close().await;

    // It runs once: a third start changes nothing
    drop(Database::init(&data).await.unwrap());
    let p = raw_pool(&data).await;
    assert_eq!(stored_sources(&p).await, with_new);
    p.close().await;
}

/// What an older kwant (or this one, before each kind's own slice) does with a source of a new
/// kind: the row sits idle. It is listed, never due, a sync of it reads nothing and makes no
/// signal, and the add route doesn't make one.
#[tokio::test]
async fn old_binary_ignores_new_kinds() {
    let e = env().await;
    let space = SpaceId::default_space();
    let p = raw_pool(&e.state.config.data_dir).await;
    sqlx::query("INSERT INTO life_spaces (id, space_id, on_, updated_at) VALUES ('ls-1', ?, 1, ?)")
        .bind(space.as_str())
        .bind(now())
        .execute(&p)
        .await
        .unwrap();
    p.close().await;
    let mut rows = Vec::new();
    for kind in ["ics"].into_iter().chain(idle_kinds()) {
        let row = LifeSourceRow {
            id: format!("src-{kind}"),
            space_id: space.as_str().to_string(),
            kind: kind.into(),
            label: kind.into(),
            config: if kind == "ics" { r#"{"origin":"https://calendar.example","hint":"…1"}"#.into() } else { r#"{"toolkit":"x"}"#.into() },
            enabled: true,
            etag: None,
            last_sync_at: None,
            last_status: None,
            last_error: None,
            created_at: now(),
        };
        e.state.db.life_source_add(&row).await.unwrap_or_else(|err| panic!("a {kind} row fits the table: {err}"));
        rows.push(row);
    }

    let due = e.state.db.life_sources_due(now() + chrono::Duration::days(1), 100).await.unwrap();
    let mut kinds = due.iter().map(|r| r.kind.as_str()).collect::<Vec<_>>();
    kinds.sort_unstable();
    // People is read since G1d (no network: its sync reads the People list)
    assert_eq!(kinds, vec!["ics", "people"], "only a kind kwant reads is ever due");

    for row in rows.iter().filter(|r| r.kind != "ics") {
        let synced = sources::sync(&e.state, row, &sources::SyncCtx::background()).await;
        assert_eq!((synced.status, synced.signals, synced.error.clone()), ("ok", 0, None), "{}: a sync reads nothing", row.kind);
    }
    let p = raw_pool(&e.state.config.data_dir).await;
    let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM life_signals").fetch_one(&p).await.unwrap();
    assert_eq!(n, 0, "no signal from a kind kwant doesn't read");
    p.close().await;

    let (s, v) = call(&e.app, "GET", "/api/life/sources", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["sources"].as_array().map(Vec::len), Some(1 + idle_kinds().count()), "every row is listed: {v}");

    for kind in idle_kinds() {
        let (s, v) = call(&e.app, "POST", "/api/life/sources", Some(json!({"kind": kind}))).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{kind}: {v}");
        assert_eq!(v["error"], "bad_kind", "{kind}: its own slice brings the add path");
    }
}
