//! kwant Life's first read, "Here's what I found" (onboarding spec §6, slice G1h): bounded by
//! its deadlines, honest when there is nothing, at most 5 model reads a run and 15 person reads a
//! day, at most 50 Composio calls a run, one run at a time per space, no send drafts, and nothing
//! written after Forget my Life data. The sources are stubs ([`Syncer`]) and the model is a stub
//! that counts its calls: no network.

mod common;

use axum::http::StatusCode;
use chrono::{Duration, Utc};
use common::{call, setup, Env};
use kwnt::db::life::{source_gone, MomentHint, NewSignal, SignalField};
use kwnt::db::life_sources::LifeSourceRow;
use kwnt::db::spaces::SpaceId;
use kwnt::documents::reader::{CallError, Page, Reply};
use kwnt::life::first_read::{self, Limits, Refused, Syncer, EMPTY_LINE, TIMEOUT_LINE};
use kwnt::life::moments::SignalKind;
use kwnt::life::reader::{reader_with, Ask, LifeReader, ModelCall, ReadError, ReadRequest, Started, DEFERRED_LINE};
use kwnt::life::sources::{SyncCtx, Synced};
use kwnt::server::AppState;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::Notify;

const SPACE: &str = "spc_default";

fn space() -> SpaceId {
    SpaceId::new(SPACE)
}

async fn raw(env: &Env) -> sqlx::SqlitePool {
    sqlx::SqlitePool::connect(&format!("sqlite://{}", env.tmp.path().join("data").join("kwnt.db").display())).await.unwrap()
}

/// Hello → you: Life is on for the default space.
async fn life_on(env: &Env) {
    let (s, v) = call(&env.app, "PUT", "/api/life/onboarding", Some(json!({"step": "you"}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["life_on"], true, "{v}");
}

async fn add_source(env: &Env, id: &str, kind: &str) -> LifeSourceRow {
    let row = LifeSourceRow {
        id: id.into(),
        space_id: SPACE.into(),
        kind: kind.into(),
        label: format!("Test {kind}"),
        config: "{}".into(),
        enabled: true,
        etag: None,
        last_sync_at: None,
        last_status: None,
        last_error: None,
        created_at: Utc::now(),
    };
    env.state.db.life_source_add(&row).await.unwrap();
    row
}

/// A flight `days` from now from `source`: a trip Moment.
fn flight(source: &str, reference: &str, days: i64) -> NewSignal {
    let starts = Utc::now() + Duration::days(days);
    let f = |v: &str| SignalField { value: v.into(), quote: v.into(), uncertain: false };
    let mut fields = BTreeMap::new();
    fields.insert("flight.out.number".to_string(), f(&format!("TP {reference}")));
    fields.insert("flight.out.departs".to_string(), f(&starts.format("%Y-%m-%dT%H:%M").to_string()));
    NewSignal {
        source_id: source.into(),
        source_ref: reference.into(),
        kind: SignalKind::Flight,
        strong_key: Some(format!("BOOK{reference}")),
        fields,
        source_label: "your airline email".into(),
        parsed_by: "jsonld".into(),
        observed_at: Utc::now(),
        moment: MomentHint {
            title: "Lisbon".into(),
            starts_at: starts,
            ends_at: Some(starts + Duration::days(3)),
            tz: "Europe/Lisbon".into(),
            subject: Some("Lisbon".into()),
            kind: None,
        },
    }
}

// ---- A model call that counts ----

#[derive(Default)]
struct CountingCall {
    calls: AtomicUsize,
}

#[async_trait::async_trait]
impl ModelCall for CountingCall {
    async fn call(&self, _system: &str, _prompt: &str, _pages: &[Page]) -> Result<Reply, CallError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(Reply { text: json!({"signals": []}).to_string(), usage: Default::default(), cost_usd: None, ai_state: None, model: "stub".into() })
    }
}

fn ask() -> ReadRequest {
    ReadRequest { space_id: SPACE.into(), started: Started::Background, ask: Ask::Signals, text: "A short note.".into(), facts: BTreeMap::new() }
}

// ---- A source that does what the test says ----

#[derive(Default)]
struct Seen {
    reads_ok: usize,
    reads_deferred: usize,
    reads_failed: Vec<String>,
    started: Vec<Started>,
    calls_ok: usize,
    /// After the release: whether the ingest was refused because the source is gone.
    late_ingest_gone: Option<bool>,
    late_read_deferred: Option<bool>,
}

#[derive(Default)]
struct Stub {
    /// Ingest this signal first (it commits on its own).
    first: Mutex<Option<NewSignal>>,
    /// Then signal `entered` and wait for `release`.
    block: bool,
    entered: Arc<Notify>,
    release: Arc<Notify>,
    /// After the release, try to write and read again.
    late: Mutex<Option<NewSignal>>,
    /// Model reads to try.
    reads: usize,
    /// Composio calls to try.
    calls: usize,
    seen: Mutex<Seen>,
}

#[async_trait::async_trait]
impl Syncer for Stub {
    async fn sync(&self, state: &AppState, row: &LifeSourceRow, ctx: &SyncCtx) -> Synced {
        let space = SpaceId::new(row.space_id.clone());
        let mut signals = 0;
        let first = self.first.lock().unwrap().take();
        if let Some(s) = first {
            state.db.life_ingest_from_source(&space, s).await.unwrap();
            signals += 1;
        }
        let reader = ctx.reader(state);
        let mut waiting = None;
        for _ in 0..self.reads {
            let out = reader.read(&ask()).await;
            let mut seen = self.seen.lock().unwrap();
            seen.started.push(ctx.started);
            match out {
                Ok(_) => seen.reads_ok += 1,
                Err(ReadError::Deferred) => {
                    seen.reads_deferred += 1;
                    waiting = Some(ReadError::Deferred);
                }
                Err(e) => seen.reads_failed.push(e.line()),
            }
        }
        for _ in 0..self.calls {
            if ctx.claim_call() {
                self.seen.lock().unwrap().calls_ok += 1;
            }
        }
        if self.block {
            self.entered.notify_one();
            self.release.notified().await;
        }
        let late = self.late.lock().unwrap().take();
        if let Some(s) = late {
            let gone = match state.db.life_ingest_from_source(&space, s).await {
                Err(e) => source_gone(&e),
                Ok(_) => false,
            };
            let _ = state.db.life_mail_mark_seen(SPACE, &row.id, "late-mail", Utc::now()).await;
            let read = reader.read(&ask()).await;
            let mut seen = self.seen.lock().unwrap();
            seen.late_ingest_gone = Some(gone);
            seen.late_read_deferred = Some(matches!(read, Err(ReadError::Deferred)));
            if gone {
                return Synced { status: "gone", signals: 0, events: 0, error: None };
            }
        }
        match waiting {
            Some(e) => Synced { status: "waiting", signals, events: 0, error: Some(e.line()) },
            None => Synced { status: "ok", signals, events: 0, error: None },
        }
    }
}

fn counting_reader(env: &Env) -> (Arc<CountingCall>, Arc<dyn LifeReader>) {
    let call = Arc::new(CountingCall::default());
    let reader = reader_with(&env.state, call.clone());
    (call, reader)
}

/// Bounds a wait on code under test, so a regression fails by name instead of hanging the job
/// (nextest's ci profile reports slow tests but never kills them).
async fn within<T>(what: &str, f: impl std::future::Future<Output = T>) -> T {
    match tokio::time::timeout(std::time::Duration::from_secs(60), f).await {
        Ok(v) => v,
        Err(_) => panic!("timed out after 60 s waiting for {what}"),
    }
}

async fn run(env: &Env, stub: Arc<Stub>, reader: Arc<dyn LifeReader>, limits: Limits) -> first_read::Preview {
    match within("the first read", first_read::run(&env.state, &space(), stub, reader, limits)).await {
        Ok(p) => p,
        Err(e) => panic!("the first read didn't run: {e:?}"),
    }
}

fn long() -> Limits {
    Limits { overall: std::time::Duration::from_secs(30), per_source: std::time::Duration::from_secs(30) }
}

/// Waits (≤ 10 s) until no first read holds the space, detached syncs included.
async fn until_free(env: &Env) {
    for _ in 0..200 {
        if env.state.db.life_first_read_begin(&space()).is_some() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("the first read still holds the space");
}

async fn person_reads_today(env: &Env) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM life_reads WHERE space_id = ? AND started = 'person'").bind(SPACE).fetch_one(&raw(env).await).await.unwrap()
}

async fn count(env: &Env, sql: &str) -> i64 {
    sqlx::query_scalar(sql).bind(SPACE).fetch_one(&raw(env).await).await.unwrap()
}

#[tokio::test]
async fn first_read_is_bounded() {
    let env = setup().await;
    life_on(&env).await;
    add_source(&env, "lsrc_slow", "mailbox").await;
    let stub = Arc::new(Stub { block: true, ..Default::default() });
    *stub.first.lock().unwrap() = Some(flight("lsrc_slow", "100", 10));
    let (_, reader) = counting_reader(&env);
    let limits = Limits { overall: std::time::Duration::from_millis(600), per_source: std::time::Duration::from_millis(400) };

    let began = std::time::Instant::now();
    let p = run(&env, stub.clone(), reader, limits).await;
    assert!(began.elapsed() < std::time::Duration::from_secs(5), "the first read waited {:?}", began.elapsed());

    // The slow source says so, and what it read before the deadline is already shown
    assert_eq!(p.sources.len(), 1);
    assert_eq!(p.sources[0].status, "timeout");
    assert_eq!(p.sources[0].line, TIMEOUT_LINE);
    assert_eq!(p.state, "partial");
    assert_eq!(p.moments.len(), 1, "the trip it read before the deadline");
    assert_eq!(p.line, None);

    // It keeps running detached and holds the space until it ends
    assert!(env.state.db.life_first_read_begin(&space()).is_none(), "a detached sync still holds the space");
    stub.release.notify_one();
    until_free(&env).await;
}

#[tokio::test]
async fn first_read_empty_is_honest() {
    let env = setup().await;
    life_on(&env).await;
    // Nothing yet: empty, with its line
    let (s, v) = call(&env.app, "POST", "/api/life/onboarding/first-read", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["state"], "empty", "{v}");
    assert_eq!(v["line"], EMPTY_LINE);
    assert_eq!(v["moments"], json!([]));
    assert_eq!(v["sources"], json!([]));
    assert_eq!(v["people"]["count"], 0);
    assert_eq!(v["people"]["next_birthday"], Value::Null);
    // It noted that it ran
    let (_, st) = call(&env.app, "GET", "/api/life/onboarding", None).await;
    assert!(st["first_read_at"].is_string(), "{st}");

    // A Moment 150 days out is still nothing coming up
    env.state.db.life_ingest_signal(&space(), flight("mail", "200", 150)).await.unwrap();
    let (_, v) = call(&env.app, "POST", "/api/life/onboarding/first-read", None).await;
    assert_eq!(v["state"], "empty", "{v}");
    assert_eq!(v["moments"], json!([]));

    // One in 20 days is shown, exactly as Today shows it
    env.state.db.life_ingest_signal(&space(), flight("mail", "300", 20)).await.unwrap();
    let (_, v) = call(&env.app, "POST", "/api/life/onboarding/first-read", None).await;
    assert_eq!(v["state"], "done", "{v}");
    assert_eq!(v["line"], Value::Null);
    assert_eq!(v["moments"].as_array().unwrap().len(), 1, "{v}");
    assert_eq!(v["moments"][0]["kind"], "trip", "{v}");

    // A source that failed is said, not hidden
    let stub = Arc::new(Stub { reads: 1, ..Default::default() });
    add_source(&env, "lsrc_a", "ics").await;
    // A reader that always defers: the source waits
    struct Later;
    #[async_trait::async_trait]
    impl LifeReader for Later {
        async fn read(&self, _req: &ReadRequest) -> Result<kwnt::life::reader::ReadOutput, ReadError> {
            Err(ReadError::Deferred)
        }
    }
    let p = run(&env, stub, Arc::new(Later), long()).await;
    assert_eq!(p.state, "partial");
    assert_eq!(p.sources[0].status, "waiting");
    assert_eq!(p.sources[0].line, DEFERRED_LINE);
}

/// An app whose sign-in ran out says `reconnect`, not `error`: only the person can fix it, and
/// the screen says so by this status.
#[tokio::test]
async fn first_read_says_which_source_needs_a_new_sign_in() {
    const SIGN_IN: &str = "Sign in to this app again so I can keep reading it.";
    /// Answers with the status the source's id names.
    struct Says;
    #[async_trait::async_trait]
    impl Syncer for Says {
        async fn sync(&self, _state: &AppState, row: &LifeSourceRow, _ctx: &SyncCtx) -> Synced {
            let (status, error) = match row.id.as_str() {
                "lsrc_signin" => ("reconnect", Some(SIGN_IN.to_string())),
                "lsrc_noline" => ("reconnect", None),
                "lsrc_broken" => ("error", Some("The calendar didn't answer.".to_string())),
                "lsrc_odd" => ("something_new", None),
                _ => ("ok", None),
            };
            Synced { status, signals: 0, events: 0, error }
        }
    }
    let env = setup().await;
    life_on(&env).await;
    for id in ["lsrc_signin", "lsrc_noline", "lsrc_broken", "lsrc_odd", "lsrc_fine"] {
        add_source(&env, id, "ics").await;
    }
    let read = || async {
        let (_, reader) = counting_reader(&env);
        match within("the first read", first_read::run(&env.state, &space(), Arc::new(Says), reader, long())).await {
            Ok(p) => p,
            Err(e) => panic!("the first read didn't run: {e:?}"),
        }
    };
    let p = read().await;
    let of = |id: &str| p.sources.iter().find(|s| s.id == id).unwrap_or_else(|| panic!("{id} is listed"));
    for (id, status) in [("lsrc_signin", "reconnect"), ("lsrc_noline", "reconnect"), ("lsrc_broken", "error"), ("lsrc_odd", "error"), ("lsrc_fine", "ok")] {
        assert_eq!(of(id).status, status, "{id}");
        assert!(!of(id).line.is_empty(), "{id} has a line");
    }
    assert_eq!(of("lsrc_signin").line, SIGN_IN);
    assert_eq!(p.state, "empty", "nothing is coming up");

    // With something to show, one app that needs a sign-in makes it partial
    until_free(&env).await;
    env.state.db.life_ingest_signal(&space(), flight("mail", "300", 20)).await.unwrap();
    assert_eq!(read().await.state, "partial");
}

#[tokio::test]
async fn first_read_caps_model_reads_at_5() {
    let env = setup().await;
    life_on(&env).await;
    add_source(&env, "lsrc_a", "mailbox").await;
    add_source(&env, "lsrc_b", "mailbox").await;
    // Two sources in parallel try 4 reads each
    let stub = Arc::new(Stub { reads: 4, ..Default::default() });
    let (calls, reader) = counting_reader(&env);
    let p = run(&env, stub.clone(), reader, long()).await;

    {
        let seen = stub.seen.lock().unwrap();
        assert_eq!(seen.reads_ok, 5, "5 model reads a run");
        assert_eq!(seen.reads_deferred, 3, "the rest wait for the background sync");
        assert!(seen.reads_failed.is_empty(), "{:?}", seen.reads_failed);
        assert!(seen.started.iter().all(|s| *s == Started::Person), "the person started it");
        assert_eq!(calls.calls.load(Ordering::SeqCst), 5, "the model was called 5 times");
    }
    assert_eq!(person_reads_today(&env).await, 5);
    assert_eq!(count(&env, "SELECT COUNT(*) FROM life_reads WHERE space_id = ? AND started = 'background'").await, 0, "the background budget is untouched");
    assert!(p.sources.iter().any(|s| s.status == "waiting" && s.line == DEFERRED_LINE), "{:?}", p.sources);
    assert_eq!(p.state, "empty");
}

#[tokio::test]
async fn first_read_person_reads_capped_daily() {
    let env = setup().await;
    life_on(&env).await;
    add_source(&env, "lsrc_a", "mailbox").await;
    let (calls, reader) = counting_reader(&env);
    let mut per_run = Vec::new();
    // "Look again" four times, 6 reads tried each time
    for _ in 0..4 {
        let stub = Arc::new(Stub { reads: 6, ..Default::default() });
        let p = run(&env, stub.clone(), reader.clone(), long()).await;
        let seen = stub.seen.lock().unwrap();
        assert!(seen.reads_failed.is_empty(), "deferred, never failed: {:?}", seen.reads_failed);
        per_run.push(seen.reads_ok);
        assert_eq!(p.sources[0].status, "waiting");
    }
    assert_eq!(per_run, vec![5, 5, 5, 0]);
    assert_eq!(person_reads_today(&env).await, 15, "at most 15 person reads a day");
    assert_eq!(calls.calls.load(Ordering::SeqCst), 15);
}

#[tokio::test]
async fn first_read_caps_composio_calls_at_50() {
    let env = setup().await;
    life_on(&env).await;
    add_source(&env, "lsrc_gmail", "mailbox").await;
    add_source(&env, "lsrc_cal", "ics").await;
    // Two sources in parallel ask for 40 calls each
    let stub = Arc::new(Stub { calls: 40, ..Default::default() });
    let (_, reader) = counting_reader(&env);
    run(&env, stub.clone(), reader.clone(), long()).await;
    assert_eq!(stub.seen.lock().unwrap().calls_ok, 50, "50 Composio calls a run");
    // A new run has its own 50
    let stub = Arc::new(Stub { calls: 60, ..Default::default() });
    run(&env, stub.clone(), reader, long()).await;
    assert_eq!(stub.seen.lock().unwrap().calls_ok, 50);
}

#[tokio::test]
async fn second_first_read_is_409() {
    let env = setup().await;
    // Before Life is on there is nothing to read into
    let (s, v) = call(&env.app, "POST", "/api/life/onboarding/first-read", None).await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    assert_eq!(v["code"], "life_off", "{v}");

    life_on(&env).await;
    add_source(&env, "lsrc_slow", "ics").await;
    let stub = Arc::new(Stub { block: true, ..Default::default() });
    let (_, reader) = counting_reader(&env);
    let first = {
        let (state, stub, reader) = (env.state.clone(), stub.clone(), reader.clone());
        tokio::spawn(async move { first_read::run(&state, &SpaceId::new(SPACE), stub, reader, long()).await })
    };
    within("the source to start reading", stub.entered.notified()).await;

    let (s, v) = call(&env.app, "POST", "/api/life/onboarding/first-read", None).await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    assert_eq!(v["code"], "running", "{v}");
    assert!(matches!(within("the second first read", first_read::run(&env.state, &space(), stub.clone(), reader.clone(), long())).await, Err(Refused::Running)));
    // Another space is not held
    let (s, v) = call(&env.app, "POST", "/api/spaces", Some(json!({"name": "Other"}))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let other = SpaceId::new(v["id"].as_str().unwrap());
    assert!(env.state.db.life_first_read_begin(&other).is_some());

    stub.release.notify_one();
    within("the first run to finish", first).await.unwrap().expect("the first run answers");
    until_free(&env).await;
    let (s, v) = call(&env.app, "POST", "/api/life/onboarding/first-read", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
}

#[tokio::test]
async fn first_read_makes_no_send_drafts() {
    let env = setup().await;
    life_on(&env).await;
    add_source(&env, "lsrc_mail", "mailbox").await;
    let stub = Arc::new(Stub { reads: 2, ..Default::default() });
    *stub.first.lock().unwrap() = Some(flight("lsrc_mail", "400", 12));
    let (_, reader) = counting_reader(&env);
    let p = run(&env, stub, reader, long()).await;
    assert_eq!(p.moments.len(), 1);
    // No step ran: no draft, no reminder, nothing sent
    assert_eq!(count(&env, "SELECT COUNT(*) FROM life_steps WHERE space_id = ?").await, 0);
    assert_eq!(count(&env, "SELECT COUNT(*) FROM life_reminders WHERE space_id = ?").await, 0);
    let shown = serde_json::to_value(&p).unwrap();
    for card in shown["moments"].as_array().unwrap() {
        for line in card["lines"].as_array().unwrap() {
            assert_eq!(line["draft"], false, "no line is a draft: {line}");
        }
    }
    let text = shown.to_string();
    assert!(!text.contains("\"kind\":\"draft\""), "no draft block: {text}");
    assert!(!text.contains("draft, not sent"), "{text}");
}

#[tokio::test]
async fn forget_during_first_read_leaves_nothing() {
    let env = setup().await;
    life_on(&env).await;
    add_source(&env, "lsrc_mail", "mailbox").await;
    let stub = Arc::new(Stub { block: true, ..Default::default() });
    *stub.first.lock().unwrap() = Some(flight("lsrc_mail", "500", 9));
    *stub.late.lock().unwrap() = Some(flight("lsrc_mail", "501", 15));
    let (calls, reader) = counting_reader(&env);
    let first = {
        let (state, stub, reader) = (env.state.clone(), stub.clone(), reader.clone());
        tokio::spawn(async move { first_read::run(&state, &SpaceId::new(SPACE), stub, reader, long()).await })
    };
    // Mid-sync: one signal is in, the source is still reading
    within("the source to start reading", stub.entered.notified()).await;
    assert_eq!(count(&env, "SELECT COUNT(*) FROM life_moments WHERE space_id = ?").await, 1);

    let (s, v) = call(&env.app, "DELETE", "/api/spaces/spc_default/life/data", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    stub.release.notify_one();
    let p = within("the run to finish", first).await.unwrap().expect("the run answers");
    until_free(&env).await;

    {
        let seen = stub.seen.lock().unwrap();
        assert_eq!(seen.late_ingest_gone, Some(true), "the late write saw the source gone");
        assert_eq!(seen.late_read_deferred, Some(true), "no model read after Forget");
    }
    assert_eq!(calls.calls.load(Ordering::SeqCst), 0);
    assert!(p.sources.is_empty(), "the forgotten source isn't reported: {:?}", p.sources);

    // Zero life_* rows for the space, in every table that has one
    let pool = raw(&env).await;
    let tables: Vec<String> = sqlx::query_scalar("SELECT name FROM sqlite_master WHERE type = 'table' AND name LIKE 'life\\_%' ESCAPE '\\'").fetch_all(&pool).await.unwrap();
    assert!(tables.len() >= 10, "{tables:?}");
    for t in &tables {
        let cols: Vec<String> = sqlx::query_scalar(&format!("SELECT name FROM pragma_table_info('{t}')")).fetch_all(&pool).await.unwrap();
        if !cols.iter().any(|c| c == "space_id") {
            continue;
        }
        let n: i64 = sqlx::query_scalar(&format!("SELECT COUNT(*) FROM {t} WHERE space_id = ?")).bind(SPACE).fetch_one(&pool).await.unwrap();
        assert_eq!(n, 0, "{t} still has rows for the forgotten space");
    }
    // And no onboarding row came back
    let (_, st) = call(&env.app, "GET", "/api/life/onboarding", None).await;
    assert_eq!(st["step"], "hello", "{st}");
}
