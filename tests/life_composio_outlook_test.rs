//! kwant Life's Outlook mail and calendar through Life's own Composio (onboarding spec §5.3, wave
//! 3, slice G1l), rule for rule as `life_composio_google_test` tests Gmail and Google Calendar:
//! only booking senders' mails are fetched, each goes through the mail gate and stays uncertain
//! (no trusted server), calendar events become `ics` signals, both kinds sync every 4 h, and
//! "Disconnect and forget" removes what a source taught Life. A fake Composio API
//! (`tests/life_fake`) answers with synthetic fixtures; nothing here reaches the network beyond
//! 127.0.0.1 and no model is called.

mod common;
mod life_fake;

use axum::{http::StatusCode, Router};
use chrono::{DateTime, Duration, Utc};
use common::call;
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{
        life::SignalField,
        life_sources::{LifeSourceRow, COMPOSIO_SYNC_EVERY_HOURS},
        spaces::SpaceId,
        Database,
    },
    life::composio as lc,
    life::moments::SignalKind,
    life::reader::{LifeReader, Proposal, ReadError, ReadOutput, ReadRequest, Started},
    life::sources::{self, google, mail, outlook},
    mcp::composio::ComposioApi,
    router::LayaRouter,
    sandbox::credentials::CredentialStore,
    server::{create_router, AppState},
    tools::ToolRunner,
};
use life_fake::{hits, Shared};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use tempfile::{tempdir, TempDir};

const LIFE_KEY: &str = "ak_LifeOwnProjectKey0123456789";
const INSTALL: &str = "0a1b2c3d";
const USER: &str = "kwant-life-0a1b2c3d-spc_default";
const MAIL: &str = "lsrc_test_outlook_mail";
const CALENDAR: &str = "lsrc_test_outlook_calendar";
const KINDS: [(&str, &str); 2] = [(MAIL, "composio_outlook_mail"), (CALENDAR, "composio_outlook_calendar")];
const TZ: &str = "Europe/Ljubljana";

const FLIGHT: &str = "AAMkAGI0flightQX7TAP-0001_AAA=";
const STAY: &str = "AAMkAGI0stayHX5521-0002_AAA=";
const NEWSLETTER: &str = "AAMkAGI0newsTAP-0003_AAA=";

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

/// An Outlook source row as `sources::add` writes it.
fn row_of(id: &str, kind: &str) -> LifeSourceRow {
    LifeSourceRow {
        id: id.into(),
        space_id: space().as_str().to_string(),
        kind: kind.into(),
        label: kind.into(),
        config: json!({"toolkit": "outlook", "user": USER, "key_source": "vault", "account_id": "ca_outlook", "people": false}).to_string(),
        enabled: true,
        etag: None,
        last_sync_at: None,
        last_status: None,
        last_error: None,
        created_at: Utc::now(),
    }
}

async fn source(k: &Kwant, id: &str, kind: &str) -> LifeSourceRow {
    let row = row_of(id, kind);
    k.state.db.life_source_add(&row).await.unwrap();
    row
}

async fn reload(k: &Kwant, id: &str) -> LifeSourceRow {
    k.state.db.life_source(space().as_str(), id).await.unwrap().expect("the source")
}

/// The fake answers Outlook mail with `outlook_answers.json`: the list, then each message.
fn answer_mail(fake: &Shared) {
    let fx = fixture("outlook_answers");
    let mut f = fake.lock().unwrap();
    f.answers.insert(outlook::MAIL_LIST.into(), fx["list"].clone());
    for (id, m) in fx["messages"].as_object().unwrap() {
        f.answers.insert(format!("{}:{id}", outlook::MAIL_MESSAGE), m.clone());
    }
}

/// The fake answers Outlook mail with one message, `message`.
fn answer_one(fake: &Shared, message: &Value) {
    let id = message["id"].as_str().unwrap();
    let mut f = fake.lock().unwrap();
    f.answers.insert(outlook::MAIL_LIST.into(), json!({"value": [{"id": id, "from": message["from"]}]}));
    f.answers.insert(format!("{}:{id}", outlook::MAIL_MESSAGE), message.clone());
}

/// A kwant whose Outlook mail holds only `message`, synced once.
async fn synced_one(message: &Value) -> (Kwant, sources::Synced) {
    let k = kwant().await;
    answer_one(&k.fake, message);
    let row = source(&k, MAIL, "composio_outlook_mail").await;
    let synced = sources::sync(&k.state, &row, &sources::SyncCtx::background()).await;
    (k, synced)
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

async fn seen_refs(k: &Kwant) -> BTreeSet<String> {
    let p = pool(k).await;
    let seen: Vec<(String,)> = sqlx::query_as("SELECT ref FROM life_mail_seen WHERE source_id = ? AND ref LIKE 'outlook:%'").bind(MAIL).fetch_all(&p).await.unwrap();
    p.close().await;
    seen.into_iter().map(|(r,)| r).collect()
}

/// Outlook's calendar view, around `now`, with times in UTC as asked: a timed appointment
/// with a place, a 3-day trip, a birthday (one occurrence of its series), a meeting Life ignores,
/// an all-day event that repeats every week, and one far outside the window.
fn calendar_answer(now: DateTime<Utc>) -> Value {
    let day = |d: i64| (now + Duration::days(d)).format("%Y-%m-%d").to_string();
    let at = |d: i64, h: u32| json!({"dateTime": format!("{}T{h:02}:00:00.0000000", day(d)), "timeZone": "UTC"});
    let event = |id: &str, subject: &str, place: &str, start: Value, end: Value, all_day: bool| {
        json!({"id": id, "iCalUId": format!("uid-{id}"), "subject": subject, "location": {"displayName": place}, "start": start, "end": end,
               "isAllDay": all_day, "isCancelled": false, "type": "singleInstance", "originalStartTimeZone": "Central Europe Standard Time"})
    };
    let mut events = vec![
        event("evtDentist01=", "Dentist", "Zobna ordinacija Example, Ljubljana", at(10, 10), at(10, 11), false),
        event("evtLisbon01=", "Lisbon", "Lisbon", at(30, 0), at(33, 0), true),
        event("evtMara01=", "Mara's birthday", "", at(20, 0), at(21, 0), true),
        event("evtStandup01=", "Standup", "", at(2, 10), at(2, 11), false),
        event("evtFar01=", "Dentist", "Ljubljana", at(400, 10), at(400, 11), false),
    ];
    events[2]["type"] = json!("occurrence");
    events[2]["seriesMasterId"] = json!("serMara01=");
    for week in 0..3 {
        let mut e = event(&format!("evtCake0{week}="), "Birthday cake duty", "", at(3 + 7 * week, 0), at(4 + 7 * week, 0), true);
        e["type"] = json!("occurrence");
        e["seriesMasterId"] = json!("serCake01=");
        events.push(e);
    }
    json!({"@odata.context": "https://graph.microsoft.com/v1.0/$metadata#users('ana')/calendarView", "value": events})
}

fn answer_calendar(fake: &Shared) {
    fake.lock().unwrap().answers.insert(outlook::CALENDAR_VIEW.into(), calendar_answer(Utc::now()));
}

// ---- §5.3 Outlook mail through the mail gate ----

#[tokio::test]
async fn outlook_mail_goes_through_the_mail_gate() {
    let k = kwant().await;
    answer_mail(&k.fake);
    let row = source(&k, MAIL, "composio_outlook_mail").await;

    let synced = sources::sync(&k.state, &row, &sources::SyncCtx::background()).await;
    assert_eq!(synced.status, "ok", "{synced:?}");
    assert_eq!((synced.events, synced.signals), (3, 2), "three booking senders' mails read, two bookings found: {synced:?}");

    let found = signals(&k, MAIL).await;
    let kinds: Vec<&str> = found.iter().map(|s| s.1.as_str()).collect();
    assert_eq!(kinds, ["flight", "lodging"]);
    for (_, kind, parsed_by, _, fields) in &found {
        assert_eq!(parsed_by, "jsonld", "{kind}");
        assert_eq!(all_uncertain(fields), Some(true), "no server is trusted for Outlook, so the {kind} waits for the person: {fields}");
    }
    assert_eq!(
        count(&k, "SELECT COUNT(*) FROM life_facts WHERE uncertain = 0 AND signal_id IN (SELECT id FROM life_signals WHERE source_id = ?)", MAIL).await,
        0
    );
    assert_eq!(seen_refs(&k).await, [FLIGHT, STAY, NEWSLETTER].map(|id| format!("outlook:{id}")).into());

    // The next sync lists again but fetches no message twice, in the session it kept
    let row = reload(&k, MAIL).await;
    let config: Value = serde_json::from_str(&row.config).unwrap();
    assert!(config["session_id"].as_str().is_some_and(|s| s.starts_with("sess_")), "{config}");
    let again = sources::sync(&k.state, &row, &sources::SyncCtx::background()).await;
    assert_eq!((again.status, again.events, again.signals), ("ok", 0, 0), "{again:?}");
    assert_eq!(executes_of(&k.fake, outlook::MAIL_MESSAGE).len(), 3);
    assert_eq!(executes_of(&k.fake, outlook::MAIL_LIST).len(), 2);
    assert_eq!(signals(&k, MAIL).await.len(), 2);
}

#[tokio::test]
async fn outlook_fetches_only_booking_senders_and_sets_top() {
    let k = kwant().await;
    answer_mail(&k.fake);
    let row = source(&k, MAIL, "composio_outlook_mail").await;
    let before = Utc::now();
    sources::sync(&k.state, &row, &sources::SyncCtx::background()).await;

    // The list: the Inbox's last 14 days, ids and senders only, `top` always set
    let lists = executes_of(&k.fake, outlook::MAIL_LIST);
    assert_eq!(lists.len(), 1);
    assert_eq!(lists[0]["folder"], "inbox");
    assert_eq!(lists[0]["top"], json!(500));
    assert_eq!(lists[0]["select"], json!(["id", "from"]), "no subject, no text");
    assert!(lists[0].get("search").is_none(), "a search would drop the filter");
    let filter = lists[0]["filter"].as_str().unwrap();
    let since = DateTime::parse_from_rfc3339(filter.strip_prefix("receivedDateTime ge ").expect(filter)).unwrap().with_timezone(&Utc);
    assert!((before - Duration::days(14) - since).num_seconds().abs() <= 60, "{filter}");

    // One message per call: never the personal mail, a look-alike domain, one without a sender
    // or a bad id, and never one twice
    let messages = executes_of(&k.fake, outlook::MAIL_MESSAGE);
    let ids: Vec<&str> = messages.iter().map(|m| m["message_id"].as_str().unwrap()).collect();
    assert_eq!(ids, [FLIGHT, STAY, NEWSLETTER]);
    for m in &messages {
        let fields: Vec<&str> = m["select"].as_array().unwrap().iter().map(|f| f.as_str().unwrap()).collect();
        assert!(fields.contains(&"internetMessageHeaders") && fields.contains(&"body"), "{fields:?}");
        assert!(!fields.iter().any(|f| f.to_lowercase().contains("attachment")), "{fields:?}");
    }
    // Only Outlook's read slugs, none of them a send
    let slugs: BTreeSet<String> = executes(&k.fake).into_iter().map(|(s, _)| s).collect();
    assert_eq!(slugs, BTreeSet::from([outlook::MAIL_LIST.to_string(), outlook::MAIL_MESSAGE.to_string()]));

    // Many bookings: at most 50 messages fetched in one sync, and the next one reads the rest
    let k = kwant().await;
    let many: Vec<Value> = (0..80).map(|i| json!({"id": format!("AAMkMany{i:04}="), "from": {"emailAddress": {"address": "noreply@booking.com"}}})).collect();
    k.fake.lock().unwrap().answers.insert(outlook::MAIL_LIST.into(), json!({"value": many}));
    let row = source(&k, MAIL, "composio_outlook_mail").await;
    let synced = sources::sync(&k.state, &row, &sources::SyncCtx::background()).await;
    assert_eq!(synced.status, "ok", "{synced:?}");
    assert_eq!(executes_of(&k.fake, outlook::MAIL_MESSAGE).len(), 50);
    sources::sync(&k.state, &reload(&k, MAIL).await, &sources::SyncCtx::background()).await;
    let fetched: BTreeSet<String> = executes_of(&k.fake, outlook::MAIL_MESSAGE).iter().map(|m| m["message_id"].as_str().unwrap().to_string()).collect();
    assert_eq!((executes_of(&k.fake, outlook::MAIL_MESSAGE).len(), fetched.len()), (80, 80));
}

/// Keeps what it was asked and finds one flight in it.
#[derive(Default)]
struct OneFlight {
    asked: Mutex<Vec<ReadRequest>>,
}

#[async_trait::async_trait]
impl LifeReader for OneFlight {
    async fn read(&self, req: &ReadRequest) -> Result<ReadOutput, ReadError> {
        self.asked.lock().unwrap().push(req.clone());
        let field = |v: &str| SignalField { value: v.into(), quote: v.into(), uncertain: false };
        let fields = BTreeMap::from([("depart_at".to_string(), field("2027-01-10T09:30")), ("booking_ref".to_string(), field("QX7TAP"))]);
        Ok(ReadOutput::Signals(vec![Proposal { kind: SignalKind::Flight, fields }]))
    }
}

#[tokio::test]
async fn outlook_newsletter_never_reaches_the_reader() {
    let fx = fixture("outlook_answers");
    let k = kwant().await;
    source(&k, MAIL, "composio_outlook_mail").await;
    let reader = OneFlight::default();
    let sp = space();
    let gate = |raw: Vec<u8>| {
        let (state, reader, sp) = (&k.state, &reader, &sp);
        async move { mail::ingest(state, sp, MAIL, &raw, outlook::TRUSTED, reader, Started::Background).await.unwrap() }
    };

    // Outlook removes the booking's script, so the reader reads the mail's words, and what it
    // finds is uncertain
    let raw = outlook::message_bytes(&fx["scripts_removed"]).expect("a rebuilt mail");
    let out = gate(raw).await;
    assert_eq!(out.way, mail::Way::Reader);
    assert_eq!(out.ingested.len(), 1);
    {
        let asked = reader.asked.lock().unwrap();
        assert_eq!(asked.len(), 1);
        assert!(asked[0].text.contains("your booking QX7TAP is confirmed"), "{}", asked[0].text);
        assert!(!asked[0].text.contains("<p>"), "{}", asked[0].text);
    }
    let found = signals(&k, MAIL).await;
    assert_eq!(all_uncertain(&found[0].4), Some(true), "{:?}", found[0].4);

    // A newsletter from the same airline keeps the headers that say so
    let news = outlook::message_bytes(&fx["messages"][NEWSLETTER]).unwrap();
    let text = String::from_utf8(news.clone()).unwrap();
    for header in ["List-Unsubscribe: <https://www.flytap.com/unsubscribe?u=ana>", "List-Id: TAP deals", "Precedence: bulk"] {
        assert!(text.contains(header), "{text}");
    }
    assert_eq!(gate(news).await.way, mail::Way::Skipped("bulk mail"));

    // A mail whose headers didn't come can't be told from a newsletter: not read either
    let bare = outlook::message_bytes(&fx["headers_missing"]).unwrap();
    assert_eq!(gate(bare).await.way, mail::Way::Skipped("bulk mail"));
    assert_eq!(reader.asked.lock().unwrap().len(), 1, "only the booking was read");
}

#[tokio::test]
async fn outlook_mail_without_a_reader_waits_and_is_read_later() {
    // No Claude and no kwant AI here: the booking isn't marked read, so a later sync reads it
    let mut fx = fixture("outlook_answers");
    let (k, synced) = synced_one(&fx["scripts_removed"].take()).await;
    assert_eq!((synced.status, synced.events, synced.signals), ("waiting", 1, 0), "{synced:?}");
    assert!(seen_refs(&k).await.is_empty());
}

/// Five bookings only the reader can read, as separate messages.
fn five_for_the_reader(fake: &Shared) -> Vec<String> {
    let message = fixture("outlook_answers")["scripts_removed"].take();
    let ids: Vec<String> = (0..5).map(|i| format!("AAMkWaits{i:04}=")).collect();
    let mut f = fake.lock().unwrap();
    let list: Vec<Value> = ids.iter().map(|id| json!({"id": id, "from": message["from"]})).collect();
    f.answers.insert(outlook::MAIL_LIST.into(), json!({"value": list}));
    for id in &ids {
        let mut m = message.clone();
        m["id"] = json!(id);
        f.answers.insert(format!("{}:{id}", outlook::MAIL_MESSAGE), m);
    }
    ids
}

#[tokio::test]
async fn outlook_stops_fetching_when_the_reader_has_to_wait() {
    // Every fetch is a billed read. No reader here, so the other four would wait too
    let k = kwant().await;
    let ids = five_for_the_reader(&k.fake);
    let row = source(&k, MAIL, "composio_outlook_mail").await;
    let synced = sources::sync(&k.state, &row, &sources::SyncCtx::background()).await;
    assert_eq!((synced.status, synced.events, synced.signals), ("waiting", 1, 0), "{synced:?}");
    assert_eq!(executes_of(&k.fake, outlook::MAIL_MESSAGE).len(), 1, "one mail asked, the rest left for later");

    // The next sync asks once more, for the same mail: nothing was marked read or skipped
    let again = sources::sync(&k.state, &reload(&k, MAIL).await, &sources::SyncCtx::background()).await;
    assert_eq!((again.status, again.events), ("waiting", 1), "{again:?}");
    let fetched: Vec<String> = executes_of(&k.fake, outlook::MAIL_MESSAGE).iter().map(|m| m["message_id"].as_str().unwrap().to_string()).collect();
    assert_eq!(fetched, [ids[0].clone(), ids[0].clone()]);
    assert!(seen_refs(&k).await.is_empty());
}

/// Keeps who started each read, and finds nothing.
#[derive(Default)]
struct Asked(Mutex<Vec<Started>>);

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
async fn outlook_syncs_keep_the_first_reads_limits() {
    let k = kwant().await;
    let ids = five_for_the_reader(&k.fake);
    source(&k, MAIL, "composio_outlook_mail").await;
    source(&k, CALENDAR, "composio_outlook_calendar").await;

    // Three calls: the list and two mails, read by the first read's own reader as the person's
    let (ctx, asked) = first_read(3);
    let synced = sources::sync(&k.state, &reload(&k, MAIL).await, &ctx).await;
    assert_eq!((synced.status, synced.events), ("waiting", 2), "{synced:?}");
    assert_eq!(executes(&k.fake).len(), 3);
    // The two mails say the same word for word, so the reader is asked once
    assert_eq!(*asked.0.lock().unwrap(), [Started::Person]);

    // None left: the calendar and the mail list aren't asked at all
    for id in [CALENDAR, MAIL] {
        let synced = sources::sync(&k.state, &reload(&k, id).await, &ctx).await;
        assert_eq!((synced.status, synced.events, synced.signals), ("waiting", 0, 0), "{id}: {synced:?}");
    }
    assert_eq!(executes(&k.fake).len(), 3);

    // The next sync goes on with the rest: the two that were read aren't fetched again
    let (ctx, _) = first_read(50);
    let synced = sources::sync(&k.state, &reload(&k, MAIL).await, &ctx).await;
    assert_eq!((synced.status, synced.events), ("ok", 3), "{synced:?}");
    let fetched: Vec<String> = executes_of(&k.fake, outlook::MAIL_MESSAGE).iter().map(|m| m["message_id"].as_str().unwrap().to_string()).collect();
    assert_eq!(fetched, ids);
}

#[test]
fn outlook_one_unreadable_mail_does_not_hold_the_others() {
    let now = Utc::now();
    // The reader says every mail has to wait: no other is fetched
    for e in [
        ReadError::DailyLimit,
        ReadError::Light { until: now },
        ReadError::Paused { message: "This month's AI is used up.".into(), resets_at: None },
        ReadError::Unavailable,
        ReadError::SpendStop("Today's limit is reached.".into()),
        ReadError::NoReader("No reader.".into()),
        ReadError::Deferred,
    ] {
        assert!(outlook::stop_fetching(&e, 1), "{e:?}");
    }
    // One mail that couldn't be read says nothing about the next one; three do
    for e in [ReadError::TooLong, ReadError::Failed("no answer".into())] {
        assert_eq!([1, 2, 3].map(|unread| outlook::stop_fetching(&e, unread)), [false, false, true], "{e:?}");
    }
}

// ---- Calendar ----

#[tokio::test]
async fn outlook_calendar_events_become_ics_signals() {
    let k = kwant().await;
    k.state.db.set_setting("timezone", TZ).await.unwrap();
    answer_calendar(&k.fake);
    let row = source(&k, CALENDAR, "composio_outlook_calendar").await;

    let synced = sources::sync(&k.state, &row, &sources::SyncCtx::background()).await;
    assert_eq!(synced.status, "ok", "{synced:?}");
    assert_eq!(synced.events, 7, "the event 400 days out is outside the window: {synced:?}");
    assert_eq!(synced.signals, 3, "the standup and the weekly duty are no Life events: {synced:?}");

    let found = signals(&k, CALENDAR).await;
    assert!(found.iter().all(|s| s.2 == "ics"), "{found:?}");
    let refs: BTreeSet<&str> = found.iter().map(|s| s.3.as_str()).collect();
    assert_eq!(refs, BTreeSet::from(["ocal:evtDentist01=", "ocal:evtLisbon01=", "ocal:evtMara01="]));
    let dentist = found.iter().find(|s| s.3 == "ocal:evtDentist01=").unwrap();
    assert_eq!(dentist.4["place"]["quote"], "LOCATION:Zobna ordinacija Example, Ljubljana");
    assert_eq!(all_uncertain(&dentist.4), Some(false), "a calendar the person connected is certain: {}", dentist.4);

    // One read: the window, at most 250, times in UTC, and never the event's text
    let reads = executes_of(&k.fake, outlook::CALENDAR_VIEW);
    assert_eq!(reads.len(), 1);
    assert_eq!(reads[0]["top"], 250);
    assert_eq!(reads[0]["timezone"], "UTC", "Microsoft doesn't list every IANA zone, {TZ} among them");
    let at = |key: &str| DateTime::parse_from_rfc3339(reads[0][key].as_str().unwrap()).unwrap();
    assert_eq!((at("end_datetime") - at("start_datetime")).num_days(), 121);
    let fields = reads[0]["select"].as_array().unwrap();
    assert!(!fields.is_empty() && !fields.iter().any(|f| f.as_str().unwrap().starts_with("body") || f == "attendees"), "{fields:?}");

    // The tile: what it saw, that it never sends, and who keeps the sign-in
    let (s, v) = call(&k.app, "GET", "/api/life/sources", None).await;
    assert_eq!(s, StatusCode::OK);
    let tile = v["sources"].as_array().unwrap().iter().find(|t| t["id"] == CALENDAR).unwrap().clone();
    assert_eq!((&tile["seen"]["events"], &tile["seen"]["trips"], &tile["seen"]["birthdays"]), (&json!(3), &json!(1), &json!(1)), "{tile}");
    assert_eq!(tile["sends"], false);
    assert_eq!(tile["meta"], "Reads only · sign-in kept by Composio");
    // Syncing again re-reads (one billed read) and adds no signal twice
    let again = sources::sync(&k.state, &reload(&k, CALENDAR).await, &sources::SyncCtx::background()).await;
    assert_eq!((again.status, again.signals), ("ok", 3), "{again:?}");
    assert_eq!(signals(&k, CALENDAR).await.len(), 3);
}

#[tokio::test]
async fn outlook_times_are_read_in_their_zone() {
    let utc = |s: &str| DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc);
    let (from, to) = (utc("2026-12-21T00:00:00Z"), utc("2027-04-21T00:00:00Z"));
    let event = |start: &str, end: &str, zone: &str| {
        json!({"id": "evt1=", "subject": "Dentist", "start": {"dateTime": start, "timeZone": zone}, "end": {"dateTime": end, "timeZone": zone}, "isAllDay": false})
    };
    let read = |v: &Value| outlook::outlook_event(v, TZ, from, to).expect("an event");

    // Outlook's Windows zone name, and an IANA one
    let e = read(&event("2027-01-10T09:30:00.0000000", "2027-01-10T10:00:00.0000000", "Pacific Standard Time"));
    assert_eq!((e.start, e.end, e.tz.as_str(), e.tz_uncertain), (utc("2027-01-10T17:30:00Z"), Some(utc("2027-01-10T18:00:00Z")), "America/Los_Angeles", false));
    let e = read(&event("2027-01-10T09:30:00.0000000", "2027-01-10T10:00:00.0000000", "Europe/Lisbon"));
    assert_eq!((e.start, e.tz.as_str()), (utc("2027-01-10T09:30:00Z"), "Europe/Lisbon"));

    // The event keeps the zone it was made in, at the same instant
    let mut v = event("2027-01-10T09:30:00.0000000", "2027-01-10T10:00:00.0000000", "UTC");
    v["originalStartTimeZone"] = json!("Tokyo Standard Time");
    let e = read(&v);
    assert_eq!((e.start, e.tz.as_str(), e.tz_uncertain), (utc("2027-01-10T09:30:00Z"), "Asia/Tokyo", false));

    // Asked in UTC, an event that doesn't name a zone kwant knows is shown in the person's, at
    // its exact instant
    for own in [Value::Null, json!("tzone://Microsoft/Custom")] {
        let mut v = event("2027-01-10T09:30:00.0000000", "2027-01-10T10:00:00.0000000", "UTC");
        v["originalStartTimeZone"] = own;
        let e = read(&v);
        assert_eq!((e.start, e.tz.as_str(), e.tz_uncertain), (utc("2027-01-10T09:30:00Z"), TZ, false));
    }

    // A zone kwant doesn't know: the person's zone, and uncertain
    let e = read(&event("2027-01-10T09:30:00.0000000", "2027-01-10T10:00:00.0000000", "tzone://Microsoft/Custom"));
    assert_eq!((e.start, e.tz.as_str(), e.tz_uncertain), (utc("2027-01-10T08:30:00Z"), TZ, true));

    // A whole day is the person's day, also when the answer's zone moved it off midnight
    let mut v = event("2027-02-01T00:00:00.0000000", "2027-02-04T00:00:00.0000000", "UTC");
    v["isAllDay"] = json!(true);
    let e = read(&v);
    assert!(e.all_day);
    assert_eq!((e.date.unwrap().to_string().as_str(), e.start, e.end), ("2027-02-01", utc("2027-01-31T23:00:00Z"), Some(utc("2027-02-03T23:00:00Z"))));
    let mut v = event("2027-01-31T23:00:00.0000000", "2027-02-03T23:00:00.0000000", "UTC");
    v["isAllDay"] = json!(true);
    assert_eq!(read(&v).date.unwrap().to_string(), "2027-02-01", "no zone of its own: the person's day");
    v["originalStartTimeZone"] = json!("Central Europe Standard Time");
    assert_eq!(read(&v).date.unwrap().to_string(), "2027-02-01");

    // Cancelled, outside the window, no start
    let mut v = event("2027-01-10T09:30:00.0000000", "2027-01-10T10:00:00.0000000", TZ);
    v["isCancelled"] = json!(true);
    assert!(read(&v).cancelled);
    assert!(outlook::outlook_event(&event("2027-06-10T09:30:00.0000000", "2027-06-10T10:00:00.0000000", TZ), TZ, from, to).is_none());
    assert!(outlook::outlook_event(&json!({"id": "evt1=", "subject": "Dentist"}), TZ, from, to).is_none());
}

#[tokio::test]
async fn outlook_reconnect_on_401() {
    let k = kwant().await;
    answer_mail(&k.fake);
    save_key(&k, "ak_badLifeKey0123456789").await;
    for (id, kind) in KINDS {
        let row = source(&k, id, kind).await;
        let synced = sources::sync(&k.state, &row, &sources::SyncCtx::background()).await;
        assert_eq!((synced.status, synced.signals), ("reconnect", 0), "{kind}: {synced:?}");
        let row = reload(&k, id).await;
        assert_eq!(row.last_status.as_deref(), Some("reconnect"), "{kind}");
        assert!(row.last_sync_at.is_some(), "{kind}: a failed sync still waits 4 h, no retry storm");
        let error = row.last_error.unwrap_or_default();
        assert!(error.contains("Sign in to this app again"), "{kind}: {error}");
        assert!(!error.contains("ak_"), "{kind}: the key is never shown");
    }
    assert!(executes(&k.fake).is_empty(), "a refused key reads nothing");

    // No key at all: reconnect too, and Composio isn't asked
    let (url, fake) = life_fake::start().await;
    let k = kwant_at(&url, fake, None).await;
    for (id, kind) in KINDS {
        let row = source(&k, id, kind).await;
        let synced = sources::sync(&k.state, &row, &sources::SyncCtx::background()).await;
        assert_eq!(synced.status, "reconnect", "{kind}: {synced:?}");
    }
    assert!(hits(&k.fake).is_empty());
}

// ---- §5.8 every 4 h ----

#[tokio::test]
async fn outlook_kinds_sync_every_4h() {
    assert_eq!(COMPOSIO_SYNC_EVERY_HOURS, 4);
    let k = kwant().await;
    let p = pool(&k).await;
    sqlx::query("INSERT INTO life_spaces (id, space_id, on_, updated_at) VALUES ('ls-1', ?, 1, ?)").bind(space().as_str()).bind(Utc::now()).execute(&p).await.unwrap();
    p.close().await;
    let now = Utc::now();
    // (id, kind, last sync hours ago)
    let rows: [(&str, &str, Option<i64>); 5] = [
        ("mail_1h", "composio_outlook_mail", Some(1)),
        ("mail_5h", "composio_outlook_mail", Some(5)),
        ("cal_3h", "composio_outlook_calendar", Some(3)),
        ("cal_never", "composio_outlook_calendar", None),
        ("gmail_5h", "composio_gmail", Some(5)),
    ];
    for (id, kind, ago) in rows {
        source(&k, id, kind).await;
        if let Some(h) = ago {
            k.state.db.life_source_synced(id, None, "ok", None, now - Duration::hours(h)).await.unwrap();
        }
    }
    let due = |at: DateTime<Utc>| {
        let db = k.state.db.clone();
        async move { db.life_sources_due(at, 50).await.unwrap().into_iter().map(|r| r.id).collect::<BTreeSet<String>>() }
    };
    let ids = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<BTreeSet<String>>();
    assert_eq!(due(now).await, ids(&["mail_5h", "cal_never", "gmail_5h"]));
    assert_eq!(due(now + Duration::minutes(61)).await, ids(&["mail_5h", "cal_3h", "cal_never", "gmail_5h"]));
    assert_eq!(due(now + Duration::hours(3) + Duration::minutes(1)).await, ids(&["mail_1h", "mail_5h", "cal_3h", "cal_never", "gmail_5h"]));
}

// ---- §5.7.4 reply addresses ----

#[tokio::test]
async fn outlook_stores_reply_addrs_only_for_signals() {
    let k = kwant().await;
    answer_mail(&k.fake);
    let row = source(&k, MAIL, "composio_outlook_mail").await;
    sources::sync(&k.state, &row, &sources::SyncCtx::background()).await;

    let kept = threads(&k).await;
    let found = signals(&k, MAIL).await;
    let signal_ids: BTreeSet<&str> = found.iter().map(|s| s.0.as_str()).collect();
    assert!(kept.iter().all(|t| signal_ids.contains(t.0.as_str())), "{kept:?}");
    // The Outlook message id, which is what OUTLOOK_REPLY_EMAIL names; never the newsletter's
    let ids: Vec<&str> = kept.iter().map(|t| t.1.as_str()).collect();
    assert_eq!(ids, [FLIGHT, STAY]);

    let tap = &kept[0];
    assert!(tap.2.as_deref().is_some_and(|m| m.contains("booking-qx7tap@flytap.com")), "{tap:?}");
    assert_eq!(tap.3, json!([{"addr": "booking@flytap.com", "via": "from"}]));
    let stay = &kept[1];
    assert_eq!(stay.3, json!([{"addr": "stay@hotel-bled.example", "via": "reply_to", "new_to_you": true}, {"addr": "noreply@booking.com", "via": "from"}]));
}

#[tokio::test]
async fn outlook_reply_to_other_domain_is_new_to_you() {
    let fx = fixture("outlook_answers");
    // From the internet headers, and from the message's own fields when those didn't come
    for message in [&fx["messages"][STAY], &fx["map_headers"]] {
        let raw = outlook::message_bytes(message).expect("a rebuilt mail");
        let addrs = google::reply_addrs(&raw);
        let pairs: Vec<(&str, bool)> = addrs.iter().map(|a| (a.addr.as_str(), a.new_to_you)).collect();
        assert_eq!(pairs, [("stay@hotel-bled.example", true), ("noreply@booking.com", false)]);
    }

    let k = kwant().await;
    answer_mail(&k.fake);
    let row = source(&k, MAIL, "composio_outlook_mail").await;
    sources::sync(&k.state, &row, &sources::SyncCtx::background()).await;
    let (db, sp) = (&k.state.db, space());
    assert!(!db.life_addr_known(sp.as_str(), "stay@hotel-bled.example").await.unwrap(), "a Reply-To on another domain stays new to you");
    assert!(db.life_addr_known(sp.as_str(), "noreply@booking.com").await.unwrap());
    assert!(!db.life_addr_known(sp.as_str(), "mara.lind@example.net").await.unwrap(), "the personal mail's sender isn't kept");
}

#[tokio::test]
async fn outlook_rebuilt_mail_keeps_header_order_and_stays_uncertain() {
    let fx = fixture("outlook_answers");

    // Microsoft's own fail on top, a forged pass under it: both kept, in order
    let text = String::from_utf8(outlook::message_bytes(&fx["forged_below_microsofts_fail"]).unwrap()).unwrap();
    let fail = text.find("dmarc=fail").expect("the fail is kept");
    let pass = text.find("dmarc=pass").expect("the pass is kept");
    assert!(fail < pass, "{text}");

    // Headers as a map: their order is lost, so no Authentication-Results at all
    let text = String::from_utf8(outlook::message_bytes(&fx["map_headers"]).unwrap()).unwrap();
    assert!(!text.contains("Authentication-Results"), "{text}");
    assert!(text.contains("From: <noreply@booking.com>"), "{text}");

    // Whatever the headers claim, also a sender naming Microsoft's or Google's server on top
    assert!(outlook::TRUSTED.is_empty());
    for case in ["forged_below_microsofts_fail", "forged_server_names", "map_headers"] {
        let (k, synced) = synced_one(&fx[case]).await;
        assert_eq!((synced.status, synced.signals), ("ok", 1), "{case}: {synced:?}");
        let found = signals(&k, MAIL).await;
        assert_eq!(all_uncertain(&found[0].4), Some(true), "{case}: {:?}", found[0].4);
    }

    // A header value can't add a header, and there is nothing to rebuild without a sender
    let sly = json!({"id": STAY, "body": {"contentType": "text", "content": "x"}, "internetMessageHeaders": [
        {"name": "From", "value": "noreply@booking.com"}, {"name": "Subject", "value": "Hi\r\nReply-To: x@evil.example"}]});
    let text = String::from_utf8(outlook::message_bytes(&sly).unwrap()).unwrap();
    assert!(!text.contains("\nReply-To:"), "{text}");
    assert!(outlook::message_bytes(&json!({"subject": "x", "body": {"contentType": "text", "content": "x"}})).is_none());
}

// ---- §5.6 Disconnect and forget ----

/// Outlook mail and calendar sources, both synced.
async fn both_synced(k: &Kwant) {
    answer_mail(&k.fake);
    answer_calendar(&k.fake);
    for (id, kind) in KINDS {
        let row = source(k, id, kind).await;
        let synced = sources::sync(&k.state, &row, &sources::SyncCtx::background()).await;
        assert_eq!(synced.status, "ok", "{kind}: {synced:?}");
    }
}

#[tokio::test]
async fn outlook_disconnect_and_forget_removes_what_it_learned() {
    let k = kwant().await;
    both_synced(&k).await;
    let mail_signals: Vec<String> = signals(&k, MAIL).await.into_iter().map(|s| s.0).collect();
    assert_eq!(mail_signals.len(), 2);
    assert!(count(&k, "SELECT COUNT(*) FROM life_mail_seen WHERE source_id = ?", MAIL).await > 0);

    let (s, v) = call(&k.app, "DELETE", &format!("/api/life/sources/{MAIL}?forget=true"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT, "{v}");
    assert!(k.state.db.life_source(space().as_str(), MAIL).await.unwrap().is_none());
    assert!(signals(&k, MAIL).await.is_empty());
    assert!(threads(&k).await.is_empty());
    assert_eq!(count(&k, "SELECT COUNT(*) FROM life_mail_seen WHERE source_id = ?", MAIL).await, 0);
    for id in &mail_signals {
        assert_eq!(count(&k, "SELECT COUNT(*) FROM life_facts WHERE signal_id = ?", id).await, 0);
    }
    assert_eq!(signals(&k, CALENDAR).await.len(), 3, "the calendar keeps what it found");

    // A sync that was still running when the source went writes nothing
    let gone = sources::sync(&k.state, &row_of(MAIL, "composio_outlook_mail"), &sources::SyncCtx::background()).await;
    assert_eq!(gone.status, "gone", "{gone:?}");
    assert!(signals(&k, MAIL).await.is_empty());
    assert!(threads(&k).await.is_empty());

    let (s, v) = call(&k.app, "DELETE", &format!("/api/life/sources/{CALENDAR}?forget=true"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT, "{v}");
    assert!(signals(&k, CALENDAR).await.is_empty());
}

#[tokio::test]
async fn delete_last_outlook_source_deletes_life_account() {
    let k = kwant().await;
    // Not connected yet: no row
    for (_, kind) in KINDS {
        let (s, v) = call(&k.app, "POST", "/api/life/sources", Some(json!({"kind": kind}))).await;
        assert_eq!(s, StatusCode::CONFLICT, "{kind}: {v}");
        assert_eq!(v["error"], "not_connected", "{kind}");
    }
    assert!(k.state.db.life_sources(space().as_str()).await.unwrap().is_empty());

    // Connected: one Outlook sign-in serves both, and the rows keep its id, never a key
    k.fake.lock().unwrap().connected.insert((USER.to_string(), "outlook".to_string()));
    let mut ids = Vec::new();
    for ((_, kind), label) in KINDS.into_iter().zip(["Outlook mail", "Outlook calendar"]) {
        let (s, v) = call(&k.app, "POST", "/api/life/sources", Some(json!({"kind": kind}))).await;
        assert_eq!(s, StatusCode::CREATED, "{kind}: {v}");
        let id = v["id"].as_str().unwrap().to_string();
        let row = reload(&k, &id).await;
        let config: Value = serde_json::from_str(&row.config).unwrap();
        assert_eq!((&config["account_id"], &config["user"], &config["toolkit"]), (&json!("ca_outlook"), &json!(USER), &json!("outlook")));
        assert!(!row.config.contains("ak_"), "{}", row.config);
        assert_eq!(row.label, label);
        let (s, v) = call(&k.app, "POST", "/api/life/sources", Some(json!({"kind": kind}))).await;
        assert_eq!(s, StatusCode::CONFLICT, "{kind}: {v}");
        assert_eq!(v["error"], "already_added");
        ids.push(id);
    }

    // Removing the mail keeps the sign-in the calendar still reads with; the last one ends it
    let deletes = || hits(&k.fake).into_iter().filter(|h| h.method == "DELETE").collect::<Vec<_>>();
    let (s, v) = call(&k.app, "DELETE", &format!("/api/life/sources/{}", ids[0]), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT, "{v}");
    assert!(deletes().is_empty(), "{:?}", deletes());
    let (s, v) = call(&k.app, "DELETE", &format!("/api/life/sources/{}", ids[1]), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT, "{v}");
    let gone = deletes();
    assert_eq!(gone.len(), 1, "{gone:?}");
    assert_eq!((gone[0].path.as_str(), gone[0].key.as_str()), ("/api/v3.1/connected_accounts/ca_outlook", LIFE_KEY));
}

// ---- Forget Life ----

#[tokio::test]
async fn forget_clears_outlook() {
    let k = kwant().await;
    both_synced(&k).await;
    assert_eq!(threads(&k).await.len(), 2);
    k.state.db.life_forget(&space()).await.unwrap();
    assert!(threads(&k).await.is_empty());
    assert!(signals(&k, MAIL).await.is_empty());
    assert!(signals(&k, CALENDAR).await.is_empty());
    assert!(seen_refs(&k).await.is_empty());
}
