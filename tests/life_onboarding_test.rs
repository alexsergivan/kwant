//! kwant Life onboarding "Get to know you", slice G1a (onboarding spec §1, §8.4, §10 row G1a).
//!
//! The per-space `life_onboarding` state behind `GET/PUT /api/life/onboarding`: hello → you turns
//! Life on in the same write (every other setting kept), only the person reaches the routes,
//! Forget my Life data starts it over, and a skipped app tile stays skipped.

mod common;

use axum::http::StatusCode;
use common::*;
use kwnt::server::continuity::{SelfScope, TurnOrigin};
use serde_json::{json, Value};

const ONBOARDING: &str = "/api/life/onboarding";

fn in_space(space: &str) -> String {
    format!("{ONBOARDING}?space={space}")
}

async fn raw(env: &Env) -> sqlx::SqlitePool {
    sqlx::SqlitePool::connect(&format!("sqlite://{}", env.tmp.path().join("data").join("kwnt.db").display())).await.unwrap()
}

async fn new_space(env: &Env, name: &str) -> String {
    let (s, v) = call(&env.app, "POST", "/api/spaces", Some(json!({"name": name}))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    v["id"].as_str().unwrap().to_string()
}

async fn put(env: &Env, uri: &str, body: Value) -> Value {
    let (s, v) = call(&env.app, "PUT", uri, Some(body.clone())).await;
    assert_eq!(s, StatusCode::OK, "PUT {uri} {body}: {v}");
    v
}

async fn rows(env: &Env, space: &str) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM life_onboarding WHERE space_id = ?").bind(space).fetch_one(&raw(env).await).await.unwrap()
}

fn tile_state<'a>(v: &'a Value, id: &str) -> &'a str {
    v["tiles"].as_array().unwrap_or_else(|| panic!("no tiles: {v}")).iter().find(|t| t["id"] == id).unwrap_or_else(|| panic!("no {id} tile: {v}"))["state"]
        .as_str()
        .unwrap()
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
async fn onboarding_hello_to_you_turns_life_on() {
    let env = setup().await;
    let work = new_space(&env, "Work").await;
    // Settings saved before onboarding, Life still off: "Let's go" keeps every one of them
    let before = put(&env, "/api/spaces/spc_default/life", json!({"quiet_max": 5, "quiet_from": "21:00", "geo_on": false, "my_birthday": "03-04", "kinds": {"trip": false}})).await;
    assert_eq!(before["on"], false, "{before}");

    let (s, v) = call(&env.app, "GET", ONBOARDING, None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!((&v["step"], &v["started_at"], &v["life_on"], &v["skipped"]), (&json!("hello"), &Value::Null, &json!(false), &json!([])), "never started: {v}");

    // A refused change saves nothing and turns nothing on
    let (s, v) = call(&env.app, "PUT", ONBOARDING, Some(json!({"step": "you", "skip_tile": "not-a-tile"}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["code"], "unknown_tile", "{v}");
    let (_, life) = call(&env.app, "GET", "/api/spaces/spc_default/life", None).await;
    assert_eq!(life["on"], false, "a refused change leaves Life off: {life}");
    assert_eq!(rows(&env, "spc_default").await, 0);
    // "Later" on hello is not "Let's go"
    let v = put(&env, ONBOARDING, json!({"later": true})).await;
    assert_eq!((&v["step"], &v["life_on"]), (&json!("hello"), &json!(false)), "{v}");
    assert!(v["later_at"].is_string(), "{v}");

    let mut rx = env.state.event_sender.subscribe();
    let v = put(&env, ONBOARDING, json!({"step": "you"})).await;
    assert_eq!((&v["step"], &v["life_on"]), (&json!("you"), &json!(true)), "one tap is Let's go: {v}");
    assert!(v["started_at"].is_string(), "{v}");
    assert_eq!(life_events(&mut rx), [json!({"space_id": "spc_default", "on": true, "moment_id": null, "state": null})], "the switch's own event");

    let (_, life) = call(&env.app, "GET", "/api/spaces/spc_default/life", None).await;
    assert_eq!(life["on"], true, "{life}");
    for key in ["quiet_max", "quiet_from", "quiet_to", "geo_on", "prep_bot", "my_birthday", "kinds"] {
        assert_eq!(life[key], before[key], "{key} kept: {life}");
    }
    assert!(env.state.db.any_life_on(), "the life loop sees it at once");

    // Both written by one transaction: the onboarding row and the switch row are there together
    let pool = raw(&env).await;
    let (step, on): (String, bool) = sqlx::query_as("SELECT o.step, s.on_ FROM life_onboarding o JOIN life_spaces s ON s.space_id = o.space_id WHERE o.space_id = 'spc_default'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!((step.as_str(), on), ("you", true));

    // Going on from you says nothing more; another space is untouched
    let v = put(&env, ONBOARDING, json!({"step": "people"})).await;
    assert_eq!(v["step"], "people", "{v}");
    assert!(life_events(&mut rx).is_empty(), "only leaving hello turns Life on");
    let (_, other) = call(&env.app, "GET", &format!("/api/spaces/{work}/life"), None).await;
    assert_eq!(other["on"], false, "{other}");
    let (_, o) = call(&env.app, "GET", &in_space(&work), None).await;
    assert_eq!((&o["step"], &o["life_on"]), (&json!("hello"), &json!(false)), "per space: {o}");
    let o = put(&env, &in_space(&work), json!({"step": "you"})).await;
    assert_eq!(o["life_on"], true, "{o}");
}

#[tokio::test]
async fn onboarding_routes_are_person_only() {
    let env = setup().await;
    let routes: [(&str, String, Option<Value>); 4] = [
        ("GET", ONBOARDING.to_string(), None),
        ("PUT", ONBOARDING.to_string(), Some(json!({"step": "you"}))),
        ("GET", in_space("spc_default"), None),
        ("PUT", in_space("spc_default"), Some(json!({"skip_tile": "gmail", "later": true}))),
    ];
    for (method, uri, _) in &routes {
        let path = uri.split('?').next().unwrap();
        assert!(kwnt::server::auth::person_only(&method.parse().unwrap(), path), "{method} {path} is person-only by path");
    }

    // Outsiders only ever reach the API through a bot's turn (Telegram customers, desk guests),
    // a pocket key, or the guest port
    let turn = |name: &str, channel: Option<&str>| SelfScope {
        kwant_id: env.a.clone(),
        kwant_name: name.into(),
        origin: Some(TurnOrigin { direct_kwant_id: channel.is_none().then(|| env.a.clone()), channel_id: channel.map(str::to_string), ..Default::default() }),
        ..Default::default()
    };
    {
        let mut tokens = env.state.self_tools.lock().await;
        tokens.insert("turn-token-of-a-bot".into(), turn("Bot", None));
        tokens.insert("turn-token-telegram-customer".into(), turn("Shop bot", Some("tg-customer-chat")));
        tokens.insert("turn-token-desk-guest".into(), turn("Desk bot", Some("pocket-desk")));
    }
    let callers: [(&str, &str, StatusCode); 5] = [
        ("a bot's turn", "Bearer turn-token-of-a-bot", StatusCode::FORBIDDEN),
        ("a Telegram customer's turn", "Bearer turn-token-telegram-customer", StatusCode::FORBIDDEN),
        ("a pocket desk guest's turn", "Bearer turn-token-desk-guest", StatusCode::FORBIDDEN),
        ("a pocket guest key", "Bearer kwnt-key.0123456789abcdef0123456789abcdef", StatusCode::FORBIDDEN),
        ("any other bearer", "Bearer not-the-api-token", StatusCode::FORBIDDEN),
    ];
    for (who, auth, want) in callers {
        for (method, uri, body) in &routes {
            let (s, v) = call_with(&env.app, method, uri, body.clone(), &[("authorization", auth)]).await;
            assert_eq!(s, want, "{who}: {method} {uri}: {v}");
        }
    }
    // The pocket guest port doesn't serve Life at all
    let guest = kwnt::pocket::guest::router(env.state.clone());
    for (method, uri, body) in &routes {
        let (s, v) = call(&guest, method, uri, body.clone()).await;
        assert!(!s.is_success(), "guest port: {method} {uri}: {s} {v}");
    }
    assert_eq!(rows(&env, "spc_default").await, 0, "no outsider started onboarding");
    let (_, life) = call(&env.app, "GET", "/api/spaces/spc_default/life", None).await;
    assert_eq!(life["on"], false, "no outsider turned Life on: {life}");

    // The person does
    for (method, uri, body) in &routes {
        let (s, v) = call(&env.app, method, uri, body.clone()).await;
        assert_eq!(s, StatusCode::OK, "the person: {method} {uri}: {v}");
    }
    let (_, life) = call(&env.app, "GET", "/api/spaces/spc_default/life", None).await;
    assert_eq!(life["on"], true, "{life}");
}

#[tokio::test]
async fn forget_clears_onboarding() {
    let env = setup().await;
    let work = new_space(&env, "Work").await;
    for space in ["spc_default", work.as_str()] {
        put(&env, &in_space(space), json!({"step": "you"})).await;
        put(&env, &in_space(space), json!({"skip": true, "skip_tile": "gmail"})).await;
        assert_eq!(rows(&env, space).await, 1);
    }

    let (s, v) = call(&env.app, "DELETE", "/api/spaces/spc_default/life/data", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(rows(&env, "spc_default").await, 0, "Forget my Life data deletes the onboarding row");
    assert_eq!(rows(&env, &work).await, 1, "the other space keeps its own");

    let (_, v) = call(&env.app, "GET", ONBOARDING, None).await;
    assert_eq!(
        (&v["step"], &v["started_at"], &v["skipped"], &v["later_at"], &v["done_at"], &v["life_on"]),
        (&json!("hello"), &Value::Null, &json!([]), &Value::Null, &Value::Null, &json!(false)),
        "back to never started: {v}"
    );
    assert_ne!(tile_state(&v, "gmail"), "skipped", "a skipped tile is forgotten too: {v}");
    let (_, w) = call(&env.app, "GET", &in_space(&work), None).await;
    assert_eq!((&w["step"], &w["skipped"]), (&json!("people"), &json!(["you"])), "{w}");
    assert_eq!(tile_state(&w, "gmail"), "skipped", "{w}");
}

#[tokio::test]
async fn skipped_tile_stays_skipped() {
    let env = setup().await;
    put(&env, ONBOARDING, json!({"step": "you"})).await;
    let v = put(&env, ONBOARDING, json!({"step": "apps"})).await;
    assert_eq!(tile_state(&v, "notion"), "needs_key", "{v}");
    assert_eq!(tile_state(&v, "calendar_link"), "not_connected", "{v}");

    let v = put(&env, ONBOARDING, json!({"skip_tile": "notion"})).await;
    assert_eq!((v["step"].as_str(), tile_state(&v, "notion")), (Some("apps"), "skipped"), "skipping a tile doesn't move the step: {v}");
    let v = put(&env, ONBOARDING, json!({"skip_tile": "calendar_link"})).await;
    assert_eq!((tile_state(&v, "notion"), tile_state(&v, "calendar_link")), ("skipped", "skipped"), "{v}");
    assert_eq!(tile_state(&v, "gmail"), "needs_key", "only the tiles skipped: {v}");

    // Through every later move it stays skipped: on, back, done and "Run Get to know you again"
    for (body, step) in [
        (json!({"skip_tile": "notion"}), "apps"),
        (json!({"step": "nudge"}), "nudge"),
        (json!({"step": "apps", "back": true}), "apps"),
        (json!({"skip": true}), "nudge"),
        (json!({"step": "done"}), "done"),
        (json!({"step": "you", "back": true}), "you"),
        (json!({"later": true}), "you"),
    ] {
        let v = put(&env, ONBOARDING, body.clone()).await;
        assert_eq!(v["step"], step, "{body}: {v}");
        assert_eq!((tile_state(&v, "notion"), tile_state(&v, "calendar_link")), ("skipped", "skipped"), "after {body}: {v}");
        let (_, g) = call(&env.app, "GET", ONBOARDING, None).await;
        assert_eq!(g, v, "GET answers what PUT saved");
    }
    let stored: String = sqlx::query_scalar("SELECT skipped_tiles FROM life_onboarding WHERE space_id = 'spc_default'").fetch_one(&raw(&env).await).await.unwrap();
    assert_eq!(serde_json::from_str::<Value>(&stored).unwrap(), json!(["notion", "calendar_link"]), "each tile once");
}

#[tokio::test]
async fn onboarding_changes_are_checked_before_anything_is_saved() {
    let env = setup().await;
    for (body, status, code) in [
        (json!({"step": "you", "auto_send": true}), StatusCode::UNPROCESSABLE_ENTITY, None),
        (json!({"step": "Hello"}), StatusCode::BAD_REQUEST, Some("bad_step")),
        (json!({}), StatusCode::BAD_REQUEST, Some("nothing_to_change")),
        (json!({"back": true}), StatusCode::BAD_REQUEST, Some("back_needs_step")),
        (json!({"skip": true}), StatusCode::BAD_REQUEST, Some("cannot_skip")),
    ] {
        let (s, v) = call(&env.app, "PUT", ONBOARDING, Some(body.clone())).await;
        assert_eq!(s, status, "{body}: {v}");
        if let Some(code) = code {
            assert_eq!(v["code"], code, "{body}: {v}");
        }
    }
    assert_eq!(rows(&env, "spc_default").await, 0, "nothing saved");
    let (s, v) = call(&env.app, "GET", &in_space("spc_nope"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "an unknown space: {v}");

    put(&env, ONBOARDING, json!({"step": "apps"})).await;
    let (s, v) = call(&env.app, "PUT", ONBOARDING, Some(json!({"step": "you"}))).await;
    assert_eq!((s, &v["code"]), (StatusCode::CONFLICT, &json!("backwards")), "only Back goes back: {v}");
    let v = put(&env, ONBOARDING, json!({"step": "done"})).await;
    let done_at = v["done_at"].clone();
    assert!(done_at.is_string(), "{v}");
    let v = put(&env, ONBOARDING, json!({"step": "you", "back": true})).await;
    assert_eq!((&v["step"], &v["done_at"]), (&json!("you"), &done_at), "Run again keeps done_at: {v}");
}
