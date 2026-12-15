//! pocket-orphan-bot (Oleks, Dec 14): Pocket apps › Running now listed "Company Team Quiz"
//! after its bot was deleted, and Open said "That bot no longer exists." A bot's delete never
//! touched `pocket_apps`, so its open pockets kept an owner that was gone.
//! - Deleting a bot ends its open pockets, the way the host's End does (the kit's retention sets
//!   when the data goes, so guests get the usual ended page).
//! - An open pocket whose bot is already gone is never listed, and the sweep ends it.
//! - A pocket with no owner (the person's own) is never touched; another bot's pocket stays open.
//!
//! Brief: /home/maus/shared/ship-software-safely/autonomy/pocket-orphan-bot/brief.md

use axum::{
    body::{to_bytes, Body},
    extract::ConnectInfo,
    http::{Request, StatusCode},
    Router,
};
use chrono::Utc;
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{spaces::SpaceId, Database},
    pocket::{self, listener, CreateRequest},
    router::LayaRouter,
    server::{
        auth::{ApiToken, Require},
        create_router, AppState,
    },
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::Arc;
use tempfile::{tempdir, TempDir};
use tower::ServiceExt;

const TOKEN: &str = "test-api-token-0123456789";

struct T {
    main: Router,
    state: AppState,
    _tmp: TempDir,
}

async fn setup() -> T {
    let tmp = tempdir().unwrap();
    let data = tmp.path().join("data");
    let db = Database::init(&data).await.unwrap();
    let config = Config { data_dir: data.clone(), pocket_port: Some(0), browser_cdp_url: Some("http://127.0.0.1:9".into()), ..Config::default() };
    let mut state = AppState::new(config.clone(), db, ToolRunner::new(data.join("workspace")), PermissionBroker::new(), LayaRouter::new(config.laya_url.clone()));
    state.api_token = Arc::new(ApiToken::for_tests(TOKEN, Require::Auto, config.port));
    state.db.set_setting(pocket::SETTING, "on").await.unwrap();
    listener::reconcile(&state).await;
    T { main: create_router(state.clone()), state, _tmp: tmp }
}

/// The person on this computer.
async fn person(t: &T, method: &str, uri: &str) -> (StatusCode, Value) {
    let mut req = Request::builder()
        .method(method)
        .uri(uri)
        .header("host", "127.0.0.1:8799")
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {TOKEN}"))
        .body(Body::empty())
        .unwrap();
    req.extensions_mut().insert(ConnectInfo("127.0.0.1:50000".parse::<SocketAddr>().unwrap()));
    let resp = t.main.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn create(t: &T, title: &str, owner: Option<&str>) -> String {
    let req = CreateRequest {
        kit: "test".into(),
        spec: json!({ "title": title, "retention": "after_end", "days": 7 }),
        owner_kwant_id: owner.map(str::to_string),
        ..Default::default()
    };
    let (s, _) = pocket::create(&t.state, req).await.unwrap();
    s.row.code.clone()
}

async fn state_of(t: &T, code: &str) -> String {
    t.state.db.pocket_get(code).await.unwrap().expect("the pocket is still stored").state
}

/// `code -> state` of every pocket the person's list shows.
async fn listed(t: &T) -> Vec<(String, String)> {
    let (s, v) = person(t, "GET", "/api/pockets").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["enabled"], true, "{v}");
    v["pockets"].as_array().unwrap().iter().map(|p| (p["code"].as_str().unwrap().to_string(), p["state"].as_str().unwrap().to_string())).collect()
}

/// Two bots of the default space that aren't the starter Assistant (the route needs another bot
/// to hand leads to, and the Assistant stays).
async fn two_bots(t: &T) -> (String, String) {
    let bots = t.state.db.list_kwants(&SpaceId::default_space()).await.unwrap();
    let ids: Vec<String> = bots.into_iter().filter(|k| k.name != "Assistant").map(|k| k.id).collect();
    assert!(ids.len() >= 2, "the default space has at least two bots besides Assistant: {ids:?}");
    (ids[0].clone(), ids[1].clone())
}

#[tokio::test]
async fn deleting_a_bot_ends_its_open_pockets_and_nothing_else() {
    let t = setup().await;
    let (gone, kept) = two_bots(&t).await;
    let quiz = create(&t, "Company Team Quiz", Some(&gone)).await;
    let second = create(&t, "Second of the same bot", Some(&gone)).await;
    let others = create(&t, "Another bot's quiz", Some(&kept)).await;
    let own = create(&t, "My own app", None).await;
    for code in [&quiz, &second, &others, &own] {
        assert_eq!(state_of(&t, code).await, "open");
    }

    let before = Utc::now();
    let (s, v) = person(&t, "DELETE", &format!("/api/kwants/{gone}")).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["status"], "deleted", "{v}");

    // Its pockets ended as an End does: ended now, data kept for the kit's 7 days
    for code in [&quiz, &second] {
        let row = t.state.db.pocket_get(code).await.unwrap().expect("ended, not deleted");
        assert_eq!(row.state, "ended", "{code}");
        let ended = row.ended_at.expect("ended_at is set");
        assert!(ended >= before - chrono::Duration::seconds(1), "{ended} vs {before}");
        let expires = row.expires_at.expect("the kit's retention sets when the data goes");
        let days = (expires - ended).num_hours();
        assert!((7 * 24 - 1..=7 * 24 + 1).contains(&days), "after_end 7 days: {days} h");
    }
    // Another bot's pocket and the person's own stay open
    assert_eq!(state_of(&t, &others).await, "open");
    assert_eq!(state_of(&t, &own).await, "open");

    // Nothing of the deleted bot's is running in the person's list
    let list = listed(&t).await;
    let running: Vec<&str> = list.iter().filter(|(_, s)| s == "open").map(|(c, _)| c.as_str()).collect();
    assert!(!running.contains(&quiz.as_str()) && !running.contains(&second.as_str()), "{list:?}");
    assert!(running.contains(&others.as_str()) && running.contains(&own.as_str()), "{list:?}");
}

#[tokio::test]
async fn an_open_pocket_whose_bot_is_gone_is_not_listed_and_the_sweep_ends_it() {
    let t = setup().await;
    let (alive, _) = two_bots(&t).await;
    // An orphan as older builds left them: open, owned by a bot id that no longer exists
    let orphan = create(&t, "Company Team Quiz", Some("bot-deleted-before-the-fix")).await;
    let own = create(&t, "My own app", None).await;
    let owned = create(&t, "A live bot's quiz", Some(&alive)).await;
    assert_eq!(state_of(&t, &orphan).await, "open");

    // The list never shows it as running, before any sweep
    let list = listed(&t).await;
    assert!(list.iter().all(|(c, _)| *c != orphan), "the orphan is left out: {list:?}");
    assert!(list.iter().any(|(c, s)| *c == own && s == "open"), "{list:?}");
    assert!(list.iter().any(|(c, s)| *c == owned && s == "open"), "{list:?}");

    // The sweep ends it (it also runs once at start-up); the others stay open
    let swept = pocket::sweep(&t.state, Utc::now()).await;
    assert_eq!(swept.ended, 1, "{swept:?}");
    let row = t.state.db.pocket_get(&orphan).await.unwrap().expect("ended, not deleted");
    assert_eq!(row.state, "ended");
    assert!(row.expires_at.is_some(), "its data goes by the kit's retention");
    assert_eq!(state_of(&t, &own).await, "open");
    assert_eq!(state_of(&t, &owned).await, "open");

    // Ended, it is listed with the ended ones, never as running; a second sweep has nothing to do
    let list = listed(&t).await;
    assert!(list.iter().any(|(c, s)| *c == orphan && s == "ended"), "{list:?}");
    assert_eq!(pocket::sweep(&t.state, Utc::now()).await.ended, 0);
}

#[tokio::test]
async fn a_pocket_with_no_owner_is_never_an_orphan() {
    let t = setup().await;
    let own = create(&t, "My own app", None).await;
    assert_eq!(pocket::sweep(&t.state, Utc::now()).await.ended, 0);
    assert_eq!(state_of(&t, &own).await, "open");
    assert!(listed(&t).await.iter().any(|(c, s)| *c == own && s == "open"));
}
