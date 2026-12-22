//! kwant Life's send door, part 1 (onboarding spec §5.7, slice G1m): the `life_sends` table and
//! its triggers, the canonical payload and its hash, the Send tap (the card's yes and the hold in
//! one `BEGIN IMMEDIATE`), Undo, Try again, the 20-a-day cap, the runner's waiting send steps and
//! every path that ends a card or forgets data.
//!
//! Nothing here reaches Composio: no route sends, and the send worker is the only caller of
//! `run_approved` (its tests are in `tests/life_send_worker_test.rs`). Addresses are made up
//! (`example.com`).

mod common;

use axum::http::StatusCode;
use chrono::{DateTime, Duration, TimeZone, Utc};
use common::*;
use kwnt::db::life::{MomentHint, NewSignal, SignalField};
use kwnt::db::life_sends::{Approve, Drafted, NewSend, LINE_DONE, LINE_GONE, LINE_NEVER, SENDS_PER_DAY};
use kwnt::db::spaces::SpaceId;
use kwnt::life::deps::Deps;
use kwnt::life::moments::{Event, SignalKind, State};
use kwnt::life::runner::{self, AfterYes, Settled};
use kwnt::life::send::{self, Payload};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::collections::BTreeMap;

const BOT: &str = "turn-token-of-a-bot";
const HOME: &str = "spc_default";
const GMAIL: &str = "lsrc_gmail";
const STEP: &str = "ooo";

fn home() -> SpaceId {
    SpaceId::default_space()
}

async fn raw(env: &Env) -> SqlitePool {
    SqlitePool::connect(&format!("sqlite://{}", env.tmp.path().join("data").join("kwnt.db").display())).await.unwrap()
}

/// A server with Life on, a Gmail source on account `ca_gmail`, and the database behind it.
async fn on() -> (Env, SqlitePool) {
    let env = setup().await;
    let (s, v) = call(&env.app, "PUT", &format!("/api/spaces/{HOME}/life"), Some(json!({"on": true}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let pool = raw(&env).await;
    gmail(&pool, "ca_gmail", true).await;
    (env, pool)
}

async fn gmail(pool: &SqlitePool, account: &str, enabled: bool) {
    let config = json!({"toolkit": "gmail", "user": "kwant-life-x", "key_source": "vault", "account_id": account, "people": false});
    sqlx::query(
        "INSERT INTO life_sources (id, space_id, kind, label, config, enabled, created_at) VALUES (?, ?, 'composio_gmail', 'Gmail', ?, ?, ?) \
         ON CONFLICT(id) DO UPDATE SET config = excluded.config, enabled = excluded.enabled",
    )
    .bind(GMAIL)
    .bind(HOME)
    .bind(config.to_string())
    .bind(enabled)
    .bind(Utc::now())
    .execute(pool)
    .await
    .unwrap();
}

/// A ready trip card whose one kept ask step (`ooo`) is a send step.
async fn card(pool: &SqlitePool, id: &str) {
    card_in(pool, id, "ready").await;
}

async fn card_in(pool: &SqlitePool, id: &str, state: &str) {
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO life_moments (id, space_id, kind, dedupe_key, title, starts_at, ends_at, tz, state, state_at, \
         playbook, playbook_version, created_at, updated_at) VALUES (?, ?, 'trip', ?, 'Lisbon', ?, NULL, 'UTC', ?, ?, 'trip', 1, ?, ?)",
    )
    .bind(id)
    .bind(HOME)
    .bind(id)
    .bind(now + Duration::days(30))
    .bind(state)
    .bind(now)
    .bind(now)
    .bind(now)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO life_steps (id, space_id, moment_id, step_key, mode, state, updated_at) VALUES (?, ?, ?, ?, 'ask', 'ready', ?)",
    )
    .bind(format!("lstep_{}", uuid::Uuid::new_v4().simple()))
    .bind(HOME)
    .bind(id)
    .bind(STEP)
    .bind(now)
    .execute(pool)
    .await
    .unwrap();
}

fn payload(subject: &str) -> String {
    send::canonical(&Payload {
        v: 1,
        kind: "email.new".into(),
        source_id: Some(GMAIL.into()),
        account_id: Some("ca_gmail".into()),
        to: vec!["Ana@Example.com".into()],
        cc: vec![],
        subject: subject.into(),
        body: "I'm away until Friday.\r\nBack on Monday.".into(),
        thread_id: None,
        in_reply_to: None,
        event: None,
    })
    .unwrap()
}

/// A fresh draft for the card's send step.
async fn draft(env: &Env, moment: &str) -> String {
    let p = payload("Away next week");
    let recipients = json!([{"addr": "ana@example.com", "origin": "people", "new_to_you": false}]).to_string();
    let new = NewSend { moment_id: moment, step_key: STEP, payload: &p, recipients: &recipients, dropped: 0 };
    match env.state.db.life_send_draft(&home(), &new, Utc::now()).await.unwrap() {
        Drafted::Made(id) => id,
        other => panic!("no draft: {other:?}"),
    }
}

async fn get(env: &Env, id: &str) -> Value {
    let (s, v) = call(&env.app, "GET", &format!("/api/life/sends/{id}"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v
}

async fn approve(env: &Env, id: &str, hash: &str, version: i64) -> (StatusCode, Value) {
    call_with(&env.app, "POST", &format!("/api/life/sends/{id}/approve"), Some(json!({"hash": hash})), &[("x-life-version", &version.to_string())]).await
}

/// The Send tap on the draft as the card shows it.
async fn tap(env: &Env, id: &str) -> (StatusCode, Value) {
    let hash = get(env, id).await["hash"].as_str().unwrap().to_string();
    let version = moment(env, "lmom_a").await.version;
    approve(env, id, &hash, version).await
}

async fn undo(env: &Env, id: &str) -> (StatusCode, Value) {
    call(&env.app, "POST", &format!("/api/life/sends/{id}/undo"), Some(json!({}))).await
}

async fn again(env: &Env, id: &str) -> (StatusCode, Value) {
    call(&env.app, "POST", &format!("/api/life/sends/{id}/again"), Some(json!({}))).await
}

async fn moment(env: &Env, id: &str) -> kwnt::db::life::LifeMoment {
    env.state.db.life_moment(&home(), id).await.unwrap().unwrap()
}

async fn send_state(pool: &SqlitePool, id: &str) -> String {
    sqlx::query_scalar("SELECT state FROM life_sends WHERE id = ?").bind(id).fetch_one(pool).await.unwrap()
}

async fn step_of(env: &Env, moment: &str) -> (String, Option<String>) {
    let s = env.state.db.life_steps(&home(), moment).await.unwrap().into_iter().find(|s| s.step_key == STEP).unwrap();
    (s.state, s.error)
}

async fn count(pool: &SqlitePool, sql: &str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
}

/// What the send worker does after the hold: `held → sending → <end>`. Raw SQL, through
/// the triggers.
async fn worker_ends(pool: &SqlitePool, id: &str, end: &str) {
    sqlx::query("UPDATE life_sends SET state = 'sending' WHERE id = ?").bind(id).execute(pool).await.unwrap();
    sqlx::query("UPDATE life_sends SET state = ? WHERE id = ?").bind(end).bind(id).execute(pool).await.unwrap();
}

fn src(path: &str) -> String {
    std::fs::read_to_string(format!("{}/{path}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

/// Every `.rs` file under `src/`, with its path.
fn sources() -> Vec<(String, String)> {
    fn walk(dir: &std::path::Path, out: &mut Vec<(String, String)>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                // Production code only: a file's unit tests start at its `#[cfg(test)]`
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

/// The body of `fn name` in `text`, up to the next top-level item.
fn body_of<'a>(text: &'a str, name: &str) -> &'a str {
    let start = text.find(&format!("fn {name}(")).unwrap_or_else(|| panic!("no fn {name}"));
    let rest = &text[start..];
    let end = rest[1..].find("\n    pub async fn ").or_else(|| rest[1..].find("\n    async fn ")).or_else(|| rest[1..].find("\n}\n")).map_or(rest.len(), |e| e + 1);
    &rest[..end]
}

// ---- §5.7.1 only the tap sends ----

#[tokio::test]
async fn only_run_approved_calls_run_send() {
    let mut callers = Vec::new();
    for (path, text) in sources() {
        for (n, line) in text.lines().enumerate() {
            if line.contains("run_send(") && !line.contains("fn run_send(") {
                callers.push(format!("{path}:{}", n + 1));
            }
        }
    }
    assert_eq!(callers.len(), 1, "run_send has exactly one caller: {callers:?}");
    assert!(callers[0].contains("src/life/send.rs:"), "{callers:?}");
    let send = src("src/life/send.rs");
    assert!(body_of(&send, "run_approved").contains("composio::run_send(life, &approved)"), "run_approved sends the stored payload");
    // run_send takes the sealed token, never a slug or arguments
    let composio = src("src/life/composio.rs");
    let sig = &composio[composio.find("fn run_send(").unwrap()..];
    assert!(sig[..sig.find('{').unwrap()].contains("&send::Approved"), "{}", &sig[..200]);
}

#[tokio::test]
async fn held_is_written_only_by_approve() {
    let mut writers = Vec::new();
    let mut holders = Vec::new();
    for (path, text) in sources() {
        for (n, line) in text.lines().enumerate() {
            if line.contains("SET state = 'held'") {
                writers.push(format!("{path}:{}", n + 1));
            }
            if line.contains("life_send_hold_in(") && !line.contains("fn life_send_hold_in(") {
                holders.push(format!("{path}:{}", n + 1));
            }
        }
    }
    assert_eq!(writers.len(), 1, "one UPDATE writes held: {writers:?}");
    assert!(writers[0].contains("src/db/life_sends.rs"), "{writers:?}");
    assert_eq!(holders.len(), 1, "only approve holds: {holders:?}");
    let db = src("src/db/life_sends.rs");
    assert!(body_of(&db, "life_send_approve").contains("life_send_hold_in("), "the hold is in approve");
    assert!(body_of(&db, "life_send_hold_in").contains("state = 'held'"));
}

#[tokio::test]
async fn send_routes_are_person_only() {
    let (env, pool) = on().await;
    card(&pool, "lmom_a").await;
    let id = draft(&env, "lmom_a").await;
    let calls = [
        ("GET", format!("/api/life/sends/{id}"), None),
        ("PATCH", format!("/api/life/sends/{id}"), Some(json!({"subject": "Mine"}))),
        ("POST", format!("/api/life/sends/{id}/approve"), Some(json!({"hash": "x"}))),
        ("POST", format!("/api/life/sends/{id}/undo"), Some(json!({}))),
        ("POST", format!("/api/life/sends/{id}/again"), Some(json!({}))),
        ("GET", format!("/api/life/sends/{id}/mailto"), None),
        ("GET", format!("/api/life/sends/{id}/event.ics"), None),
    ];
    for (method, uri, body) in calls {
        let (s, v) = call_with(&env.app, method, &uri, body, &[("authorization", &format!("Bearer {BOT}")), ("x-life-version", "1")]).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{method} {uri}: {v}");
    }
    assert_eq!(send_state(&pool, &id).await, "draft", "nothing moved");
    assert_eq!(get(&env, &id).await["subject"], "Away next week");
}

// ---- §5.7.2 the table and its triggers ----

#[tokio::test]
async fn trigger_refuses_held_without_matching_hash() {
    let (env, pool) = on().await;
    card(&pool, "lmom_a").await;
    let id = draft(&env, "lmom_a").await;
    let now = Utc::now();
    let hold = |hash: String, version: Option<i64>, at: DateTime<Utc>| {
        let (pool, id) = (pool.clone(), id.clone());
        async move {
            sqlx::query("UPDATE life_sends SET state = 'held', approved_hash = ?, approved_at = ?, moment_version = ?, send_at = ? WHERE id = ?")
                .bind(hash)
                .bind(at)
                .bind(version)
                .bind(at)
                .bind(id)
                .execute(&pool)
                .await
        }
    };
    let row = env.state.db.life_send(HOME, &id).await.unwrap().unwrap();
    assert!(hold("0".repeat(64), Some(1), now).await.is_err(), "another hash");
    assert!(hold(row.hash.clone(), None, now).await.is_err(), "no Moment version");
    assert!(hold(row.hash.clone(), Some(1), now + Duration::hours(25)).await.is_err(), "approved after it ran out");
    // A payload swapped in the same statement
    let swapped = sqlx::query("UPDATE life_sends SET state = 'held', payload = ?, approved_hash = hash, approved_at = ?, moment_version = 1 WHERE id = ?")
        .bind(payload("Something else"))
        .bind(now)
        .bind(&id)
        .execute(&pool)
        .await;
    assert!(swapped.is_err());
    assert_eq!(send_state(&pool, &id).await, "draft");
    // Only forward, and what goes out is frozen once it isn't a draft
    assert!(sqlx::query("UPDATE life_sends SET state = 'sent' WHERE id = ?").bind(&id).execute(&pool).await.is_err());
    assert!(hold(row.hash.clone(), Some(1), now).await.is_ok(), "the matching hold passes");
    let frozen = sqlx::query("UPDATE life_sends SET payload = ?, hash = ? WHERE id = ?")
        .bind(payload("Changed"))
        .bind(send::hash(&payload("Changed")))
        .bind(&id)
        .execute(&pool)
        .await;
    assert!(frozen.is_err(), "a held payload can't change");
    assert!(sqlx::query("UPDATE life_sends SET state = 'draft' WHERE id = ?").bind(&id).execute(&pool).await.is_err());
}

#[tokio::test]
async fn one_live_send_row_per_step() {
    let (env, pool) = on().await;
    card(&pool, "lmom_a").await;
    let first = draft(&env, "lmom_a").await;
    let second = draft(&env, "lmom_a").await;
    assert_eq!(send_state(&pool, &first).await, "cancelled", "a new draft replaces the live one");
    assert_eq!(send_state(&pool, &second).await, "draft");
    // SQLite itself refuses a second live row
    let dup = sqlx::query(
        "INSERT INTO life_sends (id, space_id, moment_id, step_key, kind, source_id, payload, hash, state, expires_at, created_at, updated_at) \
         SELECT 'lsend_dup', space_id, moment_id, step_key, kind, source_id, payload, hash, 'draft', expires_at, created_at, updated_at \
         FROM life_sends WHERE id = ?",
    )
    .bind(&second)
    .execute(&pool)
    .await;
    assert!(dup.is_err(), "two live rows for one step");
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_sends WHERE state IN ('draft','held','sending')").await, 1);
}

// ---- §5.7.3 the hash, single use, 24 h, edits ----

#[tokio::test]
async fn approve_binds_payload_hash() {
    let (env, pool) = on().await;
    card(&pool, "lmom_a").await;
    let id = draft(&env, "lmom_a").await;
    let shown = get(&env, &id).await;
    let p = payload("Away next week");
    assert_eq!(shown["hash"], json!(send::hash(&p)));
    assert_eq!(shown["to"], json!(["ana@example.com"]), "addresses in full, lower-cased");
    assert_eq!(shown["body"], json!("I'm away until Friday.\nBack on Monday."));
    let (s, v) = approve(&env, &id, &"f".repeat(64), 1).await;
    assert_eq!((s, &v["code"]), (StatusCode::CONFLICT, &json!("changed")), "{v}");
    assert_eq!(send_state(&pool, &id).await, "draft");
    let (s, v) = approve(&env, &id, shown["hash"].as_str().unwrap(), 1).await;
    assert_eq!((s, &v["state"]), (StatusCode::OK, &json!("held")), "{v}");
    let row = env.state.db.life_send(HOME, &id).await.unwrap().unwrap();
    assert_eq!(row.approved_hash.as_deref(), Some(row.hash.as_str()));
    assert_eq!(row.moment_version, Some(1));
    assert_eq!((row.send_at.unwrap() - row.approved_at.unwrap()).num_seconds(), 10, "the 10 s hold");
}

#[tokio::test]
async fn approve_is_single_use() {
    let (env, pool) = on().await;
    card(&pool, "lmom_a").await;
    let id = draft(&env, "lmom_a").await;
    let hash = get(&env, &id).await["hash"].as_str().unwrap().to_string();
    assert_eq!(approve(&env, &id, &hash, 1).await.0, StatusCode::OK);
    let version = moment(&env, "lmom_a").await.version;
    let (s, v) = approve(&env, &id, &hash, version).await;
    assert_eq!((s, &v["code"]), (StatusCode::CONFLICT, &json!("already")), "{v}");
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_sends WHERE state = 'held'").await, 1);
}

#[tokio::test]
async fn approve_after_24h_is_410() {
    let (env, pool) = on().await;
    card(&pool, "lmom_a").await;
    let id = draft(&env, "lmom_a").await;
    let hash = get(&env, &id).await["hash"].as_str().unwrap().to_string();
    sqlx::query("UPDATE life_sends SET expires_at = ? WHERE id = ?").bind(Utc::now() - Duration::minutes(1)).bind(&id).execute(&pool).await.unwrap();
    let (s, v) = approve(&env, &id, &hash, 1).await;
    assert_eq!((s, &v["code"]), (StatusCode::GONE, &json!("expired")), "{v}");
    assert_eq!(send_state(&pool, &id).await, "draft");
    assert_eq!(moment(&env, "lmom_a").await.state, "ready", "a refused tap is no yes");
}

#[tokio::test]
async fn edit_changes_hash_and_needs_new_tap() {
    let (env, pool) = on().await;
    card(&pool, "lmom_a").await;
    let id = draft(&env, "lmom_a").await;
    let before = get(&env, &id).await;
    let (s, after) = call(&env.app, "PATCH", &format!("/api/life/sends/{id}"), Some(json!({"subject": "Away until Friday", "cc": ["Bo@Example.com"]}))).await;
    assert_eq!(s, StatusCode::OK, "{after}");
    assert_ne!(after["hash"], before["hash"]);
    assert_eq!(after["cc"], json!(["bo@example.com"]));
    let typed = after["recipients"].as_array().unwrap().iter().find(|r| r["addr"] == "bo@example.com").unwrap().clone();
    assert_eq!((&typed["origin"], &typed["new_to_you"]), (&json!("typed"), &json!(true)), "{after}");
    // The old tap is void; the new one goes
    let (s, v) = approve(&env, &id, before["hash"].as_str().unwrap(), 1).await;
    assert_eq!((s, &v["code"]), (StatusCode::CONFLICT, &json!("changed")), "{v}");
    let (s, v) = approve(&env, &id, after["hash"].as_str().unwrap(), 1).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    // Nothing changes once held
    let (s, v) = call(&env.app, "PATCH", &format!("/api/life/sends/{id}"), Some(json!({"subject": "Late"}))).await;
    assert_eq!((s, &v["code"]), (StatusCode::CONFLICT, &json!("already")), "{v}");
    let row = env.state.db.life_send(HOME, &id).await.unwrap().unwrap();
    assert!(row.payload.contains("Away until Friday"));
}

#[tokio::test]
async fn approve_body_cannot_carry_fields() {
    let (env, pool) = on().await;
    card(&pool, "lmom_a").await;
    let id = draft(&env, "lmom_a").await;
    let hash = get(&env, &id).await["hash"].as_str().unwrap().to_string();
    for extra in [json!({"hash": hash, "to": ["eve@example.com"]}), json!({"hash": hash, "body": "other"}), json!({"hash": hash, "bcc": ["x@example.com"]})] {
        let (s, _) = call_with(&env.app, "POST", &format!("/api/life/sends/{id}/approve"), Some(extra.clone()), &[("x-life-version", "1")]).await;
        assert!(s.is_client_error(), "{extra}: {s}");
    }
    // The Moment version comes in its header, and nothing goes without it
    let (s, v) = call(&env.app, "POST", &format!("/api/life/sends/{id}/approve"), Some(json!({"hash": hash}))).await;
    assert_eq!((s, &v["code"]), (StatusCode::BAD_REQUEST, &json!("version")), "{v}");
    assert_eq!(send_state(&pool, &id).await, "draft");
    let (s, _) = call(&env.app, "PATCH", &format!("/api/life/sends/{id}"), Some(json!({"bcc": ["x@example.com"]}))).await;
    assert!(s.is_client_error());
}

#[tokio::test]
async fn account_change_voids_approval() {
    let (env, pool) = on().await;
    card(&pool, "lmom_a").await;
    let id = draft(&env, "lmom_a").await;
    // Reconnected to another Google account after the draft was made
    gmail(&pool, "ca_other", true).await;
    let (s, v) = tap(&env, &id).await;
    assert_eq!((s, &v["code"]), (StatusCode::CONFLICT, &json!("reconnect")), "{v}");
    gmail(&pool, "ca_gmail", false).await;
    let (s, v) = tap(&env, &id).await;
    assert_eq!((s, &v["code"]), (StatusCode::CONFLICT, &json!("reconnect")), "a source that's off: {v}");
    sqlx::query("DELETE FROM life_sources WHERE id = ?").bind(GMAIL).execute(&pool).await.unwrap();
    let (s, v) = tap(&env, &id).await;
    assert_eq!((s, &v["code"]), (StatusCode::CONFLICT, &json!("reconnect")), "{v}");
    assert_eq!(send_state(&pool, &id).await, "draft");
    assert_eq!(moment(&env, "lmom_a").await.state, "ready");
}

#[tokio::test]
async fn approve_is_begin_immediate_with_life_accept_in() {
    let db = src("src/db/life_sends.rs");
    let body = body_of(&db, "life_send_approve");
    let (begin, accept, hold) = (body.find("self.begin_write()"), body.find("life_accept_in("), body.find("life_send_hold_in("));
    assert!(begin.is_some() && accept.is_some() && hold.is_some(), "{body}");
    assert!(begin < accept && accept < hold, "the yes, then the hold, in one BEGIN IMMEDIATE");
    let life = src("src/db/life.rs");
    assert!(body_of(&life, "life_accept").contains("life_accept_in("), "the plain accept is the same code");
    // And it behaves as one: the tap is the card's yes
    let (env, pool) = on().await;
    card(&pool, "lmom_a").await;
    let id = draft(&env, "lmom_a").await;
    assert_eq!(tap(&env, &id).await.0, StatusCode::OK);
    let m = moment(&env, "lmom_a").await;
    assert_eq!((m.state.as_str(), m.accepted_by.as_deref()), ("doing", Some("person")));
    assert_eq!(step_of(&env, "lmom_a").await, ("doing".into(), None), "the send step waits for the worker");
}

#[tokio::test]
async fn stale_version_holds_nothing() {
    let (env, pool) = on().await;
    card(&pool, "lmom_a").await;
    let id = draft(&env, "lmom_a").await;
    let hash = get(&env, &id).await["hash"].as_str().unwrap().to_string();
    sqlx::query("UPDATE life_moments SET version = 2 WHERE id = 'lmom_a'").execute(&pool).await.unwrap();
    let (s, v) = approve(&env, &id, &hash, 1).await;
    assert_eq!((s, &v["code"], &v["current_version"]), (StatusCode::CONFLICT, &json!("stale"), &json!(2)), "{v}");
    assert_eq!(send_state(&pool, &id).await, "draft");
    assert_eq!(moment(&env, "lmom_a").await.state, "ready");
    // Not waiting for a yes at all
    let (env, pool) = on().await;
    card_in(&pool, "lmom_a", "preparing").await;
    let id = draft(&env, "lmom_a").await;
    let (s, v) = tap(&env, &id).await;
    assert_eq!((s, &v["code"]), (StatusCode::CONFLICT, &json!("state")), "{v}");
    assert_eq!(send_state(&pool, &id).await, "draft");
}

#[tokio::test]
async fn subject_newline_is_422() {
    let (env, pool) = on().await;
    card(&pool, "lmom_a").await;
    let id = draft(&env, "lmom_a").await;
    let hash = get(&env, &id).await["hash"].clone();
    for (body, code) in [
        (json!({"subject": "Hi\r\nBcc: eve@example.com"}), "subject_newline"),
        (json!({"to": ["eve@example.com, mallory@example.com"]}), "bad_address"),
        (json!({"to": ["Eve <eve@example.com>"]}), "bad_address"),
        (json!({"body": "x".repeat(10_001)}), "body_too_long"),
    ] {
        let (s, v) = call(&env.app, "PATCH", &format!("/api/life/sends/{id}"), Some(body.clone())).await;
        assert_eq!((s, &v["code"]), (StatusCode::UNPROCESSABLE_ENTITY, &json!(code)), "{body}: {v}");
        assert!(!v.to_string().contains("eve@"), "the refusal never echoes the content: {v}");
    }
    assert_eq!(get(&env, &id).await["hash"], hash, "nothing changed");
}

#[tokio::test]
async fn no_bcc_no_attachments_in_args() {
    for p in [
        payload("Away"),
        send::canonical(&Payload {
            v: 1,
            kind: "email.reply".into(),
            source_id: Some(GMAIL.into()),
            account_id: Some("ca_gmail".into()),
            to: vec!["ana@example.com".into(), "bo@example.com".into()],
            cc: vec!["cy@example.com".into()],
            subject: "Re: Lisbon".into(),
            body: "Yes".into(),
            thread_id: Some("t-1".into()),
            in_reply_to: Some("<m-1@example.com>".into()),
            event: None,
        })
        .unwrap(),
        send::canonical(&Payload {
            v: 1,
            kind: "calendar.invite".into(),
            source_id: Some("lsrc_cal".into()),
            account_id: Some("ca_cal".into()),
            to: vec![],
            cc: vec![],
            subject: String::new(),
            body: String::new(),
            thread_id: None,
            in_reply_to: None,
            event: Some(send::EventPart {
                title: "Dinner".into(),
                start: "2027-05-03T19:00:00+01:00".into(),
                end: "2027-05-03T21:00:00+01:00".into(),
                tz: "Europe/Lisbon".into(),
                place: None,
                guests: vec!["ana@example.com".into()],
            }),
        })
        .unwrap(),
    ] {
        let args = send::args_for(&serde_json::from_str(&p).unwrap()).unwrap();
        let text = args.to_string().to_lowercase();
        for banned in ["bcc", "attachment", "file", "html\":true"] {
            assert!(!text.contains(banned), "{banned} in {args}");
        }
        if let Some(html) = args.get("is_html") {
            assert_eq!(html, &json!(false));
        }
    }
    // The argument structs have no such field at all
    let send = src("src/life/send.rs");
    for name in ["EmailArgs", "ReplyArgs", "EventArgs"] {
        let def = &send[send.find(&format!("pub struct {name}")).unwrap()..];
        let def = &def[..def.find('}').unwrap()];
        assert!(!def.contains("bcc") && !def.contains("attach"), "{def}");
    }
}

// ---- §5.7.6 Undo and Try again ----

#[tokio::test]
async fn undo_makes_new_draft_and_needs_new_tap() {
    let (env, pool) = on().await;
    card(&pool, "lmom_a").await;
    let id = draft(&env, "lmom_a").await;
    let hash = get(&env, &id).await["hash"].as_str().unwrap().to_string();
    assert_eq!(tap(&env, &id).await.0, StatusCode::OK);
    let (s, v) = undo(&env, &id).await;
    assert_eq!((s, &v["state"]), (StatusCode::OK, &json!("cancelled")), "{v}");
    let fresh = v["draft_id"].as_str().unwrap().to_string();
    assert_ne!(fresh, id);
    assert_eq!(send_state(&pool, &id).await, "cancelled");
    assert_eq!(send_state(&pool, &fresh).await, "draft");
    assert_eq!(get(&env, &fresh).await["hash"], json!(hash), "the same payload");
    // The old row's tap is spent; the new draft needs its own
    let version = moment(&env, "lmom_a").await.version;
    assert_eq!(approve(&env, &id, &hash, version).await.1["code"], "already");
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_sends WHERE state = 'held'").await, 0);
    // Undo once more is too late: nothing is held
    let (s, v) = undo(&env, &id).await;
    assert_eq!((s, &v["code"]), (StatusCode::CONFLICT, &json!("too_late")), "{v}");
}

#[tokio::test]
async fn undo_puts_send_step_back_to_ready() {
    let (env, pool) = on().await;
    card(&pool, "lmom_a").await;
    let id = draft(&env, "lmom_a").await;
    assert_eq!(tap(&env, &id).await.0, StatusCode::OK);
    assert_eq!(step_of(&env, "lmom_a").await.0, "doing");
    assert_eq!(undo(&env, &id).await.0, StatusCode::OK);
    assert_eq!(step_of(&env, "lmom_a").await, ("ready".into(), None));
    // A worker that already took it: Undo is too late and writes nothing
    let fresh: String = sqlx::query_scalar("SELECT id FROM life_sends WHERE state = 'draft'").fetch_one(&pool).await.unwrap();
    assert_eq!(tap(&env, &fresh).await.0, StatusCode::OK);
    sqlx::query("UPDATE life_sends SET state = 'sending' WHERE id = ?").bind(&fresh).execute(&pool).await.unwrap();
    assert_eq!(undo(&env, &fresh).await.1["code"], "too_late");
    assert_eq!(step_of(&env, "lmom_a").await.0, "doing");
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_sends WHERE state = 'draft'").await, 0);
}

#[tokio::test]
async fn reapprove_after_undo_is_same_yes() {
    let (env, pool) = on().await;
    card(&pool, "lmom_a").await;
    let id = draft(&env, "lmom_a").await;
    assert_eq!(tap(&env, &id).await.0, StatusCode::OK);
    let yes = moment(&env, "lmom_a").await;
    let fresh = undo(&env, &id).await.1["draft_id"].as_str().unwrap().to_string();
    let (s, v) = tap(&env, &fresh).await;
    assert_eq!((s, &v["state"]), (StatusCode::OK, &json!("held")), "{v}");
    let again = moment(&env, "lmom_a").await;
    assert_eq!((again.version, again.accepted_at, again.state.as_str()), (yes.version, yes.accepted_at, "doing"), "the same yes");
    assert_eq!(step_of(&env, "lmom_a").await.0, "doing");
}

#[tokio::test]
async fn again_from_cancelled_returns_the_live_draft() {
    let (env, pool) = on().await;
    card(&pool, "lmom_a").await;
    let id = draft(&env, "lmom_a").await;
    assert_eq!(tap(&env, &id).await.0, StatusCode::OK);
    let fresh = undo(&env, &id).await.1["draft_id"].as_str().unwrap().to_string();
    let (s, v) = again(&env, &id).await;
    assert_eq!((s, &v["draft_id"], &v["state"]), (StatusCode::OK, &json!(fresh), &json!("draft")), "{v}");
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_sends").await, 2, "nothing new written");
    // From failed: a new draft, and the step goes failed → ready
    assert_eq!(tap(&env, &fresh).await.0, StatusCode::OK);
    worker_ends(&pool, &fresh, "failed").await;
    sqlx::query("UPDATE life_steps SET state = 'failed', error = 'Not sent.' WHERE step_key = ?").bind(STEP).execute(&pool).await.unwrap();
    let (s, v) = again(&env, &fresh).await;
    assert_eq!((s, &v["state"]), (StatusCode::OK, &json!("draft")), "{v}");
    assert_ne!(v["draft_id"], json!(fresh));
    assert_eq!(step_of(&env, "lmom_a").await, ("ready".into(), None));
    // After it went out: never again
    let newest = v["draft_id"].as_str().unwrap().to_string();
    assert_eq!(tap(&env, &newest).await.0, StatusCode::OK);
    worker_ends(&pool, &newest, "sent").await;
    assert_eq!(again(&env, &fresh).await.1["code"], "already_sent");
}

#[tokio::test]
async fn no_send_on_done_gone_or_never_card() {
    for end in ["done", "gone", "never"] {
        let (env, pool) = on().await;
        card(&pool, "lmom_a").await;
        let id = draft(&env, "lmom_a").await;
        sqlx::query("UPDATE life_sends SET state = 'expired' WHERE id = ?").bind(&id).execute(&pool).await.unwrap();
        let live = draft(&env, "lmom_a").await;
        sqlx::query("UPDATE life_moments SET state = ? WHERE id = 'lmom_a'").bind(end).execute(&pool).await.unwrap();
        let (s, v) = again(&env, &id).await;
        assert_eq!((s, &v["code"]), (StatusCode::CONFLICT, &json!("state")), "{end}: {v}");
        let (s, v) = tap(&env, &live).await;
        assert_eq!(s, StatusCode::CONFLICT, "{end}: {v}");
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_sends WHERE state IN ('held', 'sending', 'sent')").await, 0, "{end}");
    }
}

// ---- §5.7.6 a card that ends ----

#[tokio::test]
async fn moment_gone_never_or_person_done_during_hold_cancels() {
    for (event, line) in [(Event::Cancelled, LINE_GONE), (Event::NeverForKind, LINE_NEVER), (Event::PersonDone, LINE_DONE)] {
        let (env, pool) = on().await;
        card(&pool, "lmom_a").await;
        let id = draft(&env, "lmom_a").await;
        assert_eq!(tap(&env, &id).await.0, StatusCode::OK);
        let out = env.state.db.life_apply(&home(), "lmom_a", event.clone()).await.unwrap();
        assert!(out.is_ok(), "{event:?}: {out:?}");
        let row = env.state.db.life_send(HOME, &id).await.unwrap().unwrap();
        assert_eq!((row.state.as_str(), row.result.as_deref()), ("cancelled", Some(line)), "{event:?}");
        assert_eq!(step_of(&env, "lmom_a").await, ("failed".into(), Some(line.to_string())), "{event:?}");
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_sends WHERE state IN ('draft', 'held')").await, 0, "no new draft: {event:?}");
    }
}

fn tap_signal(source_ref: &str, kind: SignalKind) -> NewSignal {
    let at = |d: u32| Utc.with_ymd_and_hms(2027, 5, d, 5, 10, 0).unwrap();
    let mut fields = BTreeMap::new();
    for (k, v) in [("flight.out.number", "TP 571"), ("flight.out.departs", "2027-05-03T07:10")] {
        fields.insert(k.to_string(), SignalField { value: v.into(), quote: format!("{k}: {v}"), uncertain: false });
    }
    NewSignal {
        source_id: "mail".into(),
        source_ref: source_ref.into(),
        kind,
        strong_key: Some("ABC123".into()),
        fields,
        source_label: "your TAP Air Portugal email".into(),
        parsed_by: "jsonld".into(),
        observed_at: Utc::now(),
        moment: MomentHint {
            title: "Lisbon".into(),
            starts_at: at(3),
            ends_at: Some(at(7)),
            tz: "Europe/Berlin".into(),
            subject: Some("Lisbon".into()),
            kind: None,
        },
    }
}

#[tokio::test]
async fn source_cancel_runs_cancel_live_in() {
    for held in [false, true] {
        let (env, pool) = on().await;
        let db = &env.state.db;
        let trip = db.life_ingest_signal(&home(), tap_signal("<b@tap>", SignalKind::Flight)).await.unwrap().moment_id.unwrap();
        sqlx::query("UPDATE life_moments SET state = 'ready' WHERE id = ?").bind(&trip).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO life_steps (id, space_id, moment_id, step_key, mode, state, updated_at) VALUES ('lstep_s', ?, ?, ?, 'ask', 'ready', ?)")
            .bind(HOME)
            .bind(&trip)
            .bind(STEP)
            .bind(Utc::now())
            .execute(&pool)
            .await
            .unwrap();
        let id = draft(&env, &trip).await;
        if held {
            let row = db.life_send(HOME, &id).await.unwrap().unwrap();
            let version = db.life_moment(&home(), &trip).await.unwrap().unwrap().version;
            let out = db.life_send_approve(&home(), &id, &row.hash, version, Utc::now() - Duration::days(1), Utc::now()).await.unwrap();
            assert!(matches!(out, Approve::Held { .. }), "{out:?}");
        }
        db.life_ingest_signal(&home(), tap_signal("<x@tap>", SignalKind::Cancel)).await.unwrap();
        assert_eq!(db.life_moment(&home(), &trip).await.unwrap().unwrap().state, "gone");
        let row = db.life_send(HOME, &id).await.unwrap().unwrap();
        assert_eq!((row.state.as_str(), row.result.as_deref()), ("cancelled", Some(LINE_GONE)), "held: {held}");
        assert_eq!(step_of(&env, &trip).await, ("failed".into(), Some(LINE_GONE.to_string())), "held: {held}");
    }
    // The cancel and the hook share one write transaction
    let life = src("src/db/life.rs");
    let ingest = body_of(&life, "ingest_signal");
    assert!(ingest.contains("begin_write()") && ingest.contains("cancel_live_in("), "{ingest}");
}

#[tokio::test]
async fn life_apply_uses_begin_write() {
    let life = src("src/db/life.rs");
    let apply = body_of(&life, "life_apply");
    assert!(apply.contains("self.begin_write()"), "{apply}");
    assert!(!apply.contains("self.pool.begin()"), "{apply}");
    for line in ["LINE_GONE", "LINE_NEVER", "LINE_DONE"] {
        assert!(apply.contains(line), "{line} in life_apply");
    }
}

// ---- §5.7.7 twenty a day ----

/// `n` sends that went out, approved at `at`.
async fn sent_rows(pool: &SqlitePool, n: i64, at: DateTime<Utc>) {
    for i in 0..n {
        let p = payload(&format!("Old {i}"));
        sqlx::query(
            "INSERT INTO life_sends (id, space_id, moment_id, step_key, kind, source_id, payload, hash, state, approved_hash, approved_at, \
             moment_version, expires_at, created_at, updated_at) VALUES (?, ?, ?, 'old', 'email.new', ?, ?, ?, 'sent', ?, ?, 1, ?, ?, ?)",
        )
        .bind(format!("lsend_old{i}"))
        .bind(HOME)
        .bind(format!("lmom_old{i}"))
        .bind(GMAIL)
        .bind(&p)
        .bind(send::hash(&p))
        .bind(send::hash(&p))
        .bind(at)
        .bind(at + Duration::hours(24))
        .bind(at)
        .bind(at)
        .execute(pool)
        .await
        .unwrap();
    }
}

#[tokio::test]
async fn daily_cap_holds_the_21st() {
    let (env, pool) = on().await;
    card(&pool, "lmom_a").await;
    let id = draft(&env, "lmom_a").await;
    sent_rows(&pool, SENDS_PER_DAY, Utc::now() - Duration::seconds(5)).await;
    let (s, v) = tap(&env, &id).await;
    assert_eq!((s, &v["code"]), (StatusCode::TOO_MANY_REQUESTS, &json!("daily_cap")), "{v}");
    assert_eq!(send_state(&pool, &id).await, "draft", "the draft waits; nothing queues");
    assert_eq!(moment(&env, "lmom_a").await.state, "ready", "a refused tap is no yes");
    // One fewer and it goes
    sqlx::query("DELETE FROM life_sends WHERE id = 'lsend_old0'").execute(&pool).await.unwrap();
    assert_eq!(tap(&env, &id).await.0, StatusCode::OK);
}

#[tokio::test]
async fn daily_cap_uses_person_tz() {
    // 20:00 UTC on Jan 10 is 09:00 on Jan 11 in Auckland (UTC+13): Auckland's day began at 11:00 UTC
    let now = Utc.with_ymd_and_hms(2027, 1, 10, 20, 0, 0).unwrap();
    let auckland = send::day_start("Pacific/Auckland", now);
    assert_eq!(auckland, Utc.with_ymd_and_hms(2027, 1, 10, 11, 0, 0).unwrap());
    assert_eq!(send::day_start("UTC", now), Utc.with_ymd_and_hms(2027, 1, 10, 0, 0, 0).unwrap());
    let (env, pool) = on().await;
    // Twenty sent at 10:00 UTC: yesterday in Auckland, today in UTC
    sent_rows(&pool, SENDS_PER_DAY, Utc.with_ymd_and_hms(2027, 1, 10, 10, 0, 0).unwrap()).await;
    card(&pool, "lmom_a").await;
    let id = draft(&env, "lmom_a").await;
    let row = env.state.db.life_send(HOME, &id).await.unwrap().unwrap();
    sqlx::query("UPDATE life_sends SET expires_at = ? WHERE id = ?").bind(now + Duration::hours(1)).bind(&id).execute(&pool).await.unwrap();
    let db = &env.state.db;
    assert_eq!(db.life_send_approve(&home(), &id, &row.hash, 1, send::day_start("UTC", now), now).await.unwrap(), Approve::DailyCap);
    assert!(matches!(db.life_send_approve(&home(), &id, &row.hash, 1, auckland, now).await.unwrap(), Approve::Held { .. }));
    // The route reads the person's time zone
    let (env, pool) = on().await;
    env.state.db.set_setting("timezone", "Pacific/Kiritimati").await.unwrap();
    let real = Utc::now();
    let (tz, utc) = (send::day_start("Pacific/Kiritimati", real), send::day_start("UTC", real));
    assert_ne!(tz, utc);
    sent_rows(&pool, SENDS_PER_DAY, tz.min(utc) + (tz.max(utc) - tz.min(utc)) / 2).await;
    card(&pool, "lmom_a").await;
    let id = draft(&env, "lmom_a").await;
    let (s, v) = tap(&env, &id).await;
    // Rows between the two midnights count only for the zone whose day began first
    let want = if tz < utc { StatusCode::TOO_MANY_REQUESTS } else { StatusCode::OK };
    assert_eq!(s, want, "{v}");
}

// ---- Forget ----

#[tokio::test]
async fn forget_all_leaves_no_send_payload() {
    let (env, pool) = on().await;
    card(&pool, "lmom_a").await;
    let id = draft(&env, "lmom_a").await;
    assert_eq!(tap(&env, &id).await.0, StatusCode::OK);
    // A held send: Forget waits for it
    let (s, v) = call(&env.app, "DELETE", &format!("/api/spaces/{HOME}/life/data"), None).await;
    assert_eq!((s, &v["code"]), (StatusCode::CONFLICT, &json!("sending")), "{v}");
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_sends").await, 1, "nothing forgotten yet");
    let fresh = undo(&env, &id).await.1["draft_id"].as_str().unwrap().to_string();
    assert_eq!(tap(&env, &fresh).await.0, StatusCode::OK);
    worker_ends(&pool, &fresh, "sent").await;
    let (s, v) = call(&env.app, "DELETE", &format!("/api/spaces/{HOME}/life/data"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_sends").await, 0);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_sends WHERE payload LIKE '%example.com%'").await, 0);
}

#[tokio::test]
async fn forget_clears_life_sends() {
    let (env, pool) = on().await;
    card(&pool, "lmom_a").await;
    draft(&env, "lmom_a").await;
    let now = Utc::now();
    sqlx::query("UPDATE life_moments SET starts_at = ?, ends_at = ? WHERE id = 'lmom_a'")
        .bind(now - Duration::days(50))
        .bind(now - Duration::days(45))
        .execute(&pool)
        .await
        .unwrap();
    env.state.db.life_prune(&home(), now).await.unwrap();
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_sends WHERE moment_id = 'lmom_a'").await, 0);
}

// ---- §5.7.10 the runner and the plain accept ----

#[tokio::test]
async fn accept_route_refuses_card_with_kept_send_step() {
    let (env, pool) = on().await;
    card(&pool, "lmom_a").await;
    draft(&env, "lmom_a").await;
    let uri = "/api/life/moments/lmom_a/accept";
    let (s, v) = call(&env.app, "POST", uri, Some(json!({"version": 1, "left_out": []}))).await;
    assert_eq!((s, &v["code"]), (StatusCode::CONFLICT, &json!("tap_send")), "{v}");
    assert_eq!(moment(&env, "lmom_a").await.state, "ready");
    // Leaving the send step out is a plain yes again
    let (s, v) = call(&env.app, "POST", uri, Some(json!({"version": 1, "left_out": [STEP]}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
}

#[tokio::test]
async fn stopped_part_way_skips_send_steps() {
    let (env, pool) = on().await;
    card(&pool, "lmom_a").await;
    let id = draft(&env, "lmom_a").await;
    assert_eq!(tap(&env, &id).await.0, StatusCode::OK);
    // A second pass during the hold leaves the send step waiting, never "stopped part way"
    let deps = Deps::not_yet();
    let out = runner::after_yes(&env.state.db, &deps, &home(), "lmom_a", Utc::now()).await.unwrap();
    assert_eq!(out, AfterYes::Done { done: 0, failed: 0, waiting: 1 });
    assert_eq!(step_of(&env, "lmom_a").await, ("doing".into(), None));
    assert_eq!(moment(&env, "lmom_a").await.state, "doing");
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_receipts").await, 0, "nothing ran");
    // A crash after Undo left the step doing with a draft: it goes back to ready
    let fresh = undo(&env, &id).await.1["draft_id"].as_str().unwrap().to_string();
    sqlx::query("UPDATE life_steps SET state = 'doing' WHERE step_key = ?").bind(STEP).execute(&pool).await.unwrap();
    let out = runner::after_yes(&env.state.db, &deps, &home(), "lmom_a", Utc::now()).await.unwrap();
    assert_eq!(out, AfterYes::Done { done: 0, failed: 0, waiting: 0 });
    assert_eq!(step_of(&env, "lmom_a").await, ("ready".into(), None));
    assert_eq!(send_state(&pool, &fresh).await, "draft");
}

#[tokio::test]
async fn after_yes_maps_failed_with_sent_to_done() {
    let (env, pool) = on().await;
    card(&pool, "lmom_a").await;
    let id = draft(&env, "lmom_a").await;
    assert_eq!(tap(&env, &id).await.0, StatusCode::OK);
    worker_ends(&pool, &id, "sent").await;
    sqlx::query("UPDATE life_steps SET state = 'failed', error = 'Not sent.' WHERE step_key = ?").bind(STEP).execute(&pool).await.unwrap();
    let out = runner::after_yes(&env.state.db, &Deps::not_yet(), &home(), "lmom_a", Utc::now()).await.unwrap();
    assert_eq!(out, AfterYes::Done { done: 1, failed: 0, waiting: 0 });
    assert_eq!(step_of(&env, "lmom_a").await, ("done".into(), None));
    assert_eq!(moment(&env, "lmom_a").await.state, "done");
}

#[tokio::test]
async fn undo_keeps_moment_doing_until_draft_ends() {
    let (env, pool) = on().await;
    card(&pool, "lmom_a").await;
    let id = draft(&env, "lmom_a").await;
    assert_eq!(tap(&env, &id).await.0, StatusCode::OK);
    let fresh = undo(&env, &id).await.1["draft_id"].as_str().unwrap().to_string();
    // Every other step is done: the card stays doing, with its Send
    let db = &env.state.db;
    assert_eq!(runner::finish_if_settled(db, &home(), "lmom_a").await.unwrap(), Settled::Waiting);
    assert_eq!(moment(&env, "lmom_a").await.state(), Some(State::Doing));
    assert_eq!(get(&env, &fresh).await["state"], "draft");
    // The draft expires (the worker's sweep: life_send_worker_test): the card waits for Try again
    sqlx::query("UPDATE life_sends SET state = 'expired' WHERE id = ?").bind(&fresh).execute(&pool).await.unwrap();
    sqlx::query("UPDATE life_steps SET state = 'failed' WHERE step_key = ?").bind(STEP).execute(&pool).await.unwrap();
    assert_eq!(runner::finish_if_settled(db, &home(), "lmom_a").await.unwrap(), Settled::Waiting);
    assert_eq!(moment(&env, "lmom_a").await.state, "doing");
}
