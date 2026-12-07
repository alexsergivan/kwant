//! deleted-bot-says-so (#1814): a bot deleted in another tab. Sending to it is a 404 that says so
//! in plain words and saves nothing (no orphan message), and deleting or renaming a bot is pushed
//! on the event stream, placed in its space, so every open tab of that space (and only that space)
//! can update its lists and the open chat.

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{spaces::SpaceId, Database},
    drivers::events::RuntimeEvent,
    router::LayaRouter,
    server::{create_router, sse, AppState},
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use tempfile::{tempdir, TempDir};
use tower::ServiceExt;

const GONE: &str = "That bot no longer exists in this space.";

async fn setup() -> (Router, AppState, TempDir) {
    let tmp = tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    let config = Config { data_dir: tmp.path().to_path_buf(), ..Config::default() };
    let state = AppState::new(
        config.clone(),
        db,
        ToolRunner::new(tmp.path().join("workspace")),
        PermissionBroker::new(),
        LayaRouter::new(config.laya_url.clone()),
    );
    (create_router(state.clone()), state, tmp)
}

async fn call_as(app: &Router, method: &str, uri: &str, token: Option<&str>, body: Option<Value>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri).header("content-type", "application/json");
    if let Some(t) = token {
        req = req.header("authorization", format!("Bearer {t}"));
    }
    let body = body.map(|b| Body::from(b.to_string())).unwrap_or_else(Body::empty);
    let resp = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn call(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    call_as(app, method, uri, None, body).await
}

/// The default space's first bot, deleted by the person; returns its id and name.
async fn delete_first_bot(app: &Router, state: &AppState) -> (String, String) {
    let bots = state.db.list_kwants(&SpaceId::default_space()).await.unwrap();
    assert!(bots.len() >= 2, "the default space has several bots");
    let bot = bots[0].clone();
    let (s, v) = call_as(app, "DELETE", &format!("/api/kwants/{}", bot.id), Some(state.api_token.reveal()), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    (bot.id, bot.name)
}

/// The events of one wire type sent so far.
fn of_type(events: &mut tokio::sync::broadcast::Receiver<RuntimeEvent>, wire_type: &str) -> Vec<RuntimeEvent> {
    let mut out = Vec::new();
    while let Ok(ev) = events.try_recv() {
        if ev.to_wire()["type"] == wire_type {
            out.push(ev);
        }
    }
    out
}

/// Every message saved anywhere: the orphan row #1814 left had a dead `direct_kwant_id`.
async fn rows_for(state: &AppState, kwant_id: &str) -> usize {
    state.db.list_messages(kwant_id, 500).await.unwrap().len()
}

#[tokio::test]
async fn sending_to_a_deleted_bot_is_a_plain_404_and_saves_nothing() {
    let (app, state, _tmp) = setup().await;
    let (id, _) = delete_first_bot(&app, &state).await;
    assert_eq!(rows_for(&state, &id).await, 0, "its history went with it");

    // The open tab's send, as the app makes it (with and without a client id, with ?space=)
    let space = SpaceId::default_space();
    let bodies = [
        json!({"channel_id": null, "kwant_id": id, "team_id": null, "prompt": "hello?", "sender_id": "PlayerHero", "attachment_ids": []}),
        json!({"kwant_id": id, "prompt": "hello again", "sender_id": "PlayerHero", "client_message_id": "cm-1814-a"}),
    ];
    for (i, body) in bodies.into_iter().enumerate() {
        let uri = if i == 0 { "/api/chat/send".to_string() } else { format!("/api/chat/send?space={}", space.as_str()) };
        let (s, v) = call(&app, "POST", &uri, Some(body)).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "send {i}: {v}");
        assert_eq!(v["error"], GONE, "send {i}: plain words, not the 400 sentence: {v}");
        assert_eq!(v["code"], "bot_removed", "send {i}: the app can tell this 404 apart: {v}");
        assert_eq!(rows_for(&state, &id).await, 0, "send {i}: no orphan user message");
    }
    // The same client id again is not "already delivered": nothing was
    let (s, v) = call(&app, "POST", "/api/chat/send", Some(json!({"kwant_id": id, "prompt": "hello again", "sender_id": "PlayerHero", "client_message_id": "cm-1814-a"}))).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{v}");

    // `/idea` typed in that chat doesn't fall back to the default space's jar either
    let (s, v) = call(&app, "POST", "/api/chat/send", Some(json!({"kwant_id": id, "prompt": "/idea a dark mode", "sender_id": "PlayerHero"}))).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{v}");
    assert!(state.db.list_ideas(&space, None).await.unwrap().is_empty(), "no idea dropped for a gone bot's chat");
}

#[tokio::test]
async fn deleting_a_bot_tells_open_tabs_of_its_space_only() {
    let (app, state, _tmp) = setup().await;
    let mut events = state.event_sender.subscribe();
    let (id, name) = delete_first_bot(&app, &state).await;
    let removed = of_type(&mut events, "bot_removed");
    assert_eq!(removed.len(), 1, "one bot_removed per delete");
    let space = SpaceId::default_space();
    assert_eq!(removed[0].to_wire()["data"], json!({"space_id": space.as_str(), "kwant_id": id, "name": name}));

    // On the wire: placed in its space even though the bot can no longer be looked up
    let wire = sse::wire_event(&state.db, &mut HashMap::new(), &removed[0]).await;
    assert_eq!(wire["type"], "bot_removed");
    assert_eq!(wire["space_id"], space.as_str());
    assert_eq!(wire["data"]["kwant_id"], id.as_str());
    assert_eq!(wire["data"]["name"], name.as_str());
    assert!(sse::in_space(&wire, Some(space.as_str())), "a tab on this space hears it");
    assert!(!sse::in_space(&wire, Some("spc_somewhere_else")), "a tab on another space doesn't");

    // A refused delete (the space's last bot, a running bot) says nothing
    let mut events = state.event_sender.subscribe();
    let (s, _) = call_as(&app, "DELETE", &format!("/api/kwants/{id}"), Some(state.api_token.reveal()), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert!(of_type(&mut events, "bot_removed").is_empty(), "no event for a delete that didn't happen");
}

#[tokio::test]
async fn renaming_a_bot_tells_open_tabs_of_its_space() {
    let (app, state, _tmp) = setup().await;
    let (_, kwants) = call(&app, "GET", "/api/kwants", None).await;
    let k = kwants.as_array().unwrap()[0].clone();
    let id = k["id"].as_str().unwrap().to_string();
    let mut body = k.clone();
    body.as_object_mut().unwrap().retain(|key, _| ["name", "title", "persona_prompt", "soul", "avatar_sprite"].contains(&key.as_str()));
    body["name"] = json!("Renamed Ava");
    body["preferred_model"] = json!("claude");
    let mut events = state.event_sender.subscribe();
    let (s, v) = call(&app, "PUT", &format!("/api/kwants/{id}"), Some(body)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let updated = of_type(&mut events, "bot_updated");
    assert_eq!(updated.len(), 1, "one bot_updated per save");
    let space = SpaceId::default_space();
    assert_eq!(updated[0].to_wire()["data"], json!({"space_id": space.as_str(), "kwant_id": id, "name": "Renamed Ava"}));
    let wire = sse::wire_event(&state.db, &mut HashMap::new(), &updated[0]).await;
    assert_eq!(wire["type"], "bot_updated");
    assert!(sse::in_space(&wire, Some(space.as_str())));
    assert!(!sse::in_space(&wire, Some("spc_somewhere_else")));
}
