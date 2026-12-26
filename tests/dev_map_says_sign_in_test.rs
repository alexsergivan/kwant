//! drawing-says-sign-in: a project-map drawing that no account could run says so on the map in
//! kwant's own sentence (which account, and where to sign in again), without the bot's name or the
//! warning sign the chat notice has. An engine's own text never gets there, however much it reads
//! like that sentence, and the drawing still leaves no card in its chat or in Needs you.
//!
//! The drawing's turn runs for real, through the fake claude CLI. Its own binary: the harness
//! changes PATH.

mod common;

use axum::http::StatusCode;
use chrono::{Duration as Span, Utc};
use common::*;
use kwnt::{
    db::{
        models::{NewLlmProfile, NewTeam},
        spaces::SpaceId,
    },
    drivers::{
        engines::{EngineId, DISABLED_SETTING, HOST_OFF_MESSAGE, NO_ENGINE_MESSAGE},
        RuntimeEvent,
    },
    profiles::{FailClass, ProfileStatus, ProviderFailure},
    server::engine_routes,
};
use serde_json::{json, Value};
use std::time::Duration;

const SYSTEM: &str = "prf_system_claude";
const GENERAL: &str = "The bot couldn't finish the drawing.";

/// A kwant with only Claude turned on, saved as Settings does so a re-check keeps the rest off.
async fn only_claude() -> Env {
    let env = setup().await;
    let off: Vec<&str> = EngineId::ALL.into_iter().filter(|e| *e != EngineId::Claude).map(EngineId::as_str).collect();
    env.state.db.set_setting(DISABLED_SETTING, &json!(off).to_string()).await.unwrap();
    engine_routes::load_disabled(&env.state).await;
    env
}

/// This computer's own Claude login is out: nothing on the host can run a turn.
fn host_signed_out(env: &Env) {
    env.state.engines.record_failure(EngineId::Claude, &ProviderFailure { class: FailClass::Auth, retry_at: None, detail: String::new() });
}

/// Presses Draw for a repo shown as `repo` (the drawing's fixed prompt quotes it, so a marker of
/// the fake CLI can ride in it) and returns why the map says it couldn't be drawn.
async fn draw(env: &Env, repo: &str) -> String {
    let dir = env.tmp.path().join("app");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("README.md"), "An app.\n").unwrap();
    let sp = SpaceId::default_space();
    let team = NewTeam {
        name: "App".into(),
        description: None,
        icon: None,
        lead_kwant_id: env.a.clone(),
        member_kwants: vec![env.a.clone()],
        workspace_path: Some(dir.to_string_lossy().to_string()),
        repo_url: None,
    };
    let team_id = env.state.db.create_team(&sp, &team).await.unwrap().id;
    env.state.db.add_dev_repo_git(sp.as_str(), "you/app", Some(&team_id), repo, None, "main", &dir.to_string_lossy(), "team").await.unwrap();
    let uri = |tail: &str| format!("/api/spaces/{}/dev/map{tail}?repo=you%2Fapp", sp.as_str());
    let (status, body) = call(&env.app, "POST", &uri("/draw"), None).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    let mut map = Value::Null;
    for _ in 0..300 {
        map = call(&env.app, "GET", &uri(""), None).await.1;
        if map["map"]["stale"]["kind"] == "draw_failed" {
            return map["map"]["stale"]["why"].as_str().unwrap().to_string();
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the drawing never failed: {map}");
}

/// The drawing's chat has no message and Needs you no card.
async fn left_no_card(env: &Env) {
    let threads = env.state.db.list_threads(&env.a, true, 50).await.unwrap();
    let thread = threads.into_iter().find(|t| t.title.starts_with("Draw the project map")).expect("the drawing's chat");
    let said: Vec<_> = messages(env, &thread.id).await.into_iter().filter(|m| m.sender_role == "kwant" || m.meta.is_some()).map(|m| m.text).collect();
    assert!(said.is_empty(), "the map already says it: {said:?}");
    let asks: Vec<_> = env.state.db.list_waiting(None).await.unwrap().into_iter().filter(|w| w.kwant_id == env.a).collect();
    assert!(asks.is_empty(), "Needs you has nothing to answer here: {asks:?}");
}

#[tokio::test]
async fn a_lost_sign_in_is_named_on_the_map() {
    let env = only_claude().await;
    host_signed_out(&env);
    env.state.db.record_profile_failure(SYSTEM, "auth", None).await.unwrap();
    // The whole sentence: no "⚠️" and no "[bot]" in front
    assert_eq!(
        draw(&env, "you/app").await,
        "The Claude sign-in on this computer no longer works. Sign in again in Settings › This space › Apps & accounts."
    );
}

#[tokio::test]
async fn a_lost_sign_in_of_an_added_account_is_named_on_the_map() {
    let env = only_claude().await;
    host_signed_out(&env);
    let work = NewLlmProfile {
        engine: "claude".into(),
        name: "Work".into(),
        kind: "cli_home".into(),
        home_dir: Some(env.tmp.path().join("work-login").to_string_lossy().to_string()),
        priority: 1,
        enabled: true,
        is_default: false,
    };
    let work = env.state.db.create_profile(&SpaceId::default_space(), &work).await.unwrap().id;
    env.state.profiles.set_status(&work, ProfileStatus { signed_in: Some(false), ..Default::default() });
    env.state.db.record_profile_failure(&work, "auth", None).await.unwrap();
    assert_eq!(
        draw(&env, "you/app").await,
        "The sign-in for the Claude account \"Work\" no longer works. Sign in again in Settings › This space › Apps & accounts."
    );
}

/// The drawing the sign-in runs out in: refused by the provider, with no other account to go to.
#[tokio::test]
async fn an_account_refused_during_the_drawing_is_named_on_the_map() {
    let env = only_claude().await;
    assert_eq!(
        draw(&env, &late_error_marker("Not logged in · Please run /login")).await,
        "Claude on this computer is signed out or its key was rejected. Sign in again or update the key in Settings › This space › Apps & accounts."
    );
}

#[tokio::test]
async fn a_space_without_an_account_is_asked_on_the_map_to_add_one() {
    let env = only_claude().await;
    host_signed_out(&env);
    assert_eq!(draw(&env, "you/app").await, NO_ENGINE_MESSAGE);
}

/// The way a person gets there in Settings: the main account can't be turned off, so a second one is
/// made the main one, This machine is turned off, and then the second one is removed. The main role
/// goes back to This machine, which stays off.
#[tokio::test]
async fn this_machine_turned_off_is_said_on_the_map() {
    let env = only_claude().await;
    let (s, work) = call(&env.app, "POST", "/api/profiles", Some(json!({"engine": "claude", "name": "Work", "kind": "cli_home"}))).await;
    assert_eq!(s, StatusCode::CREATED, "{work}");
    let work = format!("/api/profiles/{}", work["id"].as_str().unwrap());
    let (s, v) = call(&env.app, "PATCH", &work, Some(json!({"is_default": true}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (s, v) = call(&env.app, "PATCH", &format!("/api/profiles/{SYSTEM}"), Some(json!({"enabled": false}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (s, v) = call(&env.app, "DELETE", &work, None).await;
    assert_eq!(s, StatusCode::NO_CONTENT, "{v}");
    let (_, all) = call(&env.app, "GET", "/api/profiles", None).await;
    let claude: Vec<_> = all.as_array().unwrap().iter().filter(|p| p["engine"] == "claude").map(|p| (&p["id"], &p["enabled"], &p["is_default"])).collect();
    assert_eq!(claude, [(&json!(SYSTEM), &json!(false), &json!(true))], "only This machine is left, and it is off");
    assert_eq!(draw(&env, "you/app").await, HOST_OFF_MESSAGE);
}

#[tokio::test]
async fn every_account_out_of_usage_is_said_on_the_map() {
    let env = only_claude().await;
    env.state.db.record_profile_failure(SYSTEM, "quota", Some(Utc::now() + Span::hours(2))).await.unwrap();
    let why = draw(&env, "you/app").await;
    assert!(why.starts_with("Every model is out until "), "{why}");
}

/// Guard: a provider's own words that copy kwant's notice to the letter, on the one path where a
/// turn's error carries them (a login with no account row), still give the general sentence.
#[tokio::test]
async fn an_engines_own_words_never_reach_the_map() {
    let env = only_claude().await;
    let bot = env.state.db.get_kwant(&env.a).await.unwrap().unwrap().name;
    assert!(env.state.db.delete_profile(SYSTEM).await.unwrap());
    let raw = format!("⚠️ [{bot}] The Claude sign-in on this computer no longer works. Sign in again at example.com. Not logged in");
    let mut events = env.state.event_sender.subscribe();
    assert_eq!(draw(&env, &late_error_marker(&raw)).await, GENERAL);
    // The turn did fail with those words
    let mut streamed = String::new();
    while let Ok(e) = events.try_recv() {
        if let RuntimeEvent::TextDelta(t) = e.unscoped() {
            streamed.push_str(t);
        }
    }
    assert!(streamed.contains("refused the turn (auth)") && streamed.contains("Sign in again at"), "{streamed}");
}

/// Guard: the map is the only place that says it, for a turn that never started and a refused one.
#[tokio::test]
async fn a_drawing_no_account_could_run_leaves_no_card() {
    let env = only_claude().await;
    host_signed_out(&env);
    env.state.db.record_profile_failure(SYSTEM, "auth", None).await.unwrap();
    draw(&env, "you/app").await;
    left_no_card(&env).await;

    let env = only_claude().await;
    draw(&env, &late_error_marker("Not logged in · Please run /login")).await;
    left_no_card(&env).await;
}
