//! kwant Life's Gmail and Google Calendar through Life's own Composio (onboarding spec §5.3,
//! §5.6, §5.7.4, §5.8, slice G1f): every Gmail message goes through the same mail gate as a
//! mailbox (raw or rebuilt), calendar events become `ics` signals, both kinds sync every 4 h, the
//! reply addresses of a mail that made a signal are kept, and "Disconnect and forget" removes
//! what a source taught Life and Life's Composio account. A fake Composio API (`tests/life_fake`)
//! answers with the synthetic fixtures in `tests/fixtures/life_composio/`; nothing here reaches
//! the network beyond 127.0.0.1 and no model is called (every booking is JSON-LD).

mod common;
mod life_fake;

use axum::{http::StatusCode, Router};
use chrono::{DateTime, Duration, Utc};
use common::call;
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{
        life::{AcceptOutcome, LifeFact, LifeMoment, MomentHint, NewSignal, SignalField},
        life_sources::{LifeSourceRow, COMPOSIO_SYNC_EVERY_HOURS},
        spaces::SpaceId,
        Database,
    },
    life::composio as lc,
    life::moments::{Event, SignalKind, State},
    life::reader::{LifeReader, ReadError, ReadOutput, ReadRequest, Started},
    life::sources::{self, google},
    mcp::composio::ComposioApi,
    router::LayaRouter,
    sandbox::credentials::CredentialStore,
    server::{create_router, AppState},
    tools::ToolRunner,
};
use life_fake::{hits, Shared};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use tempfile::{tempdir, TempDir};

const LIFE_KEY: &str = "ak_LifeOwnProjectKey0123456789";
const INSTALL: &str = "0a1b2c3d";
const USER: &str = "kwant-life-0a1b2c3d-spc_default";
const GMAIL: &str = "lsrc_test_gmail";
const CALENDAR: &str = "lsrc_test_calendar";

const RAW: &str = "18c1a0000000a001";
const REBUILT: &str = "18c1a0000000a002";
const NEWSLETTER: &str = "18c1a0000000a003";
const PERSONAL: &str = "18c1a0000000a004";

fn fixture(name: &str) -> Value {
    let path = format!("{}/tests/fixtures/life_composio/{name}.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap()
}

/// A kwant with Life's key saved, its install id set, and the fake Composio.
struct Kwant {
    app: Router,
    state: AppState,
    fake: Shared,
    _tmp: TempDir,
}

async fn kwant() -> Kwant {
    common::no_network_scans();
    let (url, fake) = life_fake::start().await;
    kwant_at(&url, fake, Some(LIFE_KEY)).await
}

async fn kwant_at(url: &str, fake: Shared, key: Option<&str>) -> Kwant {
    let tmp = tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    let config = Config { data_dir: tmp.path().to_path_buf(), browser_cdp_url: Some("http://127.0.0.1:9".into()), ..Config::default() };
    let mut state =
        AppState::new(config.clone(), db, ToolRunner::new(tmp.path().join("workspace")), PermissionBroker::new(), LayaRouter::new(config.laya_url.clone()));
    state.composio_api = Arc::new(ComposioApi::new(url));
    state.db.set_setting(lc::INSTALL_SETTING, INSTALL).await.unwrap();
    let k = Kwant { app: create_router(state.clone()), state, fake, _tmp: tmp };
    if let Some(key) = key {
        save_key(&k, key).await;
    }
    k
}

async fn save_key(k: &Kwant, key: &str) {
    let store: &dyn CredentialStore = k.state.credentials.as_ref();
    store.save(kwnt::life::VAULT_OWNER, lc::KEY_ORIGIN, lc::KEY_NAME, key).await.unwrap();
}

fn space() -> SpaceId {
    SpaceId::default_space()
}

/// A Gmail or Google Calendar source row as `sources::add` writes it.
async fn source(k: &Kwant, id: &str, kind: &str) -> LifeSourceRow {
    let toolkit = if kind == "composio_gmail" { "gmail" } else { "googlecalendar" };
    let row = LifeSourceRow {
        id: id.into(),
        space_id: space().as_str().to_string(),
        kind: kind.into(),
        label: toolkit.into(),
        config: json!({"toolkit": toolkit, "user": USER, "key_source": "vault", "account_id": format!("ca_{toolkit}"), "people": false}).to_string(),
        enabled: true,
        etag: None,
        last_sync_at: None,
        last_status: None,
        last_error: None,
        created_at: Utc::now(),
    };
    k.state.db.life_source_add(&row).await.unwrap();
    row
}

async fn reload(k: &Kwant, id: &str) -> LifeSourceRow {
    k.state.db.life_source(space().as_str(), id).await.unwrap().expect("the source")
}

/// The fake answers Gmail with `gmail_answers.json`: the list, then each message.
fn answer_gmail(fake: &Shared) {
    let fx = fixture("gmail_answers");
    let mut f = fake.lock().unwrap();
    f.answers.insert(google::GMAIL_LIST.into(), fx["list"].clone());
    for (id, m) in fx["messages"].as_object().unwrap() {
        f.answers.insert(format!("{}:{id}", google::GMAIL_MESSAGE), m.clone());
    }
}

/// The fake answers Gmail with one message, `message`.
fn answer_one(fake: &Shared, message: &Value) {
    let mut f = fake.lock().unwrap();
    f.answers.insert(google::GMAIL_LIST.into(), json!({"messages": [{"messageId": REBUILT, "threadId": "18c1a0000000b002"}]}));
    f.answers.insert(format!("{}:{REBUILT}", google::GMAIL_MESSAGE), message.clone());
}

/// What Life asked Composio to execute: (slug, arguments), in order.
fn executes(fake: &Shared) -> Vec<(String, Value)> {
    hits(fake)
        .into_iter()
        .filter(|s| s.method == "POST" && s.path.ends_with("/execute"))
        .map(|s| (s.body["tool_slug"].as_str().unwrap_or_default().to_string(), s.body["arguments"].clone()))
        .collect()
}

fn executes_of(fake: &Shared, slug: &str) -> Vec<Value> {
    executes(fake).into_iter().filter(|(s, _)| s == slug).map(|(_, a)| a).collect()
}

async fn pool(k: &Kwant) -> sqlx::SqlitePool {
    let url = format!("sqlite://{}", k.state.config.data_dir.join("kwnt.db").display());
    sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect(&url).await.unwrap()
}

/// A source's signals: (id, kind, parsed_by, source_ref, fields).
async fn signals(k: &Kwant, source_id: &str) -> Vec<(String, String, String, String, Value)> {
    let p = pool(k).await;
    let rows: Vec<(String, String, String, String, String)> =
        sqlx::query_as("SELECT id, kind, parsed_by, source_ref, fields FROM life_signals WHERE source_id = ? ORDER BY kind, source_ref")
            .bind(source_id)
            .fetch_all(&p)
            .await
            .unwrap();
    p.close().await;
    rows.into_iter().map(|(id, kind, by, r, f)| (id, kind, by, r, serde_json::from_str(&f).unwrap())).collect()
}

/// Every field of every signal is uncertain (`Some(true)`), none is (`Some(false)`), or mixed.
fn all_uncertain(fields: &Value) -> Option<bool> {
    let flags: BTreeSet<bool> = fields.as_object().unwrap().values().map(|f| f["uncertain"].as_bool().unwrap_or(false)).collect();
    (flags.len() == 1).then(|| flags.into_iter().next().unwrap())
}

async fn count(k: &Kwant, sql: &str, bind: &str) -> i64 {
    let p = pool(k).await;
    let n: i64 = sqlx::query_scalar(sql).bind(bind).fetch_one(&p).await.unwrap();
    p.close().await;
    n
}

/// The mail threads kept: (signal_id, thread_id, message_id, reply_addrs).
async fn threads(k: &Kwant) -> Vec<(String, String, Option<String>, Value)> {
    let p = pool(k).await;
    let rows: Vec<(String, String, Option<String>, String)> =
        sqlx::query_as("SELECT signal_id, thread_id, message_id, reply_addrs FROM life_mail_threads ORDER BY thread_id").fetch_all(&p).await.unwrap();
    p.close().await;
    rows.into_iter().map(|(s, t, m, r)| (s, t, m, serde_json::from_str(&r).unwrap())).collect()
}

/// Google Calendar's events answer, around `now`: a timed appointment with a place, a 3-day
/// trip, a yearly birthday, a meeting Life ignores, and one far outside the window.
fn calendar_answer(now: DateTime<Utc>) -> Value {
    let day = |d: i64| (now + Duration::days(d)).format("%Y-%m-%d").to_string();
    let at = |d: i64| (now + Duration::days(d)).format("%Y-%m-%dT10:00:00Z").to_string();
    json!({"kind": "calendar#events", "items": [
        {"id": "evtdentist01", "status": "confirmed", "summary": "Dentist", "location": "Zobna ordinacija Example, Ljubljana",
         "start": {"dateTime": at(10), "timeZone": "Europe/Ljubljana"}, "end": {"dateTime": at(10).replace("T10", "T11"), "timeZone": "Europe/Ljubljana"}},
        {"id": "evtlisbon01", "status": "confirmed", "summary": "Lisbon", "location": "Lisbon",
         "start": {"date": day(30)}, "end": {"date": day(33)}},
        {"id": "evtmara01", "status": "confirmed", "summary": "Mara's birthday", "eventType": "birthday",
         "start": {"date": day(20)}, "end": {"date": day(21)}, "recurrence": ["RRULE:FREQ=YEARLY"]},
        {"id": "evtstandup01", "status": "confirmed", "summary": "Standup",
         "start": {"dateTime": at(2)}, "end": {"dateTime": at(2).replace("T10", "T11")}},
        {"id": "evtfar01", "status": "confirmed", "summary": "Dentist", "location": "Ljubljana",
         "start": {"dateTime": at(400)}, "end": {"dateTime": at(400).replace("T10", "T11")}}
    ]})
}

// ---- §5.3 Gmail through the mail gate ----

#[tokio::test]
async fn gmail_goes_through_the_mail_gate() {
    let k = kwant().await;
    answer_gmail(&k.fake);
    let row = source(&k, GMAIL, "composio_gmail").await;

    let synced = sources::sync(&k.state, &row, &sources::SyncCtx::background()).await;
    assert_eq!(synced.status, "ok", "{synced:?}");
    // Four messages listed (a repeated id and a bad one are skipped), two bookings found
    assert_eq!(synced.events, 4, "{synced:?}");
    assert_eq!(synced.signals, 2, "{synced:?}");

    let found = signals(&k, GMAIL).await;
    let kinds: Vec<&str> = found.iter().map(|s| s.1.as_str()).collect();
    assert_eq!(kinds, ["flight", "lodging"], "raw (TAP) and rebuilt (Booking.com) both pass the gate");
    for (_, kind, parsed_by, _, fields) in &found {
        assert_eq!(parsed_by, "jsonld", "{kind}");
        assert_eq!(all_uncertain(fields), Some(false), "DMARC passed at mx.google.com: {kind} is certain: {fields}");
    }
    assert_eq!(
        count(&k, "SELECT COUNT(*) FROM life_facts WHERE uncertain = 1 AND signal_id IN (SELECT id FROM life_signals WHERE source_id = ?)", GMAIL).await,
        0
    );
    // The newsletter and the personal mail made nothing, and every message is marked read
    let p = pool(&k).await;
    let seen: Vec<(String,)> =
        sqlx::query_as("SELECT ref FROM life_mail_seen WHERE source_id = ? AND ref LIKE 'gmail:%' ORDER BY ref").bind(GMAIL).fetch_all(&p).await.unwrap();
    p.close().await;
    let seen: Vec<String> = seen.into_iter().map(|(r,)| r).collect();
    assert_eq!(seen, [RAW, REBUILT, NEWSLETTER, PERSONAL].map(|id| format!("gmail:{id}")));

    // The next sync lists again but fetches no message twice, in the session it kept
    let fetched = executes_of(&k.fake, google::GMAIL_MESSAGE).len();
    let row = reload(&k, GMAIL).await;
    let config: Value = serde_json::from_str(&row.config).unwrap();
    assert!(config["session_id"].as_str().is_some_and(|s| s.starts_with("sess_")), "{config}");
    let again = sources::sync(&k.state, &row, &sources::SyncCtx::background()).await;
    assert_eq!((again.status, again.events, again.signals), ("ok", 0, 0), "{again:?}");
    assert_eq!(executes_of(&k.fake, google::GMAIL_MESSAGE).len(), fetched);
    assert_eq!(executes_of(&k.fake, google::GMAIL_LIST).len(), 2);
    assert_eq!(signals(&k, GMAIL).await.len(), 2);
}

#[tokio::test]
async fn gmail_sets_max_results() {
    let k = kwant().await;
    answer_gmail(&k.fake);
    let row = source(&k, GMAIL, "composio_gmail").await;
    sources::sync(&k.state, &row, &sources::SyncCtx::background()).await;

    let lists = executes_of(&k.fake, google::GMAIL_LIST);
    assert_eq!(lists.len(), 1);
    assert_eq!(lists[0]["max_results"], json!(google::GMAIL_MAX_RESULTS));
    assert_eq!(google::GMAIL_MAX_RESULTS, 50);
    assert_eq!(lists[0]["include_payload"], json!(false), "the list reads ids only");
    let query = lists[0]["query"].as_str().unwrap();
    assert!(query.starts_with("newer_than:14d (from:("), "{query}");
    assert!(query.contains("flytap.com") && query.ends_with("OR category:travel)"), "{query}");

    // One message per call, by id, raw, never a bad id
    let messages = executes_of(&k.fake, google::GMAIL_MESSAGE);
    assert_eq!(messages, [RAW, REBUILT, NEWSLETTER, PERSONAL].map(|id| json!({"message_id": id, "format": "raw"})));
    let slugs: BTreeSet<String> = executes(&k.fake).into_iter().map(|(s, _)| s).collect();
    assert_eq!(slugs, BTreeSet::from([google::GMAIL_LIST.to_string(), google::GMAIL_MESSAGE.to_string()]));

    // A longer answer than asked for: still at most 50 messages fetched
    let k = kwant().await;
    let many: Vec<Value> = (0..80).map(|i| json!({"messageId": format!("18d{i:013x}"), "threadId": format!("18e{i:013x}")})).collect();
    k.fake.lock().unwrap().answers.insert(google::GMAIL_LIST.into(), json!({"messages": many}));
    let row = source(&k, GMAIL, "composio_gmail").await;
    let synced = sources::sync(&k.state, &row, &sources::SyncCtx::background()).await;
    assert_eq!(synced.status, "ok", "{synced:?}");
    assert_eq!(executes_of(&k.fake, google::GMAIL_MESSAGE).len(), 50);
}

/// Five bookings without the script (only the reader can read those), then `RAW`, which has it.
fn five_wait_and_one_books(fake: &Shared) -> Vec<String> {
    let fx = fixture("gmail_answers");
    let mut words = fx["messages"][REBUILT].clone();
    words["payload"]["parts"].as_array_mut().unwrap().truncate(1);
    let ids: Vec<String> = (0..5).map(|i| format!("18c1a0000000c00{i}")).collect();
    let mut f = fake.lock().unwrap();
    let list: Vec<Value> = ids.iter().map(String::as_str).chain([RAW]).map(|id| json!({"messageId": id, "threadId": id})).collect();
    f.answers.insert(google::GMAIL_LIST.into(), json!({"messages": list}));
    for id in &ids {
        f.answers.insert(format!("{}:{id}", google::GMAIL_MESSAGE), words.clone());
    }
    f.answers.insert(format!("{}:{RAW}", google::GMAIL_MESSAGE), fx["messages"][RAW].clone());
    ids
}

#[tokio::test]
async fn gmail_does_not_fetch_every_waiting_mail_again() {
    // Every fetch is a billed read, and no reader here can read the five
    let k = kwant().await;
    let ids = five_wait_and_one_books(&k.fake);
    source(&k, GMAIL, "composio_gmail").await;
    let fetched = |from: usize| -> Vec<String> {
        executes_of(&k.fake, google::GMAIL_MESSAGE)[from..].iter().map(|a| a["message_id"].as_str().unwrap().to_string()).collect()
    };

    // Each new mail is fetched once, so the booking behind the five is found at once
    let synced = sources::sync(&k.state, &reload(&k, GMAIL).await, &sources::SyncCtx::background()).await;
    assert_eq!((synced.status, synced.events, synced.signals), ("waiting", 6, 1), "{synced:?}");

    // Then one a sync asks whether the reader is back, a different one each time
    for id in &ids[..2] {
        let before = fetched(0).len();
        let synced = sources::sync(&k.state, &reload(&k, GMAIL).await, &sources::SyncCtx::background()).await;
        assert_eq!((synced.status, synced.events), ("waiting", 1), "{synced:?}");
        assert_eq!(fetched(before), std::slice::from_ref(id));
    }

    // A new mail still comes in while they wait
    {
        let mut f = k.fake.lock().unwrap();
        f.answers.get_mut(google::GMAIL_LIST).unwrap()["messages"].as_array_mut().unwrap().push(json!({"messageId": REBUILT, "threadId": REBUILT}));
        let booking = fixture("gmail_answers")["messages"][REBUILT].take();
        f.answers.insert(format!("{}:{REBUILT}", google::GMAIL_MESSAGE), booking);
    }
    let before = fetched(0).len();
    let synced = sources::sync(&k.state, &reload(&k, GMAIL).await, &sources::SyncCtx::background()).await;
    assert_eq!((synced.status, synced.signals), ("waiting", 1), "{synced:?}");
    assert_eq!(fetched(before), [REBUILT.to_string(), ids[2].clone()]);

    // Once they can be read, one sync reads all five and none is fetched again
    {
        let mut f = k.fake.lock().unwrap();
        let readable = fixture("gmail_answers")["messages"][RAW].take();
        for id in &ids {
            f.answers.insert(format!("{}:{id}", google::GMAIL_MESSAGE), readable.clone());
        }
    }
    let synced = sources::sync(&k.state, &reload(&k, GMAIL).await, &sources::SyncCtx::background()).await;
    assert_eq!((synced.status, synced.events), ("ok", 5), "{synced:?}");
    let synced = sources::sync(&k.state, &reload(&k, GMAIL).await, &sources::SyncCtx::background()).await;
    assert_eq!((synced.status, synced.events), ("ok", 0), "{synced:?}");
}

/// Keeps who started each read, and finds nothing.
#[derive(Default)]
struct Asked(std::sync::Mutex<Vec<Started>>);

#[async_trait::async_trait]
impl LifeReader for Asked {
    async fn read(&self, req: &ReadRequest) -> Result<ReadOutput, ReadError> {
        self.0.lock().unwrap().push(req.started);
        Ok(ReadOutput::Signals(Vec::new()))
    }
}

/// A sync the person started that may make `calls` Composio calls, as the first read's (§6).
fn first_read(calls: u32) -> (sources::SyncCtx, Arc<Asked>) {
    let asked = Arc::new(Asked::default());
    (sources::SyncCtx { started: Started::Person, reader: Some(asked.clone()), calls: Some(Arc::new(sources::CallBudget::new(calls))) }, asked)
}

#[tokio::test]
async fn google_syncs_keep_the_first_reads_limits() {
    let k = kwant().await;
    let ids = five_wait_and_one_books(&k.fake);
    source(&k, GMAIL, "composio_gmail").await;
    source(&k, CALENDAR, "composio_calendar").await;

    // Three calls: the list and two mails, read by the first read's own reader as the person's
    let (ctx, asked) = first_read(3);
    let synced = sources::sync(&k.state, &reload(&k, GMAIL).await, &ctx).await;
    assert_eq!((synced.status, synced.events), ("waiting", 2), "{synced:?}");
    assert_eq!(executes(&k.fake).len(), 3);
    // The two mails say the same word for word, so the reader is asked once
    assert_eq!(*asked.0.lock().unwrap(), [Started::Person]);

    // None left: the calendar and the mail list aren't asked at all
    for id in [CALENDAR, GMAIL] {
        let synced = sources::sync(&k.state, &reload(&k, id).await, &ctx).await;
        assert_eq!((synced.status, synced.events, synced.signals), ("waiting", 0, 0), "{id}: {synced:?}");
    }
    assert_eq!(executes(&k.fake).len(), 3);

    // The next sync goes on with the rest: the two that were read aren't fetched again
    let (ctx, _) = first_read(50);
    let synced = sources::sync(&k.state, &reload(&k, GMAIL).await, &ctx).await;
    assert_eq!((synced.status, synced.events), ("ok", 4), "{synced:?}");
    let fetched: Vec<String> = executes_of(&k.fake, google::GMAIL_MESSAGE).iter().map(|a| a["message_id"].as_str().unwrap().to_string()).collect();
    assert_eq!(fetched, ids.iter().cloned().chain([RAW.to_string()]).collect::<Vec<_>>());
}

// ---- Calendar ----

#[tokio::test]
async fn calendar_events_become_ics_signals() {
    let k = kwant().await;
    let now = Utc::now();
    k.fake.lock().unwrap().answers.insert(google::CALENDAR_LIST.into(), calendar_answer(now));
    let row = source(&k, CALENDAR, "composio_calendar").await;

    let synced = sources::sync(&k.state, &row, &sources::SyncCtx::background()).await;
    assert_eq!(synced.status, "ok", "{synced:?}");
    assert_eq!(synced.events, 4, "the event 400 days out is outside the window: {synced:?}");
    assert_eq!(synced.signals, 3, "the standup is no Life event: {synced:?}");

    let found = signals(&k, CALENDAR).await;
    assert!(found.iter().all(|s| s.2 == "ics"), "{found:?}");
    let refs: BTreeSet<&str> = found.iter().map(|s| s.3.as_str()).collect();
    assert_eq!(refs, BTreeSet::from(["gcal:evtdentist01", "gcal:evtlisbon01", "gcal:evtmara01"]));
    let dentist = found.iter().find(|s| s.3 == "gcal:evtdentist01").unwrap();
    assert_eq!(dentist.4["place"]["quote"], "LOCATION:Zobna ordinacija Example, Ljubljana");

    // One read: the primary calendar, single events, the window, at most 250
    let reads = executes_of(&k.fake, google::CALENDAR_LIST);
    assert_eq!(reads.len(), 1);
    assert_eq!(reads[0]["calendarId"], "primary");
    assert_eq!(reads[0]["singleEvents"], true);
    assert_eq!(reads[0]["maxResults"], 250);
    for key in ["timeMin", "timeMax"] {
        let t = reads[0][key].as_str().unwrap_or_default();
        assert!(DateTime::parse_from_rfc3339(t).is_ok(), "{key}: {t}");
    }

    // The tile: what it saw, and that it may send after a yes
    let (s, v) = call(&k.app, "GET", "/api/life/sources", None).await;
    assert_eq!(s, StatusCode::OK);
    let tile = v["sources"].as_array().unwrap().iter().find(|t| t["id"] == CALENDAR).unwrap().clone();
    assert_eq!(tile["seen"]["events"], 3, "{tile}");
    assert_eq!(tile["seen"]["trips"], 1, "{tile}");
    assert_eq!(tile["sends"], true);
    assert_eq!(tile["meta"], "Reads to learn · sends only when you tap Send · sign-in kept by Composio");
    // Syncing again re-reads (one billed read) and adds no signal twice
    let again = sources::sync(&k.state, &reload(&k, CALENDAR).await, &sources::SyncCtx::background()).await;
    assert_eq!((again.status, again.signals), ("ok", 3), "{again:?}");
    assert_eq!(signals(&k, CALENDAR).await.len(), 3);
}

#[tokio::test]
async fn reconnect_on_401() {
    let k = kwant().await;
    answer_gmail(&k.fake);
    save_key(&k, "ak_badLifeKey0123456789").await;
    for (id, kind) in [(GMAIL, "composio_gmail"), (CALENDAR, "composio_calendar")] {
        let row = source(&k, id, kind).await;
        let synced = sources::sync(&k.state, &row, &sources::SyncCtx::background()).await;
        assert_eq!(synced.status, "reconnect", "{kind}: {synced:?}");
        assert_eq!(synced.signals, 0);
        let row = reload(&k, id).await;
        assert_eq!(row.last_status.as_deref(), Some("reconnect"), "{kind}");
        assert!(row.last_sync_at.is_some(), "{kind}: a failed sync still waits 4 h, no retry storm");
        let error = row.last_error.unwrap_or_default();
        assert!(error.contains("Sign in to this app again"), "{kind}: {error}");
        assert!(!error.contains("ak_"), "{kind}: the key is never shown");
    }
    assert!(executes(&k.fake).is_empty(), "a refused key reads nothing");
    assert!(signals(&k, GMAIL).await.is_empty());

    // No key at all: reconnect too, and Composio isn't asked
    let (url, fake) = life_fake::start().await;
    let k = kwant_at(&url, fake, None).await;
    let row = source(&k, GMAIL, "composio_gmail").await;
    let synced = sources::sync(&k.state, &row, &sources::SyncCtx::background()).await;
    assert_eq!(synced.status, "reconnect", "{synced:?}");
    assert!(hits(&k.fake).is_empty());
}

// ---- §5.8 every 4 h ----

#[tokio::test]
async fn composio_kinds_sync_every_4h() {
    assert_eq!(COMPOSIO_SYNC_EVERY_HOURS, 4);
    let k = kwant().await;
    let p = pool(&k).await;
    sqlx::query("INSERT INTO life_spaces (id, space_id, on_, updated_at) VALUES ('ls-1', ?, 1, ?)").bind(space().as_str()).bind(Utc::now()).execute(&p).await.unwrap();
    p.close().await;
    let now = Utc::now();
    let row = |id: &str, kind: &str| LifeSourceRow {
        id: id.into(),
        space_id: space().as_str().to_string(),
        kind: kind.into(),
        label: id.into(),
        config: "{}".into(),
        enabled: true,
        etag: None,
        last_sync_at: None,
        last_status: None,
        last_error: None,
        created_at: now,
    };
    // (id, kind, last sync hours ago)
    let rows: [(&str, &str, Option<i64>); 7] = [
        ("gmail_1h", "composio_gmail", Some(1)),
        ("gmail_5h", "composio_gmail", Some(5)),
        ("cal_3h", "composio_calendar", Some(3)),
        ("cal_never", "composio_calendar", None),
        ("ics_1h", "ics", Some(1)),
        ("mailbox_never", "mailbox", None),
        ("notion_never", "composio_notion", None),
    ];
    for (id, kind, ago) in rows {
        k.state.db.life_source_add(&row(id, kind)).await.unwrap();
        if let Some(h) = ago {
            k.state.db.life_source_synced(id, None, "ok", None, now - Duration::hours(h)).await.unwrap();
        }
    }
    let due = |at: DateTime<Utc>| {
        let db = k.state.db.clone();
        async move { db.life_sources_due(at, 50).await.unwrap().into_iter().map(|r| r.id).collect::<BTreeSet<String>>() }
    };
    let ids = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<BTreeSet<String>>();
    // Links and mailboxes stay on 30 minutes; Gmail and Calendar wait 4 h; Notion was never read
    assert_eq!(due(now).await, ids(&["gmail_5h", "cal_never", "ics_1h", "mailbox_never", "notion_never"]));
    assert_eq!(due(now + Duration::minutes(61)).await, ids(&["gmail_5h", "cal_3h", "cal_never", "ics_1h", "mailbox_never", "notion_never"]));
    assert_eq!(
        due(now + Duration::hours(3) + Duration::minutes(1)).await,
        ids(&["gmail_1h", "gmail_5h", "cal_3h", "cal_never", "ics_1h", "mailbox_never", "notion_never"])
    );
    // Never synced comes first
    let first = k.state.db.life_sources_due(now, 50).await.unwrap();
    assert!(first[0].last_sync_at.is_none(), "{:?}", first[0]);
}

// ---- §5.7.4 thread and reply addresses ----

#[tokio::test]
async fn gmail_stores_thread_reply_addrs_only_for_signals() {
    let k = kwant().await;
    answer_gmail(&k.fake);
    let row = source(&k, GMAIL, "composio_gmail").await;
    sources::sync(&k.state, &row, &sources::SyncCtx::background()).await;

    let kept = threads(&k).await;
    let found = signals(&k, GMAIL).await;
    assert_eq!(kept.len(), 2, "only the two mails that made a signal: {kept:?}");
    let signal_ids: BTreeSet<&str> = found.iter().map(|s| s.0.as_str()).collect();
    assert!(kept.iter().all(|t| signal_ids.contains(t.0.as_str())), "{kept:?}");
    let thread_ids: Vec<&str> = kept.iter().map(|t| t.1.as_str()).collect();
    assert_eq!(thread_ids, ["18c1a0000000b001", "18c1a0000000b002"], "never the newsletter's or the personal mail's thread");

    let tap = &kept[0];
    assert!(tap.2.as_deref().is_some_and(|m| m.contains("booking-qx7tap@flytap.com")), "{tap:?}");
    assert_eq!(tap.3, json!([{"addr": "booking@flytap.com", "via": "from"}]));
    let stay = &kept[1];
    assert!(stay.2.as_deref().is_some_and(|m| m.contains("stay-hx5521@booking.com")), "{stay:?}");
    assert_eq!(stay.3, json!([{"addr": "stay@hotel-bled.example", "via": "reply_to", "new_to_you": true}, {"addr": "noreply@booking.com", "via": "from"}]));

    // Ids and addresses only: no subject, no body
    let p = pool(&k).await;
    let cols: Vec<(String,)> = sqlx::query_as("SELECT name FROM pragma_table_info('life_mail_threads') ORDER BY cid").fetch_all(&p).await.unwrap();
    let all: Vec<(String,)> = sqlx::query_as("SELECT signal_id || thread_id || COALESCE(message_id, '') || reply_addrs FROM life_mail_threads").fetch_all(&p).await.unwrap();
    p.close().await;
    let cols: Vec<String> = cols.into_iter().map(|(c,)| c).collect();
    assert_eq!(cols, ["signal_id", "space_id", "thread_id", "message_id", "reply_addrs", "created_at"]);
    for (text,) in all {
        for word in ["HX5521 is confirmed", "QX7TAP is confirmed", "Hello Ana"] {
            assert!(!text.contains(word), "{text}");
        }
    }
}

#[tokio::test]
async fn reply_to_other_domain_is_new_to_you() {
    let fx = fixture("gmail_answers");
    let raw = google::rebuild_rfc822(&fx["messages"][REBUILT]).expect("a rebuilt mail");
    let addrs = google::reply_addrs(&raw);
    let pairs: Vec<(&str, bool)> = addrs.iter().map(|a| (a.addr.as_str(), a.new_to_you)).collect();
    assert_eq!(pairs, [("stay@hotel-bled.example", true), ("noreply@booking.com", false)]);

    let k = kwant().await;
    answer_gmail(&k.fake);
    let row = source(&k, GMAIL, "composio_gmail").await;
    sources::sync(&k.state, &row, &sources::SyncCtx::background()).await;
    let db = &k.state.db;
    let sp = space();
    assert!(!db.life_addr_known(sp.as_str(), "stay@hotel-bled.example").await.unwrap(), "a Reply-To on another domain stays new to you");
    assert!(db.life_addr_known(sp.as_str(), "noreply@booking.com").await.unwrap());
    assert!(db.life_addr_known(sp.as_str(), " Booking@FlyTap.com ").await.unwrap());
    assert!(!db.life_addr_known(sp.as_str(), "friend@mail.example").await.unwrap(), "the personal mail made no signal, so its sender isn't kept");
    assert!(!db.life_addr_known("spc_other", "noreply@booking.com").await.unwrap(), "per space");
}

#[tokio::test]
async fn rebuilt_mail_keeps_header_order_or_is_uncertain() {
    let fx = fixture("gmail_answers");

    // Google's own fail on top, a forged pass under it: both kept, in order
    let forged = &fx["rebuilt_forged_below"];
    let text = String::from_utf8(google::rebuild_rfc822(forged).unwrap()).unwrap();
    let fail = text.find("dmarc=fail").expect("the fail is kept");
    let pass = text.find("dmarc=pass").expect("the pass is kept");
    assert!(fail < pass, "{text}");
    assert!(text.starts_with("Authentication-Results: mx.google.com; dmarc=fail"), "{text}");
    let k = kwant().await;
    answer_one(&k.fake, forged);
    let row = source(&k, GMAIL, "composio_gmail").await;
    let synced = sources::sync(&k.state, &row, &sources::SyncCtx::background()).await;
    assert_eq!((synced.status, synced.signals), ("ok", 1), "{synced:?}");
    let found = signals(&k, GMAIL).await;
    assert_eq!(all_uncertain(&found[0].4), Some(true), "the topmost result failed: {:?}", found[0].4);

    // Headers as a map: their order is lost, so no Authentication-Results at all
    let mapped = &fx["rebuilt_map_headers"];
    let text = String::from_utf8(google::rebuild_rfc822(mapped).unwrap()).unwrap();
    assert!(!text.contains("Authentication-Results"), "{text}");
    assert!(text.contains("From: Booking.com <noreply@booking.com>"), "{text}");
    let k = kwant().await;
    answer_one(&k.fake, mapped);
    let row = source(&k, GMAIL, "composio_gmail").await;
    let synced = sources::sync(&k.state, &row, &sources::SyncCtx::background()).await;
    assert_eq!((synced.status, synced.signals), ("ok", 1), "{synced:?}");
    let found = signals(&k, GMAIL).await;
    assert_eq!(all_uncertain(&found[0].4), Some(true), "no DMARC result: {:?}", found[0].4);

    // The same mail with its headers in order and Google's pass is certain
    let k = kwant().await;
    answer_one(&k.fake, &fx["messages"][REBUILT]);
    let row = source(&k, GMAIL, "composio_gmail").await;
    sources::sync(&k.state, &row, &sources::SyncCtx::background()).await;
    assert_eq!(all_uncertain(&signals(&k, GMAIL).await[0].4), Some(false));

    // Nothing to rebuild from: no From
    assert!(google::rebuild_rfc822(&json!({"payload": {"headers": [{"name": "Subject", "value": "x"}]}})).is_none());
}

// ---- §5.6 Disconnect and forget ----

/// Gmail and Calendar sources, both synced.
async fn both_synced(k: &Kwant) {
    answer_gmail(&k.fake);
    k.fake.lock().unwrap().answers.insert(google::CALENDAR_LIST.into(), calendar_answer(Utc::now()));
    for (id, kind) in [(GMAIL, "composio_gmail"), (CALENDAR, "composio_calendar")] {
        let row = source(k, id, kind).await;
        let synced = sources::sync(&k.state, &row, &sources::SyncCtx::background()).await;
        assert_eq!(synced.status, "ok", "{kind}: {synced:?}");
    }
}

#[tokio::test]
async fn disconnect_and_forget_removes_what_it_learned() {
    let k = kwant().await;
    both_synced(&k).await;
    let gmail_signals: Vec<String> = signals(&k, GMAIL).await.into_iter().map(|s| s.0).collect();
    assert_eq!(gmail_signals.len(), 2);
    let p = pool(&k).await;
    let gmail_moments: Vec<(String,)> =
        sqlx::query_as("SELECT DISTINCT moment_id FROM life_signals WHERE source_id = ? AND moment_id IS NOT NULL").bind(GMAIL).fetch_all(&p).await.unwrap();
    p.close().await;
    assert!(!gmail_moments.is_empty());
    let calendar_moments = count(&k, "SELECT COUNT(DISTINCT moment_id) FROM life_signals WHERE source_id = ?", CALENDAR).await;
    assert!(count(&k, "SELECT COUNT(*) FROM life_mail_seen WHERE source_id = ?", GMAIL).await > 0);

    let (s, v) = call(&k.app, "DELETE", &format!("/api/life/sources/{GMAIL}?forget=true"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT, "{v}");

    assert!(k.state.db.life_source(space().as_str(), GMAIL).await.unwrap().is_none());
    assert!(signals(&k, GMAIL).await.is_empty());
    assert!(threads(&k).await.is_empty());
    assert_eq!(count(&k, "SELECT COUNT(*) FROM life_mail_seen WHERE source_id = ?", GMAIL).await, 0);
    for id in &gmail_signals {
        assert_eq!(count(&k, "SELECT COUNT(*) FROM life_facts WHERE signal_id = ?", id).await, 0);
    }
    for (m,) in &gmail_moments {
        assert_eq!(count(&k, "SELECT COUNT(*) FROM life_moments WHERE id = ?", m).await, 0, "a Moment only Gmail made goes");
        assert_eq!(count(&k, "SELECT COUNT(*) FROM life_facts WHERE moment_id = ?", m).await, 0);
    }
    // Calendar keeps what it found
    assert_eq!(signals(&k, CALENDAR).await.len(), 3);
    assert_eq!(count(&k, "SELECT COUNT(DISTINCT moment_id) FROM life_signals WHERE source_id = ?", CALENDAR).await, calendar_moments);

    // A plain remove keeps what the source found
    let (s, _) = call(&k.app, "DELETE", &format!("/api/life/sources/{CALENDAR}"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert!(k.state.db.life_source(space().as_str(), CALENDAR).await.unwrap().is_none());
    assert_eq!(signals(&k, CALENDAR).await.len(), 3);

    // A sync that was still running when the source went writes nothing
    let gone = sources::sync(&k.state, &gone_gmail(), &sources::SyncCtx::background()).await;
    assert_eq!(gone.status, "gone", "{gone:?}");
    assert!(signals(&k, GMAIL).await.is_empty());
    assert!(threads(&k).await.is_empty());
}

/// `source_id` says the same Lisbon stay's check-in is at `value`.
async fn says(k: &Kwant, source_id: &str, value: &str) -> String {
    let at = |d: i64| Utc::now() + Duration::days(d);
    let signal = NewSignal {
        source_id: source_id.into(),
        source_ref: format!("{source_id}-stay"),
        kind: SignalKind::Lodging,
        strong_key: Some(format!("{source_id}-stay")),
        fields: BTreeMap::from([("hotel.checkin".to_string(), SignalField { value: value.into(), quote: format!("{source_id} says {value}"), uncertain: false })]),
        source_label: source_id.into(),
        parsed_by: "jsonld".into(),
        observed_at: Utc::now(),
        moment: MomentHint { title: "Lisbon".into(), starts_at: at(30), ends_at: Some(at(33)), tz: "Europe/Lisbon".into(), subject: Some("Lisbon".into()), kind: None },
    };
    k.state.db.life_ingest_signal(&space(), signal).await.unwrap().moment_id.expect("a trip")
}

/// The trip and its only fact.
async fn trip(k: &Kwant, id: &str) -> (LifeMoment, LifeFact) {
    let mut facts = k.state.db.life_facts(&space(), id).await.unwrap();
    assert_eq!(facts.len(), 1, "{facts:?}");
    (k.state.db.life_moment(&space(), id).await.unwrap().unwrap(), facts.remove(0))
}

#[tokio::test]
async fn forget_takes_its_disagreement_out_of_a_fact() {
    let k = kwant().await;
    source(&k, GMAIL, "composio_gmail").await;
    let id = says(&k, CALENDAR, "15:00").await;
    assert_eq!(says(&k, GMAIL, "16:00").await, id, "one trip");
    let (before, asked) = trip(&k, &id).await;
    assert!(asked.uncertain && asked.conflict.as_deref().is_some_and(|c| c.contains("16:00")), "{asked:?}");

    assert!(k.state.db.life_source_forget(space().as_str(), GMAIL).await.unwrap().source);

    let (after, fact) = trip(&k, &id).await;
    assert_eq!((fact.value.as_str(), fact.uncertain, fact.conflict.as_deref()), ("15:00", false, None), "{fact:?}");
    assert_eq!(after.version, before.version, "the same value, so a yes to it holds");
}

#[tokio::test]
async fn forget_leaves_the_other_sources_answer() {
    let k = kwant().await;
    source(&k, GMAIL, "composio_gmail").await;
    let id = says(&k, GMAIL, "16:00").await;
    assert_eq!(says(&k, CALENDAR, "15:00").await, id, "one trip");
    let (db, sp) = (&k.state.db, space());
    db.life_apply(&sp, &id, Event::LeadReached).await.unwrap().unwrap();
    db.life_apply(&sp, &id, Event::StepsSettled).await.unwrap().unwrap();
    let (m, asked) = trip(&k, &id).await;
    assert_eq!(asked.value, "16:00", "{asked:?}");
    assert_eq!(db.life_accept(&sp, &id, m.version).await.unwrap(), AcceptOutcome::Accepted);

    assert!(db.life_source_forget(sp.as_str(), GMAIL).await.unwrap().source);

    let (after, fact) = trip(&k, &id).await;
    assert_eq!((fact.value.as_str(), fact.uncertain, fact.conflict.as_deref()), ("15:00", false, None), "{fact:?}");
    assert_eq!(fact.quote, format!("{CALENDAR} says 15:00"));
    // The yes was to the other time
    assert_eq!((after.version, after.state(), after.accepted_by), (m.version + 1, Some(State::Ready), None));
}

/// The Gmail row as a sync that started before the removal still holds it.
fn gone_gmail() -> LifeSourceRow {
    LifeSourceRow {
        id: GMAIL.into(),
        space_id: space().as_str().to_string(),
        kind: "composio_gmail".into(),
        label: "gmail".into(),
        config: json!({"toolkit": "gmail", "user": USER}).to_string(),
        enabled: true,
        etag: None,
        last_sync_at: None,
        last_status: None,
        last_error: None,
        created_at: Utc::now(),
    }
}

#[tokio::test]
async fn delete_composio_source_deletes_life_account() {
    let k = kwant().await;
    k.fake.lock().unwrap().connected.insert((USER.to_string(), "gmail".to_string()));

    // Not connected yet: no row
    let (s, v) = call(&k.app, "POST", "/api/life/sources", Some(json!({"kind": "composio_calendar"}))).await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    assert_eq!(v["error"], "not_connected");
    assert!(k.state.db.life_sources(space().as_str()).await.unwrap().is_empty());

    // Connected: the row keeps Life's account id, never a key
    let (s, v) = call(&k.app, "POST", "/api/life/sources", Some(json!({"kind": "composio_gmail"}))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let id = v["id"].as_str().unwrap().to_string();
    let row = reload(&k, &id).await;
    let config: Value = serde_json::from_str(&row.config).unwrap();
    assert_eq!(config["account_id"], "ca_gmail");
    assert_eq!(config["user"], USER);
    assert_eq!(config["toolkit"], "gmail");
    assert!(!row.config.contains("ak_"), "{}", row.config);
    assert_eq!(row.label, "Gmail");
    let (s, v) = call(&k.app, "POST", "/api/life/sources", Some(json!({"kind": "composio_gmail"}))).await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    assert_eq!(v["error"], "already_added");

    // Remove: Life's Gmail account on Composio goes too, with Life's key
    let (s, v) = call(&k.app, "DELETE", &format!("/api/life/sources/{id}"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT, "{v}");
    let deletes: Vec<_> = hits(&k.fake).into_iter().filter(|h| h.method == "DELETE").collect();
    assert_eq!(deletes.len(), 1, "{deletes:?}");
    assert_eq!(deletes[0].path, "/api/v3.1/connected_accounts/ca_gmail");
    assert_eq!(deletes[0].key, LIFE_KEY);
    assert!(k.state.db.life_source(space().as_str(), &id).await.unwrap().is_none());
}

#[tokio::test]
async fn composio_unreachable_reports_left() {
    let (_url, fake) = life_fake::start().await;
    common::no_network_scans();
    // Nothing listens on port 1
    let k = kwant_at("http://127.0.0.1:1", fake, Some(LIFE_KEY)).await;
    source(&k, GMAIL, "composio_gmail").await;
    source(&k, CALENDAR, "composio_calendar").await;

    let (s, v) = call(&k.app, "DELETE", &format!("/api/life/sources/{GMAIL}?forget=true"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["composio_left"], json!(["gmail"]));
    assert_eq!(v["message"], "Remove kwant Life's Gmail at composio.dev too");
    assert!(k.state.db.life_source(space().as_str(), GMAIL).await.unwrap().is_none(), "the row goes anyway");

    let (s, v) = call(&k.app, "DELETE", &format!("/api/life/sources/{CALENDAR}"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["composio_left"], json!(["googlecalendar"]));
    assert_eq!(v["message"], "Remove kwant Life's Google Calendar at composio.dev too");
    assert!(k.state.db.life_sources(space().as_str()).await.unwrap().is_empty());
}

// ---- Forget Life ----

#[tokio::test]
async fn forget_clears_life_mail_threads() {
    let k = kwant().await;
    both_synced(&k).await;
    assert_eq!(threads(&k).await.len(), 2);
    k.state.db.life_forget(&space()).await.unwrap();
    assert!(threads(&k).await.is_empty());
    assert!(signals(&k, GMAIL).await.is_empty());
}
