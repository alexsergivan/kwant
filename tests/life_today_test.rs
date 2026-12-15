//! kwant Life S9, the Today API (spec autonomy/kwant-life/spec.md §5.1, §5.1a, §5.2, §5.3, §5.4, §11 row S9).
//!
//! `GET /api/life/today` and `GET /api/life/moments/:id` show only what has a source, every action
//! is the person's alone, checks the card's version and runs once, and nothing unsafe from a mail
//! or a model reaches a link or an icon.

mod common;

use axum::http::StatusCode;
use chrono::{DateTime, Duration, Utc};
use common::*;
use serde_json::{json, Value};
use sqlx::SqlitePool;

const BOT: &str = "turn-token-of-a-bot";
const HOME: &str = "spc_default";

async fn raw(env: &Env) -> SqlitePool {
    SqlitePool::connect(&format!("sqlite://{}", env.tmp.path().join("data").join("kwnt.db").display())).await.unwrap()
}

/// A server with Life on in the default space, and the database behind it.
async fn on() -> (Env, SqlitePool) {
    let env = setup().await;
    turn_on(&env, HOME).await;
    let pool = raw(&env).await;
    (env, pool)
}

async fn turn_on(env: &Env, space: &str) {
    let (s, v) = call(&env.app, "PUT", &format!("/api/spaces/{space}/life"), Some(json!({"on": true}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
}

async fn new_space(env: &Env, name: &str) -> String {
    let (s, v) = call(&env.app, "POST", "/api/spaces", Some(json!({"name": name}))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    v["id"].as_str().unwrap().to_string()
}

async fn signal(pool: &SqlitePool, space: &str, id: &str, label: &str) {
    sqlx::query(
        "INSERT INTO life_signals (id, space_id, source_id, source_ref, kind, fields, source_label, parsed_by, observed_at, created_at) \
         VALUES (?, ?, 'lsrc_mail', ?, 'flight', '[]', ?, 'jsonld', ?, ?)",
    )
    .bind(id)
    .bind(space)
    .bind(id)
    .bind(label)
    .bind(Utc::now())
    .bind(Utc::now())
    .execute(pool)
    .await
    .unwrap();
}

struct M<'a> {
    id: &'a str,
    space: &'a str,
    kind: &'a str,
    title: &'a str,
    state: &'a str,
    starts_at: DateTime<Utc>,
    act_by: Option<DateTime<Utc>>,
    snooze_until: Option<DateTime<Utc>>,
}

impl Default for M<'_> {
    fn default() -> Self {
        M {
            id: "lmom_a",
            space: HOME,
            kind: "trip",
            title: "Lisbon",
            state: "ready",
            starts_at: Utc::now() + Duration::days(30),
            act_by: None,
            snooze_until: None,
        }
    }
}

async fn moment(pool: &SqlitePool, m: M<'_>) {
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO life_moments (id, space_id, kind, dedupe_key, title, starts_at, ends_at, tz, state, state_at, snooze_until, act_by, \
         playbook, playbook_version, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, NULL, 'UTC', ?, ?, ?, ?, ?, 1, ?, ?)",
    )
    .bind(m.id)
    .bind(m.space)
    .bind(m.kind)
    .bind(m.id)
    .bind(m.title)
    .bind(m.starts_at)
    .bind(m.state)
    .bind(now)
    .bind(m.snooze_until)
    .bind(m.act_by)
    .bind(m.kind)
    .bind(now)
    .bind(now)
    .execute(pool)
    .await
    .unwrap();
}

async fn fact(pool: &SqlitePool, moment: &str, key: &str, value: &str, signal: &str, quote: &str) {
    sqlx::query(
        "INSERT INTO life_facts (id, space_id, moment_id, key, value, signal_id, quote, uncertain, confirmed) \
         VALUES (?, (SELECT space_id FROM life_moments WHERE id = ?), ?, ?, ?, ?, ?, 0, 0)",
    )
    .bind(format!("lfact_{}", uuid::Uuid::new_v4().simple()))
    .bind(moment)
    .bind(moment)
    .bind(key)
    .bind(value)
    .bind(signal)
    .bind(quote)
    .execute(pool)
    .await
    .unwrap();
}

async fn step(pool: &SqlitePool, moment: &str, key: &str, mode: &str, state: &str, result: Option<Value>, error: Option<&str>) {
    sqlx::query(
        "INSERT INTO life_steps (id, space_id, moment_id, step_key, mode, state, result, error, updated_at) \
         VALUES (?, (SELECT space_id FROM life_moments WHERE id = ?), ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(format!("lstep_{}", uuid::Uuid::new_v4().simple()))
    .bind(moment)
    .bind(moment)
    .bind(key)
    .bind(mode)
    .bind(state)
    .bind(result.map(|r| r.to_string()))
    .bind(error)
    .bind(Utc::now())
    .execute(pool)
    .await
    .unwrap();
}

/// A ready trip to Lisbon: sourced flight and hotel lines, and two steps waiting for the yes.
async fn lisbon(pool: &SqlitePool) {
    signal(pool, HOME, "lsig_tap", "TAP email, Dec 12").await;
    signal(pool, HOME, "lsig_casa", "Casa Azul email, Dec 13").await;
    moment(pool, M::default()).await;
    fact(pool, "lmom_a", "dest.city", "Lisbon", "lsig_tap", "Your trip to Lisbon").await;
    fact(pool, "lmom_a", "flight.out.number", "TP 571", "lsig_tap", "Flight TP 571 Berlin to Lisbon").await;
    fact(pool, "lmom_a", "hotel.name", "Casa Azul", "lsig_casa", "Your stay at Casa Azul").await;
    let items = |key: &str, value: &str, sig: &str| json!({"type": "facts", "items": [{"key": key, "value": value, "signal_id": sig, "uncertain": false}]});
    step(pool, "lmom_a", "flights", "auto", "ready", Some(items("flight.out.number", "TP 571", "lsig_tap")), None).await;
    step(pool, "lmom_a", "hotel", "auto", "ready", Some(items("hotel.name", "Casa Azul", "lsig_casa")), None).await;
    step(pool, "lmom_a", "ooo", "ask", "ready", Some(json!({"type": "draft", "text": "I'm away until May 7.", "sent": false})), None).await;
    step(pool, "lmom_a", "calendar", "ask", "ready", Some(json!({"type": "after_yes", "text": "Adds it to your calendar."})), None).await;
}

async fn today(env: &Env) -> Value {
    let (s, v) = call(&env.app, "GET", "/api/life/today", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v
}

async fn details(env: &Env, id: &str) -> Value {
    let (s, v) = call(&env.app, "GET", &format!("/api/life/moments/{id}"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v
}

fn ids(list: &Value) -> Vec<String> {
    list.as_array().unwrap_or_else(|| panic!("not a list: {list}")).iter().map(|m| m["moment_id"].as_str().unwrap().to_string()).collect()
}

fn line<'a>(card: &'a Value, step: &str) -> &'a Value {
    card["lines"].as_array().unwrap().iter().find(|l| l["step"] == step).unwrap_or_else(|| panic!("no {step} line in {card}"))
}

async fn count(pool: &SqlitePool, sql: &str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
}

/// The `life` events on the stream so far.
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
async fn life_off_answers_as_before() {
    let env = setup().await;
    let pool = raw(&env).await;
    lisbon(&pool).await;
    let (s, v) = call(&env.app, "GET", "/api/life/today", None).await;
    assert_eq!((s, v), (StatusCode::OK, json!({"on": false})));
    // And nothing about a Moment is readable or changeable while it is off
    let (s, v) = call(&env.app, "GET", "/api/life/moments/lmom_a", None).await;
    assert_eq!((s, &v["code"]), (StatusCode::NOT_FOUND, &json!("life_off")), "{v}");
    let (s, v) = call(&env.app, "POST", "/api/life/moments/lmom_a/accept", Some(json!({"version": 1, "left_out": []}))).await;
    assert_eq!((s, &v["code"]), (StatusCode::NOT_FOUND, &json!("life_off")), "{v}");
}

#[tokio::test]
async fn an_empty_today_is_a_first_time_today() {
    let (env, _pool) = on().await;
    let v = today(&env).await;
    assert_eq!(v["hello"], json!({"ready": 0, "handled_today": 0, "first_time": true}), "{v}");
    assert_eq!((&v["live"], &v["ready"], &v["coming"], &v["done_quietly"]), (&json!([]), &json!([]), &json!([]), &json!([])), "{v}");
    assert_eq!(v["budget"], json!({"used": 0, "max": 3}), "{v}");
}

#[tokio::test]
async fn ready_is_ordered_by_act_by_and_snoozed_stays_hidden_until_its_time() {
    let (env, pool) = on().await;
    let now = Utc::now();
    let at = |h: i64| Some(now + Duration::hours(h));
    moment(&pool, M { id: "lmom_late", act_by: at(72), ..M::default() }).await;
    moment(&pool, M { id: "lmom_soon", act_by: at(5), ..M::default() }).await;
    moment(&pool, M { id: "lmom_mid", act_by: at(24), ..M::default() }).await;
    moment(&pool, M { id: "lmom_snoozed", state: "snoozed", act_by: at(1), snooze_until: at(10), ..M::default() }).await;
    moment(&pool, M { id: "lmom_woken", state: "snoozed", act_by: at(30), snooze_until: at(-1), ..M::default() }).await;
    step(&pool, "lmom_woken", "flights", "auto", "ready", None, None).await;
    moment(&pool, M { id: "lmom_noticed", state: "noticed", ..M::default() }).await;

    let v = today(&env).await;
    assert_eq!(ids(&v["ready"]), ["lmom_soon", "lmom_mid", "lmom_woken", "lmom_late"], "{v}");
    assert_eq!(v["hello"]["ready"], 4, "{v}");
    assert_eq!(v["hello"]["first_time"], false, "{v}");
    assert!(!ids(&v["coming"]).contains(&"lmom_snoozed".to_string()), "a snoozed card is hidden everywhere: {v}");
    // A noticed one is only coming up
    let row = v["coming"].as_array().unwrap().iter().find(|c| c["moment_id"] == "lmom_noticed").unwrap();
    assert_eq!((&row["state"], &row["kind"]), (&json!("later"), &json!("trip")), "{row}");
}

#[tokio::test]
async fn coming_up_is_90_days_and_never_the_past() {
    let (env, pool) = on().await;
    let now = Utc::now();
    moment(&pool, M { id: "lmom_past", starts_at: now - Duration::days(2), ..M::default() }).await;
    moment(&pool, M { id: "lmom_far", state: "noticed", starts_at: now + Duration::days(120), ..M::default() }).await;
    moment(&pool, M { id: "lmom_never", state: "never", ..M::default() }).await;
    moment(&pool, M { id: "lmom_prep", state: "preparing", starts_at: now + Duration::days(20), ..M::default() }).await;
    let v = today(&env).await;
    assert_eq!(ids(&v["coming"]), ["lmom_prep"], "{v}");
    assert_eq!(v["coming"][0]["state"], "preparing", "{v}");
    assert_eq!(v["coming"][0]["date"], (now + Duration::days(20)).date_naive().to_string(), "{v}");
    assert_eq!(v["ready"], json!([]), "a trip that is over asks for nothing: {v}");
}

#[tokio::test]
async fn an_appointment_in_two_hours_is_live_first() {
    let (env, pool) = on().await;
    let starts_at = Utc::now() + Duration::minutes(90);
    let leave_at = starts_at - Duration::minutes(35);
    signal(&pool, HOME, "lsig_cal", "your calendar").await;
    moment(&pool, M { id: "lmom_dentist", kind: "appointment", title: "Dentist", starts_at, ..M::default() }).await;
    fact(&pool, "lmom_dentist", "place.address", "Musterstr. 1, Berlin", "lsig_cal", "Dentist, Musterstr. 1").await;
    let leave = json!({"type": "data", "value": {"minutes": 18}, "fetched_at": Utc::now(), "leave_at": leave_at});
    step(&pool, "lmom_dentist", "leave", "auto", "ready", Some(leave), None).await;
    let go = json!({"type": "go", "google": "https://www.google.com/maps/dir/?api=1&destination=x", "apple": "https://maps.apple.com/?daddr=x"});
    step(&pool, "lmom_dentist", "go", "auto", "ready", Some(go), None).await;

    let v = today(&env).await;
    let live = &v["live"][0];
    assert_eq!(live["moment_id"], "lmom_dentist", "{v}");
    assert_eq!(live["title"], format!("Dentist at {}", starts_at.format("%H:%M")), "{live}");
    assert_eq!((&live["leave_by"], &live["drive_min"]), (&json!(leave_at.format("%H:%M").to_string()), &json!(18)), "{live}");
    assert_eq!(live["go"]["google"], "https://www.google.com/maps/dir/?api=1&destination=x", "{live}");

    // An unsafe link never becomes a Go button
    sqlx::query("UPDATE life_steps SET result = ? WHERE step_key = 'go'")
        .bind(json!({"type": "go", "google": "javascript:alert(1)", "apple": "http://maps.apple.com/"}).to_string())
        .execute(&pool)
        .await
        .unwrap();
    let v = today(&env).await;
    assert_eq!(v["live"], json!([]), "{v}");
    assert!(!v.to_string().contains("javascript:") && !v.to_string().contains("http://"), "{v}");
}

#[tokio::test]
async fn a_stale_version_is_a_409_with_the_current_one() {
    let (env, pool) = on().await;
    lisbon(&pool).await;
    sqlx::query("UPDATE life_moments SET version = 3 WHERE id = 'lmom_a'").execute(&pool).await.unwrap();
    let (s, v) = call(&env.app, "POST", "/api/life/moments/lmom_a/accept", Some(json!({"version": 2, "left_out": []}))).await;
    assert_eq!((s, &v["current_version"], &v["code"]), (StatusCode::CONFLICT, &json!(3), &json!("stale")), "{v}");
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_receipts").await, 0);
    let v = today(&env).await;
    assert_eq!(ids(&v["ready"]), ["lmom_a"], "nothing moved: {v}");
}

#[tokio::test]
async fn accepting_twice_runs_the_after_yes_steps_once() {
    let (env, pool) = on().await;
    lisbon(&pool).await;
    let mut rx = env.state.event_sender.subscribe();
    let body = json!({"version": 1, "left_out": []});
    let (s, first) = call(&env.app, "POST", "/api/life/moments/lmom_a/accept", Some(body.clone())).await;
    assert_eq!(s, StatusCode::OK, "{first}");
    assert_eq!((&first["moment_id"], &first["state"]), (&json!("lmom_a"), &json!("done")), "{first}");
    assert_eq!((&line(&first, "ooo")["state"], &line(&first, "calendar")["state"]), (&json!("done"), &json!("done")), "{first}");
    assert_eq!(first["receipts"].as_array().unwrap().len(), 2, "{first}");
    assert_eq!(first["progress"], json!({"done": 2, "total": 2}), "{first}");
    assert!(first["done_at"].is_string(), "{first}");
    let events = life_events(&mut rx);
    assert_eq!(events.last(), Some(&json!({"space_id": HOME, "moment_id": "lmom_a", "state": "done"})), "{events:?}");

    let (s, second) = call(&env.app, "POST", "/api/life/moments/lmom_a/accept", Some(body)).await;
    assert_eq!(s, StatusCode::OK, "{second}");
    assert_eq!(second, first, "the same card again");
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_receipts").await, 2, "one receipt per step");

    // What it did today is listed, with its Undo state
    let v = today(&env).await;
    assert_eq!(v["done_quietly"].as_array().unwrap().len(), 2, "{v}");
    assert_eq!(v["hello"]["handled_today"], 2, "{v}");
    assert_eq!(v["ready"], json!([]), "{v}");
}

#[tokio::test]
async fn two_yeses_at_once_run_the_steps_once() {
    let (env, pool) = on().await;
    lisbon(&pool).await;
    let body = json!({"version": 1, "left_out": []});
    let uri = "/api/life/moments/lmom_a/accept";
    let (a, b) = tokio::join!(call(&env.app, "POST", uri, Some(body.clone())), call(&env.app, "POST", uri, Some(body.clone())));
    assert_eq!((a.0, b.0), (StatusCode::OK, StatusCode::OK), "{} {}", a.1, b.1);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_receipts").await, 2);
}

#[tokio::test]
async fn a_left_out_step_never_runs() {
    let (env, pool) = on().await;
    lisbon(&pool).await;
    let uri = "/api/life/moments/lmom_a/accept";
    // Only this playbook's steps, and a sane list
    let (s, v) = call(&env.app, "POST", uri, Some(json!({"version": 1, "left_out": ["nonsense"]}))).await;
    assert_eq!((s, &v["code"]), (StatusCode::BAD_REQUEST, &json!("unknown_step")), "{v}");
    assert_eq!(today(&env).await["ready"][0]["state"], "ready", "a refused yes changes nothing");

    let (s, v) = call(&env.app, "POST", uri, Some(json!({"version": 1, "left_out": ["ooo"]}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!((&line(&v, "ooo")["state"], &line(&v, "calendar")["state"]), (&json!("left_out"), &json!("done")), "{v}");
    assert_eq!(v["progress"], json!({"done": 1, "total": 1}), "{v}");
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_receipts WHERE step_key = 'ooo'").await, 0);
}

#[tokio::test]
async fn a_bot_gets_403_and_another_space_404_everywhere() {
    let (env, pool) = on().await;
    lisbon(&pool).await;
    let work = new_space(&env, "Work").await;
    turn_on(&env, &work).await;
    sqlx::query(
        "INSERT INTO life_receipts (id, space_id, moment_id, step_key, action, summary, detail, undo, created_at) \
         VALUES ('lrcpt_a', 'spc_default', 'lmom_a', 'ooo', 'draft.text', 'Wrote a draft', '{}', 'undoable', ?)",
    )
    .bind(Utc::now())
    .execute(&pool)
    .await
    .unwrap();
    let (s, v) = call_with(&env.app, "GET", "/api/life/today", None, &[("authorization", &format!("Bearer {BOT}"))]).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{v}");
    let calls = [
        ("POST", "/api/life/receipts/lrcpt_a/undo", Some(json!({}))),
        ("GET", "/api/life/moments/lmom_a", None),
        ("POST", "/api/life/moments/lmom_a/accept", Some(json!({"version": 1, "left_out": []}))),
        ("POST", "/api/life/moments/lmom_a/not-now", Some(json!({"until": "tomorrow"}))),
        ("PATCH", "/api/life/moments/lmom_a/facts", Some(json!({"key": "hotel.name", "value": "Mine"}))),
        ("POST", "/api/life/moments/lmom_a/undo-all", Some(json!({}))),
        ("GET", "/api/life/moments/lmom_a/event.ics", None),
    ];
    for (method, uri, body) in calls {
        let (s, v) = call_with(&env.app, method, uri, body.clone(), &[("authorization", &format!("Bearer {BOT}"))]).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{method} {uri}: {v}");
        let (s, v) = call(&env.app, method, &format!("{uri}?space={work}"), body).await;
        assert_eq!((s, &v["code"]), (StatusCode::NOT_FOUND, &json!("not_found")), "{method} {uri}: {v}");
    }
    let (_, v) = call(&env.app, "GET", &format!("/api/life/today?space={work}"), None).await;
    assert_eq!((&v["ready"], &v["coming"]), (&json!([]), &json!([])), "{v}");
    let card = today(&env).await["ready"][0].clone();
    assert_eq!((&card["version"], &card["state"]), (&json!(1), &json!("ready")), "nothing moved: {card}");
    assert_eq!(card["receipts"][0]["undo"], "undoable", "nothing undone: {card}");
}

#[tokio::test]
async fn a_yes_to_a_card_that_isnt_ready_is_a_409() {
    let (env, pool) = on().await;
    for state in ["noticed", "preparing"] {
        moment(&pool, M { id: state, state, ..M::default() }).await;
        let (s, v) = call(&env.app, "POST", &format!("/api/life/moments/{state}/accept"), Some(json!({"version": 1, "left_out": []}))).await;
        assert_eq!((s, &v["code"], &v["current_version"]), (StatusCode::CONFLICT, &json!("state"), &json!(1)), "{v}");
        assert_eq!(details(&env, state).await["state"], state);
    }
}

#[tokio::test]
async fn nothing_is_shown_without_its_source() {
    let (env, pool) = on().await;
    lisbon(&pool).await;
    // A fact whose signal is gone, and one whose signal sits in another space
    let work = new_space(&env, "Work").await;
    signal(&pool, &work, "lsig_work", "a work email").await;
    fact(&pool, "lmom_a", "flight.back.number", "TP 999", "lsig_gone", "Lost quote nine").await;
    fact(&pool, "lmom_a", "hotel.address", "Rua Secreta 1", "lsig_work", "Work quote").await;
    let items = json!({"type": "facts", "items": [
        {"key": "flight.out.number", "value": "TP 571", "signal_id": "lsig_tap", "uncertain": false},
        {"key": "flight.back.number", "value": "TP 999", "signal_id": "lsig_gone", "uncertain": false},
        {"key": "flight.made.up", "value": "Invented", "uncertain": false},
    ]});
    sqlx::query("UPDATE life_steps SET result = ? WHERE step_key = 'flights'").bind(items.to_string()).execute(&pool).await.unwrap();

    for v in [today(&env).await, details(&env, "lmom_a").await] {
        let text = v.to_string();
        for lost in ["TP 999", "Lost quote nine", "Rua Secreta 1", "Work quote", "a work email", "Invented"] {
            assert!(!text.contains(lost), "{lost} has no source here: {text}");
        }
        let card = if v["ready"].is_array() { &v["ready"][0] } else { &v };
        assert_eq!(line(card, "flights")["facts"], json!([{"key": "flight.out.number", "value": "TP 571", "signal_id": "lsig_tap", "uncertain": false}]));
        for l in card["lines"].as_array().unwrap() {
            let keys: Vec<&Value> = l["facts"].as_array().unwrap().iter().inspect(|f| assert!(f["signal_id"].is_string(), "{f}")).map(|f| &f["key"]).collect();
            for p in l["parts"].as_array().into_iter().flatten().filter(|p| p.get("fact").is_some()) {
                assert!(keys.contains(&&p["fact"]), "{p} names no fact on its line: {l}");
            }
        }
        assert!(card["why"]["signal_id"].is_string() && !card["why"]["quote"].as_str().unwrap().is_empty(), "{}", card["why"]);
        for q in card["why"]["quotes"].as_array().unwrap() {
            assert!(q["signal_id"].is_string(), "{q}");
        }
        assert_eq!(card["why"]["notes"], json!(["It read these 2 sources only."]), "{}", card["why"]);
    }
}

#[tokio::test]
async fn raw_step_states_round_trip_and_every_row_names_its_step() {
    let (env, pool) = on().await;
    moment(&pool, M::default()).await;
    let states = [("flights", "ready"), ("hotel", "failed"), ("weather", "pending"), ("packing", "running"), ("travel", "left_out")];
    for (key, state) in states {
        step(&pool, "lmom_a", key, "auto", state, None, (state == "failed").then_some("I couldn't find the hotel in what kwant read.")).await;
    }
    let card = details(&env, "lmom_a").await;
    for (key, state) in states {
        assert_eq!(line(&card, key)["state"], state, "{card}");
    }
    assert!(line(&card, "hotel")["text"].as_str().unwrap().starts_with("I couldn't find the hotel"), "{card}");
    // In the playbook's order
    let keys: Vec<&str> = card["lines"].as_array().unwrap().iter().map(|l| l["step"].as_str().unwrap()).collect();
    assert_eq!(keys, ["flights", "hotel", "weather", "packing", "travel"], "{card}");
}

#[tokio::test]
async fn needs_you_comes_only_from_ready_with_a_failed_step() {
    let (env, pool) = on().await;
    lisbon(&pool).await;
    let card = details(&env, "lmom_a").await;
    assert_eq!((&card["state"], &card["checked"], card.get("needs")), (&json!("ready"), &json!(true), None), "{card}");

    sqlx::query("UPDATE life_steps SET state = 'failed', result = NULL, error = 'I couldn''t find the hotel.' WHERE step_key = 'hotel'")
        .execute(&pool)
        .await
        .unwrap();
    let card = details(&env, "lmom_a").await;
    assert_eq!((&card["state"], &card["checked"]), (&json!("needs_you"), &json!(false)), "{card}");
    assert!(card["needs"]["primary"].is_string(), "{card}");
    assert_eq!(today(&env).await["hello"]["ready"], 1, "it still waits for the person");

    for state in ["noticed", "preparing"] {
        sqlx::query("UPDATE life_moments SET state = ? WHERE id = 'lmom_a'").bind(state).execute(&pool).await.unwrap();
        let card = details(&env, "lmom_a").await;
        assert_eq!((&card["state"], &card["checked"], card.get("needs")), (&json!(state), &json!(false), None), "{card}");
    }
}

#[tokio::test]
async fn unsafe_links_unknown_icons_and_control_characters_are_dropped() {
    let (env, pool) = on().await;
    lisbon(&pool).await;
    moment(&pool, M { id: "lmom_b", kind: "appointment", title: "Dent\u{1b}[31mist\u{202e}", ..M::default() }).await;
    let go = json!({"type": "go", "google": "javascript:alert(1)", "apple": "https://maps.apple.com/?daddr=x", "line_icon": "skull"});
    step(&pool, "lmom_b", "go", "auto", "ready", Some(go), None).await;
    let bring = json!({"type": "steps", "line_icon": "skull", "items": [{"text": "x".repeat(5000), "idea": true}]});
    step(&pool, "lmom_b", "bring", "auto", "ready", Some(bring), None).await;
    let card = details(&env, "lmom_b").await;
    let text = card.to_string();
    assert!(!text.contains("javascript:") && !text.contains("skull") && !text.contains("\\u001b") && !text.contains('\u{202e}'), "{text}");
    assert!(line(&card, "go")["parts"].to_string().contains("https://maps.apple.com/?daddr=x"), "the safe link stays: {card}");
    assert!(text.len() < 6000, "every string is capped");

    // A receipt's button too
    sqlx::query(
        "INSERT INTO life_receipts (id, space_id, moment_id, step_key, action, summary, detail, undo, created_at) \
         VALUES ('lrcpt_x', 'spc_default', 'lmom_a', 'split', 'pocket.create', 'Made a link', ?, 'undoable', ?)",
    )
    .bind(json!({"pocket_id": "p1", "link": "javascript:alert(2)"}).to_string())
    .bind(Utc::now())
    .execute(&pool)
    .await
    .unwrap();
    let card = details(&env, "lmom_a").await;
    assert_eq!(card["receipts"], json!([{"receipt_id": "lrcpt_x", "summary": "Made a link", "undo": "undoable"}]), "{card}");
}

#[tokio::test]
async fn not_now_snoozes_once_and_never_stops_the_kind() {
    let (env, pool) = on().await;
    lisbon(&pool).await;
    let uri = "/api/life/moments/lmom_a/not-now";
    let (s, v) = call(&env.app, "POST", uri, Some(json!({"until": "someday"}))).await;
    assert_eq!((s, &v["code"]), (StatusCode::BAD_REQUEST, &json!("bad_until")), "{v}");
    let mut rx = env.state.event_sender.subscribe();
    let asked = Utc::now().date_naive();
    let (s, v) = call(&env.app, "POST", uri, Some(json!({"until": "tomorrow"}))).await;
    assert_eq!((s, &v["state"]), (StatusCode::OK, &json!("snoozed")), "{v}");
    let until: DateTime<Utc> = v["snooze_until"].as_str().unwrap().parse().unwrap();
    // Either side of midnight, should the test run across it
    assert!([asked, Utc::now().date_naive()].contains(&(until.date_naive() - Duration::days(1))), "{v}");
    assert_eq!(life_events(&mut rx), [json!({"space_id": HOME, "moment_id": "lmom_a", "state": "snoozed"})]);
    assert_eq!(today(&env).await["ready"], json!([]));

    // Pressed twice: one snooze, counted once towards "stop pinging me"
    let (s, v) = call(&env.app, "POST", uri, Some(json!({"until": "tomorrow"}))).await;
    assert_eq!((s, &v["state"]), (StatusCode::OK, &json!("snoozed")), "{v}");
    assert!(life_events(&mut rx).is_empty());
    assert_eq!(count(&pool, "SELECT not_now_30d FROM life_kind_prefs WHERE kind = 'trip'").await, 1);

    for _ in 0..2 {
        let (s, v) = call(&env.app, "POST", uri, Some(json!({"until": "never_kind"}))).await;
        assert_eq!((s, &v["state"]), (StatusCode::OK, &json!("never")), "{v}");
    }
    let (_, v) = call(&env.app, "GET", "/api/spaces/spc_default/life", None).await;
    assert_eq!(v["kinds"]["trip"], false, "{v}");
}

#[tokio::test]
async fn picking_an_unsure_fact_confirms_it_and_bumps_the_version() {
    let (env, pool) = on().await;
    lisbon(&pool).await;
    let conflict = json!({"value": "TP 573", "quote": "Moved to TP 573", "signal_id": "lsig_casa"});
    sqlx::query("UPDATE life_facts SET uncertain = 1, conflict = ? WHERE key = 'flight.out.number'")
        .bind(conflict.to_string())
        .execute(&pool)
        .await
        .unwrap();
    let card = details(&env, "lmom_a").await;
    let unsure = &card["uncertain"][0];
    assert_eq!((&unsure["key"], &unsure["options"]), (&json!("flight.out.number"), &json!(["TP 571", "TP 573"])), "{card}");
    assert_eq!(unsure["quotes"].as_array().unwrap().len(), 2, "{unsure}");
    for q in unsure["quotes"].as_array().unwrap() {
        assert!(q["text"].as_str().unwrap().contains(q["mark"].as_str().unwrap()) && q["signal_id"].is_string(), "{q}");
    }
    assert_eq!(card["checked"], false, "an open question is not checked: {card}");

    let uri = "/api/life/moments/lmom_a/facts";
    let (s, v) = call(&env.app, "PATCH", uri, Some(json!({"key": "no.such", "value": "x"}))).await;
    assert_eq!((s, &v["code"]), (StatusCode::NOT_FOUND, &json!("unknown_fact")), "{v}");
    let (s, v) = call(&env.app, "PATCH", uri, Some(json!({"key": "flight.out.number", "value": " \u{1b}[0m "}))).await;
    assert_eq!((s, &v["code"]), (StatusCode::BAD_REQUEST, &json!("bad_value")), "{v}");

    for _ in 0..2 {
        let (s, v) = call(&env.app, "PATCH", uri, Some(json!({"key": "flight.out.number", "value": "TP 573"}))).await;
        assert_eq!((s, &v["version"], &v["uncertain"]), (StatusCode::OK, &json!(2), &json!([])), "one new version, however often: {v}");
        let f = &line(&v, "flights")["facts"][0];
        assert_eq!((&f["value"], &f["signal_id"], &f["uncertain"]), (&json!("TP 573"), &json!("lsig_casa"), &json!(false)), "{v}");
    }
    // The card they looked at before is out of date now
    let (s, v) = call(&env.app, "POST", "/api/life/moments/lmom_a/accept", Some(json!({"version": 1, "left_out": []}))).await;
    assert_eq!((s, &v["current_version"]), (StatusCode::CONFLICT, &json!(2)), "{v}");
}

#[tokio::test]
async fn correcting_a_fact_after_the_yes_asks_again() {
    let (env, pool) = on().await;
    lisbon(&pool).await;
    assert_eq!(details(&env, "lmom_a").await["after_yes"]["calendar"], 1, "the yes adds it");
    let (s, v) = call(&env.app, "POST", "/api/life/moments/lmom_a/accept", Some(json!({"version": 1, "left_out": []}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["after_yes"]["calendar"], 1, "what the yes covered: {v}");
    let (s, v) = call(&env.app, "PATCH", "/api/life/moments/lmom_a/facts", Some(json!({"key": "hotel.name", "value": "Casa Verde"}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    // The calendar step ran for the first yes, so a second one doesn't promise it again
    assert_eq!((&line(&v, "calendar")["state"], &v["after_yes"]["calendar"], &v["after_yes"]["reminders"]), (&json!("done"), &json!(0), &json!(0)), "{v}");
    assert_eq!((&v["state"], &v["version"]), (&json!("ready"), &json!(2)), "{v}");
    assert!(v["changed"].is_string() && v["changed_receipt_id"].is_string(), "{v}");
    // The person is the source of what they typed, not the email it corrects
    let f = &line(&v, "hotel")["facts"][0];
    assert!(f["value"] == "Casa Verde" && f["signal_id"].is_string() && f["signal_id"] != "lsig_casa", "{f}");
    let yes: Option<String> = sqlx::query_scalar("SELECT accepted_by FROM life_moments WHERE id = 'lmom_a'").fetch_one(&pool).await.unwrap();
    assert_eq!(yes, None, "the old yes is gone");
}

#[tokio::test]
async fn undo_and_undo_all_answer_with_the_new_card() {
    let (env, pool) = on().await;
    lisbon(&pool).await;
    let (_, card) = call(&env.app, "POST", "/api/life/moments/lmom_a/accept", Some(json!({"version": 1, "left_out": []}))).await;
    let receipt = |action: &str| card["receipts"].as_array().unwrap().iter().find(|r| r["undo"] == action).unwrap()["receipt_id"].as_str().unwrap().to_string();
    let draft = receipt("undoable");
    for _ in 0..2 {
        let (s, v) = call(&env.app, "POST", &format!("/api/life/receipts/{draft}/undo"), Some(json!({}))).await;
        assert_eq!((s, &v["undone"], &v["moment_id"]), (StatusCode::OK, &json!(true), &json!("lmom_a")), "{v}");
        assert_eq!(line(&v, "ooo")["state"], "undone", "{v}");
    }
    let (s, v) = call(&env.app, "POST", &format!("/api/life/receipts/{}/undo", receipt("not_undoable")), Some(json!({}))).await;
    assert_eq!((s, &v["code"]), (StatusCode::UNPROCESSABLE_ENTITY, &json!("not_undoable")), "{v}");
    let (s, v) = call(&env.app, "POST", "/api/life/moments/lmom_a/undo-all", Some(json!({}))).await;
    assert_eq!((s, &v["results"], &v["moment_id"]), (StatusCode::OK, &json!([]), &json!("lmom_a")), "{v}");
}

#[tokio::test]
async fn the_calendar_file_comes_only_after_the_yes() {
    let (env, pool) = on().await;
    lisbon(&pool).await;
    let uri = "/api/life/moments/lmom_a/event.ics";
    assert_eq!(call(&env.app, "GET", uri, None).await.0, StatusCode::NOT_FOUND);
    let (_, card) = call(&env.app, "POST", "/api/life/moments/lmom_a/accept", Some(json!({"version": 1, "left_out": []}))).await;
    let link = format!("{uri}?space={HOME}");
    let offered: Vec<&Value> = card["receipts"].as_array().unwrap().iter().filter(|r| r["action"]["href"] == link).collect();
    assert_eq!(offered.len(), 1, "{card}");
    assert_eq!(call(&env.app, "GET", &link, None).await.0, StatusCode::OK);
}

#[tokio::test]
async fn the_calendar_link_works_in_another_space() {
    let (env, pool) = on().await;
    let work = new_space(&env, "Work").await;
    turn_on(&env, &work).await;
    moment(&pool, M { id: "lmom_w", space: &work, ..M::default() }).await;
    step(&pool, "lmom_w", "calendar", "ask", "ready", Some(json!({"type": "after_yes", "text": "Adds it to your calendar."})), None).await;
    let uri = format!("/api/life/moments/lmom_w/accept?space={work}");
    let (s, card) = call(&env.app, "POST", &uri, Some(json!({"version": 1, "left_out": []}))).await;
    assert_eq!(s, StatusCode::OK, "{card}");
    let on_line = line(&card, "calendar")["parts"].as_array().unwrap().iter().find_map(|p| p["href"].as_str());
    let on_receipt = card["receipts"][0]["action"]["href"].as_str();
    for href in [on_line, on_receipt] {
        let href = href.unwrap_or_else(|| panic!("no calendar link: {card}"));
        assert_eq!(call(&env.app, "GET", href, None).await.0, StatusCode::OK, "{href}");
    }
}

#[tokio::test]
async fn away_tells_a_bot_nothing_about_life() {
    let (env, pool) = on().await;
    moment(&pool, M::default()).await;
    let until = Some(Utc::now() - Duration::hours(1));
    moment(&pool, M { id: "lmom_due", state: "snoozed", snooze_until: until, ..M::default() }).await;
    let mut rx = env.state.event_sender.subscribe();
    let (s, v) = call_with(&env.app, "GET", "/api/away", None, &[("authorization", &format!("Bearer {BOT}"))]).await;
    assert_eq!(s, StatusCode::OK, "the list itself stays open: {v}");
    assert!(!v.to_string().contains("life_ready") && !v.to_string().contains("Today"), "{v}");
    // Nor does its read wake a card
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_moments WHERE state = 'snoozed'").await, 1);
    assert!(life_events(&mut rx).is_empty());

    let (_, v) = call(&env.app, "GET", "/api/away", None).await;
    assert_eq!(v["finished"][0]["kind"], "life_ready", "the person still sees it: {v}");
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_moments WHERE state = 'snoozed'").await, 0);
}

#[tokio::test]
async fn away_has_one_row_for_everything_ready() {
    let (env, pool) = on().await;
    let row = |v: &Value| -> Vec<Value> { v["finished"].as_array().unwrap().iter().filter(|r| r["kind"] == "life_ready").cloned().collect() };
    let (_, v) = call(&env.app, "GET", "/api/away", None).await;
    assert!(row(&v).is_empty(), "nothing ready, no row: {v}");
    let total = v["unseen"]["total"].clone();
    for id in ["lmom_a", "lmom_b", "lmom_c"] {
        moment(&pool, M { id, ..M::default() }).await;
    }
    let (_, v) = call(&env.app, "GET", "/api/away", None).await;
    let rows = row(&v);
    assert_eq!(rows.len(), 1, "{v}");
    assert_eq!((&rows[0]["title"], &rows[0]["link"]["today"]), (&json!("3 things are ready in Today"), &json!(true)), "{v}");
    assert!(!v.to_string().contains("Lisbon"), "it never lists them twice: {v}");
    assert_eq!(v["unseen"]["total"], total, "Today counts its own cards");

    sqlx::query("UPDATE life_moments SET state = 'gone' WHERE id != 'lmom_a'").execute(&pool).await.unwrap();
    let (_, v) = call(&env.app, "GET", "/api/away", None).await;
    assert_eq!(row(&v)[0]["title"], "1 thing is ready in Today", "{v}");
    let (s, _) = call(&env.app, "PUT", "/api/spaces/spc_default/life", Some(json!({"on": false}))).await;
    assert_eq!(s, StatusCode::OK);
    let (_, v) = call(&env.app, "GET", "/api/away", None).await;
    assert!(row(&v).is_empty(), "Life off, no row: {v}");
}

#[tokio::test]
async fn a_date_reads_like_a_date_and_is_only_corrected_by_one() {
    let (env, pool) = on().await;
    lisbon(&pool).await;
    fact(&pool, "lmom_a", "hotel.checkin", "2027-05-03", "lsig_casa", "Check-in May 3").await;
    let facts = line(&details(&env, "lmom_a").await, "hotel")["facts"].clone();
    assert_eq!(facts[1]["value"], "May 3, 2027", "{facts}");
    let uri = "/api/life/moments/lmom_a/facts";
    let (s, v) = call(&env.app, "PATCH", uri, Some(json!({"key": "hotel.checkin", "value": "some day soon"}))).await;
    assert_eq!((s, &v["code"]), (StatusCode::BAD_REQUEST, &json!("bad_value")), "{v}");
    // What the card showed is the same value, so it keeps its source and its machine form
    let (s, v) = call(&env.app, "PATCH", uri, Some(json!({"key": "hotel.checkin", "value": "May 3, 2027"}))).await;
    assert_eq!((s, &line(&v, "hotel")["facts"][1]["signal_id"]), (StatusCode::OK, &json!("lsig_casa")), "{v}");
    let stored: String = sqlx::query_scalar("SELECT value FROM life_facts WHERE key = 'hotel.checkin'").fetch_one(&pool).await.unwrap();
    assert_eq!(stored, "2027-05-03");
}

#[tokio::test]
async fn a_list_item_with_a_quote_needs_a_fact_that_backs_it() {
    let (env, pool) = on().await;
    lisbon(&pool).await;
    let items = json!({"type": "steps", "items": [
        {"text": "Booking for Casa Azul", "quote": "stay at Casa Azul", "idea": false},
        {"text": "A visa for Portugal", "quote": "you need a visa", "idea": false},
        {"text": "A light jacket", "idea": true},
    ]});
    step(&pool, "lmom_a", "packing", "auto", "ready", Some(items), None).await;
    let card = details(&env, "lmom_a").await;
    let shown: Vec<&Value> = line(&card, "packing")["block"]["items"].as_array().unwrap().iter().map(|i| &i["text"]).collect();
    assert_eq!(shown, ["Booking for Casa Azul", "A light jacket"], "{card}");
    assert_eq!(line(&card, "packing")["block"]["items"][0]["signal_id"], "lsig_casa", "{card}");
}

/// Throwaway: prints one real answer per route for impl.md. Never merges.
#[tokio::test]
async fn examples() {
    let show = |name: &str, s: StatusCode, v: &Value| println!("=== {name}\n{}\n{}\n=== end", s.as_u16(), serde_json::to_string_pretty(v).unwrap());
    let env = setup().await;
    let (s, v) = call(&env.app, "GET", "/api/life/today", None).await;
    show("GET /api/life/today (Life off)", s, &v);
    turn_on(&env, HOME).await;
    let pool = raw(&env).await;
    lisbon(&pool).await;
    fact(&pool, "lmom_a", "hotel.checkin", "2027-05-03", "lsig_casa", "Check-in May 3").await;
    sqlx::query("UPDATE life_facts SET uncertain = 1, conflict = ? WHERE key = 'flight.out.number'")
        .bind(json!({"value": "TP 573", "quote": "Moved to TP 573", "signal_id": "lsig_casa"}).to_string())
        .execute(&pool)
        .await
        .unwrap();
    let starts_at = Utc::now() + Duration::minutes(90);
    signal(&pool, HOME, "lsig_cal", "your calendar").await;
    moment(&pool, M { id: "lmom_dentist", kind: "appointment", title: "Dentist", starts_at, ..M::default() }).await;
    fact(&pool, "lmom_dentist", "place.address", "Musterstr. 1, Berlin", "lsig_cal", "Dentist, Musterstr. 1").await;
    let leave = json!({"type": "data", "value": {"minutes": 18}, "fetched_at": Utc::now(), "leave_at": starts_at - Duration::minutes(35)});
    step(&pool, "lmom_dentist", "leave", "auto", "ready", Some(leave), None).await;
    let go = json!({"type": "go", "google": "https://www.google.com/maps/dir/?api=1&destination=x", "apple": "https://maps.apple.com/?daddr=x"});
    step(&pool, "lmom_dentist", "go", "auto", "ready", Some(go), None).await;
    moment(&pool, M { id: "lmom_soon", state: "noticed", title: "Porto", starts_at: Utc::now() + Duration::days(60), ..M::default() }).await;

    let a = "/api/life/moments/lmom_a";
    let (s, v) = call(&env.app, "GET", "/api/life/today", None).await;
    show("GET /api/life/today", s, &v);
    let (s, v) = call(&env.app, "GET", a, None).await;
    show("GET /api/life/moments/lmom_a", s, &v);
    let (s, v) = call(&env.app, "PATCH", &format!("{a}/facts"), Some(json!({"key": "flight.out.number", "value": "TP 573"}))).await;
    show("PATCH /api/life/moments/lmom_a/facts", s, &v);
    let (s, v) = call(&env.app, "POST", &format!("{a}/accept"), Some(json!({"version": 1, "left_out": []}))).await;
    show("POST /api/life/moments/lmom_a/accept (old version)", s, &v);
    let (s, v) = call(&env.app, "POST", &format!("{a}/accept"), Some(json!({"version": 2, "left_out": []}))).await;
    show("POST /api/life/moments/lmom_a/accept", s, &v);
    let id = v["receipts"].as_array().unwrap().iter().find(|r| r["undo"] == "undoable").unwrap()["receipt_id"].as_str().unwrap().to_string();
    let (s, v) = call(&env.app, "POST", &format!("/api/life/receipts/{id}/undo"), Some(json!({}))).await;
    show("POST /api/life/receipts/:id/undo", s, &v);
    let (s, v) = call(&env.app, "POST", &format!("{a}/undo-all"), Some(json!({}))).await;
    show("POST /api/life/moments/lmom_a/undo-all", s, &v);
    let (s, v) = call(&env.app, "POST", "/api/life/moments/lmom_dentist/not-now", Some(json!({"until": "tomorrow"}))).await;
    show("POST /api/life/moments/lmom_dentist/not-now", s, &v);
    moment(&pool, M { id: "lmom_b", ..M::default() }).await;
    let (s, v) = call(&env.app, "GET", "/api/away", None).await;
    show("GET /api/away", s, &v);
}
