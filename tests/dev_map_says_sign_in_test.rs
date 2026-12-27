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
    profiles::{
        usage::{AccountUsage, UsageReading},
        FailClass, ProfileStatus, ProviderFailure,
    },
    router::LayaRouter,
    server::engine_routes,
};
use serde_json::{json, Value};
use std::time::Duration;

const SYSTEM: &str = "prf_system_claude";
const GENERAL: &str = "The bot couldn't finish the drawing.";

/// A kwant with only Claude turned on, saved as Settings does so a re-check keeps the rest off.
async fn only_claude() -> Env {
    only(&[EngineId::Claude]).await
}

async fn only(on: &[EngineId]) -> Env {
    turned_on(setup().await, on).await
}

async fn turned_on(env: Env, on: &[EngineId]) -> Env {
    let off: Vec<&str> = EngineId::ALL.into_iter().filter(|e| !on.contains(e)).map(EngineId::as_str).collect();
    env.state.db.set_setting(DISABLED_SETTING, &json!(off).to_string()).await.unwrap();
    engine_routes::load_disabled(&env.state).await;
    env
}

/// Claude, and a signed-in Grok account next to it: a turn has somewhere else to go, a drawing
/// doesn't (it never runs on Grok).
async fn claude_and_grok() -> Env {
    let env = only(&[EngineId::Claude, EngineId::Grok]).await;
    add_account(&env, "grok", "Spare", 50, true).await;
    env
}

/// Adds a signed-in or signed-out account with its own login; answers its id.
async fn add_account(env: &Env, engine: &str, name: &str, priority: i64, signed_in: bool) -> String {
    let account = NewLlmProfile {
        engine: engine.into(),
        name: name.into(),
        kind: "cli_home".into(),
        home_dir: Some(env.tmp.path().join(format!("{name}-login")).to_string_lossy().to_string()),
        priority,
        enabled: true,
        is_default: false,
    };
    let id = env.state.db.create_profile(&SpaceId::default_space(), &account).await.unwrap().id;
    env.state.profiles.set_status(&id, ProfileStatus { signed_in: Some(signed_in), ..Default::default() });
    id
}

/// Claude's own login on this computer was refused in an earlier turn.
async fn claude_was_refused(env: &Env) {
    host_signed_out(env);
    env.state.profiles.set_status(SYSTEM, ProfileStatus { signed_in: Some(false), ..Default::default() });
    env.state.db.record_profile_failure(SYSTEM, "auth", None).await.unwrap();
}

/// The lead's engine, as the bot's settings save it.
async fn put_lead_on(env: &Env, engine: &str) {
    let mut body = call(&env.app, "GET", "/api/kwants", None).await.1.as_array().unwrap().iter().find(|k| k["id"] == json!(env.a)).unwrap().clone();
    body.as_object_mut().unwrap().retain(|key, _| ["name", "title", "persona_prompt", "soul", "avatar_sprite"].contains(&key.as_str()));
    body["preferred_model"] = json!(engine);
    let (s, v) = call(&env.app, "PUT", &format!("/api/kwants/{}", env.a), Some(body)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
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
    press(env).await
}

/// Presses Draw (again) for the repo [`draw`] added. The press itself clears the last reason, so
/// the one read here is this drawing's.
async fn press(env: &Env) -> String {
    let sp = SpaceId::default_space();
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

/// No drawing's chat has a message and Needs you no card.
async fn left_no_card(env: &Env) {
    let threads = env.state.db.list_threads(&env.a, true, 50).await.unwrap();
    let drawings: Vec<_> = threads.into_iter().filter(|t| t.title.starts_with("Draw the project map")).collect();
    assert!(!drawings.is_empty(), "the drawing's chat");
    for thread in drawings {
        let said: Vec<_> = messages(env, &thread.id).await.into_iter().filter(|m| m.sender_role == "kwant" || m.meta.is_some()).map(|m| m.text).collect();
        assert!(said.is_empty(), "the map already says it: {said:?}");
    }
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

const SIGN_IN_AGAIN: &str = "The Claude sign-in on this computer no longer works. Sign in again in Settings › This space › Apps & accounts.";
const OTHER_ENGINE: &str = "The map is drawn only on Claude or Codex; put the team's lead on one of them, then try again.";

/// second-draw-names-the-right-account: the first press finds Claude signed out; the next one skips
/// it, and only Grok is left, which never draws. It still names the Claude sign-in.
#[tokio::test]
async fn the_second_press_names_the_lost_sign_in_with_another_engine_on() {
    let env = claude_and_grok().await;
    assert_eq!(
        draw(&env, &late_error_marker("Not logged in · Please run /login")).await,
        "Claude on this computer is signed out or its key was rejected. Sign in again or update the key in Settings › This space › Apps & accounts."
    );
    assert_eq!(press(&env).await, SIGN_IN_AGAIN);
    left_no_card(&env).await;
}

/// Out of usage until a known time: both presses say the same, and never that every model is out.
#[tokio::test]
async fn the_second_press_names_the_account_out_of_usage_with_another_engine_on() {
    let env = claude_and_grok().await;
    let first = draw(&env, "QUOTAALWAYS/QUOTARESET:7200").await;
    assert!(first.starts_with("Claude on this computer is out of usage until "), "{first}");
    assert_eq!(press(&env).await, first);
}

/// On Auto the router no longer offers Claude, so the drawing would go to Grok: Claude is named.
#[tokio::test]
async fn a_lead_on_auto_is_told_which_account_is_out() {
    let env = claude_and_grok().await;
    put_lead_on(&env, "auto").await;
    claude_was_refused(&env).await;
    assert_eq!(draw(&env, "you/app").await, SIGN_IN_AGAIN);
}

/// With a Claude and a Codex account out, the lead's own engine is the one named.
#[tokio::test]
async fn with_claude_and_codex_out_the_leads_own_is_named() {
    let env = only(&[EngineId::Claude, EngineId::Codex, EngineId::Grok]).await;
    add_account(&env, "grok", "Spare", 50, true).await;
    let codex = add_account(&env, "codex", "Second", 1, false).await;
    claude_was_refused(&env).await;
    // Codex's own login here is out too, its refusal is the newer one, and it is higher in the list
    env.state.profiles.set_status("prf_system_codex", ProfileStatus { signed_in: Some(false), ..Default::default() });
    env.state.db.record_profile_failure(&codex, "auth", None).await.unwrap();
    assert_eq!(draw(&env, "you/app").await, SIGN_IN_AGAIN);
    put_lead_on(&env, "codex").await;
    assert_eq!(press(&env).await, "The sign-in for the Codex account \"Second\" no longer works. Sign in again in Settings › This space › Apps & accounts.");
}

/// Guard: a lead on another engine is still told to change it, whatever happened to Claude.
#[tokio::test]
async fn a_lead_on_another_engine_is_still_told_to_change_it() {
    let env = claude_and_grok().await;
    put_lead_on(&env, "grok").await;
    claude_was_refused(&env).await;
    assert_eq!(draw(&env, "you/app").await, OTHER_ENGINE);
}

/// Guard: a lead on Auto, kept on its Grok account, never used Claude: it is told of no other account.
#[tokio::test]
async fn a_lead_kept_on_one_account_is_not_told_about_another() {
    let env = only(&[EngineId::Claude, EngineId::Grok]).await;
    let spare = add_account(&env, "grok", "Spare", 50, true).await;
    put_lead_on(&env, "auto").await;
    env.state.db.set_kwant_binding(&env.a, Some(Some(&spare)), Some(false)).await.unwrap();
    claude_was_refused(&env).await;
    assert_eq!(draw(&env, "you/app").await, OTHER_ENGINE);
}

/// Guard: Claude that never worked here has nothing to sign in to again.
#[tokio::test]
async fn an_account_that_never_worked_is_not_named() {
    let env = claude_and_grok().await;
    host_signed_out(&env);
    env.state.profiles.set_status(SYSTEM, ProfileStatus { signed_in: Some(false), ..Default::default() });
    assert_eq!(draw(&env, "you/app").await, OTHER_ENGINE);
}

// -- signed-out-asks-per-account: each account is asked on its own --------------------------------

/// Claude, Codex and a signed-in Grok account, with a lead on Auto that has no account of its own
/// and doesn't go on to other accounts. The router sends every turn to Grok, so the drawing never
/// starts, whichever of the others work. This machine is last in the list.
async fn auto_picks_grok() -> Env {
    let answer = json!({"answers": {"model_selection": {"choice": "grok", "confidence": 0.9}, "effort_level": {"choice": "medium"}}});
    let router = axum::Router::new().route("/v1/systemone", axum::routing::post(move || async move { axum::Json(answer) }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await });
    let env = turned_on(setup_with(|state| state.router = LayaRouter::new(url)).await, &[EngineId::Claude, EngineId::Codex, EngineId::Grok]).await;
    add_account(&env, "grok", "Spare", 50, true).await;
    for id in [SYSTEM, "prf_system_codex"] {
        let (s, v) = call(&env.app, "PATCH", &format!("/api/profiles/{id}"), Some(json!({"priority": 90}))).await;
        assert_eq!(s, StatusCode::OK, "{v}");
    }
    put_lead_on(&env, "auto").await;
    env.state.db.set_kwant_binding(&env.a, Some(None), Some(false)).await.unwrap();
    env
}

/// An account with its own login whose last turn was refused `hours` ago; answers its id.
async fn add_refused(env: &Env, engine: &str, name: &str, priority: i64, hours: i64) -> String {
    let id = add_account(env, engine, name, priority, false).await;
    refused(env, &id, hours).await;
    id
}

/// A turn on this account was refused `hours` ago.
async fn refused(env: &Env, id: &str, hours: i64) {
    env.state.db.record_profile_failure(id, "auth", None).await.unwrap();
    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", env.state.config.data_dir.join("kwnt.db").display())).await.unwrap();
    let set = "UPDATE llm_profile_state SET updated_at = datetime(?) WHERE profile_id = ?";
    sqlx::query(set).bind(Utc::now() - Span::hours(hours)).bind(id).execute(&pool).await.unwrap();
    pool.close().await;
}

/// What the map says about an added account that was signed out.
fn sign_in_to(account: &str) -> String {
    format!("The sign-in for the {account} no longer works. Sign in again in Settings › This space › Apps & accounts.")
}

/// Codex is out and first in the list, but Claude works: the lead's engine is what to change.
#[tokio::test]
async fn a_working_claude_below_a_lost_codex_means_change_the_engine() {
    let env = auto_picks_grok().await;
    add_refused(&env, "codex", "Second", 1, 1).await;
    add_account(&env, "claude", "Work", 2, true).await;
    assert_eq!(draw(&env, "you/app").await, OTHER_ENGINE);
}

/// Guard: with Claude out as well, the first of the two in the list is named.
#[tokio::test]
async fn with_both_out_and_no_account_of_its_own_the_first_in_the_list_is_named() {
    let env = auto_picks_grok().await;
    add_refused(&env, "codex", "Second", 1, 2).await;
    add_refused(&env, "claude", "Work", 2, 1).await;
    assert_eq!(draw(&env, "you/app").await, sign_in_to("Codex account \"Second\""));
}

/// Guard: a second Claude account that works is no help to a lead that uses only the first.
#[tokio::test]
async fn a_working_second_account_of_the_engine_does_not_hide_the_first() {
    let env = auto_picks_grok().await;
    add_refused(&env, "claude", "Work", 1, 1).await;
    add_account(&env, "claude", "Home", 2, true).await;
    add_refused(&env, "codex", "Second", 3, 2).await;
    assert_eq!(draw(&env, "you/app").await, sign_in_to("Claude account \"Work\""));
}

/// A Codex account that never worked is first in the list: the Claude one that did is named.
#[tokio::test]
async fn a_codex_that_never_worked_does_not_hide_a_lost_claude() {
    let env = auto_picks_grok().await;
    add_account(&env, "codex", "Second", 1, false).await;
    add_refused(&env, "claude", "Work", 2, 1).await;
    assert_eq!(draw(&env, "you/app").await, sign_in_to("Claude account \"Work\""));
}

/// This machine ran out of usage in a turn of another space: it is out here too.
#[tokio::test]
async fn this_machine_out_of_usage_in_another_space_is_named() {
    let env = auto_picks_grok().await;
    let until = Utc::now() + Span::hours(2);
    let side = side_space(&env).await;
    env.state.db.record_profile_failure(&side, "quota", Some(until)).await.unwrap();
    env.state.engines.record_failure(EngineId::Claude, &ProviderFailure { class: FailClass::Quota, retry_at: Some(until), detail: String::new() });
    let why = draw(&env, "you/app").await;
    assert!(why.starts_with("Claude on this computer is out of usage until "), "{why}");
}

/// Another space where This machine is on; answers its Claude row there.
async fn side_space(env: &Env) -> String {
    let (s, v) = call(&env.app, "POST", "/api/spaces", Some(json!({"name": "Side", "this_machine_enabled": true}))).await;
    assert!(s.is_success(), "{v}");
    let id = format!("{SYSTEM}_{}", v["id"].as_str().unwrap());
    assert!(env.state.db.get_profile(&id).await.unwrap().is_some(), "This machine in the other space: {id}");
    id
}

/// Only kwant's own check found Claude signed out, and a Grok account was refused in a turn: the
/// refusal is the one the space's chats name, but a drawing never runs on Grok.
#[tokio::test]
async fn a_claude_found_signed_out_is_named_beside_a_refused_grok() {
    let env = claude_and_grok().await;
    let reading = AccountUsage::new(UsageReading::default(), "check", Utc::now());
    env.state.db.record_profile_usage(SYSTEM, &reading).await.unwrap();
    host_signed_out(&env);
    env.state.profiles.set_status(SYSTEM, ProfileStatus { signed_in: Some(false), ..Default::default() });
    add_refused(&env, "grok", "Old", 60, 0).await;
    assert_eq!(draw(&env, "you/app").await, SIGN_IN_AGAIN);
}

/// This machine was refused in another space only, before a Grok account here was.
#[tokio::test]
async fn a_claude_refused_in_another_space_is_named_beside_a_refused_grok() {
    let env = claude_and_grok().await;
    let side = side_space(&env).await;
    host_signed_out(&env);
    env.state.profiles.set_status(SYSTEM, ProfileStatus { signed_in: Some(false), ..Default::default() });
    refused(&env, &side, 2).await;
    add_refused(&env, "grok", "Old", 60, 1).await;
    assert_eq!(draw(&env, "you/app").await, SIGN_IN_AGAIN);
}
