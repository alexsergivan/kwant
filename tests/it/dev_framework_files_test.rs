//! df7b framework-files-pr over HTTP: a team on BMad Method whose linked repo (on a connected
//! GitHub) has no `_bmad/` gets a `framework_files` entry on the Dev mode reply. "Add the files"
//! starts exactly one turn of the team's lead in a new chat, with the fixed prompt; a second add
//! while that chat is open is a 409. Under today's spending stop the chat is made and waits with no
//! turn until the stop lifts. "Not now" is idempotent. A bot's token or a turn's token gets a 403
//! and changes nothing.
//!
//! The team folders are throwaway `git init`s; the lead runs on the fake claude CLI, so nothing
//! here touches the network or a real repo.

use crate::common;

use chrono::Utc;
use common::*;
use kwnt::db::{
    dev_framework_files::{FILES_TURN_SPEND_HELD, FILES_TURN_STARTED, FILES_TURN_STOPPED},
    models::{Kwant, NewTeam},
    spaces::SpaceId,
    zombie::SourceRow,
};
use kwnt::server::{
    continuity::{SelfScope, TurnOrigin},
    dev::framework_files,
    mcp_runtime, spend_stop,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const FILES: [&str; 3] = ["_bmad/config.toml", "_bmad/custom/.gitignore", "_bmad/render/.gitignore"];

fn space() -> SpaceId {
    SpaceId::default_space()
}

fn space_uri(tail: &str) -> String {
    format!("/api/spaces/{}/{tail}", space().as_str())
}

fn git(dir: &Path, args: &[&str]) {
    let out = std::process::Command::new("git").arg("-C").arg(dir).args(args).env("GIT_CONFIG_NOSYSTEM", "1").output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

/// A git folder `name` under the test's temp dir.
fn folder(env: &Env, name: &str, remote: Option<&str>) -> PathBuf {
    let d = env.tmp.path().join("teams").join(name);
    std::fs::create_dir_all(&d).unwrap();
    git(&d, &["init", "-q", "-b", "main"]);
    if let Some(r) = remote {
        git(&d, &["remote", "add", "origin", r]);
    }
    d
}

/// A team led by `env.a`, on `framework` when given.
async fn team(env: &Env, name: &str, dir: &Path, repo_url: Option<&str>, framework: Option<&str>) -> String {
    let t = NewTeam {
        name: name.into(),
        description: None,
        icon: None,
        lead_kwant_id: env.a.clone(),
        member_kwants: vec![env.a.clone()],
        workspace_path: Some(dir.to_string_lossy().to_string()),
        repo_url: repo_url.map(str::to_string),
    };
    let id = env.state.db.create_team(&space(), &t).await.unwrap().id;
    if let Some(f) = framework {
        env.state.db.set_team_framework(&id, Some(f), None).await.unwrap();
    }
    id
}

/// A team on BMad Method with the linked repo `acme/<name>` and a checkout of it.
async fn linked(env: &Env, name: &str) -> (String, PathBuf) {
    let url = format!("https://github.com/acme/{name}");
    let dir = folder(env, name, Some(&format!("{url}.git")));
    (team(env, &format!("Team {name}"), &dir, Some(&url), Some("bmad")).await, dir)
}

/// The GitHub connection of Loose ends (github.com), so a pull request can be opened.
async fn connect_github(env: &Env) {
    env.state
        .db
        .zombie_put_source(&SourceRow {
            id: "gh1".into(),
            kind: "github".into(),
            label: "GitHub".into(),
            config: json!({"api_base": "https://api.github.com"}).to_string(),
            enabled: true,
            last_scan_at: None,
            last_status: None,
            last_error: None,
            created_at: Utc::now(),
        })
        .await
        .unwrap();
}

async fn entries(env: &Env) -> Vec<Value> {
    let (s, v) = call(&env.app, "GET", &space_uri("dev_mode"), None).await;
    assert_eq!(s.as_u16(), 200, "{v}");
    v["framework_files"].as_array().cloned().unwrap_or_else(|| panic!("no framework_files: {v}"))
}

fn entry<'a>(all: &'a [Value], repo: &str) -> Option<&'a Value> {
    all.iter().find(|e| e["repo"] == repo)
}

async fn add(env: &Env, team_id: &str) -> (u16, Value) {
    let (s, v) = call(&env.app, "POST", &space_uri("dev/framework-files/add"), Some(json!({"team_id": team_id, "framework_id": "bmad"}))).await;
    (s.as_u16(), v)
}

/// The add-files chats of `env.a` for `repo`.
async fn chats(env: &Env, repo: &str) -> Vec<kwnt::db::threads::Thread> {
    let title = format!("Add BMad Method files: {repo}");
    env.state.db.list_threads(&env.a, true, 200).await.unwrap().into_iter().filter(|t| t.title == title).collect()
}

async fn rows_for(env: &Env, thread_id: &str) -> Vec<String> {
    env.state.db.framework_files_chats(space().as_str()).await.unwrap().into_iter().filter(|r| r.thread_id == thread_id).map(|r| r.turn).collect()
}

fn meta(m: &kwnt::db::models::Message) -> Value {
    m.meta.as_deref().and_then(|s| serde_json::from_str(s).ok()).unwrap_or(Value::Null)
}

/// The prompts the fake CLI got for the add-files turn on `repo`.
fn prompts_for(repo: &str) -> Vec<String> {
    invocations_with(&format!("repo: {repo}\n")).into_iter().filter(|p| p.contains("Add BMad Method's own files to this team's repo")).collect()
}

/// A bot's own token (no turn) and a live turn's token, for `env.a`.
async fn bot_tokens(env: &Env) -> Vec<String> {
    let bot: Kwant = env.state.db.get_kwant(&env.a).await.unwrap().unwrap();
    let dir = tempfile::tempdir().unwrap().keep();
    let plain = SelfScope { kwant_id: bot.id.clone(), kwant_name: bot.name.clone(), ..Default::default() };
    let (_, bot_token) = mcp_runtime::prepare_turn_with_self(&env.state, &bot, None, Some(dir.clone()), Some(plain)).await.unwrap();
    let turn = format!("turn-{}", bot.id);
    let scope = SelfScope {
        kwant_id: bot.id.clone(),
        kwant_name: bot.name.clone(),
        origin: Some(TurnOrigin { direct_kwant_id: Some(bot.id.clone()), ..Default::default() }),
        cancel: Some(tokio_util::sync::CancellationToken::new()),
        turn_id: Some(turn.clone()),
        sandbox_target: Some(bot.id.clone()),
        ..Default::default()
    };
    let (_, turn_token) = mcp_runtime::prepare_turn_with_self(&env.state, &bot, Some(turn), Some(dir), Some(scope)).await.unwrap();
    vec![bot_token, turn_token]
}

async fn stop_spending(env: &Env) {
    let (s, v) = call(&env.app, "POST", "/api/settings", Some(json!({"daily_spend_stop_tokens": 1000}))).await;
    assert_eq!(s.as_u16(), 200, "{v}");
    spend_stop::book(&env.state, 1500, None).await;
    assert!(spend_stop::held(&env.state, space().as_str()).await.is_some());
}

async fn continue_today(env: &Env) {
    let (s, v) = call(&env.app, "POST", "/api/usage/today/continue", None).await;
    assert_eq!(s.as_u16(), 200, "{v}");
    assert!(spend_stop::held(&env.state, space().as_str()).await.is_none());
}

#[tokio::test]
async fn an_entry_only_for_a_linked_repo_on_a_connected_host_without_the_marker() {
    let env = setup().await;
    let (_web, web_dir) = linked(&env, "web").await;
    // A local-only folder on BMad Method, and a linked repo on kwant default
    let notes = folder(&env, "notes", None);
    team(&env, "Notes", &notes, None, Some("bmad")).await;
    let plain_dir = folder(&env, "plain", Some("https://github.com/acme/plain.git"));
    team(&env, "Plain", &plain_dir, Some("https://github.com/acme/plain"), None).await;

    // No GitHub connection yet: no pull request can be opened, so no entry
    assert!(entries(&env).await.is_empty());
    connect_github(&env).await;
    let all = entries(&env).await;
    assert_eq!(all.len(), 1, "{all:?}");
    let e = &all[0];
    assert_eq!(e["key"], "github.com/acme/web");
    assert_eq!(e["team"], "Team web");
    assert_eq!(e["framework_id"], "bmad");
    assert_eq!(e["framework_name"], "BMad Method");
    assert_eq!(e["marker"], "_bmad/");
    assert_eq!(e["files"], json!(FILES));
    assert_eq!(e["offered"], true);
    // The df7 offers stay as they were
    let (_, v) = call(&env.app, "GET", &space_uri("dev_mode"), None).await;
    assert!(v["framework_offers"].is_array(), "{v}");

    // Once the repo has `_bmad/`, no entry
    std::fs::create_dir(web_dir.join("_bmad")).unwrap();
    assert!(entries(&env).await.is_empty());
}

#[tokio::test]
async fn add_starts_exactly_one_chat_and_turn_and_a_second_add_is_already_started() {
    let env = setup().await;
    connect_github(&env).await;
    let (web, _) = linked(&env, "addweb").await;

    let (s, v) = add(&env, &web).await;
    assert_eq!(s, 200, "{v}");
    let thread_id = v["thread_id"].as_str().unwrap().to_string();
    assert_eq!(entry(v["framework_files"].as_array().unwrap(), "acme/addweb").unwrap()["offered"], false, "{v}");

    let made = chats(&env, "acme/addweb").await;
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].id, thread_id);
    assert_eq!(made[0].team_id.as_deref(), Some(web.as_str()));
    assert_eq!(rows_for(&env, &thread_id).await, [FILES_TURN_STARTED]);
    let note = messages(&env, &thread_id).await.into_iter().find(|m| meta(m)["kind"] == "framework_files").expect("the chat's first line");
    assert!(note.text.contains("`kwant/add-bmad-files`") && note.text.contains("Merging it is your choice"), "{}", note.text);

    // The lead's one turn gets the fixed prompt: the pack's files and nothing else
    wait_for("the lead's add-files turn", || async { prompts_for("acme/addweb").len() == 1 }).await;
    let p = &prompts_for("acme/addweb")[0];
    for f in FILES {
        assert!(p.contains(&format!("`{f}`")), "{f} in {p}");
    }
    assert!(p.contains("Add BMad Method files (v7.1.0)") && p.contains("Never merge the pull request"), "{p}");

    // A second add while the chat is open: 409, no second chat or turn
    let (s, v) = add(&env, &web).await;
    assert_eq!((s, v["code"].as_str()), (409, Some("already_started")), "{v}");
    assert_eq!(chats(&env, "acme/addweb").await.len(), 1);
    assert_eq!(env.state.db.framework_files_chats(space().as_str()).await.unwrap().len(), 1);
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(prompts_for("acme/addweb").len(), 1);

    // Archived, the chat no longer blocks: offered again, and an add starts a new one
    env.state.db.update_thread(&thread_id, None, Some(true)).await.unwrap();
    assert_eq!(entry(&entries(&env).await, "acme/addweb").unwrap()["offered"], true);
    let (s, v) = add(&env, &web).await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(chats(&env, "acme/addweb").await.len(), 2);
}

#[tokio::test]
async fn add_refuses_with_plain_codes_and_changes_nothing() {
    let env = setup().await;
    connect_github(&env).await;
    let (web, web_dir) = linked(&env, "codes").await;
    let notes = folder(&env, "codes-notes", None);
    let local = team(&env, "Codes notes", &notes, None, Some("bmad")).await;
    let plain_dir = folder(&env, "codes-plain", Some("https://github.com/acme/codes-plain.git"));
    let plain = team(&env, "Codes plain", &plain_dir, Some("https://github.com/acme/codes-plain"), None).await;

    for (body, status, code) in [
        (json!({"team_id": web, "framework_id": "nope"}), 400, "bad_request"),
        (json!({"team_id": web}), 400, "bad_request"),
        (json!({"team_id": web, "framework_id": "bmad", "extra": 1}), 400, "bad_request"),
        (json!({"team_id": "no-such-team", "framework_id": "bmad"}), 404, "not_found"),
        // Plain is on kwant default, Web isn't on kwant default, and kwant default has no files.
        // (Only kwant default and BMad Method are available on every base this test runs on.)
        (json!({"team_id": plain, "framework_id": "bmad"}), 409, "no_files"),
        (json!({"team_id": web, "framework_id": "kwant"}), 409, "no_files"),
        (json!({"team_id": plain, "framework_id": "kwant"}), 409, "no_files"),
        // A local-only folder
        (json!({"team_id": local, "framework_id": "bmad"}), 409, "not_linked"),
    ] {
        let (s, v) = call(&env.app, "POST", &space_uri("dev/framework-files/add"), Some(body.clone())).await;
        assert_eq!((s.as_u16(), v["code"].as_str()), (status, Some(code)), "{body}: {v}");
    }
    std::fs::create_dir(web_dir.join("_bmad")).unwrap();
    let (s, v) = add(&env, &web).await;
    assert_eq!((s, v["code"].as_str()), (409, Some("marker_present")), "{v}");
    assert!(env.state.db.framework_files_chats(space().as_str()).await.unwrap().is_empty());
    assert!(chats(&env, "acme/codes").await.is_empty());
}

#[tokio::test]
async fn bot_and_turn_tokens_get_403_and_change_nothing() {
    let env = setup().await;
    connect_github(&env).await;
    let (web, _) = linked(&env, "tokens").await;
    for token in bot_tokens(&env).await {
        let auth = format!("Bearer {token}");
        let (s, v) = call_with(&env.app, "POST", &space_uri("dev/framework-files/add"), Some(json!({"team_id": web, "framework_id": "bmad"})), &[("authorization", &auth)]).await;
        assert_eq!(s.as_u16(), 403, "{v}");
        let (s, v) = call_with(&env.app, "POST", &space_uri("dev/framework-files/dismiss"), Some(json!({"repo": "github.com/acme/tokens", "framework_id": "bmad"})), &[("authorization", &auth)]).await;
        assert_eq!(s.as_u16(), 403, "{v}");
    }
    assert!(env.state.db.framework_files_chats(space().as_str()).await.unwrap().is_empty());
    assert!(chats(&env, "acme/tokens").await.is_empty());
    assert!(env.state.db.dismissed_framework_offers(space().as_str()).await.unwrap().is_empty());
    assert_eq!(entry(&entries(&env).await, "acme/tokens").unwrap()["offered"], true);
}

#[tokio::test]
async fn dismiss_is_idempotent_and_only_for_files() {
    let env = setup().await;
    connect_github(&env).await;
    linked(&env, "notnow").await;
    let body = json!({"repo": "github.com/acme/notnow", "framework_id": "bmad"});
    for _ in 0..2 {
        let (s, v) = call(&env.app, "POST", &space_uri("dev/framework-files/dismiss"), Some(body.clone())).await;
        assert_eq!(s.as_u16(), 200, "{v}");
        assert_eq!(v["dismissed"], json!({"key": "github.com/acme/notnow", "framework_id": "bmad"}));
        assert_eq!(entry(v["framework_files"].as_array().unwrap(), "acme/notnow").unwrap()["offered"], false);
    }
    let stored = env.state.db.dismissed_framework_offers(space().as_str()).await.unwrap();
    assert_eq!(stored, [("github.com/acme/notnow".to_string(), "files:bmad".to_string())]);
    assert_eq!(entry(&entries(&env).await, "acme/notnow").unwrap()["offered"], false);
    // By its repo name too; an unknown repo or a bad body is refused
    let (s, _) = call(&env.app, "POST", &space_uri("dev/framework-files/dismiss"), Some(json!({"repo": "acme/notnow", "framework_id": "bmad"}))).await;
    assert_eq!(s.as_u16(), 200);
    let (s, v) = call(&env.app, "POST", &space_uri("dev/framework-files/dismiss"), Some(json!({"repo": "github.com/acme/else", "framework_id": "bmad"}))).await;
    assert_eq!((s.as_u16(), v["code"].as_str()), (404, Some("not_found")), "{v}");
    let (s, v) = call(&env.app, "POST", &space_uri("dev/framework-files/dismiss"), Some(json!({"repo": "acme/notnow"}))).await;
    assert_eq!((s.as_u16(), v["code"].as_str()), (400, Some("bad_request")), "{v}");
    assert_eq!(env.state.db.dismissed_framework_offers(space().as_str()).await.unwrap().len(), 1);
}

#[tokio::test]
async fn under_the_spending_stop_the_chat_waits_with_no_turn_until_it_lifts() {
    let env = setup().await;
    connect_github(&env).await;
    let (web, _) = linked(&env, "held").await;
    stop_spending(&env).await;

    let (s, v) = add(&env, &web).await;
    assert_eq!(s, 200, "{v}");
    let thread_id = v["thread_id"].as_str().unwrap().to_string();
    assert_eq!(rows_for(&env, &thread_id).await, [FILES_TURN_SPEND_HELD]);
    let note = messages(&env, &thread_id).await.into_iter().find(|m| meta(m)["kind"] == "framework_files").unwrap();
    assert!(note.text.contains("Today's spending stop holds new turns"), "{}", note.text);
    assert!(!env.state.turns.has_job(&thread_id));
    // Still held: the poller's resume starts nothing
    framework_files::resume_held(&env.state).await;
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(prompts_for("acme/held").is_empty());
    assert_eq!(rows_for(&env, &thread_id).await, [FILES_TURN_SPEND_HELD]);
    // A second add while it waits is still one chat
    let (s, v) = add(&env, &web).await;
    assert_eq!((s, v["code"].as_str()), (409, Some("already_started")), "{v}");

    // The stop lifts: the next resume starts exactly one turn
    continue_today(&env).await;
    framework_files::resume_held(&env.state).await;
    framework_files::resume_held(&env.state).await;
    assert_eq!(rows_for(&env, &thread_id).await, [FILES_TURN_STARTED]);
    wait_for("the held add-files turn", || async { prompts_for("acme/held").len() == 1 }).await;
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(prompts_for("acme/held").len(), 1);
}

#[tokio::test]
async fn a_held_chat_archived_before_the_stop_lifts_never_starts() {
    let env = setup().await;
    connect_github(&env).await;
    let (web, _) = linked(&env, "archived").await;
    stop_spending(&env).await;
    let (s, v) = add(&env, &web).await;
    assert_eq!(s, 200, "{v}");
    let thread_id = v["thread_id"].as_str().unwrap().to_string();
    env.state.db.update_thread(&thread_id, None, Some(true)).await.unwrap();
    continue_today(&env).await;
    framework_files::resume_held(&env.state).await;
    assert_eq!(rows_for(&env, &thread_id).await, [FILES_TURN_STOPPED]);
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(prompts_for("acme/archived").is_empty());
}
