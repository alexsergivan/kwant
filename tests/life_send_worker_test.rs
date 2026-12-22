//! kwant Life's send worker and its routes, part 2 of the send door (onboarding spec §5.7.6,
//! §5.7.8, §5.7.9, §13e; slice G1m): the 10 s hold, one call with no retry, the 60 s bound, the
//! boot sweep before the first tick, the 24 h draft sweep, a receipt per send, content-free logs,
//! the Calendar 403 → .ics fallback and the `mailto:` / `.ics` routes.
//!
//! The worker is driven one beat at a time (`send_worker::tick` with an explicit `now`), against
//! the fake Composio in `tests/life_fake`; nothing reaches the network beyond 127.0.0.1. Every
//! address is made up (`example.com`).

mod common;
mod life_fake;

use axum::http::StatusCode;
use chrono::{DateTime, Duration, Utc};
use common::*;
use kwnt::db::life_sends::{
    Claim, Drafted, NewSend, LINE_CHANGED, LINE_DRAFT_EXPIRED, LINE_RECONNECT, LINE_REJECTED, LINE_SCOPE, LINE_STALE, LINE_UNKNOWN,
    LINE_WENT_OUT_CHANGED,
};
use kwnt::db::spaces::SpaceId;
use kwnt::life::composio as lc;
use kwnt::life::deps::Deps;
use kwnt::life::moments::Event;
use kwnt::life::runner::{self, AfterYes, Settled};
use kwnt::life::send::{self, EventPart, Payload};
use kwnt::life::send_worker;
use kwnt::mcp::composio::ComposioApi;
use kwnt::sandbox::credentials::CredentialStore;
use life_fake::{Gate, Seen, Shared};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::sync::{Arc, Mutex};
use std::time::Duration as StdDuration;

const HOME: &str = "spc_default";
const GMAIL: &str = "lsrc_gmail";
const CALENDAR: &str = "lsrc_calendar";
const STEP: &str = "ooo";
const LIFE_KEY: &str = "ak_LifeOwnProjectKey0123456789";
const INSTALL: &str = "0a1b2c3d";
const USER: &str = "kwant-life-0a1b2c3d-spc_default";
const SUBJECT: &str = "Away next week";
const BODY: &str = "I'm away until Friday.\r\nBack on Monday.";
/// The one call's bound in these tests (15 s in the loop).
const LIMIT: StdDuration = StdDuration::from_secs(5);

fn home() -> SpaceId {
    SpaceId::default_space()
}

/// A server with Life on, Life's own key saved, the fake Composio, and a Gmail source on account
/// `ca_gmail`.
struct W {
    env: Env,
    pool: SqlitePool,
    fake: Shared,
}

async fn on() -> W {
    let (url, fake) = life_fake::start().await;
    let env = setup_with(|s| s.composio_api = Arc::new(ComposioApi::new(&url))).await;
    let (s, v) = call(&env.app, "PUT", &format!("/api/spaces/{HOME}/life"), Some(json!({"on": true}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    env.state.db.set_setting(lc::INSTALL_SETTING, INSTALL).await.unwrap();
    let store: &dyn CredentialStore = env.state.credentials.as_ref();
    store.save(kwnt::life::VAULT_OWNER, lc::KEY_ORIGIN, lc::KEY_NAME, LIFE_KEY).await.unwrap();
    let pool = SqlitePool::connect(&format!("sqlite://{}", env.tmp.path().join("data").join("kwnt.db").display())).await.unwrap();
    source(&pool, GMAIL, "composio_gmail", "gmail", "ca_gmail", true).await;
    W { env, pool, fake }
}

async fn source(pool: &SqlitePool, id: &str, kind: &str, toolkit: &str, account: &str, enabled: bool) {
    let config = json!({"toolkit": toolkit, "user": USER, "key_source": "vault", "account_id": account, "people": false});
    sqlx::query(
        "INSERT INTO life_sources (id, space_id, kind, label, config, enabled, created_at) VALUES (?, ?, ?, ?, ?, ?, ?) \
         ON CONFLICT(id) DO UPDATE SET config = excluded.config, enabled = excluded.enabled",
    )
    .bind(id)
    .bind(HOME)
    .bind(kind)
    .bind(toolkit)
    .bind(config.to_string())
    .bind(enabled)
    .bind(Utc::now())
    .execute(pool)
    .await
    .unwrap();
}

/// A ready trip card with its kept ask steps (`ooo` is the send step).
async fn card(pool: &SqlitePool, id: &str) {
    card_with(pool, id, &[STEP]).await;
}

async fn card_with(pool: &SqlitePool, id: &str, steps: &[&str]) {
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO life_moments (id, space_id, kind, dedupe_key, title, starts_at, ends_at, tz, state, state_at, \
         playbook, playbook_version, created_at, updated_at) VALUES (?, ?, 'trip', ?, 'Lisbon', ?, NULL, 'UTC', 'ready', ?, 'trip', 1, ?, ?)",
    )
    .bind(id)
    .bind(HOME)
    .bind(id)
    .bind(now + Duration::days(30))
    .bind(now)
    .bind(now)
    .bind(now)
    .execute(pool)
    .await
    .unwrap();
    for key in steps {
        sqlx::query("INSERT INTO life_steps (id, space_id, moment_id, step_key, mode, state, updated_at) VALUES (?, ?, ?, ?, 'ask', 'ready', ?)")
            .bind(format!("lstep_{}", uuid::Uuid::new_v4().simple()))
            .bind(HOME)
            .bind(id)
            .bind(key)
            .bind(now)
            .execute(pool)
            .await
            .unwrap();
    }
}

fn email(source: Option<&str>) -> Payload {
    Payload {
        v: 1,
        kind: "email.new".into(),
        source_id: source.map(str::to_string),
        account_id: source.map(|_| "ca_gmail".to_string()),
        to: vec!["Ana@Example.com".into()],
        cc: vec![],
        subject: SUBJECT.into(),
        body: BODY.into(),
        thread_id: None,
        in_reply_to: None,
        event: None,
    }
}

fn invite(guests: &[&str], source: Option<&str>) -> Payload {
    Payload {
        v: 1,
        kind: "calendar.invite".into(),
        source_id: source.map(str::to_string),
        account_id: source.map(|_| "ca_googlecalendar".to_string()),
        to: vec![],
        cc: vec![],
        subject: String::new(),
        body: String::new(),
        thread_id: None,
        in_reply_to: None,
        event: Some(EventPart {
            title: "Dinner with Bo".into(),
            start: "2027-05-03T19:00:00+01:00".into(),
            end: "2027-05-03T21:00:00+01:00".into(),
            tz: "Europe/Lisbon".into(),
            place: Some("Rua Augusta 1".into()),
            guests: guests.iter().map(|g| g.to_string()).collect(),
        }),
    }
}

async fn draft_with(env: &Env, moment: &str, p: &Payload) -> String {
    let payload = send::canonical(p).unwrap();
    let recipients = json!([{"addr": "ana@example.com", "origin": "people", "new_to_you": false}]).to_string();
    let new = NewSend { moment_id: moment, step_key: STEP, payload: &payload, recipients: &recipients, dropped: 0 };
    match env.state.db.life_send_draft(&home(), &new, Utc::now()).await.unwrap() {
        Drafted::Made(id) => id,
        other => panic!("no draft: {other:?}"),
    }
}

async fn draft(env: &Env, moment: &str) -> String {
    draft_with(env, moment, &email(Some(GMAIL))).await
}

async fn get(env: &Env, id: &str) -> Value {
    let (s, v) = call(&env.app, "GET", &format!("/api/life/sends/{id}"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v
}

/// The Send tap on the draft as the card shows it.
async fn tap(env: &Env, moment_id: &str, id: &str) -> (StatusCode, Value) {
    let hash = get(env, id).await["hash"].as_str().unwrap().to_string();
    let version = moment(env, moment_id).await.version;
    call_with(&env.app, "POST", &format!("/api/life/sends/{id}/approve"), Some(json!({"hash": hash})), &[("x-life-version", &version.to_string())])
        .await
}

async fn undo(env: &Env, id: &str) -> (StatusCode, Value) {
    call(&env.app, "POST", &format!("/api/life/sends/{id}/undo"), Some(json!({}))).await
}

async fn moment(env: &Env, id: &str) -> kwnt::db::life::LifeMoment {
    env.state.db.life_moment(&home(), id).await.unwrap().unwrap()
}

async fn send_state(pool: &SqlitePool, id: &str) -> String {
    sqlx::query_scalar("SELECT state FROM life_sends WHERE id = ?").bind(id).fetch_one(pool).await.unwrap()
}

async fn result_of(pool: &SqlitePool, id: &str) -> Option<String> {
    sqlx::query_scalar("SELECT result FROM life_sends WHERE id = ?").bind(id).fetch_one(pool).await.unwrap()
}

async fn step_of(env: &Env, moment_id: &str, key: &str) -> (String, Option<String>) {
    let s = env.state.db.life_steps(&home(), moment_id).await.unwrap().into_iter().find(|s| s.step_key == key).unwrap();
    (s.state, s.error)
}

async fn count(pool: &SqlitePool, sql: &str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
}

/// The send calls the fake got.
fn sends(fake: &Shared) -> Vec<Seen> {
    life_fake::hits(fake).into_iter().filter(|s| s.path.starts_with("/api/v3.1/tools/execute/")).collect()
}

/// Past the 10 s hold of a tap made just now.
fn due() -> DateTime<Utc> {
    Utc::now() + Duration::seconds(11)
}

async fn tick(w: &W, now: DateTime<Utc>) {
    send_worker::tick(&w.env.state, now, LIMIT).await;
}

/// What the fake answers a send slug with.
fn answer(w: &W, slug: &str, status: u16, body: Value) {
    w.fake.lock().unwrap().direct.insert(slug.into(), (status, body));
}

/// The Moment once its spawned after-yes pass has ended (a few seconds at most).
async fn settled_state(env: &Env, id: &str, want: &str) -> String {
    for _ in 0..100 {
        let state = moment(env, id).await.state;
        if state == want {
            return state;
        }
        tokio::time::sleep(StdDuration::from_millis(50)).await;
    }
    moment(env, id).await.state
}

/// A GET whose answer isn't JSON (the .ics file).
async fn call_raw(env: &Env, uri: &str) -> axum::response::Response {
    use tower::ServiceExt;
    let req = axum::http::Request::builder().method("GET").uri(uri).body(axum::body::Body::empty()).unwrap();
    env.app.clone().oneshot(req).await.unwrap()
}

async fn call_text(env: &Env, uri: &str) -> (StatusCode, String) {
    let res = call_raw(env, uri).await;
    let s = res.status();
    let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
    (s, String::from_utf8(bytes.to_vec()).unwrap())
}

fn src(path: &str) -> String {
    std::fs::read_to_string(format!("{}/{path}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

/// Every `.rs` file under `src/`, production code only (up to its `#[cfg(test)]`).
fn sources() -> Vec<(String, String)> {
    fn walk(dir: &std::path::Path, out: &mut Vec<(String, String)>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = std::fs::read_to_string(&path).unwrap();
                let text = text.split("#[cfg(test)]").next().unwrap_or_default().to_string();
                out.push((path.display().to_string(), text));
            }
        }
    }
    let mut out = Vec::new();
    walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut out);
    out
}

// ---- §5.7.1 only the worker reaches run_approved ----

#[tokio::test]
async fn only_worker_reaches_run_approved() {
    let mut callers = Vec::new();
    for (path, text) in sources() {
        for (n, line) in text.lines().enumerate() {
            if line.contains("run_approved(") && !line.contains("fn run_approved(") {
                callers.push(format!("{path}:{}", n + 1));
            }
        }
    }
    assert_eq!(callers.len(), 1, "run_approved has exactly one caller: {callers:?}");
    assert!(callers[0].contains("src/life/send_worker.rs:"), "{callers:?}");
    // It is live code now: no dead_code allowance in front of it
    let send = src("src/life/send.rs");
    let at = send.find("pub(crate) async fn run_approved(").expect("run_approved");
    let before = &send[send[..at].rfind("\n\n").unwrap_or(0)..at];
    assert!(!before.contains("dead_code"), "{before}");
    // The worker starts next to the sources tick
    assert!(src("src/server/scheduler.rs").contains("crate::life::send_worker::spawn(state.clone(), shutdown.clone());"));
}

// ---- §5.7.6 the hold, Undo and the race ----

#[tokio::test]
async fn send_waits_10s_hold() {
    let w = on().await;
    card(&w.pool, "lmom_a").await;
    let id = draft(&w.env, "lmom_a").await;
    assert_eq!(tap(&w.env, "lmom_a", &id).await.0, StatusCode::OK);
    let row = w.env.state.db.life_send(HOME, &id).await.unwrap().unwrap();
    let send_at = row.send_at.unwrap();
    assert!(send_at >= row.approved_at.unwrap() + Duration::seconds(10), "{send_at} vs {:?}", row.approved_at);
    tick(&w, Utc::now()).await;
    tick(&w, send_at - Duration::milliseconds(1)).await;
    assert_eq!(sends(&w.fake).len(), 0, "no call before send_at");
    assert_eq!(send_state(&w.pool, &id).await, "held");
    tick(&w, send_at).await;
    assert_eq!(sends(&w.fake).len(), 1);
    assert_eq!(send_state(&w.pool, &id).await, "sent");
    assert_eq!(result_of(&w.pool, &id).await.as_deref(), Some("sent-1"), "the provider's id");
    // One call, never again
    tick(&w, send_at + Duration::seconds(2)).await;
    assert_eq!(sends(&w.fake).len(), 1);
}

#[tokio::test]
async fn undo_in_hold_sends_nothing() {
    let w = on().await;
    card(&w.pool, "lmom_a").await;
    let id = draft(&w.env, "lmom_a").await;
    assert_eq!(tap(&w.env, "lmom_a", &id).await.0, StatusCode::OK);
    let (s, v) = undo(&w.env, &id).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    // Another card's send in the same beat goes out: the worker ran, and skipped the undone one
    card(&w.pool, "lmom_b").await;
    let other = draft(&w.env, "lmom_b").await;
    assert_eq!(tap(&w.env, "lmom_b", &other).await.0, StatusCode::OK);
    tick(&w, due()).await;
    tick(&w, due() + Duration::seconds(30)).await;
    assert_eq!(sends(&w.fake).len(), 1, "only the other card's");
    assert_eq!(send_state(&w.pool, &other).await, "sent");
    assert_eq!(send_state(&w.pool, &id).await, "cancelled");
    let fresh = v["draft_id"].as_str().unwrap();
    assert_eq!(send_state(&w.pool, fresh).await, "draft", "the worker never touches a draft");
    assert_eq!(count(&w.pool, "SELECT COUNT(*) FROM life_receipts WHERE moment_id = 'lmom_a'").await, 0, "nothing went out, so no receipt");
}

#[tokio::test]
async fn undo_and_worker_race_one_wins() {
    // Both at once: exactly one of them wins
    let w = on().await;
    card(&w.pool, "lmom_a").await;
    let id = draft(&w.env, "lmom_a").await;
    assert_eq!(tap(&w.env, "lmom_a", &id).await.0, StatusCode::OK);
    let ((s, v), ()) = tokio::join!(undo(&w.env, &id), tick(&w, due()));
    let state = send_state(&w.pool, &id).await;
    match s {
        StatusCode::OK => {
            assert_eq!(state, "cancelled");
            assert_eq!(sends(&w.fake).len(), 0);
        }
        StatusCode::CONFLICT => {
            assert_eq!(v["code"], "too_late", "{v}");
            assert_eq!(state, "sent");
            assert_eq!(sends(&w.fake).len(), 1);
        }
        other => panic!("{other}: {v}"),
    }
    // Undo first: the worker's claim finds nothing held
    let w = on().await;
    card(&w.pool, "lmom_a").await;
    let id = draft(&w.env, "lmom_a").await;
    assert_eq!(tap(&w.env, "lmom_a", &id).await.0, StatusCode::OK);
    assert_eq!(undo(&w.env, &id).await.0, StatusCode::OK);
    assert_eq!(w.env.state.db.life_send_claim(HOME, &id, due()).await.unwrap(), Claim::Lost);
    // The worker first: Undo is too late and writes nothing
    let fresh: String = sqlx::query_scalar("SELECT id FROM life_sends WHERE state = 'draft'").fetch_one(&w.pool).await.unwrap();
    assert_eq!(tap(&w.env, "lmom_a", &fresh).await.0, StatusCode::OK);
    assert!(matches!(w.env.state.db.life_send_claim(HOME, &fresh, due()).await.unwrap(), Claim::Go(_)));
    let (s, v) = undo(&w.env, &fresh).await;
    assert_eq!((s, &v["code"]), (StatusCode::CONFLICT, &json!("too_late")), "{v}");
    assert_eq!(send_state(&w.pool, &fresh).await, "sending");
    assert_eq!(count(&w.pool, "SELECT COUNT(*) FROM life_sends WHERE state = 'draft'").await, 0);
}

#[tokio::test]
async fn reapprove_after_other_steps_finished_holds() {
    let w = on().await;
    card_with(&w.pool, "lmom_a", &[STEP, "split"]).await;
    let id = draft(&w.env, "lmom_a").await;
    assert_eq!(tap(&w.env, "lmom_a", &id).await.0, StatusCode::OK);
    // The other step ran with the yes and finished during the hold
    let split = step_of(&w.env, "lmom_a", "split").await.0;
    assert!(split == "done" || split == "failed", "{split}");
    let fresh = undo(&w.env, &id).await.1["draft_id"].as_str().unwrap().to_string();
    assert_eq!(runner::finish_if_settled(&w.env.state.db, &home(), "lmom_a").await.unwrap(), Settled::Waiting);
    assert_eq!(moment(&w.env, "lmom_a").await.state, "doing", "its new draft is live");
    let (s, v) = tap(&w.env, "lmom_a", &fresh).await;
    assert_eq!((s, &v["state"]), (StatusCode::OK, &json!("held")), "{v}");
    tick(&w, due()).await;
    assert_eq!(send_state(&w.pool, &fresh).await, "sent");
    assert_eq!(sends(&w.fake).len(), 1);
    assert_eq!(step_of(&w.env, "lmom_a", STEP).await, ("done".into(), None));
    assert_eq!(moment(&w.env, "lmom_a").await.state, "done");
}

// ---- §5.7.6 the 60 s bound and the restart rule ----

#[tokio::test]
async fn worker_expires_stale_held() {
    let w = on().await;
    card(&w.pool, "lmom_a").await;
    let id = draft(&w.env, "lmom_a").await;
    assert_eq!(tap(&w.env, "lmom_a", &id).await.0, StatusCode::OK);
    let send_at = w.env.state.db.life_send(HOME, &id).await.unwrap().unwrap().send_at.unwrap();
    // A worker that stalled (a sleeping laptop) wakes up past the bound: it never sends
    tick(&w, send_at + Duration::seconds(61)).await;
    assert_eq!(sends(&w.fake).len(), 0);
    assert_eq!(send_state(&w.pool, &id).await, "expired");
    assert_eq!(result_of(&w.pool, &id).await.as_deref(), Some(LINE_STALE));
    assert_eq!(step_of(&w.env, "lmom_a", STEP).await, ("failed".into(), Some(LINE_STALE.to_string())));
    assert_eq!(count(&w.pool, "SELECT COUNT(*) FROM life_receipts").await, 0, "nothing went out");
    assert_eq!(moment(&w.env, "lmom_a").await.state, "doing", "the card waits for Try again");
}

#[tokio::test]
async fn boot_sweep_runs_before_first_tick() {
    let w = on().await;
    card(&w.pool, "lmom_a").await;
    let id = draft(&w.env, "lmom_a").await;
    assert_eq!(tap(&w.env, "lmom_a", &id).await.0, StatusCode::OK);
    // Held before a restart, and due by the time the worker starts
    sqlx::query("UPDATE life_sends SET send_at = ? WHERE id = ?").bind(Utc::now() - Duration::seconds(1)).bind(&id).execute(&w.pool).await.unwrap();
    let shutdown = tokio_util::sync::CancellationToken::new();
    let worker = send_worker::start(w.env.state.clone(), shutdown.clone()).await;
    // `start` returns only after the sweep: the row is already expired, before any tick
    assert_eq!(send_state(&w.pool, &id).await, "expired");
    assert_eq!(result_of(&w.pool, &id).await.as_deref(), Some(LINE_STALE));
    shutdown.cancel();
    worker.await.unwrap();
    assert_eq!(sends(&w.fake).len(), 0, "a restart never sends");
    // And in the code: the sweep is awaited before the loop is spawned
    let worker = src("src/life/send_worker.rs");
    let start = &worker[worker.find("pub async fn start(").unwrap()..];
    let (sweep, spawn) = (start.find("boot_sweep(").unwrap(), start.find("tokio::spawn(").unwrap());
    assert!(sweep < spawn, "the boot sweep runs before the first tick");
}

#[tokio::test]
async fn boot_expires_held_and_marks_sending_unknown() {
    let w = on().await;
    card(&w.pool, "lmom_a").await;
    card(&w.pool, "lmom_b").await;
    let held = draft(&w.env, "lmom_a").await;
    let sending = draft(&w.env, "lmom_b").await;
    assert_eq!(tap(&w.env, "lmom_a", &held).await.0, StatusCode::OK);
    assert_eq!(tap(&w.env, "lmom_b", &sending).await.0, StatusCode::OK);
    sqlx::query("UPDATE life_sends SET state = 'sending' WHERE id = ?").bind(&sending).execute(&w.pool).await.unwrap();
    send_worker::boot_sweep(&w.env.state, Utc::now()).await;
    assert_eq!((send_state(&w.pool, &held).await, result_of(&w.pool, &held).await), ("expired".into(), Some(LINE_STALE.into())));
    assert_eq!((send_state(&w.pool, &sending).await, result_of(&w.pool, &sending).await), ("unknown".into(), Some(LINE_UNKNOWN.into())));
    assert_eq!(step_of(&w.env, "lmom_a", STEP).await, ("failed".into(), Some(LINE_STALE.to_string())));
    assert_eq!(step_of(&w.env, "lmom_b", STEP).await, ("failed".into(), Some(LINE_UNKNOWN.to_string())));
    // Only the one that may have gone out has a receipt
    assert_eq!(count(&w.pool, "SELECT COUNT(*) FROM life_receipts WHERE moment_id = 'lmom_b'").await, 1);
    assert_eq!(count(&w.pool, "SELECT COUNT(*) FROM life_receipts").await, 1);
    tick(&w, due()).await;
    assert_eq!(sends(&w.fake).len(), 0, "a restart never sends, and an unknown send is never retried");
}

#[tokio::test]
async fn timeout_is_unknown_not_retried() {
    let w = on().await;
    w.fake.lock().unwrap().hang = true;
    card(&w.pool, "lmom_a").await;
    let id = draft(&w.env, "lmom_a").await;
    assert_eq!(tap(&w.env, "lmom_a", &id).await.0, StatusCode::OK);
    let at = due();
    send_worker::tick(&w.env.state, at, StdDuration::from_millis(300)).await;
    assert_eq!(send_state(&w.pool, &id).await, "unknown");
    assert_eq!(step_of(&w.env, "lmom_a", STEP).await, ("failed".into(), Some(LINE_UNKNOWN.to_string())));
    let summary: String = sqlx::query_scalar("SELECT summary FROM life_receipts").fetch_one(&w.pool).await.unwrap();
    assert!(summary.starts_with("Maybe sent from your Gmail"), "{summary}");
    tick(&w, at + Duration::seconds(5)).await;
    tick(&w, at + Duration::seconds(30)).await;
    assert_eq!(sends(&w.fake).len(), 1, "never retried");
    assert_eq!(get(&w.env, &id).await["result"], LINE_UNKNOWN);
}

// ---- §5.7.6 every send leaves a receipt; §5.7.3 the stored draft is sent ----

#[tokio::test]
async fn every_send_leaves_a_receipt() {
    let refused = json!({"error": {"message": "Invalid To header"}, "successful": false});
    for (status, body, end, line) in [
        (200, json!({"data": {"id": "18c1a0000000b001"}, "error": null, "successful": true}), "sent", None),
        (400, refused.clone(), "failed", Some(LINE_REJECTED)),
        (502, json!({"error": {"message": "Bad gateway"}}), "unknown", Some(LINE_UNKNOWN)),
    ] {
        let w = on().await;
        answer(&w, "GMAIL_SEND_EMAIL", status, body);
        card(&w.pool, "lmom_a").await;
        let id = draft(&w.env, "lmom_a").await;
        assert_eq!(tap(&w.env, "lmom_a", &id).await.0, StatusCode::OK);
        tick(&w, due()).await;
        assert_eq!(send_state(&w.pool, &id).await, end, "{status}");
        if let Some(line) = line {
            assert_eq!(result_of(&w.pool, &id).await.as_deref(), Some(line), "{status}");
        }
        let receipts: Vec<(String, String, String, String)> =
            sqlx::query_as("SELECT action, summary, detail, undo FROM life_receipts").fetch_all(&w.pool).await.unwrap();
        assert_eq!(receipts.len(), 1, "{status}: {receipts:?}");
        let (action, summary, detail, undo) = &receipts[0];
        assert_eq!((action.as_str(), undo.as_str()), ("email.send", "not_undoable"));
        let detail: Value = serde_json::from_str(detail).unwrap();
        assert_eq!(detail, json!({"send_id": id, "kind": "email.new"}));
        for secret in ["example.com", SUBJECT, "Friday"] {
            assert!(!summary.contains(secret), "{summary}");
        }
        let want = match end {
            "sent" => "Sent from your Gmail · ",
            "failed" => "Not sent from your Gmail · ",
            _ => "Maybe sent from your Gmail · ",
        };
        assert!(summary.starts_with(want), "{status}: {summary}");
        assert_eq!(sends(&w.fake).len(), 1);
    }
    // Cancelled writes none: nothing went out
    let w = on().await;
    card(&w.pool, "lmom_a").await;
    let id = draft(&w.env, "lmom_a").await;
    assert_eq!(tap(&w.env, "lmom_a", &id).await.0, StatusCode::OK);
    assert_eq!(undo(&w.env, &id).await.0, StatusCode::OK);
    tick(&w, due()).await;
    assert_eq!(count(&w.pool, "SELECT COUNT(*) FROM life_receipts").await, 0);
}

#[tokio::test]
async fn worker_sends_stored_payload() {
    let w = on().await;
    card(&w.pool, "lmom_a").await;
    let id = draft(&w.env, "lmom_a").await;
    // The person's edit is what's stored, and what's stored is what goes out
    let (s, v) = call(&w.env.app, "PATCH", &format!("/api/life/sends/{id}"), Some(json!({"subject": "Mine"}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(tap(&w.env, "lmom_a", &id).await.0, StatusCode::OK);
    tick(&w, due()).await;
    let calls = sends(&w.fake);
    assert_eq!(calls.len(), 1);
    let call = &calls[0];
    assert_eq!(call.path, "/api/v3.1/tools/execute/GMAIL_SEND_EMAIL");
    assert_eq!(call.key, LIFE_KEY);
    let stored: Payload = serde_json::from_str(&w.env.state.db.life_send(HOME, &id).await.unwrap().unwrap().payload).unwrap();
    assert_eq!(call.body["arguments"], send::args_for(&stored).unwrap(), "exactly the stored payload's arguments");
    let args = &call.body["arguments"];
    assert_eq!(args["recipient_email"], "ana@example.com");
    assert_eq!(args["subject"], "Mine");
    assert_eq!(args["body"], "I'm away until Friday.\nBack on Monday.");
    assert_eq!((&args["is_html"], &args["include_signature"]), (&json!(false), &json!(false)));
    assert!(args.get("bcc").is_none() && args.get("attachment").is_none(), "{args}");
}

#[tokio::test]
async fn run_approved_rechecks_account_and_passes_connected_account_id() {
    // On the approved account: the call names it
    let w = on().await;
    card(&w.pool, "lmom_a").await;
    let id = draft(&w.env, "lmom_a").await;
    assert_eq!(tap(&w.env, "lmom_a", &id).await.0, StatusCode::OK);
    tick(&w, due()).await;
    let calls = sends(&w.fake);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].body["connected_account_id"], "ca_gmail");
    assert_eq!(calls[0].body["user_id"], USER);
    // Reconnected to another account during the hold, or turned off: nothing goes out
    for (account, enabled) in [("ca_other", true), ("ca_gmail", false)] {
        let w = on().await;
        card(&w.pool, "lmom_a").await;
        let id = draft(&w.env, "lmom_a").await;
        assert_eq!(tap(&w.env, "lmom_a", &id).await.0, StatusCode::OK);
        source(&w.pool, GMAIL, "composio_gmail", "gmail", account, enabled).await;
        tick(&w, due()).await;
        assert_eq!(sends(&w.fake).len(), 0, "{account} {enabled}");
        assert_eq!(send_state(&w.pool, &id).await, "failed");
        assert_eq!(step_of(&w.env, "lmom_a", STEP).await, ("failed".into(), Some(LINE_RECONNECT.to_string())));
    }
}

// ---- S9, S2, F1, L1: the card after the send ----

#[tokio::test]
async fn send_step_waits_doing_until_worker() {
    let w = on().await;
    card(&w.pool, "lmom_a").await;
    let id = draft(&w.env, "lmom_a").await;
    assert_eq!(tap(&w.env, "lmom_a", &id).await.0, StatusCode::OK);
    // After the yes the send step waits for the worker, and so does the Moment
    assert_eq!(step_of(&w.env, "lmom_a", STEP).await, ("doing".into(), None));
    assert_eq!(moment(&w.env, "lmom_a").await.state, "doing");
    let out = runner::after_yes(&w.env.state.db, &Deps::not_yet(), &home(), "lmom_a", Utc::now()).await.unwrap();
    assert_eq!(out, AfterYes::Done { done: 0, failed: 0, waiting: 1 });
    // The worker's `sent`, then finish_if_settled after its COMMIT (S9): no SQLITE_BUSY
    tick(&w, due()).await;
    assert_eq!(send_state(&w.pool, &id).await, "sent");
    assert_eq!(step_of(&w.env, "lmom_a", STEP).await, ("done".into(), None));
    assert_eq!(moment(&w.env, "lmom_a").await.state, "done");
}

#[tokio::test]
async fn after_yes_finished_waits_for_live_send() {
    let w = on().await;
    card_with(&w.pool, "lmom_a", &[STEP, "remind"]).await;
    let id = draft(&w.env, "lmom_a").await;
    assert_eq!(tap(&w.env, "lmom_a", &id).await.0, StatusCode::OK);
    // The reminder ran with the yes; the Moment waits for the send
    let remind = step_of(&w.env, "lmom_a", "remind").await.0;
    assert!(remind == "done" || remind == "failed", "the reminder ran: {remind}");
    assert_eq!(step_of(&w.env, "lmom_a", STEP).await.0, "doing");
    assert_eq!(moment(&w.env, "lmom_a").await.state, "doing");
    assert_eq!(runner::finish_if_settled(&w.env.state.db, &home(), "lmom_a").await.unwrap(), Settled::Waiting);
    tick(&w, due()).await;
    assert_eq!(moment(&w.env, "lmom_a").await.state, "done");
}

#[tokio::test]
async fn fact_change_during_send_call_keeps_receipt_and_frees_card() {
    let w = on().await;
    let gate = Gate::default();
    w.fake.lock().unwrap().gate = Some(gate.clone());
    card(&w.pool, "lmom_a").await;
    let id = draft(&w.env, "lmom_a").await;
    assert_eq!(tap(&w.env, "lmom_a", &id).await.0, StatusCode::OK);
    let (state, at) = (w.env.state.clone(), due());
    let worker = tokio::spawn(async move { send_worker::tick(&state, at, LIMIT).await });
    tokio::time::timeout(StdDuration::from_secs(10), gate.arrived.notified()).await.expect("the worker made its call");
    assert_eq!(send_state(&w.pool, &id).await, "sending");
    // A fact changes while the call is out: the yes is cleared
    let out = w.env.state.db.life_apply(&home(), "lmom_a", Event::FactChanged).await.unwrap();
    assert!(out.is_ok(), "{out:?}");
    w.fake.lock().unwrap().gate = None;
    gate.release.notify_one();
    worker.await.unwrap();
    assert_eq!(send_state(&w.pool, &id).await, "sent");
    assert_eq!(count(&w.pool, "SELECT COUNT(*) FROM life_receipts").await, 1);
    assert_eq!(step_of(&w.env, "lmom_a", STEP).await, ("failed".into(), Some(LINE_WENT_OUT_CHANGED.to_string())));
    let m = moment(&w.env, "lmom_a").await;
    assert_eq!(m.state, "ready", "the card isn't wedged");
    // "Looks good": the step that went out counts as settled, and F1c puts it done
    let (s, v) = call(&w.env.app, "POST", "/api/life/moments/lmom_a/accept", Some(json!({"version": m.version, "left_out": []}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(settled_state(&w.env, "lmom_a", "done").await, "done");
    assert_eq!(step_of(&w.env, "lmom_a", STEP).await, ("done".into(), None));
    assert_eq!(sends(&w.fake).len(), 1, "it went out once");
}

#[tokio::test]
async fn change_after_sent_does_not_redraft() {
    let w = on().await;
    card(&w.pool, "lmom_a").await;
    let id = draft(&w.env, "lmom_a").await;
    assert_eq!(tap(&w.env, "lmom_a", &id).await.0, StatusCode::OK);
    tick(&w, due()).await;
    assert_eq!(send_state(&w.pool, &id).await, "sent");
    // A Change re-prepares the card; the step that went out is never drafted again
    assert!(w.env.state.db.life_apply(&home(), "lmom_a", Event::FactChanged).await.unwrap().is_ok());
    assert_eq!(moment(&w.env, "lmom_a").await.state, "ready");
    let payload = send::canonical(&email(Some(GMAIL))).unwrap();
    let new = NewSend { moment_id: "lmom_a", step_key: STEP, payload: &payload, recipients: "[]", dropped: 0 };
    assert_eq!(w.env.state.db.life_send_draft(&home(), &new, Utc::now()).await.unwrap(), Drafted::AlreadySent);
    assert_eq!(count(&w.pool, "SELECT COUNT(*) FROM life_sends WHERE state IN ('draft', 'held', 'sending')").await, 0, "no Send action");
    assert_eq!(count(&w.pool, "SELECT COUNT(*) FROM life_receipts").await, 1, "the receipt shows");
    let (s, v) = call(&w.env.app, "POST", &format!("/api/life/sends/{id}/again"), Some(json!({}))).await;
    assert_eq!((s, &v["code"]), (StatusCode::CONFLICT, &json!("already_sent")), "{v}");
    assert_eq!(sends(&w.fake).len(), 1);
}

#[tokio::test]
async fn change_after_unknown_draft_warns() {
    let w = on().await;
    answer(&w, "GMAIL_SEND_EMAIL", 504, json!({"error": {"message": "timeout"}}));
    card(&w.pool, "lmom_a").await;
    let id = draft(&w.env, "lmom_a").await;
    assert_eq!(tap(&w.env, "lmom_a", &id).await.0, StatusCode::OK);
    tick(&w, due()).await;
    assert_eq!(send_state(&w.pool, &id).await, "unknown");
    // Change: the card is prepared again and the step drafted again
    assert!(w.env.state.db.life_apply(&home(), "lmom_a", Event::FactChanged).await.unwrap().is_ok());
    assert_eq!(moment(&w.env, "lmom_a").await.state, "ready");
    sqlx::query("UPDATE life_steps SET state = 'ready', error = NULL WHERE moment_id = 'lmom_a'").execute(&w.pool).await.unwrap();
    let first = draft(&w.env, "lmom_a").await;
    assert_eq!(get(&w.env, &first).await["check_sent_first"], json!(true));
    // A second Change: the cancelled draft in between doesn't hide the warning (L1)
    let second = draft(&w.env, "lmom_a").await;
    assert_eq!(send_state(&w.pool, &first).await, "cancelled");
    assert_eq!(get(&w.env, &second).await["check_sent_first"], json!(true));
    // Approve → Undo: still warns
    w.fake.lock().unwrap().direct.clear();
    assert_eq!(tap(&w.env, "lmom_a", &second).await.0, StatusCode::OK);
    let third = undo(&w.env, &second).await.1["draft_id"].as_str().unwrap().to_string();
    assert_eq!(get(&w.env, &third).await["check_sent_first"], json!(true));
    assert_eq!(sends(&w.fake).len(), 1);
}

#[tokio::test]
async fn moment_change_during_hold_cancels() {
    let w = on().await;
    card(&w.pool, "lmom_a").await;
    let id = draft(&w.env, "lmom_a").await;
    assert_eq!(tap(&w.env, "lmom_a", &id).await.0, StatusCode::OK);
    let out = w.env.state.db.life_apply(&home(), "lmom_a", Event::FactChanged).await.unwrap();
    assert!(out.is_ok(), "{out:?}");
    tick(&w, due()).await;
    assert_eq!(sends(&w.fake).len(), 0);
    assert_eq!((send_state(&w.pool, &id).await, result_of(&w.pool, &id).await), ("cancelled".into(), Some(LINE_CHANGED.into())));
    // Exactly as Undo: a new draft, the step back to ready, no receipt
    assert_eq!(count(&w.pool, "SELECT COUNT(*) FROM life_sends WHERE state = 'draft'").await, 1);
    assert_eq!(step_of(&w.env, "lmom_a", STEP).await, ("ready".into(), None));
    assert_eq!(count(&w.pool, "SELECT COUNT(*) FROM life_receipts").await, 0);
}

#[tokio::test]
async fn boot_sweep_sent_after_bump_falls_back_to_failed() {
    // It went out, then the process died before the step moved, and a fact changed meanwhile
    let w = on().await;
    card(&w.pool, "lmom_a").await;
    let id = draft(&w.env, "lmom_a").await;
    assert_eq!(tap(&w.env, "lmom_a", &id).await.0, StatusCode::OK);
    sqlx::query("UPDATE life_sends SET state = 'sending' WHERE id = ?").bind(&id).execute(&w.pool).await.unwrap();
    sqlx::query("UPDATE life_sends SET state = 'sent' WHERE id = ?").bind(&id).execute(&w.pool).await.unwrap();
    assert!(w.env.state.db.life_apply(&home(), "lmom_a", Event::FactChanged).await.unwrap().is_ok());
    send_worker::boot_sweep(&w.env.state, Utc::now()).await;
    assert_eq!(step_of(&w.env, "lmom_a", STEP).await, ("failed".into(), Some(LINE_WENT_OUT_CHANGED.to_string())));
    assert_eq!(send_state(&w.pool, &id).await, "sent");
    // Without the bump the boot sweep puts it done, and the card finishes
    let w = on().await;
    card(&w.pool, "lmom_a").await;
    let id = draft(&w.env, "lmom_a").await;
    assert_eq!(tap(&w.env, "lmom_a", &id).await.0, StatusCode::OK);
    sqlx::query("UPDATE life_sends SET state = 'sending' WHERE id = ?").bind(&id).execute(&w.pool).await.unwrap();
    sqlx::query("UPDATE life_sends SET state = 'sent' WHERE id = ?").bind(&id).execute(&w.pool).await.unwrap();
    send_worker::boot_sweep(&w.env.state, Utc::now()).await;
    assert_eq!(step_of(&w.env, "lmom_a", STEP).await, ("done".into(), None));
    assert_eq!(moment(&w.env, "lmom_a").await.state, "done");
}

#[tokio::test]
async fn stopped_part_way_skips_send_steps_after_restart() {
    // A crash left the send step `doing` with only a draft: back to ready, the card waits for it
    let w = on().await;
    card(&w.pool, "lmom_a").await;
    let id = draft(&w.env, "lmom_a").await;
    assert_eq!(tap(&w.env, "lmom_a", &id).await.0, StatusCode::OK);
    let fresh = undo(&w.env, &id).await.1["draft_id"].as_str().unwrap().to_string();
    sqlx::query("UPDATE life_steps SET state = 'doing' WHERE step_key = ?").bind(STEP).execute(&w.pool).await.unwrap();
    send_worker::boot_sweep(&w.env.state, Utc::now()).await;
    assert_eq!(step_of(&w.env, "lmom_a", STEP).await, ("ready".into(), None));
    assert_eq!(send_state(&w.pool, &fresh).await, "draft");
    assert_eq!(moment(&w.env, "lmom_a").await.state, "doing");
    // Only a cancelled row: ready, and the card settles
    sqlx::query("UPDATE life_sends SET state = 'cancelled' WHERE id = ?").bind(&fresh).execute(&w.pool).await.unwrap();
    sqlx::query("UPDATE life_steps SET state = 'doing' WHERE step_key = ?").bind(STEP).execute(&w.pool).await.unwrap();
    send_worker::boot_sweep(&w.env.state, Utc::now()).await;
    assert_eq!(step_of(&w.env, "lmom_a", STEP).await, ("ready".into(), None));
    assert_eq!(moment(&w.env, "lmom_a").await.state, "done");
    // Newest sent: done (the "sent" half of boot_sweep_sent_after_bump_falls_back_to_failed)
    assert_eq!(sends(&w.fake).len(), 0, "the sweep never sends");
}

// ---- L3 and S8: the draft that outlives the yes ----

#[tokio::test]
async fn undo_keeps_moment_doing_until_draft_ends() {
    // (2) the draft expires through the sweep: the step fails with the line and the card waits
    // for Try again
    let w = on().await;
    card(&w.pool, "lmom_a").await;
    let id = draft(&w.env, "lmom_a").await;
    assert_eq!(tap(&w.env, "lmom_a", &id).await.0, StatusCode::OK);
    let fresh = undo(&w.env, &id).await.1["draft_id"].as_str().unwrap().to_string();
    assert_eq!(moment(&w.env, "lmom_a").await.state, "doing");
    let now = Utc::now();
    send_worker::sweep_drafts(&w.env.state, now).await;
    assert_eq!(send_state(&w.pool, &fresh).await, "draft", "not yet 24 h");
    send_worker::sweep_drafts(&w.env.state, now + Duration::hours(25)).await;
    assert_eq!((send_state(&w.pool, &fresh).await, result_of(&w.pool, &fresh).await), ("expired".into(), Some(LINE_DRAFT_EXPIRED.into())));
    assert_eq!(step_of(&w.env, "lmom_a", STEP).await, ("failed".into(), Some(LINE_DRAFT_EXPIRED.to_string())));
    assert_eq!(moment(&w.env, "lmom_a").await.state, "doing");
    // (3) Undo → approve → the worker's sent: done
    let w = on().await;
    card(&w.pool, "lmom_a").await;
    let id = draft(&w.env, "lmom_a").await;
    assert_eq!(tap(&w.env, "lmom_a", &id).await.0, StatusCode::OK);
    let fresh = undo(&w.env, &id).await.1["draft_id"].as_str().unwrap().to_string();
    assert_eq!(tap(&w.env, "lmom_a", &fresh).await.0, StatusCode::OK);
    tick(&w, due()).await;
    assert_eq!(send_state(&w.pool, &fresh).await, "sent");
    assert_eq!(moment(&w.env, "lmom_a").await.state, "done");
    // S8: a draft prepared ahead on a ready card expires: the step stays ready, no line
    let w = on().await;
    card(&w.pool, "lmom_a").await;
    let id = draft(&w.env, "lmom_a").await;
    let before = format!("{:?}", moment(&w.env, "lmom_a").await);
    send_worker::sweep_drafts(&w.env.state, Utc::now() + Duration::hours(25)).await;
    assert_eq!(send_state(&w.pool, &id).await, "expired");
    assert_eq!(step_of(&w.env, "lmom_a", STEP).await, ("ready".into(), None));
    assert_eq!(format!("{:?}", moment(&w.env, "lmom_a").await), before, "the card is untouched");
    let (s, v) = tap(&w.env, "lmom_a", &id).await;
    assert_eq!((s, &v["code"]), (StatusCode::CONFLICT, &json!("already")), "{v}");
}

// ---- §5.7.9 Calendar's fallback and no route ----

#[tokio::test]
async fn calendar_403_falls_back_to_ics() {
    let w = on().await;
    source(&w.pool, CALENDAR, "composio_calendar", "googlecalendar", "ca_googlecalendar", true).await;
    answer(&w, "GOOGLECALENDAR_CREATE_EVENT", 403, json!({"error": {"message": "Request had insufficient authentication scopes."}}));
    card(&w.pool, "lmom_a").await;
    let id = draft_with(&w.env, "lmom_a", &invite(&["bo@example.com"], Some(CALENDAR))).await;
    assert_eq!(tap(&w.env, "lmom_a", &id).await.0, StatusCode::OK);
    tick(&w, due()).await;
    assert_eq!(sends(&w.fake).len(), 1, "one call, no retry");
    assert_eq!((send_state(&w.pool, &id).await, result_of(&w.pool, &id).await), ("failed".into(), Some(LINE_SCOPE.into())));
    assert_eq!(step_of(&w.env, "lmom_a", STEP).await, ("failed".into(), Some(LINE_SCOPE.to_string())));
    let config: String = sqlx::query_scalar("SELECT config FROM life_sources WHERE id = ?").bind(CALENDAR).fetch_one(&w.pool).await.unwrap();
    assert_eq!(serde_json::from_str::<Value>(&config).unwrap()["can_write"], json!(false), "the tile asks to reconnect");
    // The card offers the file instead
    let (s, ics) = call_text(&w.env, &format!("/api/life/sends/{id}/event.ics")).await;
    assert_eq!(s, StatusCode::OK);
    assert!(ics.contains("BEGIN:VCALENDAR") && ics.contains("Dinner with Bo"), "{ics}");
    assert!(!ics.contains("ATTENDEE") && !ics.contains("bo@example.com"), "{ics}");
    let summary: String = sqlx::query_scalar("SELECT summary FROM life_receipts").fetch_one(&w.pool).await.unwrap();
    assert!(summary.starts_with("Not added to your Google Calendar"), "{summary}");
}

#[tokio::test]
async fn ics_fallback_has_no_attendees() {
    let w = on().await;
    source(&w.pool, CALENDAR, "composio_calendar", "googlecalendar", "ca_googlecalendar", true).await;
    card(&w.pool, "lmom_a").await;
    let p = invite(&["bo@example.com", "cy@example.com"], Some(CALENDAR));
    let id = draft_with(&w.env, "lmom_a", &p).await;
    let ics = send::ics(&id, &p, Utc::now()).unwrap();
    assert!(!ics.contains("ATTENDEE") && !ics.contains("ORGANIZER") && !ics.contains("example.com"), "{ics}");
    assert!(ics.contains(&format!("{id}@kwant.si")), "{ics}");
    let res = call_raw(&w.env, &format!("/api/life/sends/{id}/event.ics")).await;
    assert_eq!(res.status(), StatusCode::OK);
    let h = res.headers();
    assert!(h["content-type"].to_str().unwrap().starts_with("text/calendar"), "{h:?}");
    assert!(h["content-disposition"].to_str().unwrap().starts_with("attachment"), "{h:?}");
    // An email has no .ics, and an invite no mailto
    card(&w.pool, "lmom_b").await;
    let email_card = draft_with(&w.env, "lmom_b", &email(Some(GMAIL))).await;
    assert_eq!(call_raw(&w.env, &format!("/api/life/sends/{email_card}/event.ics")).await.status(), StatusCode::CONFLICT);
    assert_eq!(call(&w.env.app, "GET", &format!("/api/life/sends/{id}/mailto"), None).await.0, StatusCode::CONFLICT);
}

#[tokio::test]
async fn no_route_offers_mailto_and_ics() {
    let w = on().await;
    card(&w.pool, "lmom_a").await;
    card(&w.pool, "lmom_b").await;
    let mail = draft_with(&w.env, "lmom_a", &email(None)).await;
    assert_eq!(get(&w.env, &mail).await["route"], "none");
    let (s, v) = call(&w.env.app, "GET", &format!("/api/life/sends/{mail}/mailto"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let href = v["href"].as_str().unwrap();
    assert_eq!(href, "mailto:ana@example.com?subject=Away%20next%20week&body=I%27m%20away%20until%20Friday.%0ABack%20on%20Monday.");
    let event = draft_with(&w.env, "lmom_b", &invite(&["bo@example.com"], None)).await;
    assert_eq!(get(&w.env, &event).await["route"], "none");
    let (s, ics) = call_text(&w.env, &format!("/api/life/sends/{event}/event.ics")).await;
    assert_eq!(s, StatusCode::OK);
    assert!(ics.contains("BEGIN:VEVENT") && !ics.contains("ATTENDEE"), "{ics}");
    // A long body is clipped to fit, with an ellipsis
    let mut long = email(None);
    long.body = "word ".repeat(1500);
    let href = send::mailto(&long);
    assert!(href.len() <= send::MAILTO_MAX, "{}", href.len());
    assert!(href.ends_with("%E2%80%A6"), "{}", &href[href.len() - 20..]);
    // Nothing went out, and nothing could
    tick(&w, due()).await;
    assert_eq!(sends(&w.fake).len(), 0);
}

#[tokio::test]
async fn send_updates_none_without_guests() {
    let w = on().await;
    source(&w.pool, CALENDAR, "composio_calendar", "googlecalendar", "ca_googlecalendar", true).await;
    card(&w.pool, "lmom_a").await;
    card(&w.pool, "lmom_b").await;
    let alone = draft_with(&w.env, "lmom_a", &invite(&[], Some(CALENDAR))).await;
    let guests = draft_with(&w.env, "lmom_b", &invite(&["bo@example.com"], Some(CALENDAR))).await;
    assert_eq!(tap(&w.env, "lmom_a", &alone).await.0, StatusCode::OK);
    tick(&w, due()).await;
    assert_eq!(tap(&w.env, "lmom_b", &guests).await.0, StatusCode::OK);
    tick(&w, due()).await;
    let calls = sends(&w.fake);
    assert_eq!(calls.len(), 2);
    for c in &calls {
        assert_eq!(c.path, "/api/v3.1/tools/execute/GOOGLECALENDAR_CREATE_EVENT");
        assert_eq!(c.body["connected_account_id"], "ca_googlecalendar");
        assert_eq!(c.body["arguments"]["create_meeting_room"], json!(false), "no Meet link the card never showed");
        assert_eq!(c.body["arguments"]["calendar_id"], "primary");
    }
    assert_eq!((&calls[0].body["arguments"]["send_updates"], &calls[0].body["arguments"]["attendees"]), (&json!("none"), &json!([])));
    assert_eq!((&calls[1].body["arguments"]["send_updates"], &calls[1].body["arguments"]["attendees"]), (&json!("all"), &json!(["bo@example.com"])));
    let summaries: Vec<String> = sqlx::query_scalar("SELECT summary FROM life_receipts ORDER BY created_at, rowid").fetch_all(&w.pool).await.unwrap();
    assert!(summaries[0].starts_with("Added to your Google Calendar · "), "{summaries:?}");
    assert_eq!(summaries[1], "Added to your Google Calendar · invites sent to 1 guest");
}

// ---- §5.7.8 logs ----

/// A log writer for one test.
#[derive(Clone, Default)]
struct Logs(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Logs {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn send_logs_carry_no_content() {
    let logs = Logs::default();
    let writer = logs.clone();
    let subscriber = tracing_subscriber::fmt().with_max_level(tracing::Level::INFO).with_ansi(false).with_writer(move || writer.clone()).finish();
    let _logging = tracing::subscriber::set_default(subscriber);

    // Sent, refused by Google (its error names the address), maybe sent, and stale
    let w = on().await;
    for (n, (status, body)) in [
        (200, json!({"data": {"id": "18c1a0000000b001"}, "successful": true, "error": null})),
        (400, json!({"error": {"message": "Invalid To header: ana@example.com"}, "successful": false})),
        (503, json!({"error": {"message": "Away next week could not be sent"}})),
    ]
    .into_iter()
    .enumerate()
    {
        let m = format!("lmom_{n}");
        card(&w.pool, &m).await;
        answer(&w, "GMAIL_SEND_EMAIL", status, body);
        let id = draft(&w.env, &m).await;
        assert_eq!(tap(&w.env, &m, &id).await.0, StatusCode::OK);
        tick(&w, due()).await;
    }
    card(&w.pool, "lmom_stale").await;
    let stale = draft(&w.env, "lmom_stale").await;
    assert_eq!(tap(&w.env, "lmom_stale", &stale).await.0, StatusCode::OK);
    tick(&w, due() + Duration::seconds(70)).await;

    let text = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    let lines: Vec<&str> = text.lines().filter(|l| l.contains("life send ")).collect();
    for want in ["life send email.new ok", "life send email.new failed", "life send email.new unknown", "life send email.new cancelled"] {
        assert!(lines.iter().any(|l| l.trim_end().ends_with(want)), "{want} in {lines:?}");
    }
    for line in &lines {
        let tail = &line[line.find("life send ").unwrap()..];
        assert_eq!(tail.trim_end().split(' ').count(), 4, "only `life send <kind> <end>`: {line}");
        assert!(!line.contains("lsend_") && !line.contains("18c1a"), "no id: {line}");
    }
    for secret in ["example.com", "Ana@", SUBJECT, "Friday", "Invalid To header", "could not be sent"] {
        assert!(!text.contains(secret), "{secret} in the logs:\n{text}");
    }
}
