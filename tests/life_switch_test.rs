//! kwant Life S2, the per-space switch (spec autonomy/kwant-life/spec.md §9, §5, §11 row S2).
//!
//! Life is off by default and only the person turns it on: `GET/PUT /api/spaces/:id/life`, a
//! `life` event on the switch, `GET /api/life/today` is `{"on":false}` while it is off, and
//! `DELETE /api/spaces/:id/life/data` forgets the space's Life rows and their vault secrets.
//! A bot's turn token gets 403 on every one of these routes.

mod common;

use axum::http::StatusCode;
use common::*;
use kwnt::sandbox::credentials::CredentialStore;
use serde_json::{json, Value};

const BOT: &str = "turn-token-of-a-bot";
/// The vault owner Life source secrets are saved under (`kwnt::life::VAULT_OWNER`).
const LIFE_VAULT: &str = "kwnt-life";
/// Every table that holds a space's Life data. `life_geo_cache` has no space and is not listed:
/// forgetting empties it (`forget_removes_the_looked_up_addresses`).
const LIFE_TABLES: [&str; 11] = [
    "life_spaces",
    "life_sources",
    "life_signals",
    "life_moments",
    "life_facts",
    "life_steps",
    "life_receipts",
    "life_kind_prefs",
    "life_nudges",
    "life_reads",
    "life_mail_seen",
];

fn life(space: &str) -> String {
    format!("/api/spaces/{space}/life")
}

async fn as_bot(env: &Env, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    call_with(&env.app, method, uri, body, &[("authorization", &format!("Bearer {BOT}"))]).await
}

async fn raw(env: &Env) -> sqlx::SqlitePool {
    sqlx::SqlitePool::connect(&format!("sqlite://{}", env.tmp.path().join("data").join("kwnt.db").display())).await.unwrap()
}

async fn new_space(env: &Env, name: &str) -> String {
    let (s, v) = call(&env.app, "POST", "/api/spaces", Some(json!({"name": name}))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    v["id"].as_str().unwrap().to_string()
}

/// Every Moment kind (spec §13.3) set to `on`, as `kinds` reads.
fn all_kinds(on: bool) -> Value {
    json!({
        "trip": on, "birthday_mine": on, "birthday_theirs": on, "appointment": on,
        "renewal": on, "return_by": on, "parked": on,
    })
}

/// The `life` events on the stream so far, as they go over the wire.
fn life_events(rx: &mut tokio::sync::broadcast::Receiver<kwnt::drivers::events::RuntimeEvent>) -> Vec<Value> {
    let mut out = vec![];
    while let Ok(e) = rx.try_recv() {
        let wire = e.to_wire();
        if wire["type"] == "life" {
            out.push(wire["data"].clone());
        }
    }
    out
}

#[tokio::test]
async fn life_is_off_by_default() {
    let env = setup().await;
    let (s, v) = call(&env.app, "GET", &life("spc_default"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        v,
        json!({
            "on": false, "quiet_max": 3, "quiet_from": "22:00", "quiet_to": "07:00", "geo_on": true, "prep_bot": null,
            "updated_at": null, "my_birthday": null, "kinds": all_kinds(true),
        }),
        "a space that never touched Life reads as the defaults"
    );
    let (s, v) = call(&env.app, "GET", "/api/life/today", None).await;
    assert_eq!((s, v), (StatusCode::OK, json!({"on": false})), "off means Today is only {{\"on\":false}}");
    let (s, v) = call(&env.app, "GET", "/api/spaces/spc_nope/life", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "an unknown space: {v}");
}

#[tokio::test]
async fn put_on_then_get_on_then_off_again() {
    let env = setup().await;
    let mut rx = env.state.event_sender.subscribe();

    let (s, v) = call(&env.app, "PUT", &life("spc_default"), Some(json!({"on": true}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["on"], true, "{v}");
    assert_eq!(v["quiet_max"], 3, "fields left out keep their value: {v}");
    assert!(v["updated_at"].is_string(), "{v}");
    let (_, v) = call(&env.app, "GET", &life("spc_default"), None).await;
    assert_eq!(v["on"], true, "{v}");
    assert_eq!(life_events(&mut rx), [json!({"space_id": "spc_default", "on": true, "moment_id": null, "state": null})]);

    // Today answers as on (S9 fills the lists); it is never {"on":false} now
    let (s, v) = call(&env.app, "GET", "/api/life/today", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["on"], true, "{v}");

    // The rest of the settings, then off again: the settings stay
    let (s, v) = call(
        &env.app,
        "PUT",
        &life("spc_default"),
        Some(json!({"quiet_max": 0, "quiet_from": "21:30", "quiet_to": "06:45", "geo_on": false, "prep_bot": env.a})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (&v["on"], &v["quiet_max"], &v["quiet_from"], &v["quiet_to"], &v["geo_on"], &v["prep_bot"]),
        (&json!(true), &json!(0), &json!("21:30"), &json!("06:45"), &json!(false), &json!(env.a)),
        "{v}"
    );
    assert!(life_events(&mut rx).is_empty(), "only the switch sends an event");

    let (s, v) = call(&env.app, "PUT", &life("spc_default"), Some(json!({"on": false, "prep_bot": null}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!((&v["on"], &v["quiet_max"], &v["prep_bot"]), (&json!(false), &json!(0), &Value::Null), "{v}");
    assert_eq!(life_events(&mut rx), [json!({"space_id": "spc_default", "on": false, "moment_id": null, "state": null})]);
    let (_, v) = call(&env.app, "GET", "/api/life/today", None).await;
    assert_eq!(v, json!({"on": false}));
}

#[tokio::test]
async fn the_switch_is_per_space() {
    let env = setup().await;
    let work = new_space(&env, "Work").await;
    let (s, v) = call(&env.app, "PUT", &life(&work), Some(json!({"on": true}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (_, v) = call(&env.app, "GET", &format!("/api/life/today?space={work}"), None).await;
    assert_eq!(v["on"], true, "{v}");
    let (_, v) = call(&env.app, "GET", "/api/life/today", None).await;
    assert_eq!(v, json!({"on": false}), "the default space is still off");
    let (_, v) = call(&env.app, "GET", &life("spc_default"), None).await;
    assert_eq!(v["on"], false, "{v}");
}

#[tokio::test]
async fn an_agent_token_gets_403_and_changes_nothing() {
    let env = setup().await;
    for (method, uri, body) in [
        ("GET", life("spc_default"), None),
        ("PUT", life("spc_default"), Some(json!({"on": true}))),
        ("DELETE", format!("{}/data", life("spc_default")), None),
        ("GET", "/api/life/today".to_string(), None),
    ] {
        let (s, v) = as_bot(&env, method, &uri, body).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{method} {uri}: {v}");
    }
    let (_, v) = call(&env.app, "GET", &life("spc_default"), None).await;
    assert_eq!(v["on"], false, "a bot can't switch Life on: {v}");
}

#[tokio::test]
async fn settings_are_checked_before_anything_is_saved() {
    let env = setup().await;
    let other = new_space(&env, "Other").await;
    for body in [
        json!({"on": true, "quiet_max": 11}),
        json!({"on": true, "quiet_max": -1}),
        json!({"on": true, "quiet_from": "25:00"}),
        json!({"on": true, "quiet_to": "7:00"}),
        json!({"on": true, "quiet_to": "07:00; DROP TABLE life_spaces"}),
        json!({"on": true, "prep_bot": "no-such-bot"}),
        json!({"on": true, "prep_bot": env.a}),
        json!({"on": true, "kinds": {"holidays": false}}),
        json!({"on": true, "kinds": {"trip": false, "TRIP": false}}),
        json!({"on": true, "my_birthday": "1990-02-29"}),
        json!({"on": true, "my_birthday": "02-30"}),
        json!({"on": true, "my_birthday": "13-01"}),
        json!({"on": true, "my_birthday": "next friday"}),
        json!({"on": true, "my_birthday": "0000-01-02"}),
    ] {
        let space = if body["prep_bot"] == json!(env.a) { other.as_str() } else { "spc_default" };
        let (s, v) = call(&env.app, "PUT", &life(space), Some(body.clone())).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{body}: {v}");
        assert!(v["error"].is_string(), "{v}");
    }
    let (s, _) = call(&env.app, "PUT", &life("spc_default"), Some(json!({"on": true, "surprise": 1}))).await;
    assert!(s.is_client_error(), "an unknown field is refused, not ignored: {s}");
    let (s, _) = call(&env.app, "PUT", &life("spc_default"), Some(json!({"on": true, "kinds": {"trip": "no"}}))).await;
    assert!(s.is_client_error(), "a kind is on or off, nothing else: {s}");
    for space in ["spc_default", other.as_str()] {
        let (_, v) = call(&env.app, "GET", &life(space), None).await;
        assert_eq!((&v["on"], &v["kinds"], &v["my_birthday"]), (&json!(false), &all_kinds(true), &Value::Null), "nothing was saved: {v}");
    }
}

#[tokio::test]
async fn what_kwant_prepares_and_my_birthday() {
    let env = setup().await;
    let mut rx = env.state.event_sender.subscribe();
    let (s, v) = call(&env.app, "PUT", &life("spc_default"), Some(json!({"kinds": {"parked": false, "trip": false}, "my_birthday": "1990-01-02"}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let mut want = all_kinds(true);
    want["parked"] = json!(false);
    want["trip"] = json!(false);
    assert_eq!(v["kinds"], want, "{v}");
    assert_eq!(v["my_birthday"], "01-02", "the year is not kept: {v}");
    assert_eq!(v["on"], false, "kinds and a birthday don't switch Life on: {v}");
    assert!(life_events(&mut rx).is_empty(), "only the switch sends an event");

    // Only the kinds named change; the birthday stays
    let (s, v) = call(&env.app, "PUT", &life("spc_default"), Some(json!({"kinds": {"trip": true}}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    want["trip"] = json!(true);
    assert_eq!((&v["kinds"], &v["my_birthday"]), (&want, &json!("01-02")), "{v}");
    let (_, v) = call(&env.app, "GET", &life("spc_default"), None).await;
    assert_eq!((&v["kinds"], &v["my_birthday"]), (&want, &json!("01-02")), "{v}");

    // A card's "Never prepare …" and the toggle are the same flag
    let pool = raw(&env).await;
    let rows: Vec<(String, bool)> = sqlx::query_as("SELECT kind, never FROM life_kind_prefs WHERE space_id = 'spc_default' ORDER BY kind").fetch_all(&pool).await.unwrap();
    assert_eq!(rows, [("parked".to_string(), true), ("trip".to_string(), false)], "a row only for each kind the person touched");

    for (day, saved) in [("02-29", json!("02-29")), ("2000-02-29", json!("02-29")), ("", Value::Null)] {
        let (s, v) = call(&env.app, "PUT", &life("spc_default"), Some(json!({"my_birthday": day}))).await;
        assert_eq!((s, &v["my_birthday"]), (StatusCode::OK, &saved), "{day}: {v}");
    }
    let (_, v) = call(&env.app, "PUT", &life("spc_default"), Some(json!({"my_birthday": "12-31"}))).await;
    assert_eq!(v["my_birthday"], "12-31", "{v}");
    let (_, v) = call(&env.app, "PUT", &life("spc_default"), Some(json!({"my_birthday": null}))).await;
    assert_eq!(v["my_birthday"], Value::Null, "null clears it: {v}");
}

#[tokio::test]
async fn forget_deletes_the_spaces_life_rows_and_secrets_only() {
    let env = setup().await;
    let (s, v) = call(&env.app, "DELETE", &format!("{}/data", life("spc_default")), None).await;
    assert_eq!(s, StatusCode::OK, "forgetting an empty space is fine: {v}");
    assert_eq!(v["forgot"]["moments"], 0, "{v}");
    assert_eq!(v["on"], false, "{v}");

    let work = new_space(&env, "Work").await;
    let pool = raw(&env).await;
    for space in ["spc_default", work.as_str()] {
        let (s, v) = call(&env.app, "PUT", &life(space), Some(json!({"on": true}))).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        let p = |id: &str| format!("{space}-{id}");
        for (sql, binds) in [
            (
                "INSERT INTO life_sources (id, space_id, kind, label, config, created_at) VALUES (?, ?, 'ics', 'Calendar', '{}', CURRENT_TIMESTAMP)",
                vec![p("src")],
            ),
            (
                "INSERT INTO life_signals (id, space_id, source_id, source_ref, kind, fields, source_label, parsed_by, observed_at, moment_id, created_at) \
                 VALUES (?, ?, ?, 'uid-1', 'appointment', '{}', 'your calendar', 'ics', CURRENT_TIMESTAMP, ?, CURRENT_TIMESTAMP)",
                vec![p("sig"), p("src"), p("mom")],
            ),
            (
                "INSERT INTO life_moments (id, space_id, kind, dedupe_key, title, starts_at, tz, state_at, playbook, playbook_version, created_at, updated_at) \
                 VALUES (?, ?, 'appointment', 'appt:1', 'Dentist', CURRENT_TIMESTAMP, 'Europe/Berlin', CURRENT_TIMESTAMP, 'appointment', 1, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)",
                vec![p("mom")],
            ),
            (
                "INSERT INTO life_facts (id, space_id, moment_id, key, value, signal_id, quote, uncertain, confirmed) VALUES (?, ?, ?, 'place.name', 'Dr. Example', ?, 'Dr. Example', 0, 0)",
                vec![p("fact"), p("mom"), p("sig")],
            ),
            (
                "INSERT INTO life_steps (id, space_id, moment_id, step_key, mode, state, updated_at) VALUES (?, ?, ?, 'leave_by', 'auto', 'ready', CURRENT_TIMESTAMP)",
                vec![p("step"), p("mom")],
            ),
            (
                "INSERT INTO life_receipts (id, space_id, moment_id, step_key, action, summary, detail, undo, created_at) \
                 VALUES (?, ?, ?, 'leave_by', 'reminder', 'Reminder set', '{}', 'undoable', CURRENT_TIMESTAMP)",
                vec![p("rcp"), p("mom")],
            ),
            ("INSERT INTO life_kind_prefs (id, space_id, kind, never) VALUES (?, ?, 'trip', 1)", vec![p("pref")]),
            (
                "INSERT INTO life_nudges (id, space_id, moment_id, reason, critical, local_day, sent_at) VALUES (?, ?, ?, 'ready', 0, '2026-12-14', CURRENT_TIMESTAMP)",
                vec![p("ndg"), p("mom")],
            ),
        ] {
            // The second bind is always the space; the rest are ids in column order
            let mut q = sqlx::query(sql).bind(&binds[0]).bind(space);
            for b in &binds[1..] {
                q = q.bind(b);
            }
            q.execute(&pool).await.unwrap_or_else(|e| panic!("{sql}: {e}"));
        }
        // S5's read log (its id is a number, so it's not in the list above)
        sqlx::query("INSERT INTO life_reads (space_id, local_day, started, created_at) VALUES (?, '2026-12-14', 'background', CURRENT_TIMESTAMP)")
            .bind(space)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO life_mail_seen (source_id, ref, space_id, seen_at) VALUES (?, '<a@b>', ?, CURRENT_TIMESTAMP)")
            .bind(p("src"))
            .bind(space)
            .execute(&pool)
            .await
            .unwrap();
        env.state.credentials.save(LIFE_VAULT, "https://calendar.example", &p("src"), "secret-ics-token").await.unwrap();
    }
    // A secret of something else entirely is never touched
    env.state.credentials.save(LIFE_VAULT, "https://calendar.example", "not-a-source-of-this-space", "keep-me").await.unwrap();

    let mut rx = env.state.event_sender.subscribe();
    let (s, v) = call(&env.app, "DELETE", &format!("{}/data", life("spc_default")), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        v["forgot"],
        json!({"sources": 1, "signals": 1, "moments": 1, "facts": 1, "steps": 1, "receipts": 1, "kind_prefs": 1, "nudges": 1, "people": 0, "secrets": 1}),
        "{v}"
    );
    assert_eq!(v["on"], false, "forgetting turns Life off too: {v}");
    assert_eq!(life_events(&mut rx), [json!({"space_id": "spc_default", "on": false, "moment_id": null, "state": null})]);

    for table in LIFE_TABLES {
        let mine: i64 = sqlx::query_scalar(&format!("SELECT COUNT(*) FROM {table} WHERE space_id = 'spc_default'")).fetch_one(&pool).await.unwrap();
        assert_eq!(mine, 0, "{table} still has rows of the forgotten space");
        let theirs: i64 = sqlx::query_scalar(&format!("SELECT COUNT(*) FROM {table} WHERE space_id = ?")).bind(&work).fetch_one(&pool).await.unwrap();
        assert_eq!(theirs, 1, "{table}: the other space keeps its row");
    }
    let left: Vec<String> = env.state.credentials.list(LIFE_VAULT).await.unwrap().into_iter().map(|m| m.username).collect();
    assert_eq!(left.len(), 2, "{left:?}");
    assert!(left.contains(&format!("{work}-src")) && left.contains(&"not-a-source-of-this-space".to_string()), "{left:?}");

    let (_, v) = call(&env.app, "GET", &life("spc_default"), None).await;
    assert_eq!((&v["on"], &v["kinds"]), (&json!(false), &all_kinds(true)), "forgotten: off, every kind back on: {v}");
    let (_, v) = call(&env.app, "GET", "/api/life/today", None).await;
    assert_eq!(v, json!({"on": false}));
    let (_, v) = call(&env.app, "GET", &life(&work), None).await;
    assert_eq!(v["on"], true, "the other space is still on: {v}");
    assert_eq!(v["kinds"]["trip"], false, "the other space keeps its never for trips: {v}");
}

#[tokio::test]
async fn forget_removes_the_looked_up_addresses() {
    let env = setup().await;
    let pool = raw(&env).await;
    sqlx::query(
        "INSERT INTO life_geo_cache (key, provider, body, fetched_at, expires_at) \
         VALUES ('nominatim:musterstrasse, 12345 musterstadt', 'nominatim', '[]', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)",
    )
    .execute(&pool)
    .await
    .unwrap();
    let (s, v) = call(&env.app, "DELETE", &format!("{}/data", life("spc_default")), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM life_geo_cache").fetch_one(&pool).await.unwrap();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn a_locked_vault_stops_forget_before_anything_is_deleted() {
    // Bitwarden set up and not unlocked: the vault answers Locked
    let env = setup_with(|state| {
        use kwnt::sandbox::bitwarden::{BitwardenConfig, CONFIG_FILE};
        let data = state.config.data_dir.clone();
        let dir = data.join(kwnt::sandbox::credentials::VAULT_DIR);
        std::fs::create_dir_all(&dir).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o700)).unwrap();
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let cfg = BitwardenConfig {
            server_url: "https://vault.bitwarden.test".into(),
            email: "dummy@example.test".into(),
            client_id: None,
            device_id: "d".into(),
        };
        std::fs::write(dir.join(CONFIG_FILE), serde_json::to_vec(&cfg).unwrap()).unwrap();
        state.credentials = std::sync::Arc::new(kwnt::sandbox::vault::PasswordVault::open(&data));
    })
    .await;
    assert!(env.state.credentials.is_locked().await, "the test needs a locked vault");
    let (s, v) = call(&env.app, "PUT", &life("spc_default"), Some(json!({"on": true}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let pool = raw(&env).await;
    sqlx::query("INSERT INTO life_sources (id, space_id, kind, label, config, created_at) VALUES ('src-1', 'spc_default', 'ics', 'Calendar', '{}', CURRENT_TIMESTAMP)")
        .execute(&pool)
        .await
        .unwrap();

    let mut rx = env.state.event_sender.subscribe();
    let (s, v) = call(&env.app, "DELETE", &format!("{}/data", life("spc_default")), None).await;
    assert_eq!(s, StatusCode::LOCKED, "{v}");
    assert_eq!((&v["code"], &v["locked"]), (&json!("vault_locked"), &json!(true)), "{v}");
    let sources: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM life_sources WHERE space_id = 'spc_default'").fetch_one(&pool).await.unwrap();
    assert_eq!(sources, 1, "nothing is deleted while the secrets can't be");
    let (_, v) = call(&env.app, "GET", &life("spc_default"), None).await;
    assert_eq!(v["on"], true, "Life stays on: {v}");
    assert!(life_events(&mut rx).is_empty(), "nothing changed, so nothing is sent");
}
