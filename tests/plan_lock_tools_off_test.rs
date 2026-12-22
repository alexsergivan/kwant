//! #1880 F1 (Rigel's QA of #2324): with the bots' own tools off (`agent_tools` "off") and a bot
//! with no apps, a turn has no permission session. Its plan lock was dropped before the driver
//! read it, so a locked Codex or grok turn started as if the plan were approved (codex
//! `--sandbox workspace-write`, grok `--allow Edit(<folder>/**)`). The turn now keeps the lock.
//!
//! Fake `codex` and `grok` CLIs on PATH record how kwant launches a turn (NUL-separated argv in
//! `$KWNT_TEST_ARGV/<cli>-<ns>`) and answer at once; no model runs. Its own test binary: it changes
//! PATH and `GROK_HOME`.
#![cfg(unix)]

#[path = "common/exe.rs"]
mod exe;

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::Database,
    router::LayaRouter,
    server::{create_router, AppState},
    teams::templates,
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;
use tower::ServiceExt;

const FAKE_CODEX: &str = r#"#!/bin/sh
case "$1 $2" in
  "--version "*) echo "codex-cli 0.162.1"; exit 0 ;;
  "login status") echo "Logged in using ChatGPT"; exit 0 ;;
  "debug models") echo '{"models":[{"slug":"gpt-6.1-sol","display_name":"GPT-6.1 Sol","visibility":"list","priority":1}]}'; exit 0 ;;
  "mcp list") echo '[]'; exit 0 ;;
esac
printf '%s\0' "$@" > "$KWNT_TEST_ARGV/codex-$(date +%s%N)"
out=""
prev=""
for a in "$@"; do
  if [ "$prev" = "-o" ]; then out="$a"; fi
  prev="$a"
done
[ -n "$out" ] && printf 'The plan is in this reply.\nDone: plan posted.' > "$out"
exit 0
"#;

const FAKE_GROK: &str = r#"#!/bin/sh
case "$1" in
  --version) echo "grok 1.0.62"; exit 0 ;;
  models) printf 'Default model: grok-4.6\n\nAvailable models:\n  * grok-4.6 (default)\n'; exit 0 ;;
  mcp) echo '[]'; exit 0 ;;
esac
printf '%s\0' "$@" > "$KWNT_TEST_ARGV/grok-$(date +%s%N)"
echo '{"type":"available_commands","tools":[]}'
echo '{"type":"text","data":"The plan is in this reply.\nDone: plan posted."}'
exit 0
"#;

struct Dirs {
    argv: PathBuf,
}

fn dirs() -> &'static Dirs {
    static DIRS: OnceLock<Dirs> = OnceLock::new();
    DIRS.get_or_init(|| {
        let root = tempfile::tempdir().unwrap().keep();
        let (bin, argv, grok_home) = (root.join("bin"), root.join("argv"), root.join("grok-home"));
        for d in [&bin, &argv, &grok_home] {
            std::fs::create_dir_all(d).unwrap();
        }
        exe::write_executable(bin.join("codex"), FAKE_CODEX);
        exe::write_executable(bin.join("grok"), FAKE_GROK);
        // grok copies the model settings and login from the user's grok home
        std::fs::write(grok_home.join("config.toml"), "[models]\ndefault = \"mock\"\n\n[model.mock]\nmodel = \"m\"\nbase_url = \"http://127.0.0.1:1/v1\"\n").unwrap();
        std::fs::write(grok_home.join("auth.json"), r#"{"xai::api_key":{"key":"xai-FAKE","auth_mode":"api_key"}}"#).unwrap();
        std::env::set_var("GROK_HOME", &grok_home);
        std::env::remove_var("GROK_AUTH_PATH");
        std::env::set_var("KWNT_TEST_ARGV", &argv);
        std::env::set_var("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()));
        Dirs { argv }
    })
}

/// The argv of every turn kwant launched with `cli` (`codex`, `grok`), oldest first.
fn launches(cli: &str) -> Vec<Vec<String>> {
    let mut found: Vec<(u128, Vec<String>)> = std::fs::read_dir(&dirs().argv)
        .unwrap()
        .filter_map(|e| {
            let e = e.ok()?;
            let ns = e.file_name().into_string().ok()?.strip_prefix(&format!("{cli}-"))?.parse().ok()?;
            let raw = std::fs::read(e.path()).ok()?;
            let mut args: Vec<String> = raw.split(|b| *b == 0).map(|a| String::from_utf8_lossy(a).into_owned()).collect();
            args.pop(); // after the last NUL
            Some((ns, args))
        })
        .collect();
    found.sort();
    found.into_iter().map(|(_, a)| a).collect()
}

async fn call(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let req = Request::builder().method(method).uri(uri).header("content-type", "application/json");
    let fut = app.clone().oneshot(req.body(body.map(|v| Body::from(v.to_string())).unwrap_or_else(Body::empty)).unwrap());
    let resp = tokio::time::timeout(Duration::from_secs(30), fut).await.unwrap_or_else(|_| panic!("{method} {uri} didn't answer")).unwrap();
    let s = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (s, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

struct Env {
    app: Router,
    state: AppState,
    tmp: tempfile::TempDir,
}

async fn setup() -> Env {
    dirs();
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let db = Database::init(&data).await.unwrap();
    db.set_setting("mission_board", "false").await.unwrap();
    db.set_setting("keep_going_turns", "0").await.unwrap();
    // The setup F1 needs: the bots' own tools off (Settings › All spaces), so a bot with no apps
    // gets no permission session
    db.set_setting("agent_tools", "off").await.unwrap();
    let config = Config {
        data_dir: data.clone(),
        laya_url: "http://127.0.0.1:9".into(),
        browser_cdp_url: Some("http://127.0.0.1:9".into()),
        ..Config::default()
    };
    let state = AppState::new(
        config.clone(),
        db,
        ToolRunner::new(data.join("workspace")),
        PermissionBroker::new(),
        LayaRouter::new(config.laya_url.clone()),
    );
    let env = Env { app: create_router(state.clone()), state, tmp };
    // The engine list is probed at start-up; make sure it has seen the fake CLIs
    let (s, v) = call(&env.app, "POST", "/api/engines/recheck", None).await;
    assert!(s.is_success(), "{s} {v}");
    env
}

/// A one-bot BMad team whose change stops before the build, working in its own folder, with a
/// `model` CLI bot (`codex`, `grok`) and no apps. Returns the team's chat and its folder.
async fn locked_team(env: &Env, name: &str, model: &str) -> (String, PathBuf) {
    let (s, v) = call(&env.app, "POST", "/api/kwants", Some(json!({"name": name, "title": "Tech Lead", "persona_prompt": "", "soul": "", "avatar_sprite": "default", "driver_type": "cli", "preferred_model": model}))).await;
    assert!(s.is_success(), "{s} {v}");
    let bot = v["id"].as_str().or(v["kwant"]["id"].as_str()).unwrap().to_string();
    env.state.db.set_kwant_approvals(&bot, "off").await.unwrap();
    let folder = env.tmp.path().join(format!("work-{name}"));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("orders.py"), "print('orders')\n").unwrap();
    let team = format!("tools-off-{}", name.to_lowercase());
    let (s, v) = call(&env.app, "POST", "/api/teams", Some(json!({"name": team, "lead_kwant_id": bot, "member_kwants": [bot], "workspace_path": folder}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let team_id = v["id"].as_str().or(v["team"]["id"].as_str()).expect("the team's id").to_string();
    let (_, channels) = call(&env.app, "GET", "/api/channels", None).await;
    let channel = channels.as_array().unwrap().iter().find(|c| c["name"] == format!("team-{team}").as_str()).unwrap()["id"].as_str().unwrap().to_string();
    env.state.db.set_team_instructions(&team_id, &templates::get("coding").expect("the coding template").instructions).await.unwrap();
    env.state.db.set_team_framework(&team_id, Some("bmad"), Some("before_build")).await.unwrap();
    let (s, v) = call(&env.app, "POST", "/api/chat/send", Some(json!({"channel_id": channel, "prompt": format!("@{name} add CSV export to the orders table"), "sender_id": "user"}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    (channel, folder.canonicalize().unwrap())
}

/// Every turn kwant launched with `cli` for the person's message, once it has launched one and the
/// chat's turns are over (a helper turn may launch it too; none may run unlocked).
async fn turns_launched(env: &Env, cli: &str) -> Vec<Vec<String>> {
    for _ in 0..300 {
        if !launches(cli).is_empty() && env.state.turns.active_turns().is_empty() {
            tokio::time::sleep(Duration::from_millis(500)).await;
            return launches(cli);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("timed out waiting for kwant to launch {cli}: {:?}", launches(cli));
}

fn has_pair(argv: &[String], flag: &str, value: &str) -> bool {
    argv.windows(2).any(|w| w[0] == flag && w[1] == value)
}

fn allow_rules(argv: &[String]) -> Vec<String> {
    argv.windows(2).filter(|w| w[0] == "--allow").map(|w| w[1].clone()).collect()
}

fn edit_rules_for(folder: &Path, place: &str) -> Vec<String> {
    let dir = folder.display().to_string().replace(')', "\\)");
    ["Edit", "Write"].iter().map(|t| format!("{t}({dir}/{place})")).collect()
}

/// Codex: read-only sandbox and the "[Plan lock]" note, never workspace-write.
#[tokio::test]
async fn own_tools_off_a_locked_codex_turn_runs_read_only() {
    let env = setup().await;
    locked_team(&env, "Codl", "codex").await;
    let turns = turns_launched(&env, "codex").await;
    for argv in &turns {
        assert!(!argv.iter().any(|a| a == "workspace-write"), "a codex turn may write the folder: {argv:?}");
    }
    let locked = turns.iter().find(|a| a.iter().any(|x| x.contains("[Plan lock]"))).unwrap_or_else(|| panic!("no plan-locked codex turn: {turns:?}"));
    assert!(locked.iter().any(|a| a == "exec"), "{locked:?}");
    assert!(has_pair(locked, "--sandbox", "read-only"), "a plan-locked codex turn: {locked:?}");
}

/// grok: edits only under BMad's planning path, never the whole folder.
#[tokio::test]
async fn own_tools_off_a_locked_grok_turn_edits_only_planning_paths() {
    let env = setup().await;
    let (_, folder) = locked_team(&env, "Grol", "grok").await;
    let turns = turns_launched(&env, "grok").await;
    for argv in &turns {
        let rules = allow_rules(argv);
        for rule in edit_rules_for(&folder, "**") {
            assert!(!rules.contains(&rule), "a grok turn may edit the whole folder: {rules:?}");
        }
    }
    let planning = edit_rules_for(&folder, "_bmad-output/**");
    let locked = turns.iter().find(|a| planning.iter().all(|r| allow_rules(a).contains(r))).unwrap_or_else(|| panic!("no plan-locked grok turn: {turns:?}"));
    assert!(locked.iter().any(|a| a == "--output-format"), "{locked:?}");
}
