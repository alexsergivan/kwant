//! quiet-runs-say-the-reason: when no account can run the bot, Look now (the idea jar), Start (a
//! Jira ticket) and Write (Show it once) say so in kwant's own sentence: which account, and where to
//! fix it. An engine's own text never gets there, however much it reads like that sentence, and
//! none of the three leaves a card in a chat or in Needs you.
//!
//! The turns run for real, through the fake claude CLI. Its own binary: the harness changes PATH.
// The ticket tests hold GATEWAY (a std Mutex) on purpose: it serialises the process-wide
// KWANT_ATLASSIAN_GATEWAY_URL, so no test can reach the real gateway.
#![allow(clippy::await_holding_lock)]

mod common;
#[path = "support/mock_atlassian.rs"]
mod mock_atlassian;

use axum::http::StatusCode;
use chrono::{Duration as Span, Utc};
use common::*;
use kwnt::{
    db::{
        models::{NewLlmProfile, NewTeam, UpdateKwant},
        show_once::NewStep,
        spaces::SpaceId,
    },
    drivers::engines::{EngineId, DISABLED_SETTING, NO_ENGINE_MESSAGE},
    profiles::{
        usage::{AccountUsage, UsageReading},
        FailClass, ProfileStatus, ProviderFailure,
    },
    server::{engine_routes, idea_jar},
};
use mock_atlassian::MockAtlassian;
use serde_json::{json, Value};
use std::time::Duration;

const SYSTEM: &str = "prf_system_claude";
const SIGN_IN: &str = "The Claude sign-in on this computer no longer works. Sign in again in Settings › This space › Apps & accounts.";
const DRAFT_GENERAL: &str =
    "Claude stopped with an error before the draft was done. Check that it's signed in under Settings › This space › Apps & accounts.";
const TICKET_GENERAL: &str = "Couldn't turn this ticket into a brief.";

static GATEWAY: std::sync::Mutex<()> = std::sync::Mutex::new(());

// -- what can't run -----------------------------------------------------------------------------

/// A kwant with only Claude turned on, saved as Settings does so a re-check keeps the rest off.
async fn only_claude() -> Env {
    only(&[EngineId::Claude]).await
}

async fn only(on: &[EngineId]) -> Env {
    let env = setup().await;
    let off: Vec<&str> = EngineId::ALL.into_iter().filter(|e| !on.contains(e)).map(EngineId::as_str).collect();
    env.state.db.set_setting(DISABLED_SETTING, &json!(off).to_string()).await.unwrap();
    engine_routes::load_disabled(&env.state).await;
    env
}

/// This computer's own Claude login is out and no account ever worked: nothing can run a turn.
async fn no_account() -> Env {
    let env = only_claude().await;
    env.state.engines.record_failure(EngineId::Claude, &ProviderFailure { class: FailClass::Auth, retry_at: None, detail: String::new() });
    env
}

/// As [`no_account`], after an account that did work.
async fn lost_sign_in() -> Env {
    let env = no_account().await;
    env.state.db.record_profile_failure(SYSTEM, "auth", None).await.unwrap();
    env
}

/// As [`lost_sign_in`], with a signed-in Grok account next to it: Grok never reads a ticket.
async fn lost_sign_in_beside_grok() -> Env {
    let env = signed_out_beside_grok().await;
    env.state.db.record_profile_failure(SYSTEM, "auth", None).await.unwrap();
    env
}

/// This computer's own Claude login is out, no turn was refused, and a Grok account is signed in.
async fn signed_out_beside_grok() -> Env {
    let env = only(&[EngineId::Claude, EngineId::Grok]).await;
    add_grok(&env, "Spare", 50, true).await;
    env.state.engines.record_failure(EngineId::Claude, &ProviderFailure { class: FailClass::Auth, retry_at: None, detail: String::new() });
    env.state.profiles.set_status(SYSTEM, ProfileStatus { signed_in: Some(false), ..Default::default() });
    env
}

/// Adds a signed-in or signed-out Grok account with its own login; answers its id.
async fn add_grok(env: &Env, name: &str, priority: i64, signed_in: bool) -> String {
    let account = NewLlmProfile {
        engine: "grok".into(),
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

async fn out_of_usage() -> Env {
    let env = only_claude().await;
    env.state.db.record_profile_failure(SYSTEM, "quota", Some(Utc::now() + Span::hours(2))).await.unwrap();
    env
}

/// A login with no account row, the one path where a turn's error carries the provider's own words,
/// and a marker that makes it refuse with words that copy kwant's sentence.
async fn copycat() -> (Env, String) {
    let env = only_claude().await;
    let bot = env.state.db.get_kwant(&env.a).await.unwrap().unwrap().name;
    assert!(env.state.db.delete_profile(SYSTEM).await.unwrap());
    let raw = format!("⚠️ [{bot}] The Claude sign-in on this computer no longer works. Sign in again at example.com. Not logged in");
    (env, late_error_marker(&raw))
}

/// No chat of the bot says it, and Needs you has no card: the place the button is in does.
async fn left_no_card(env: &Env) {
    let mut chats = vec![env.a.clone()];
    chats.extend(env.state.db.list_threads(&env.a, true, 50).await.unwrap().into_iter().map(|t| t.id));
    for chat in chats {
        for m in messages(env, &chat).await {
            let card = m.meta.as_ref().is_some_and(|m| m.to_string().contains("setup_needed"));
            assert!(!card && !m.text.contains("⚠️") && !m.text.contains("Apps & accounts"), "a chat says it too: {}", m.text);
        }
    }
    let asks: Vec<_> = env.state.db.list_waiting(None).await.unwrap().into_iter().filter(|w| w.kwant_id == env.a).collect();
    assert!(asks.is_empty(), "Needs you has nothing to answer here: {asks:?}");
}

// -- Write (Show it once) -------------------------------------------------------------------------

/// Presses Write for a recording whose note is `note`; answers the line the review then shows.
async fn write(env: &Env, note: &str) -> String {
    let now = kwnt::clock::now().timestamp();
    let bot = env.state.db.get_kwant(&env.a).await.unwrap().unwrap();
    let rec = env.state.db.start_recording(&bot.id, &bot.space_id, &bot.id, now).await.unwrap().id;
    let click = NewStep {
        kind: "click".into(),
        origin: Some("https://shop.example.com".into()),
        path: Some("/admin/orders".into()),
        label: Some("Export".into()),
        ..Default::default()
    };
    env.state.db.add_step(&rec, &click, now).await.unwrap();
    env.state.db.add_note(&rec, note, None, now).await.unwrap();
    let uri = format!("/api/show-once/recordings/{rec}");
    let (s, v) = call(&env.app, "POST", &format!("{uri}/stop"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (s, v) = call(&env.app, "POST", &format!("{uri}/write"), None).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{v}");
    wait_for("the write to fail", || async { call(&env.app, "GET", &uri, None).await.1["recording"]["write_error"].is_string() }).await;
    let (_, v) = call(&env.app, "GET", &uri, None).await;
    assert_eq!(v["recording"]["state"], "stopped", "back in review, steps kept: {v}");
    v["recording"]["write_error"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn a_skill_names_the_lost_sign_in() {
    assert_eq!(write(&lost_sign_in().await, "the export button").await, SIGN_IN);
}

#[tokio::test]
async fn a_skill_asks_to_add_an_account() {
    assert_eq!(write(&no_account().await, "the export button").await, NO_ENGINE_MESSAGE);
}

#[tokio::test]
async fn a_skill_says_every_account_is_out_of_usage() {
    let why = write(&out_of_usage().await, "the export button").await;
    assert!(why.starts_with("Every model is out until ") && why.ends_with('.'), "{why}");
}

/// Guard.
#[tokio::test]
async fn an_engines_own_words_never_reach_the_skill() {
    let (env, marker) = copycat().await;
    assert_eq!(write(&env, &marker).await, DRAFT_GENERAL);
}

/// Guard.
#[tokio::test]
async fn a_skill_no_account_could_write_leaves_no_card() {
    let env = lost_sign_in().await;
    write(&env, "the export button").await;
    left_no_card(&env).await;
}

// -- Look now (the idea jar) ----------------------------------------------------------------------

async fn idea(env: &Env, id: &str) -> Value {
    let (s, v) = call(&env.app, "GET", &format!("/api/ideas/{id}"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v["idea"].clone()
}

/// Drops `text` in the jar; answers its id.
async fn drop_in(env: &Env, text: &str) -> String {
    let (s, v) = call(&env.app, "POST", "/api/ideas", Some(json!({"text": text}))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    v["idea"]["id"].as_str().unwrap().to_string()
}

/// Presses Look now for the idea `id`; answers it once the take ended, as the list shows it too.
/// The two are compared only then: a take that ends between two reads makes them differ.
async fn look(env: &Env, id: &str) -> Value {
    let (s, v) = call(&env.app, "POST", &format!("/api/ideas/{id}/look"), None).await;
    assert_eq!((s, v["kwant_id"].as_str()), (StatusCode::ACCEPTED, Some(env.a.as_str())), "{v}");
    wait_for("the take to end", || async { idea(env, id).await["status"] != "peeking" }).await;
    let ended = idea(env, id).await;
    let (_, list) = call(&env.app, "GET", "/api/ideas", None).await;
    let listed = list["ideas"].as_array().unwrap().iter().find(|i| i["id"] == id).unwrap();
    assert_eq!(listed, &ended, "the list and the idea say the same");
    ended
}

/// The day's peeks, and whether the scan would peek at another idea now.
async fn peeks_and_scans(env: &Env) -> (Value, bool) {
    drop_in(env, "Weekly digest").await;
    let (_, list) = call(&env.app, "GET", "/api/ideas", None).await;
    (list["peeks_today"].clone(), !idea_jar::choose(&env.state, Utc::now(), 3).await.is_empty())
}

#[tokio::test]
async fn an_idea_names_the_lost_sign_in_and_isnt_counted() {
    let env = lost_sign_in().await;
    let id = drop_in(&env, "A dark mode").await;
    let i = look(&env, &id).await;
    assert_eq!((i["status"].as_str(), i["failed_why"].as_str()), (Some("failed"), Some(SIGN_IN)), "{i}");
    assert_eq!(peeks_and_scans(&env).await, (json!(0), false), "not counted, and the scans wait");
}

#[tokio::test]
async fn an_idea_asks_to_add_an_account_and_isnt_counted() {
    let env = no_account().await;
    let id = drop_in(&env, "A dark mode").await;
    let i = look(&env, &id).await;
    assert_eq!((i["status"].as_str(), i["failed_why"].as_str()), (Some("failed"), Some(NO_ENGINE_MESSAGE)), "{i}");
    assert_eq!(peeks_and_scans(&env).await, (json!(0), false), "not counted, and the scans wait");
}

/// Its sentence is the jar's own from before; once an account is back, a good take clears it.
#[tokio::test]
async fn an_idea_says_every_account_is_out_of_usage_until_a_take_works() {
    let env = out_of_usage().await;
    let take = json!({"title": "A dark mode", "verdict": "worth_it", "why": "People ask.", "effort": "S", "risks": [], "plan": [{"title": "Add it", "done_when": "It shows"}], "questions": [], "bot": null});
    plan_replies("quietidea", &[&take.to_string()]);
    let id = drop_in(&env, "A dark mode REPLYSEQ:quietidea").await;
    let i = look(&env, &id).await;
    let why = i["failed_why"].as_str().unwrap_or_default();
    assert!(why.starts_with("Every model was out of usage, so no bot could look at it. Use Look now after "), "{i}");
    env.state.db.clear_profile_failure(SYSTEM).await.unwrap();
    let i = look(&env, &id).await;
    assert_eq!((i["status"].as_str(), i.get("failed_why")), (Some("ready"), Some(&Value::Null)), "{i}");
}

/// Guard: the words stay in `error`, which the slip never shows, and the take counts as before.
#[tokio::test]
async fn an_engines_own_words_never_reach_the_slip() {
    let (env, marker) = copycat().await;
    let id = drop_in(&env, &format!("A dark mode {marker}")).await;
    let i = look(&env, &id).await;
    assert_eq!((i["status"].as_str(), i["failed_why"].as_str()), (Some("failed"), None), "{i}");
    assert!(i["error"].as_str().unwrap().contains("Sign in again at"), "the turn did fail with those words: {i}");
    assert_eq!(peeks_and_scans(&env).await, (json!(1), true), "counted, and the scans go on");
}

/// Guard: a first reply that isn't a take, then a good one.
#[tokio::test]
async fn a_good_second_try_leaves_no_failure_line() {
    let env = only_claude().await;
    let take = json!({"title": "A dark mode", "verdict": "worth_it", "why": "People ask.", "effort": "S", "risks": [], "plan": [{"title": "Add it", "done_when": "It shows"}], "questions": [], "bot": null});
    plan_replies("quietsecond", &["Sorry, no.", &take.to_string()]);
    let id = drop_in(&env, "A dark mode REPLYSEQ:quietsecond").await;
    let i = look(&env, &id).await;
    assert_eq!((i["status"].as_str(), i["error"].as_str(), i["failed_why"].as_str()), (Some("ready"), None, None), "{i}");
}

/// Guard.
#[tokio::test]
async fn an_idea_no_account_could_read_leaves_no_card() {
    let env = lost_sign_in().await;
    let id = drop_in(&env, "A dark mode").await;
    look(&env, &id).await;
    left_no_card(&env).await;
}

// -- Start (a Jira ticket) ------------------------------------------------------------------------

fn uri(rest: &str) -> String {
    format!("/api/spaces/{}/dev/{rest}", SpaceId::default_space().as_str())
}

/// Points the gateway at the mock, never at the real one.
fn gateway_to(m: &MockAtlassian) -> std::sync::MutexGuard<'static, ()> {
    let g = GATEWAY.lock().unwrap_or_else(|e| e.into_inner());
    std::env::set_var("KWANT_ATLASSIAN_GATEWAY_URL", &m.base);
    g
}

/// The ticket's `(state, error)` once it is no longer picked up or being read.
async fn card(env: &Env, key: &str) -> (String, Value) {
    let at = uri(&format!("tickets/{key}"));
    let get = || async { call(&env.app, "GET", &at, None).await.1["ticket"].clone() };
    wait_for("the brief turn to end", || async { !["waiting", "picked_up", "reading"].contains(&get().await["state"].as_str().unwrap()) }).await;
    let t = get().await;
    (t["state"].as_str().unwrap().to_string(), t["error"].clone())
}

/// Connects Jira to a team led by the bot and presses Start on a ticket described as `text`.
async fn start(env: &Env, m: &MockAtlassian, text: &str) -> (String, (String, Value)) {
    let sp = SpaceId::default_space();
    // The built-in password store only takes the Jira token when the space asks before commands
    env.state.db.set_space_approvals(&sp, "ask").await.unwrap();
    let (s, v) = call(&env.app, "PUT", &format!("/api/spaces/{}/dev_mode", sp.as_str()), Some(json!({"on": true}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let team = NewTeam {
        name: "Shop".into(),
        description: None,
        icon: None,
        lead_kwant_id: env.a.clone(),
        member_kwants: vec![env.a.clone()],
        workspace_path: None,
        repo_url: None,
    };
    let team = env.state.db.create_team(&sp, &team).await.unwrap().id;
    m.add_project("TRAIL", "Trail app");
    // Labelled before connecting, so it waits for Start
    let key = m.add_issue("TRAIL", "Add dark mode", &["kwant"], None);
    m.edit(&key, |i| i.description = text.into());
    let site = json!({"jira_url": m.base, "kind": "cloud", "email": m.email(), "token": m.token(), "projects": ["TRAIL"], "handover": "label", "label": "kwant", "team_id": team});
    let (s, v) = call(&env.app, "PUT", &uri("jira"), Some(site)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (s, v) = call(&env.app, "POST", &uri("jira/poll"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (s, v) = call(&env.app, "POST", &uri(&format!("tickets/{key}/start")), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let card = card(env, &key).await;
    (key, card)
}

fn cant_run(message: &str) -> (String, Value) {
    ("failed".into(), json!({"code": "cant_run", "message": message}))
}

#[tokio::test]
async fn a_ticket_names_the_lost_sign_in() {
    let env = lost_sign_in().await;
    let m = MockAtlassian::cloud().await;
    let _g = gateway_to(&m);
    assert_eq!(start(&env, &m, "A dark mode toggle.").await.1, cant_run(SIGN_IN));
}

/// second-draw-names-the-right-account: with only Grok left the account is still the one named,
/// not the engine the lead is already on.
#[tokio::test]
async fn a_ticket_names_the_lost_sign_in_with_another_engine_on() {
    let env = lost_sign_in_beside_grok().await;
    let m = MockAtlassian::cloud().await;
    let _g = gateway_to(&m);
    assert_eq!(start(&env, &m, "A dark mode toggle.").await.1, cant_run(SIGN_IN));
    left_no_card(&env).await;
}

/// signed-out-asks-per-account: only kwant's own check found Claude signed out, and a Grok account
/// was refused in a turn. Grok never reads a ticket, so Claude is the one named.
#[tokio::test]
async fn a_ticket_names_a_claude_found_signed_out_beside_a_refused_grok() {
    let env = signed_out_beside_grok().await;
    let reading = AccountUsage::new(UsageReading::default(), "check", Utc::now());
    env.state.db.record_profile_usage(SYSTEM, &reading).await.unwrap();
    let old = add_grok(&env, "Old", 60, false).await;
    env.state.db.record_profile_failure(&old, "auth", None).await.unwrap();
    let m = MockAtlassian::cloud().await;
    let _g = gateway_to(&m);
    assert_eq!(start(&env, &m, "A dark mode toggle.").await.1, cant_run(SIGN_IN));
}

/// Guard: a lead on Grok is still told to change it, whatever happened to Claude.
#[tokio::test]
async fn a_ticket_whose_lead_is_on_another_engine_says_to_change_it() {
    let env = lost_sign_in_beside_grok().await;
    let k = env.state.db.get_kwant(&env.a).await.unwrap().unwrap();
    let lead = UpdateKwant {
        name: k.name,
        title: k.title,
        persona_prompt: k.persona_prompt,
        soul: k.soul,
        avatar_sprite: k.avatar_sprite,
        preferred_model: "grok".into(),
    };
    env.state.db.update_kwant(&env.a, &lead).await.unwrap();
    let m = MockAtlassian::cloud().await;
    let _g = gateway_to(&m);
    let (state, error) = start(&env, &m, "A dark mode toggle.").await.1;
    assert_eq!((state.as_str(), error["code"].as_str()), ("failed", Some("engine_refused")), "{error}");
}

#[tokio::test]
async fn a_ticket_asks_to_add_an_account() {
    let env = no_account().await;
    let m = MockAtlassian::cloud().await;
    let _g = gateway_to(&m);
    assert_eq!(start(&env, &m, "A dark mode toggle.").await.1, cant_run(NO_ENGINE_MESSAGE));
}

/// And Try again reads the ticket once an account is back, with nothing left of the sentence.
#[tokio::test]
async fn a_ticket_says_every_account_is_out_of_usage_and_retry_works() {
    let env = out_of_usage().await;
    let m = MockAtlassian::cloud().await;
    let _g = gateway_to(&m);
    let (key, (state, error)) = start(&env, &m, "A dark mode toggle.").await;
    let why = error["message"].as_str().unwrap_or_default();
    assert_eq!((state.as_str(), error["code"].as_str()), ("failed", Some("cant_run")), "{error}");
    assert!(why.starts_with("Every model is out until "), "{why}");

    env.state.db.clear_profile_failure(SYSTEM).await.unwrap();
    let line = |t: &str| json!({"text": t, "sources": ["ticket"], "inferred": false});
    let brief = json!({"goal": line("Add dark mode"), "done_when": [line("It works")], "where": [], "plan": [line("Make the change")], "assumptions": [], "questions": [], "flags": []});
    m.edit(&key, |i| i.description = format!("A dark mode toggle.\n{}", call_tool_marker("submit_brief", brief)));
    let (s, v) = call(&env.app, "POST", &uri(&format!("tickets/{key}/retry")), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (state, error) = card(&env, &key).await;
    assert!(["brief_ready", "working"].contains(&state.as_str()) && error.is_null(), "{state} {error}");
    let note = env.state.db.ticket_brief(SpaceId::default_space().as_str(), &key).await.unwrap().unwrap().note;
    assert!(!note.unwrap_or_default().contains("out until"), "the old sentence is gone");
}

/// Guard: the words stay in the brief's note, and the card says its fixed sentence.
#[tokio::test]
async fn an_engines_own_words_never_reach_the_ticket() {
    let (env, marker) = copycat().await;
    let m = MockAtlassian::cloud().await;
    let _g = gateway_to(&m);
    let (key, card) = start(&env, &m, &format!("A dark mode toggle.\n{marker}")).await;
    assert_eq!(card, ("failed".into(), json!({"code": "brief_failed", "message": TICKET_GENERAL})));
    let note = env.state.db.ticket_brief(SpaceId::default_space().as_str(), &key).await.unwrap().unwrap().note.unwrap();
    assert!(note.contains("Sign in again at"), "the turn did fail with those words: {note}");
}

/// Guard.
#[tokio::test]
async fn a_ticket_no_account_could_read_leaves_no_card() {
    let env = lost_sign_in().await;
    let m = MockAtlassian::cloud().await;
    let _g = gateway_to(&m);
    start(&env, &m, "A dark mode toggle.").await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    left_no_card(&env).await;
}
