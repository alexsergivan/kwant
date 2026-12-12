//! accounts-tell-the-truth (#1798): a new API key is tried against its provider's free model list
//! before it is saved. A refused key (401) gets a plain 400 and nothing is saved; a key the
//! check couldn't settle (a 403, or no answer) is saved but doesn't show as signed in ("couldn't
//! check yet"), and isn't counted as needing the person. A fake provider stands in for Anthropic and OpenAI.
//!
//! The fake's address goes in through `KWNT_TEST_KEY_CHECK_BASE`, which only builds with the
//! test seams read. One test function, so the env var never changes under another test.

mod common;

use axum::{http::HeaderMap, http::StatusCode, routing::get, Json, Router};
use common::*;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

const BASE_ENV: &str = "KWNT_TEST_KEY_CHECK_BASE";
const GOOD: &str = "sk-good-0123456789";
const GOOD2: &str = "sk-good-9876543210";
const WRONG: &str = "sk-wrong-0123456789";
const FORBIDDEN: &str = "sk-forbidden-0123456789";

/// Every key the fake was asked about, with how it came (x-api-key for Anthropic, bearer otherwise).
type Seen = Arc<Mutex<Vec<(String, String)>>>;

async fn fake_provider(seen: Seen) -> String {
    let app = Router::new().route(
        "/v1/models",
        get(move |h: HeaderMap| {
            let seen = seen.clone();
            async move {
                let (how, key) = match h.get("x-api-key").and_then(|v| v.to_str().ok()) {
                    Some(k) => ("x-api-key", k.to_string()),
                    None => (
                        "bearer",
                        h.get("authorization")
                            .and_then(|v| v.to_str().ok())
                            .and_then(|v| v.strip_prefix("Bearer "))
                            .unwrap_or_default()
                            .to_string(),
                    ),
                };
                seen.lock().unwrap().push((how.to_string(), key.clone()));
                match key.as_str() {
                    GOOD | GOOD2 => (StatusCode::OK, Json(json!({"data": []}))),
                    FORBIDDEN => (StatusCode::FORBIDDEN, Json(json!({"error": {"type": "permission_error"}}))),
                    _ => (
                        StatusCode::UNAUTHORIZED,
                        Json(json!({"type": "error", "error": {"type": "authentication_error", "message": "invalid x-api-key"}})),
                    ),
                }
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

async fn profiles(env: &Env) -> Vec<Value> {
    let (s, v) = call(&env.app, "GET", "/api/profiles", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v.as_array().unwrap().clone()
}

async fn profile(env: &Env, id: &str) -> Value {
    profiles(env).await.into_iter().find(|p| p["id"] == id).unwrap_or_else(|| panic!("no profile {id}"))
}

async fn account_connection(env: &Env, id: &str) -> Value {
    let (s, v) = call(&env.app, "GET", "/api/connections", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let list = v.as_array().cloned().or_else(|| v["connections"].as_array().cloned()).unwrap();
    list.into_iter().find(|c| c["id"] == format!("account:{id}")).unwrap_or_else(|| panic!("no connection for {id}: {v}"))
}

#[tokio::test]
async fn a_new_key_is_checked_before_it_counts_as_signed_in() {
    let seen: Seen = Arc::default();
    let fake = fake_provider(seen.clone()).await;
    std::env::set_var(BASE_ENV, &fake);
    let env = setup().await;
    let before = profiles(&env).await.len();

    // 1. A wrong Anthropic key: 400 in plain words, and nothing is saved
    let (s, v) = call(
        &env.app,
        "POST",
        "/api/profiles",
        Some(json!({"engine": "claude", "name": "Work API", "kind": "api_key", "api_key": WRONG})),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "That key was refused by Anthropic. Check it and paste it again.");
    assert_eq!(profiles(&env).await.len(), before, "a refused key leaves no account behind");
    assert!(
        seen.lock().unwrap().contains(&("x-api-key".to_string(), WRONG.to_string())),
        "Anthropic keys go in x-api-key: {:?}",
        seen.lock().unwrap()
    );

    // 2. A good key: saved and signed in
    let (s, v) = call(
        &env.app,
        "POST",
        "/api/profiles",
        Some(json!({"engine": "claude", "name": "Work API", "kind": "api_key", "api_key": GOOD})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let id = v["id"].as_str().unwrap().to_string();
    assert_eq!(v["signed_in"], true, "{v}");
    assert_eq!(v["last_error"], Value::Null, "{v}");
    assert_eq!(account_connection(&env, &id).await["status"], "connected");

    // 3. Updating it to a wrong key: 400, and the good key stays as it was
    let (s, v) = call(&env.app, "PUT", &format!("/api/profiles/{id}/key"), Some(json!({"api_key": WRONG}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "That key was refused by Anthropic. Check it and paste it again.");
    let kept = env.state.db.get_profile_key(&id).await.unwrap().expect("the key is still there");
    assert_eq!(kept.0, GOOD, "a refused key never replaces the one that works");
    assert_eq!(profile(&env, &id).await["signed_in"], true);

    // 4. Every provider: a 401 refuses (OpenAI-style keys go as a bearer token), nothing is saved
    let n = profiles(&env).await.len();
    let (s, v) = call(
        &env.app,
        "POST",
        "/api/profiles",
        Some(json!({"engine": "codex", "name": "OpenAI key", "kind": "api_key", "api_key": WRONG})),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "That key was refused by OpenAI. Check it and paste it again.");
    assert_eq!(profiles(&env).await.len(), n, "a refused key leaves no account behind");
    assert!(seen.lock().unwrap().contains(&("bearer".to_string(), WRONG.to_string())));

    // 4b. A 403 isn't a refusal: OpenAI restricted keys without the model-list permission answer
    // 403 there and still work. The key is saved, marked unchecked, like an unreachable provider.
    let (s, v) = call(
        &env.app,
        "POST",
        "/api/profiles",
        Some(json!({"engine": "codex", "name": "OpenAI key", "kind": "api_key", "api_key": FORBIDDEN})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "a 403 saves the key: {v}");
    let restricted = v["id"].as_str().unwrap().to_string();
    assert_eq!(v["has_key"], true, "{v}");
    assert_ne!(v["signed_in"], true, "a 403 key is not green: {v}");
    assert_eq!(v["last_error"], "unchecked", "{v}");
    assert_eq!(env.state.db.get_profile_key(&restricted).await.unwrap().unwrap().0, FORBIDDEN);
    assert_eq!(account_connection(&env, &restricted).await["status"], "unknown");
    assert!(seen.lock().unwrap().contains(&("bearer".to_string(), FORBIDDEN.to_string())));

    // 4c. Replacing a working key with one that gets a 403: saved, marked unchecked
    let (s, v) = call(&env.app, "PUT", &format!("/api/profiles/{id}/key"), Some(json!({"api_key": FORBIDDEN}))).await;
    assert_eq!(s, StatusCode::NO_CONTENT, "{v}");
    assert_eq!(env.state.db.get_profile_key(&id).await.unwrap().unwrap().0, FORBIDDEN);
    assert_eq!(profile(&env, &id).await["last_error"], "unchecked");

    // 5. The check can't reach the provider: the key is saved, but not shown as signed in, and
    // it isn't something the person must fix
    std::env::set_var(BASE_ENV, "http://127.0.0.1:9");
    let (s, v) = call(
        &env.app,
        "POST",
        "/api/profiles",
        Some(json!({"engine": "claude", "name": "Home API", "kind": "api_key", "api_key": GOOD2})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let home = v["id"].as_str().unwrap().to_string();
    assert_eq!(v["has_key"], true, "{v}");
    assert_ne!(v["signed_in"], true, "an unchecked key is not green: {v}");
    assert_eq!(v["last_error"], "unchecked", "{v}");
    let c = account_connection(&env, &home).await;
    assert_eq!(c["status"], "unknown", "{c}");
    assert_eq!(c["status_detail"], "Saved; the key couldn't be checked yet", "{c}");

    // 6. Once the provider answers again, kwant checks it again by itself (at most once a minute)
    // and it turns green: nobody has to paste the key again
    std::env::set_var(BASE_ENV, &fake);
    assert_eq!(profile(&env, &home).await["last_error"], "unchecked", "not again within the minute");
    std::env::set_var(kwnt::clock::TEST_NOW_OFFSET_ENV, "120");
    let p = profile(&env, &home).await;
    assert_eq!(p["signed_in"], true, "{p}");
    assert_eq!(p["last_error"], Value::Null, "{p}");

    // 7. Updating a key the check can't reach: saved, marked unchecked again
    std::env::set_var(BASE_ENV, "http://127.0.0.1:9");
    let (s, _) = call(&env.app, "PUT", &format!("/api/profiles/{id}/key"), Some(json!({"api_key": GOOD2}))).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert_eq!(env.state.db.get_profile_key(&id).await.unwrap().unwrap().0, GOOD2);
    assert_eq!(profile(&env, &id).await["last_error"], "unchecked");
    std::env::remove_var(BASE_ENV);
    std::env::remove_var(kwnt::clock::TEST_NOW_OFFSET_ENV);
}
