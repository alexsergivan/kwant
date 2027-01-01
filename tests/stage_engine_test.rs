//! df3a stage engine: a coding team's change walks its Framework's steps. A fake claude CLI on
//! PATH answers as the bot named in its system prompt ("You are <name>, …") from files under
//! `$KWNT_TEST_BEHAVE` (`<name>` for a turn, `<name>.resume` for a lead resumed with results,
//! `<name>.next` for the turn kwnt starts for the next step after a `Done:`) and
//! saves every argument of every call, the system prompt included, as
//! `$KWNT_TEST_PROMPTS/<name>-<ns>`. Its own test binary: it changes PATH.
//!
//! A file whose first line is `WAIT:<path>` answers with the rest once `<path>` is there; with
//! `LIMIT:<path>` the first call hits a usage limit (and makes `<path>`), later ones answer.
//! `<name>.decide` is the second go of a held reply.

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
    db::{
        framework_changes::{NewChange, StepState},
        models::Message,
        spaces::SpaceId,
        Database,
    },
    router::LayaRouter,
    server::{create_router, stage_engine, AppState},
    teams::{methods, templates},
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;
use tower::ServiceExt;

const FAKE_CLAUDE: &str = r#"#!/bin/sh
case "$1" in
  auth) echo '{"loggedIn":true}'; exit 0 ;;
esac
for a; do last="$a"; done
me=$(printf '%s\n' "$@" | sed -n 's/.*You are \([A-Za-z0-9]*\), .*/\1/p' | head -n 1)
printf '%s\n' "$@" > "$KWNT_TEST_PROMPTS/$me-$(date +%s%N)"
file="$KWNT_TEST_BEHAVE/$me"
case "$last" in
  *"[Decide first]"*) [ -f "$file.decide" ] && file="$file.decide" ;;
  *"as one numbered list"*) [ -f "$file.list" ] && file="$file.list" ;;
  *"finished the task you delegated"*|*"tasks you delegated have ended"*) [ -f "$file.resume" ] && file="$file.resume" ;;
  *"step is next"*) [ -f "$file.next" ] && file="$file.next" ;;
esac
if [ ! -f "$file" ]; then
  echo '{"type":"result","is_error":false,"num_turns":1,"result":"Done."}'
  exit 0
fi
first=$(head -n 1 "$file")
case "$first" in
  FAIL) echo "boom" >&2; exit 1 ;;
  WAIT:*)
    release="${first#WAIT:}"
    i=0
    while [ ! -f "$release" ] && [ $i -lt 600 ]; do sleep 0.1; i=$((i+1)); done
    out=$(tail -n +2 "$file" | sed -e ':a' -e 'N' -e '$!ba' -e 's/\n/\\n/g') ;;
  LIMIT:*)
    hit="${first#LIMIT:}"
    if [ ! -f "$hit" ]; then
      : > "$hit"
      echo '{"type":"result","is_error":true,"num_turns":1,"result":"Claude AI usage limit reached|'$(($(date +%s) + 2))'"}'
      exit 1
    fi
    out=$(tail -n +2 "$file" | sed -e ':a' -e 'N' -e '$!ba' -e 's/\n/\\n/g') ;;
  *) out=$(sed -e ':a' -e 'N' -e '$!ba' -e 's/\n/\\n/g' "$file") ;;
esac
printf '{"type":"result","is_error":false,"num_turns":1,"result":"%s"}\n' "$out"
"#;

struct Dirs {
    prompts: PathBuf,
    behave: PathBuf,
}

fn dirs() -> &'static Dirs {
    static DIRS: OnceLock<Dirs> = OnceLock::new();
    DIRS.get_or_init(|| {
        let root = tempfile::tempdir().unwrap().keep();
        let (bin, prompts, behave) = (root.join("bin"), root.join("prompts"), root.join("behave"));
        for d in [&bin, &prompts, &behave] {
            std::fs::create_dir_all(d).unwrap();
        }
        let fake = bin.join("claude");
        exe::write_executable(&fake, FAKE_CLAUDE);
        std::env::set_var("KWNT_TEST_PROMPTS", &prompts);
        std::env::set_var("KWNT_TEST_BEHAVE", &behave);
        std::env::set_var("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()));
        Dirs { prompts, behave }
    })
}

/// What bot `name` replies (see the module doc); names are unique per test.
fn behave(name: &str, reply: &str) {
    std::fs::write(dirs().behave.join(name), reply).unwrap();
}

/// Prompts bot `name` got, oldest first.
fn prompts_of(name: &str) -> Vec<String> {
    let mut found: Vec<(u128, String)> = std::fs::read_dir(&dirs().prompts)
        .unwrap()
        .filter_map(|e| {
            let e = e.ok()?;
            let file = e.file_name().into_string().ok()?;
            let ns = file.strip_prefix(&format!("{name}-"))?.parse().ok()?;
            Some((ns, std::fs::read_to_string(e.path()).ok()?))
        })
        .collect();
    found.sort();
    found.into_iter().map(|(_, p)| p).collect()
}

async fn call(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(uri)
                .header("content-type", "application/json")
                .body(body.map(|v| Body::from(v.to_string())).unwrap_or_else(Body::empty))
                .unwrap(),
        )
        .await
        .unwrap();
    let s = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (s, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

struct Env {
    app: Router,
    state: AppState,
    data: PathBuf,
    _tmp: tempfile::TempDir,
}

async fn setup() -> Env {
    dirs();
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let db = Database::init(&data).await.unwrap();
    // These turns predate the mission board, which is now on by default; keep it off here.
    db.set_setting("mission_board", "false").await.unwrap();
    // These chains predate keep-going turns; a stalled lead isn't nudged here.
    db.set_setting("keep_going_turns", "0").await.unwrap();
    let state = state_of(&data, db);
    Env { app: create_router(state.clone()), state, data, _tmp: tmp }
}

fn state_of(data: &std::path::Path, db: Database) -> AppState {
    // Laya is unreachable: turns use the kwant's preferred model, the fake claude
    let config = Config {
        data_dir: data.to_path_buf(),
        laya_url: "http://127.0.0.1:9".into(),
        browser_cdp_url: Some("http://127.0.0.1:9".into()),
        ..Config::default()
    };
    let laya = LayaRouter::new(config.laya_url.clone());
    AppState::new(config, db, ToolRunner::new(data.join("workspace")), PermissionBroker::new(), laya)
}

async fn add_bot(env: &Env, name: &str, title: &str) -> String {
    add_described_bot(env, name, title, "").await
}

async fn add_described_bot(env: &Env, name: &str, title: &str, about: &str) -> String {
    let (s, v) = call(&env.app, "POST", "/api/kwants", Some(json!({"name": name, "title": title, "persona_prompt": about, "soul": "", "avatar_sprite": "default", "driver_type": "cli", "preferred_model": "claude"}))).await;
    assert!(s.is_success(), "{s} {v}");
    v["id"].as_str().or(v["kwant"]["id"].as_str()).unwrap().to_string()
}

/// A team led by the first of `bots` (name, title) with all of them in it; returns the team, its
/// channel and the bot ids.
async fn team(env: &Env, team: &str, bots: &[(&str, &str)]) -> (String, String, Vec<String>) {
    let mut ids = Vec::new();
    for (n, title) in bots {
        ids.push(add_bot(env, n, title).await);
    }
    let (team_id, channel) = team_of(env, team, &ids).await;
    (team_id, channel, ids)
}

/// A team of the bots `ids`, led by the first; returns the team and its channel.
async fn team_of(env: &Env, team: &str, ids: &[String]) -> (String, String) {
    let (s, v) = call(&env.app, "POST", "/api/teams", Some(json!({"name": team, "lead_kwant_id": ids[0], "member_kwants": ids}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let team_id = v["id"].as_str().or(v["team"]["id"].as_str()).expect("the team's id").to_string();
    let (_, channels) = call(&env.app, "GET", "/api/channels", None).await;
    let channel = channels.as_array().unwrap().iter().find(|c| c["name"] == format!("team-{team}").as_str()).unwrap()["id"].as_str().unwrap().to_string();
    (team_id, channel)
}

async fn say_in(env: &Env, channel: &str, prompt: &str) {
    let (s, v) = call(&env.app, "POST", "/api/chat/send", Some(json!({"channel_id": channel, "prompt": prompt, "sender_id": "user"}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
}

async fn messages(env: &Env, channel: &str) -> Vec<Message> {
    env.state.db.list_messages(channel, 200).await.unwrap()
}

async fn wait_for<F, Fut>(what: &str, mut check: F)
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    for _ in 0..300 {
        if check().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("timed out waiting for {what}");
}

/// What still runs for `channel`: a job holding the chat or one of its hand-offs, or a turn in any
/// chat of the test's server (a hand-off's turn has a chat of its own). So a chat can't [`settle`]
/// while a bot is held in another one.
/// - The person's message holds a job keyed by the chat until its turn, the hand-offs that run in that
///   turn's task (a teammate's @mentions, in order, "once @An1 has the numbers" ones too) and the
///   one list of asks are done (routes.rs `send_chat`, `execute_single_turn`). A lead resumed with
///   results holds the chat too (delegation.rs `continue_lead`).
/// - A lead's hand-off runs in a job keyed by its own id, not the chat's (delegation.rs `spawn_run`),
///   and one parked behind another starts or fails in its prerequisite's `finish`. That job ends
///   with the specialist's turn, before `finish` saves the result and resumes the lead (`run`
///   drops it first), so a lead's test waits for the lead's resume ([`lead_resumed`]) before it settles.
async fn running(env: &Env, channel: &str) -> Vec<String> {
    let turns = &env.state.turns;
    let mut what: Vec<String> = turns.active_turns().iter().map(|t| format!("{} turn of {} in {}", t.state, t.kwant_id, t.context_id)).collect();
    if turns.has_job(channel) {
        what.push(format!("a job holding the chat: {:?}", turns.job_keys_holding(channel)));
    }
    for d in env.state.db.list_delegations(None, None, 200).await.unwrap() {
        if d.origin_channel_id.as_deref() == Some(channel) && turns.has_job(&d.id) {
            what.push(format!("the hand-off to {} ({}): {:?}", d.specialist_kwant_id, d.status, turns.job_keys_holding(&d.id)));
        }
    }
    what
}

/// Waits until the chat's dispatches have ended, then checks nothing starts there again.
async fn settle(env: &Env, channel: &str) {
    let mut left = running(env, channel).await;
    for _ in 0..300 {
        if left.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        left = running(env, channel).await;
    }
    assert!(left.is_empty(), "timed out waiting for the dispatches of chat {channel} to end, still running: {left:#?}");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let late = running(env, channel).await;
    assert!(late.is_empty(), "started in the chat after its dispatches ended: {late:?}");
}

/// Whether lead `name` was resumed with its hand-offs' results (the prompts of delegation.rs `continue_lead`).
fn lead_resumed(name: &str) -> bool {
    prompts_of(name).iter().any(|p| p.contains("tasks you delegated have ended") || p.contains("finished the task you delegated"))
}

async fn delegation_to(env: &Env, lead: &str, to: &str) -> Option<kwnt::db::threads::Delegation> {
    env.state.db.list_delegations(Some(lead), None, 20).await.unwrap().into_iter().find(|d| d.specialist_kwant_id == to)
}

// --- helpers of this file ---

/// The coding template's pinned instructions: a team with them takes part in the stage engine.
fn coding_instructions() -> String {
    templates::get("coding").expect("the coding template").instructions.clone()
}

/// The prompts `name` got that carry a "[Framework step]" block.
fn step_prompts(name: &str) -> Vec<String> {
    prompts_of(name).into_iter().filter(|p| p.contains("[Framework step]")).collect()
}

/// The team's changes as the person reads them.
async fn changes(env: &Env, team_id: &str) -> Vec<Value> {
    let (s, v) = call(&env.app, "GET", &format!("/api/teams/{team_id}/changes"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v.as_array().cloned().unwrap_or_else(|| v["changes"].as_array().cloned().expect("a list of changes"))
}

fn statuses(change: &Value) -> Vec<(String, String)> {
    change["steps"].as_array().unwrap().iter().map(|s| (s["id"].as_str().unwrap().to_string(), s["status"].as_str().unwrap().to_string())).collect()
}

fn pair(id: &str, status: &str) -> (String, String) {
    (id.to_string(), status.to_string())
}

/// The team's folder, where its turns run.
fn team_folder(env: &Env, team: &str) -> PathBuf {
    kwnt::tools::team_workspace_path(&kwnt::db::spaces::space_data_dir(&env.data, &SpaceId::default_space()), team, None, None)
}

/// A two-step Framework for these tests: the lead writes `specs/spec.md`, then a developer builds.
fn register_two_step() {
    let base = methods::get(methods::DEFAULT_ID).expect("kwant default").clone();
    let mut m = base.clone();
    m.id = "se-two".into();
    m.name = "Two steps".into();
    let plan = base.stages.iter().find(|s| s.id == "plan").unwrap();
    let build = base.stages.iter().find(|s| s.id == "build").unwrap();
    let mut spec = plan.clone();
    spec.id = "spec".into();
    spec.label = "Spec".into();
    spec.artifact_path = Some("specs/spec.md".into());
    m.stages = vec![spec, build.clone()];
    m.tracks.all = vec!["spec".into(), "build".into()];
    m.tracks.fewer = None;
    methods::test_seams::register(m);
}

// --- tests ---

/// kwant default on a coding team that chose "never": the person's change goes plan → build, every
/// step's bot gets its block with the pack rules, the record ends done with the tests' result, and
/// nothing stops to ask. (A team's default, "before_build", stops at the Plan: stage_gates_test.rs.)
#[tokio::test]
async fn kwant_default_walks_plan_then_build() {
    let env = setup().await;
    let (team_id, channel, _) = team(&env, "se-kwant", &[("TL1", "Tech Lead"), ("Be1", "Backend Engineer")]).await;
    env.state.db.set_team_instructions(&team_id, &coding_instructions()).await.unwrap();
    env.state.db.set_team_framework(&team_id, None, Some("never")).await.unwrap();
    behave("TL1", "Plan: change the button's handler, then test it.\n@Be1 please build it.");
    behave("TL1.resume", "Be1 built it and the tests pass.");
    behave("Be1", "Built it.\ntest result: ok. 4 passed; 0 failed\nDone: the login button works.");
    say_in(&env, &channel, "@TL1 fix the login button").await;
    wait_for("Be1's turn", || async { !prompts_of("Be1").is_empty() }).await;
    wait_for("the lead's resume", || async { lead_resumed("TL1") }).await;
    settle(&env, &channel).await;

    let tl = step_prompts("TL1");
    assert_eq!(tl.len(), 1, "the lead gets the Plan block once");
    assert!(tl[0].contains("step \"Plan\"") && tl[0].contains("Lead hat"), "{}", tl[0]);
    assert!(!tl[0].contains("change's last step"), "plan isn't the last step");
    // QA F1: no new stop for an existing coding lead
    assert!(!tl[0].contains("wait for the person's OK"), "{}", tl[0]);
    assert!(tl[0].contains(stage_engine::HAND_ON), "{}", tl[0]);
    let be = step_prompts("Be1");
    assert_eq!(be.len(), 1, "the developer gets the Build block once");
    assert!(be[0].contains("step \"Build\"") && be[0].contains("Developer hat"), "{}", be[0]);
    assert!(be[0].contains("change's last step"), "build asks for proof: {}", be[0]);
    for rule in stage_engine::pack_rules() {
        assert!(be[0].contains(rule.as_str()), "the pack rule {rule:?} is in the Build prompt");
    }

    let list = changes(&env, &team_id).await;
    assert_eq!(list.len(), 1, "{list:?}");
    let c = &list[0];
    assert_eq!(c["framework_id"], "kwant");
    assert_eq!(c["path"], "all");
    assert_eq!(c["team_id"], team_id.as_str());
    assert_eq!(c["title"], "fix the login button");
    assert_eq!(c["tests_passed"], true);
    assert!(c["pr_number"].is_null(), "no PR in df3a");
    assert_eq!(statuses(c), [pair("plan", "done"), pair("build", "done")]);
    assert!(!c["closed_at"].is_null(), "a finished change is closed");

    // No new stop: nothing waits on the person, and the hand-off ran without an OK
    let msgs = messages(&env, &channel).await;
    assert!(msgs.iter().all(|m| !m.text.contains("[Framework step]")), "the block stays in prompts");
    assert!(env.state.db.list_delegations(None, None, 20).await.unwrap().iter().all(|d| !d.is_open()), "no hand-off is left waiting");

    // An unknown team has no list
    let (s, v) = call(&env.app, "GET", "/api/teams/no-such-team/changes", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{v}");
}

/// A change asked for while the lead still answers something else is started by that message's own
/// turn, though the lead's reply stands after it in the chat by then.
#[tokio::test]
async fn a_change_asked_for_while_the_lead_still_answers_starts_at_its_first_step() {
    let env = setup().await;
    let (team_id, channel, _) = team(&env, "se-waits", &[("TLw", "Tech Lead"), ("Bew", "Backend Engineer")]).await;
    env.state.db.set_team_instructions(&team_id, &coding_instructions()).await.unwrap();
    let release = env._tmp.path().join("first-may-end");
    behave("TLw", &format!("WAIT:{}\nIt listens on 8080.", release.display()));
    say_in(&env, &channel, "@TLw which port does the server use?").await;
    wait_for("TLw's first turn", || async { prompts_of("TLw").len() == 1 }).await;
    say_in(&env, &channel, "@TLw fix the login button").await;
    std::fs::write(&release, "").unwrap();
    wait_for("TLw's second turn", || async { prompts_of("TLw").len() >= 2 }).await;
    settle(&env, &channel).await;

    let list = changes(&env, &team_id).await;
    assert_eq!(list.len(), 1, "the message started its change: {list:?}");
    assert_eq!(list[0]["title"], "fix the login button");
    assert_eq!(statuses(&list[0])[0], pair("plan", "now"));
    let steps = step_prompts("TLw");
    assert!(steps.first().is_some_and(|p| p.contains("step \"Plan\"")), "{steps:?}");
}

/// The same request to a bot that isn't the lead stays with that bot: no change starts, so the lead
/// isn't started on it too.
#[tokio::test]
async fn a_change_asked_for_while_another_bot_still_answers_stays_with_that_bot() {
    let env = setup().await;
    let (team_id, channel, _) = team(&env, "se-stays", &[("TLv", "Tech Lead"), ("Bev", "Backend Engineer")]).await;
    env.state.db.set_team_instructions(&team_id, &coding_instructions()).await.unwrap();
    let release = env._tmp.path().join("first-may-end");
    behave("Bev", &format!("WAIT:{}\nIt listens on 8080.", release.display()));
    say_in(&env, &channel, "@Bev which port does the server use?").await;
    wait_for("Bev's first turn", || async { prompts_of("Bev").len() == 1 }).await;
    say_in(&env, &channel, "@Bev fix the login button").await;
    std::fs::write(&release, "").unwrap();
    wait_for("Bev's second turn", || async { prompts_of("Bev").len() >= 2 }).await;
    settle(&env, &channel).await;
    assert!(changes(&env, &team_id).await.is_empty(), "{:?}", changes(&env, &team_id).await);
    assert!(prompts_of("TLv").is_empty());
}

/// A step that makes a file stays `now` until the file exists: the next bot's hand-off gets no
/// block, then once the file is there the list shows the step done and the next bot gets its block.
#[tokio::test]
async fn a_file_step_waits_for_its_file() {
    register_two_step();
    let env = setup().await;
    let (team_id, channel, _) = team(&env, "se-files", &[("TL2", "Tech Lead"), ("Be2", "Backend Engineer")]).await;
    // "never": this test is about the file, not the person's gate after the Spec
    env.state.db.set_team_framework(&team_id, Some("se-two"), Some("never")).await.unwrap();
    behave("TL2", "Writing the spec first.\n@Be2 please build the search page.");
    behave("TL2.resume", "Be2 waits for the spec.");
    behave("Be2", "Built.\ntest result: ok. 2 passed; 0 failed");
    say_in(&env, &channel, "@TL2 add a search page").await;
    wait_for("Be2's turn", || async { !prompts_of("Be2").is_empty() }).await;
    wait_for("the lead's resume", || async { lead_resumed("TL2") }).await;
    settle(&env, &channel).await;

    let tl = step_prompts("TL2");
    assert!(!tl.is_empty() && tl[0].contains("step \"Spec\""), "the lead gets the Spec block: {tl:?}");
    assert!(step_prompts("Be2").is_empty(), "no Build block while specs/spec.md is missing");
    let c = &changes(&env, &team_id).await[0];
    assert_eq!(c["framework_id"], "se-two");
    assert_eq!(statuses(c), [pair("spec", "now"), pair("build", "upcoming")]);

    let folder = team_folder(&env, "se-files");
    std::fs::create_dir_all(folder.join("specs")).unwrap();
    std::fs::write(folder.join("specs/spec.md"), "# Search\n").unwrap();
    let c = &changes(&env, &team_id).await[0];
    assert_eq!(statuses(c), [pair("spec", "done"), pair("build", "now")]);
    assert_eq!(c["steps"][0]["file_path"], "specs/spec.md");

    say_in(&env, &channel, "@Be2 build it now").await;
    wait_for("Be2's Build block", || async { !step_prompts("Be2").is_empty() }).await;
    settle(&env, &channel).await;
    let be = step_prompts("Be2");
    assert!(be[0].contains("step \"Build\"") && be[0].contains("change's last step"), "{}", be[0]);
    let c = &changes(&env, &team_id).await[0];
    assert_eq!(statuses(c), [pair("spec", "done"), pair("build", "done")]);
    assert_eq!(c["tests_passed"], true);
    assert_eq!(changes(&env, &team_id).await.len(), 1, "the follow-up joined the open change");
}

/// df5: a BMad Method team's first request starts at BMad's first step, Brief, with the analyst's
/// hat (no analyst on the team, so the lead wears it) and the pinned stage text.
#[tokio::test]
async fn a_bmad_teams_first_request_starts_at_the_brief_in_the_analysts_hat() {
    let env = setup().await;
    let (team_id, channel, _) = team(&env, "se-bmad", &[("TL6", "Tech Lead"), ("Be6", "Backend Engineer")]).await;
    env.state.db.set_team_framework(&team_id, Some("bmad"), None).await.unwrap();
    behave("TL6", "Brief drafted for your read.");
    say_in(&env, &channel, "@TL6 add a search page").await;
    wait_for("TL6's turn", || async { !prompts_of("TL6").is_empty() }).await;
    settle(&env, &channel).await;

    let tl = step_prompts("TL6");
    assert_eq!(tl.len(), 1, "the lead gets the Brief block once: {tl:?}");
    assert!(tl[0].contains("BMad Method · step \"Brief\". You are wearing the Analyst (Mary) hat for this step."), "{}", tl[0]);
    assert!(tl[0].contains("You are Mary, the Business Analyst."), "{}", tl[0]);
    assert!(tl[0].contains("`_bmad-output/brief-<slug>/brief-<slug>.md`"), "{}", tl[0]);
    assert!(tl[0].contains("skills/method/bmad-agent-analyst/SKILL.md"), "the text credits its source: {}", tl[0]);
    assert!(!tl[0].contains("change's last step"), "brief isn't the last step");
    assert!(step_prompts("Be6").is_empty(), "the builder has no step yet");

    let c = &changes(&env, &team_id).await[0];
    assert_eq!(c["framework_id"], "bmad");
    assert!(c["fallback_reason"].is_null(), "bmad is available: {c}");
    assert_eq!(
        statuses(c),
        [
            pair("brief", "now"),
            pair("prd", "upcoming"),
            pair("ux", "upcoming"),
            pair("architecture", "upcoming"),
            pair("stories", "upcoming"),
            pair("story-plan", "upcoming"),
            pair("build", "upcoming"),
            pair("review", "upcoming"),
        ]
    );
}

/// df8a: an OpenSpec team's first request starts at OpenSpec's first step, Explore, in the lead's
/// hat, with the pinned stage text.
#[tokio::test]
async fn an_openspec_teams_first_request_starts_at_explore_in_the_leads_hat() {
    let env = setup().await;
    let (team_id, channel, _) = team(&env, "se-openspec", &[("TL8", "Tech Lead"), ("Be8", "Backend Engineer")]).await;
    env.state.db.set_team_framework(&team_id, Some("openspec"), None).await.unwrap();
    behave("TL8", "Explored the change with you.");
    say_in(&env, &channel, "@TL8 add a dark mode").await;
    wait_for("TL8's turn", || async { !prompts_of("TL8").is_empty() }).await;
    settle(&env, &channel).await;

    let tl = step_prompts("TL8");
    assert_eq!(tl.len(), 1, "the lead gets the Explore block once: {tl:?}");
    assert!(tl[0].contains("OpenSpec · step \"Explore\". You are wearing the Lead hat for this step."), "{}", tl[0]);
    assert!(tl[0].contains("You are the Lead, in OpenSpec's explore mode"), "{}", tl[0]);
    assert!(tl[0].contains("`openspec/changes/<name>/`"), "{}", tl[0]);
    assert!(tl[0].contains("skills/openspec-explore/SKILL.md"), "the text credits its source: {}", tl[0]);
    assert!(!tl[0].contains("change's last step"), "explore isn't the last step");
    assert!(step_prompts("Be8").is_empty(), "the developer has no step yet");

    let c = &changes(&env, &team_id).await[0];
    assert_eq!(c["framework_id"], "openspec");
    assert!(c["fallback_reason"].is_null(), "openspec is available: {c}");
    assert_eq!(
        statuses(c),
        [
            pair("explore", "now"),
            pair("propose", "upcoming"),
            pair("apply", "upcoming"),
            pair("verify", "upcoming"),
            pair("archive", "upcoming"),
        ]
    );
}

/// df8b: a Spec Kit team's first request starts at Spec Kit's first step, Constitution, in the
/// lead's hat, with the pinned stage text.
#[tokio::test]
async fn a_spec_kit_teams_first_request_starts_at_the_constitution_in_the_leads_hat() {
    let env = setup().await;
    let (team_id, channel, _) = team(&env, "se-speckit", &[("TL7", "Tech Lead"), ("Be7", "Backend Engineer")]).await;
    env.state.db.set_team_framework(&team_id, Some("spec-kit"), None).await.unwrap();
    behave("TL7", "Constitution drafted for your read.");
    say_in(&env, &channel, "@TL7 add a search page").await;
    wait_for("TL7's turn", || async { !prompts_of("TL7").is_empty() }).await;
    settle(&env, &channel).await;

    let tl = step_prompts("TL7");
    assert_eq!(tl.len(), 1, "the lead gets the Constitution block once: {tl:?}");
    assert!(tl[0].contains("Spec Kit · step \"Constitution\". You are wearing the Lead hat for this step."), "{}", tl[0]);
    assert!(tl[0].contains("You keep the project's constitution"), "{}", tl[0]);
    assert!(tl[0].contains("`.specify/memory/constitution.md`"), "{}", tl[0]);
    assert!(tl[0].contains("templates/commands/constitution.md"), "the text credits its source: {}", tl[0]);
    assert!(!tl[0].contains("change's last step"), "constitution isn't the last step");
    assert!(step_prompts("Be7").is_empty(), "the builder has no step yet");

    let c = &changes(&env, &team_id).await[0];
    assert_eq!(c["framework_id"], "spec-kit");
    assert!(c["fallback_reason"].is_null(), "spec-kit is available: {c}");
    assert_eq!(
        statuses(c),
        [
            pair("constitution", "now"),
            pair("specify", "upcoming"),
            pair("clarify", "upcoming"),
            pair("plan", "upcoming"),
            pair("checklist", "upcoming"),
            pair("tasks", "upcoming"),
            pair("analyze", "upcoming"),
            pair("implement", "upcoming"),
            pair("converge", "upcoming"),
        ]
    );
}

/// A Superpowers team's first request starts at Superpowers' first step, Brainstorm, in the
/// lead's hat, with the pinned stage text.
#[tokio::test]
async fn a_superpowers_teams_first_request_starts_at_the_brainstorm_in_the_leads_hat() {
    let env = setup().await;
    let (team_id, channel, _) = team(&env, "se-superpowers", &[("TL15", "Tech Lead"), ("Be15", "Backend Engineer")]).await;
    env.state.db.set_team_framework(&team_id, Some("superpowers"), None).await.unwrap();
    behave("TL15", "What should someone do when they land on the search page?");
    say_in(&env, &channel, "@TL15 add a search page").await;
    wait_for("TL15's turn", || async { !prompts_of("TL15").is_empty() }).await;
    settle(&env, &channel).await;

    let tl = step_prompts("TL15");
    assert_eq!(tl.len(), 1, "the lead gets the Brainstorm block once: {tl:?}");
    assert!(tl[0].contains("Superpowers · step \"Brainstorm\". You are wearing the Lead hat for this step."), "{}", tl[0]);
    assert!(tl[0].contains("You find out what the person actually wants, and why"), "{}", tl[0]);
    assert!(tl[0].contains("`docs/superpowers/specs/YYYY-MM-DD-<topic>-design.md`"), "{}", tl[0]);
    assert!(tl[0].contains("skills/brainstorming/SKILL.md"), "the text credits its source: {}", tl[0]);
    assert!(!tl[0].contains("change's last step"), "brainstorm isn't the last step");
    assert!(step_prompts("Be15").is_empty(), "the builder has no step yet");

    let c = &changes(&env, &team_id).await[0];
    assert_eq!(c["framework_id"], "superpowers");
    assert!(c["fallback_reason"].is_null(), "superpowers is available: {c}");
    assert_eq!(
        statuses(c),
        [pair("brainstorm", "now"), pair("plan", "upcoming"), pair("build", "upcoming"), pair("review", "upcoming"), pair("finish", "upcoming")]
    );
}

/// A Framework this build can't run yet: the change runs kwant default and says why.
#[tokio::test]
async fn an_unavailable_framework_falls_back_to_kwant_default() {
    let env = setup().await;
    let (team_id, channel, _) = team(&env, "se-fall", &[("TL3", "Tech Lead")]).await;
    // Straight into the store: the API refuses it, an older or edited database may still hold it
    // Every built-in is available, so a synthetic id stands in for one this build can't run
    env.state.db.set_team_framework(&team_id, Some("taskmaster"), None).await.unwrap();
    behave("TL3", "Plan: fix the typo.");
    say_in(&env, &channel, "@TL3 fix the typo on the home page").await;
    wait_for("TL3's turn", || async { !prompts_of("TL3").is_empty() }).await;
    settle(&env, &channel).await;

    let c = &changes(&env, &team_id).await[0];
    assert_eq!(c["framework_id"], "kwant");
    let why = c["fallback_reason"].as_str().expect("a reason");
    assert!(why.contains("runs kwant default") && !why.contains('\n'), "{why}");
    let tl = step_prompts("TL3");
    assert!(!tl.is_empty() && tl[0].contains("step \"Plan\"") && tl[0].contains(why), "{tl:?}");
    assert_eq!(statuses(c)[0], pair("plan", "now"));
}

/// A hand-off on a team with a Framework other than kwant default carries the team, so the
/// teammate is offered method_doc for the Framework's files.
#[tokio::test]
async fn a_handoff_on_a_framework_team_is_offered_method_doc() {
    register_two_step();
    let env = setup().await;
    let (team_id, channel, ids) = team(&env, "se-doc", &[("TL4", "Tech Lead"), ("Be4", "Backend Engineer")]).await;
    env.state.db.set_team_framework(&team_id, Some("se-two"), None).await.unwrap();
    behave("TL4", "@Be4 please look at the spec template.");
    say_in(&env, &channel, "@TL4 explain how we write specs").await;
    wait_for("Be4's turn", || async { !prompts_of("Be4").is_empty() }).await;
    wait_for("the lead's resume", || async { lead_resumed("TL4") }).await;
    settle(&env, &channel).await;

    let d = delegation_to(&env, &ids[0], &ids[1]).await.expect("the hand-off");
    let thread = env.state.db.get_thread(&d.thread_id).await.unwrap().expect("its thread");
    assert_eq!(thread.team_id.as_deref(), Some(team_id.as_str()));
    assert!(kwnt::server::method_doc::offered_for(&env.state.db, thread.team_id.as_deref()).await);
    assert!(changes(&env, &team_id).await.is_empty(), "a question starts no change");
}

/// QA F4: a team that isn't a coding team (no template, plain instructions) asks for a change:
/// no bot gets a Framework step and the team has no change record.
#[tokio::test]
async fn a_non_coding_team_gets_no_steps_and_no_record() {
    let env = setup().await;
    let (team_id, channel, _) = team(&env, "se-plain", &[("TL5", "Support Lead"), ("Be5", "Backend Engineer")]).await;
    env.state.db.set_team_instructions(&team_id, "Answer customers politely and keep replies short.").await.unwrap();
    behave("TL5", "@Be5 please fix the signup form.");
    behave("TL5.resume", "Be5 fixed it.\nDone: the signup form works.");
    behave("Be5", "Fixed.\ntest result: ok. 3 passed; 0 failed\nDone: the signup form works.");
    say_in(&env, &channel, "@TL5 fix the signup form").await;
    wait_for("Be5's turn", || async { !prompts_of("Be5").is_empty() }).await;
    wait_for("the lead's resume", || async { lead_resumed("TL5") }).await;
    settle(&env, &channel).await;

    assert!(!prompts_of("TL5").is_empty(), "the lead ran");
    assert!(step_prompts("TL5").is_empty(), "no Framework step for the lead: {:?}", step_prompts("TL5"));
    assert!(step_prompts("Be5").is_empty(), "no Framework step for the teammate: {:?}", step_prompts("Be5"));
    assert!(changes(&env, &team_id).await.is_empty(), "no change record");
}

// --- #1785: a new request in a coding team goes to its lead ---

/// The request from #1785: a build request that says "tests", which QA's words match.
const TODO_CLI: &str = "Build a small todo CLI with add, list and done commands. Add unit tests with unittest, plus tests.";

/// A Coding pack team's bots (lead first), named `<p>Lead`, `<p>Fe`, `<p>Be` and `<p>QA`.
fn coding_pack(p: &str) -> [(String, &'static str); 4] {
    [(format!("{p}Lead"), "Tech Lead"), (format!("{p}Fe"), "Frontend Engineer"), (format!("{p}Be"), "Backend Engineer"), (format!("{p}QA"), "QA & Test Engineer")]
}

/// The person's message in the team chat as the app sends it: the chat and its team.
async fn say_in_team(env: &Env, team_id: &str, channel: &str, prompt: &str) {
    let body = json!({"channel_id": channel, "team_id": team_id, "prompt": prompt, "sender_id": "user"});
    let (s, v) = call(&env.app, "POST", "/api/chat/send", Some(body)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
}

/// Sends `prompt`, waits for one of `bots` to get it and for the chat to settle, and returns who got it.
async fn who_gets(env: &Env, team_id: &str, channel: &str, prompt: &str, bots: &[String]) -> Vec<String> {
    let before: Vec<usize> = bots.iter().map(|b| prompts_of(b).len()).collect();
    say_in_team(env, team_id, channel, prompt).await;
    let got = || bots.iter().zip(&before).filter(|(b, n)| prompts_of(b).len() > **n).map(|(b, _)| b.clone()).collect::<Vec<_>>();
    wait_for("a bot's turn", || async { !got().is_empty() }).await;
    settle(env, channel).await;
    got()
}

/// #1785: without Laya, the person's new request in a Coding pack team that names no bot and says
/// "tests" goes to the lead, who starts the Framework steps, not to QA. A follow-up inside the open
/// change keeps today's routing.
#[tokio::test]
async fn a_new_request_in_a_coding_team_without_laya_goes_to_the_lead() {
    let env = setup().await;
    let bots = coding_pack("Gl85");
    let pairs: Vec<(&str, &str)> = bots.iter().map(|(n, t)| (n.as_str(), *t)).collect();
    let names: Vec<String> = bots.iter().map(|(n, _)| n.clone()).collect();
    let (team_id, channel, _) = team(&env, "se-1785-lead", &pairs).await;
    env.state.db.set_team_instructions(&team_id, &coding_instructions()).await.unwrap();
    behave("Gl85Lead", "Plan: a small CLI and its tests.");

    let got = who_gets(&env, &team_id, &channel, TODO_CLI, &names).await;
    assert_eq!(got, ["Gl85Lead"], "the new request goes to the lead, not QA");
    let tl = step_prompts("Gl85Lead");
    assert!(tl.first().is_some_and(|p| p.contains("step \"Plan\"")), "the lead starts the steps: {tl:?}");
    let list = changes(&env, &team_id).await;
    assert_eq!(list.len(), 1, "{list:?}");
    assert!(list[0]["closed_at"].is_null(), "the change is open");

    // Inside the open change, the words route as before: more tests are QA's
    let got = who_gets(&env, &team_id, &channel, "Add more tests for the empty list case", &names).await;
    assert_eq!(got, ["Gl85QA"], "a follow-up in the open change keeps today's routing");
    assert_eq!(changes(&env, &team_id).await.len(), 1, "no second change");
}

/// #1785: a bot the person names still gets the new request, @mentioned or by name.
#[tokio::test]
async fn a_named_bot_in_a_coding_team_still_gets_the_request() {
    let env = setup().await;
    let bots = coding_pack("Gl86");
    let pairs: Vec<(&str, &str)> = bots.iter().map(|(n, t)| (n.as_str(), *t)).collect();
    let names: Vec<String> = bots.iter().map(|(n, _)| n.clone()).collect();
    let (team_id, channel, _) = team(&env, "se-1785-named", &pairs).await;
    env.state.db.set_team_instructions(&team_id, &coding_instructions()).await.unwrap();

    let got = who_gets(&env, &team_id, &channel, "@Gl86QA add unit tests for the parser", &names).await;
    assert_eq!(got, ["Gl86QA"], "an @mentioned bot keeps the request");
    let got = who_gets(&env, &team_id, &channel, "Gl86QA, run the tests and tell me what fails", &names).await;
    assert_eq!(got, ["Gl86QA"], "a bot named without @ keeps it too");
}

/// #1785: a team that doesn't walk Framework steps keeps today's keyword routing: the same request
/// goes to QA.
#[tokio::test]
async fn a_new_request_in_a_plain_team_keeps_its_keyword_pick() {
    let env = setup().await;
    let bots = coding_pack("Gl87");
    let pairs: Vec<(&str, &str)> = bots.iter().map(|(n, t)| (n.as_str(), *t)).collect();
    let names: Vec<String> = bots.iter().map(|(n, _)| n.clone()).collect();
    let (team_id, channel, _) = team(&env, "se-1785-plain", &pairs).await;
    env.state.db.set_team_instructions(&team_id, "Answer customers politely and keep replies short.").await.unwrap();

    let got = who_gets(&env, &team_id, &channel, TODO_CLI, &names).await;
    assert_eq!(got, ["Gl87QA"], "no Framework steps here, so the words pick QA as before");
    assert!(changes(&env, &team_id).await.is_empty(), "no change record");
}

// --- one everyday word doesn't pick the bot ---

/// A plain team (no Framework steps) of two: `<p>Lead` (Producer) leads, and `<p><name>` has a title
/// and a description. Returns the team, its chat and the bots' names, lead first.
async fn described_team(env: &Env, p: &str, (name, title, about): (&str, &str, &str)) -> (String, String, Vec<String>) {
    let names = vec![format!("{p}Lead"), format!("{p}{name}")];
    let ids = [add_bot(env, &names[0], "Producer").await, add_described_bot(env, &names[1], title, about).await];
    let (team_id, channel) = team_of(env, &format!("ow-{}", p.to_lowercase()), &ids).await;
    env.state.db.set_team_instructions(&team_id, "Keep replies short.").await.unwrap();
    (team_id, channel, names)
}

/// The latest "Who answers" reason and basis saved in the chat.
async fn last_route(env: &Env, channel: &str) -> (String, String) {
    let all = messages(env, channel).await;
    let meta = all.iter().rev().find_map(|m| {
        let v: Value = serde_json::from_str(m.meta.as_deref()?).ok()?;
        v.get("routing").filter(|r| r.is_object()).cloned()
    });
    let r = meta.expect("a saved route");
    (r["basis"].as_str().unwrap_or_default().into(), r["reason"].as_str().unwrap_or_default().into())
}

const NEW_GAME: &str = "Come up with a completely new garden game concept, do deep research on what players enjoy, then build the first playable version";

/// "…do deep research on…" in a long request for a new game goes to the lead, not to the analyst
/// whose role list has "research"; "Who answers" says why.
#[tokio::test]
async fn a_new_request_with_one_role_word_goes_to_the_lead() {
    let env = setup().await;
    let (team_id, channel, names) = described_team(&env, "Ow1", ("Tally", "Retention & Revenue Analyst", "Says what keeps players coming back.")).await;

    let got = who_gets(&env, &team_id, &channel, NEW_GAME, &names).await;
    assert_eq!(got, ["Ow1Lead"], "one everyday word doesn't pick the analyst");
    let (basis, reason) = last_route(&env, &channel).await;
    assert_eq!(basis, "lead");
    assert_eq!(reason, "Only the word \"research\" pointed to Ow1Tally, so it went to the team lead, Ow1Lead (Producer)");
}

/// "does not work properly" goes to the lead, not to the builder whose description says "properly
/// licensed".
#[tokio::test]
async fn a_complaint_with_one_description_word_goes_to_the_lead() {
    let env = setup().await;
    let (team_id, channel, names) = described_team(&env, "Ow2", ("Mason", "Level Builder", "Places properly licensed plants and rocks.")).await;

    let got = who_gets(&env, &team_id, &channel, "Tilting the watering can on the phone does not work properly", &names).await;
    assert_eq!(got, ["Ow2Lead"], "\"properly\" says nothing about whose work it is");
}

/// The same analyst keeps what is theirs: named in the message, a short request, a question.
#[tokio::test]
async fn one_role_word_still_picks_the_specialist_when_named_short_or_asked() {
    let env = setup().await;
    let (team_id, channel, names) = described_team(&env, "Ow3", ("Tally", "Retention & Revenue Analyst", "Says what keeps players coming back.")).await;

    for prompt in [
        format!("@Ow3Tally {NEW_GAME}"),
        "Research three rival garden games".into(),
        "What does the research say about how long players stay in garden games, and which rewards bring them back?".into(),
    ] {
        let got = who_gets(&env, &team_id, &channel, &prompt, &names).await;
        assert_eq!(got, ["Ow3Tally"], "{prompt}");
    }
}

// --- df6c: "Steps for your next message" ---

/// The person's message with `steps_path` set.
async fn say_with_path(env: &Env, channel: &str, prompt: &str, path: &str) {
    let body = json!({"channel_id": channel, "prompt": prompt, "sender_id": "user", "steps_path": path});
    let (s, v) = call(&env.app, "POST", "/api/chat/send", Some(body)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
}

/// The steps a BMad change on fewer steps walks, as the list shows them at its start.
fn fewer_start() -> [(String, String); 3] {
    [pair("story-plan", "now"), pair("build", "upcoming"), pair("review", "upcoming")]
}

/// The lead's note while it picks the path (stage_engine::path_note for BMad).
const PICK_NOTE: &str = "`Path: Fewer steps` (Story plan, Build, Code review, for small fixes)";

/// "Fewer steps" on a BMad team: the change walks tracks.fewer, set by the person; the message
/// keeps the pick; the lead isn't asked to pick; a follow-up with another pick changes nothing.
#[tokio::test]
async fn a_fewer_steps_message_on_a_bmad_team_starts_on_the_fewer_path() {
    let env = setup().await;
    let (team_id, channel, _) = team(&env, "sp-fewer", &[("TL21", "Tech Lead"), ("Be21", "Backend Engineer")]).await;
    env.state.db.set_team_framework(&team_id, Some("bmad"), None).await.unwrap();
    behave("TL21", "On it.");
    say_with_path(&env, &channel, "@TL21 fix the typo in the footer", "fewer").await;
    wait_for("TL21's turn", || async { !prompts_of("TL21").is_empty() }).await;
    settle(&env, &channel).await;

    let list = changes(&env, &team_id).await;
    assert_eq!(list.len(), 1);
    let c = &list[0];
    assert_eq!((c["path"].as_str(), c["path_by"].as_str()), (Some("fewer"), Some("person")), "{c}");
    assert_eq!(statuses(c), fewer_start());
    let sent = messages(&env, &channel).await.into_iter().find(|m| m.sender_role == "user").expect("the person's message");
    let meta: Value = serde_json::from_str(sent.meta.as_deref().unwrap_or("{}")).unwrap();
    assert_eq!(meta["steps_path"], "fewer", "{meta}");
    assert!(prompts_of("TL21").iter().all(|p| !p.contains(PICK_NOTE)), "the person picked: the lead isn't asked");

    // A follow-up in the open change keeps its path, whatever it sends
    say_with_path(&env, &channel, "@TL21 and the one in the header", "all").await;
    wait_for("TL21's second turn", || async { prompts_of("TL21").len() >= 2 }).await;
    settle(&env, &channel).await;
    let list = changes(&env, &team_id).await;
    assert_eq!(list.len(), 1, "still the same change: {list:?}");
    assert_eq!((list[0]["change_id"].as_str(), list[0]["path"].as_str()), (c["change_id"].as_str(), Some("fewer")));
    assert_eq!(statuses(&list[0]), fewer_start());
}

/// "All steps" on a BMad team walks every step, and the lead isn't asked to pick.
#[tokio::test]
async fn an_all_steps_message_on_a_bmad_team_walks_every_step() {
    let env = setup().await;
    let (team_id, channel, _) = team(&env, "sp-all", &[("TL22", "Tech Lead"), ("Be22", "Backend Engineer")]).await;
    env.state.db.set_team_framework(&team_id, Some("bmad"), None).await.unwrap();
    behave("TL22", "Brief drafted.\nPath: Fewer steps");
    say_with_path(&env, &channel, "@TL22 add a search page", "all").await;
    wait_for("TL22's turn", || async { !prompts_of("TL22").is_empty() }).await;
    settle(&env, &channel).await;

    let c = &changes(&env, &team_id).await[0];
    assert_eq!((c["path"].as_str(), c["path_by"].as_str()), (Some("all"), Some("person")), "the person's pick stays: {c}");
    let all = methods::get("bmad").unwrap().tracks.all.clone();
    assert_eq!(statuses(c).iter().map(|(id, _)| id.clone()).collect::<Vec<_>>(), all);
    assert_eq!(statuses(c)[0], pair("brief", "now"));
    let tl = step_prompts("TL22");
    assert!(!tl.is_empty() && tl.iter().all(|p| p.contains("step \"Brief\"") && !p.contains(PICK_NOTE)), "{tl:?}");
}

/// No pick on a BMad team: the change starts on all steps with the lead to pick, the lead's Brief
/// block asks for a `Path:` line, and its `Path: Fewer steps` switches the change to fewer steps.
/// A later `Path: All steps` changes nothing.
#[tokio::test]
async fn without_a_pick_the_leads_path_line_picks_fewer_steps() {
    let env = setup().await;
    let (team_id, channel, _) = team(&env, "sp-lead", &[("TL23", "Tech Lead"), ("Be23", "Backend Engineer")]).await;
    env.state.db.set_team_framework(&team_id, Some("bmad"), None).await.unwrap();
    behave("TL23", "Plan: change one word in the footer.\nPath: Fewer steps");
    say_in(&env, &channel, "@TL23 fix the typo in the footer").await;
    wait_for("TL23's turn", || async { !prompts_of("TL23").is_empty() }).await;
    settle(&env, &channel).await;

    let tl = step_prompts("TL23");
    assert_eq!(tl.len(), 1, "{tl:?}");
    assert!(tl[0].contains("step \"Brief\"") && tl[0].contains(PICK_NOTE) && tl[0].contains("`Path: All steps` (Brief,"), "{}", tl[0]);
    let c = &changes(&env, &team_id).await[0];
    assert_eq!((c["path"].as_str(), c["path_by"].as_str()), (Some("fewer"), Some("lead_picked")), "{c}");
    assert_eq!(statuses(c), fewer_start());

    behave("TL23", "Thinking again.\nPath: All steps");
    say_in(&env, &channel, "@TL23 any news?").await;
    wait_for("TL23's second turn", || async { prompts_of("TL23").len() >= 2 }).await;
    settle(&env, &channel).await;
    assert!(prompts_of("TL23").iter().skip(1).all(|p| !p.contains(PICK_NOTE)), "the path is picked: the note is gone");
    let list = changes(&env, &team_id).await;
    assert_eq!(list.len(), 1);
    assert_eq!((list[0]["path"].as_str(), list[0]["path_by"].as_str()), (Some("fewer"), Some("lead_picked")));
    assert_eq!(statuses(&list[0]), fewer_start());
}

/// No pick and no `Path:` line in the lead's reply: the change stays on all steps, settled.
#[tokio::test]
async fn without_a_pick_or_a_path_line_the_change_stays_on_all_steps() {
    let env = setup().await;
    let (team_id, channel, _) = team(&env, "sp-none", &[("TL24", "Tech Lead"), ("Be24", "Backend Engineer")]).await;
    env.state.db.set_team_framework(&team_id, Some("bmad"), None).await.unwrap();
    behave("TL24", "Brief drafted for your read.");
    say_in(&env, &channel, "@TL24 add a search page").await;
    wait_for("TL24's turn", || async { !prompts_of("TL24").is_empty() }).await;
    settle(&env, &channel).await;
    let c = &changes(&env, &team_id).await[0];
    assert_eq!((c["path"].as_str(), c["path_by"].as_str()), (Some("all"), Some("lead_picked")), "{c}");
    assert_eq!(statuses(c)[0], pair("brief", "now"));
    assert_eq!(statuses(c).len(), methods::get("bmad").unwrap().tracks.all.len());
}

/// kwant default has one path: "fewer" is ignored, and nobody is asked to pick.
#[tokio::test]
async fn a_one_path_framework_ignores_fewer_steps() {
    let env = setup().await;
    let (team_id, channel, _) = team(&env, "sp-kwant", &[("TL25", "Tech Lead")]).await;
    env.state.db.set_team_instructions(&team_id, &coding_instructions()).await.unwrap();
    behave("TL25", "Plan: fix it.\nPath: Fewer steps");
    say_with_path(&env, &channel, "@TL25 fix the login button", "fewer").await;
    wait_for("TL25's turn", || async { !prompts_of("TL25").is_empty() }).await;
    settle(&env, &channel).await;
    let c = &changes(&env, &team_id).await[0];
    assert_eq!(c["framework_id"], "kwant");
    assert_eq!((c["path"].as_str(), c["path_by"].as_str()), (Some("all"), Some("person")), "{c}");
    assert_eq!(statuses(c), [pair("plan", "now"), pair("build", "upcoming")]);
    assert!(step_prompts("TL25").iter().all(|p| !p.contains("Path: Fewer steps")));
}

// --- lead-done-mid-change: the lead's `Done:` on its own step keeps the change going ---

/// A Lead + Builder team on BMad Method: the lead wears the Analyst hat, so its `Done:` on the
/// Brief finishes the Brief and the change moves on to the PRD. It doesn't end the change.
#[tokio::test]
async fn the_leads_done_on_its_own_brief_keeps_the_change_going() {
    let env = setup().await;
    let (team_id, channel, _) = team(&env, "se-lead-done", &[("TL11", "Tech Lead"), ("Be11", "Backend Engineer")]).await;
    env.state.db.set_team_framework(&team_id, Some("bmad"), None).await.unwrap();
    behave("TL11", "Brief drafted for your read.\nDone: brief at `_bmad-output/brief-search/brief-search.md`.");
    // The PRD's turn kwnt starts after the Brief's `Done:` (fw-next-step-starts) leaves it open
    behave("TL11.next", "Requirements drafted for your read.");
    say_in(&env, &channel, "@TL11 add a search page").await;
    wait_for("TL11's turn", || async { !prompts_of("TL11").is_empty() }).await;
    settle(&env, &channel).await;

    let c = &changes(&env, &team_id).await[0];
    assert_eq!(c["framework_id"], "bmad");
    assert_eq!(
        statuses(c),
        [
            pair("brief", "done"),
            pair("prd", "now"),
            pair("ux", "upcoming"),
            pair("architecture", "upcoming"),
            pair("stories", "upcoming"),
            pair("story-plan", "upcoming"),
            pair("build", "upcoming"),
            pair("review", "upcoming"),
        ]
    );
    assert!(c["closed_at"].is_null(), "the lead's Done: on the Brief doesn't end the change: {c}");
}

/// Same team, stopping at every step: the lead's `Done:` on the Brief holds it for the person,
/// and the change stays open (today's behaviour).
#[tokio::test]
async fn the_leads_done_on_a_brief_that_stops_holds_it_for_the_person() {
    let env = setup().await;
    let (team_id, channel, _) = team(&env, "se-lead-hold", &[("TL12", "Tech Lead"), ("Be12", "Backend Engineer")]).await;
    env.state.db.set_team_framework(&team_id, Some("bmad"), Some("every")).await.unwrap();
    behave("TL12", "Brief drafted for your read.\nDone: brief at `_bmad-output/brief-search/brief-search.md`.");
    say_in(&env, &channel, "@TL12 add a search page").await;
    wait_for("TL12's turn", || async { !prompts_of("TL12").is_empty() }).await;
    settle(&env, &channel).await;

    let c = &changes(&env, &team_id).await[0];
    assert_eq!(statuses(c)[0], pair("brief", "waiting"));
    assert_eq!(statuses(c)[1], pair("prd", "upcoming"));
    assert_eq!(c["gate"]["step_id"], "brief", "{c}");
    assert!(c["closed_at"].is_null(), "{c}");
}

/// kwant default, "never": the lead plans and hands on, the builder works on the Build without
/// proof, and the change is still open with the Build `now`. Returns the team and its chat.
async fn build_in_progress(env: &Env, name: &str, lead: &str, dev: &str) -> (String, String) {
    let (team_id, channel, _) = team(env, name, &[(lead, "Tech Lead"), (dev, "Backend Engineer")]).await;
    env.state.db.set_team_instructions(&team_id, &coding_instructions()).await.unwrap();
    env.state.db.set_team_framework(&team_id, None, Some("never")).await.unwrap();
    behave(lead, &format!("Plan: change the handler, then test it.\n@{dev} please build it."));
    behave(&format!("{lead}.resume"), &format!("{dev} is on it."));
    behave(dev, "Changed the handler, still on it.");
    say_in(env, &channel, &format!("@{lead} fix the login button")).await;
    wait_for("the builder's turn", || async { !prompts_of(dev).is_empty() }).await;
    wait_for("the lead's resume", || async { lead_resumed(lead) }).await;
    settle(env, &channel).await;
    let c = &changes(env, &team_id).await[0];
    assert_eq!(statuses(c), [pair("plan", "done"), pair("build", "now")]);
    assert!(c["closed_at"].is_null(), "{c}");
    (team_id, channel)
}

/// The lead says `Done:` in the person's chat with `reply`; returns the change once it's quiet.
async fn lead_says_done(env: &Env, team_id: &str, channel: &str, lead: &str, reply: &str) -> Value {
    let before = prompts_of(lead).len();
    behave(lead, reply);
    say_in(env, channel, &format!("@{lead} where are we?")).await;
    wait_for("the lead's turn", || async { prompts_of(lead).len() > before }).await;
    settle(env, channel).await;
    changes(env, team_id).await[0].clone()
}

/// kwant default: the lead's closing `Done:` with the tests' result, after the builder's work,
/// still ends the change, the Build done (today's behaviour).
#[tokio::test]
async fn kwant_default_the_leads_closing_done_still_ends_the_change() {
    let env = setup().await;
    let (team_id, channel) = build_in_progress(&env, "se-lead-close", "TL13", "Be13").await;
    let c = lead_says_done(&env, &team_id, &channel, "TL13", "Be13 built it.\ntest result: ok. 4 passed; 0 failed\nDone: the login button works.").await;
    assert_eq!(statuses(&c), [pair("plan", "done"), pair("build", "done")]);
    assert_eq!(c["tests_passed"], true);
    assert!(!c["closed_at"].is_null(), "{c}");
}

/// kwant default: the lead's `Done:` while the builder's Build is still `now` ends the change,
/// the Build waiting without proof (today's behaviour).
#[tokio::test]
async fn kwant_default_the_leads_done_mid_build_still_ends_the_change() {
    let env = setup().await;
    let (team_id, channel) = build_in_progress(&env, "se-lead-mid", "TL14", "Be14").await;
    let c = lead_says_done(&env, &team_id, &channel, "TL14", "Stopping here for now.\nDone: Be14 changed the handler.").await;
    assert_eq!(statuses(&c), [pair("plan", "done"), pair("build", "waiting")]);
    assert!(!c["closed_at"].is_null(), "{c}");
}

// --- fw-next-step-starts (#1784): after a step's `Done:` the next step starts by itself ---

/// The prompts `name` got from kwnt's turn for the next step.
fn next_prompts(name: &str) -> Vec<String> {
    prompts_of(name).into_iter().filter(|p| p.contains("step is next")).collect()
}

/// The person's own messages in the chat.
async fn person_messages(env: &Env, channel: &str) -> usize {
    messages(env, channel).await.iter().filter(|m| m.sender_role == "user").count()
}

/// BMad Method, the lead wearing the Analyst and the PM hats: its `Done:` on the Brief moves the
/// change to the Requirements, and the lead's next turn starts at once with the Requirements block,
/// without a second message from the person.
#[tokio::test]
async fn after_the_briefs_done_the_leads_requirements_turn_starts_by_itself() {
    let env = setup().await;
    let (team_id, channel, _) = team(&env, "nx-bmad", &[("NxA", "Tech Lead"), ("NxB", "Backend Engineer")]).await;
    env.state.db.set_team_framework(&team_id, Some("bmad"), None).await.unwrap();
    behave("NxA", "Brief drafted.\nDone: brief at `_bmad-output/brief-search/brief-search.md`.");
    behave("NxA.next", "Requirements drafted for your read.");
    say_in(&env, &channel, "@NxA add a search page").await;
    wait_for("the lead's Requirements turn", || async { step_prompts("NxA").len() >= 2 }).await;
    settle(&env, &channel).await;

    let tl = step_prompts("NxA");
    assert_eq!(tl.len(), 2, "one Brief turn, then one Requirements turn: {tl:?}");
    assert!(tl[0].contains("step \"Brief\""), "{}", tl[0]);
    assert!(tl[1].contains("step \"Requirements\"") && tl[1].contains("Product manager (John) hat"), "{}", tl[1]);
    assert!(tl[1].contains("step is next"), "kwnt started it, nobody asked: {}", tl[1]);
    assert_eq!(person_messages(&env, &channel).await, 1, "the person wrote once");
    assert!(
        messages(&env, &channel).await.iter().any(|m| m.text.contains("Requirements drafted for your read.")),
        "the Requirements reply is in the chat"
    );
    let c = &changes(&env, &team_id).await[0];
    assert_eq!(statuses(c)[..3], [pair("brief", "done"), pair("prd", "now"), pair("ux", "upcoming")]);
    assert!(c["closed_at"].is_null(), "{c}");
    assert!(step_prompts("NxB").is_empty(), "the builder has no step yet");
}

/// Spec Kit with a product manager on the team: the lead's `Done:` on the Constitution moves the
/// change to Specify, which the product manager wears. The lead gets a turn that hands it on, and
/// the product manager starts Specify with its block: the lead wearing the later Plan doesn't skip
/// Specify on the turn that hands it on. (Where the lead's results turn leaves the change is the
/// skip rules', #1792, so it isn't asserted here.)
#[tokio::test]
async fn after_the_constitutions_done_specify_is_handed_on_by_itself() {
    let env = setup().await;
    let (team_id, channel, ids) = team(&env, "nx-spec", &[("NxC", "Tech Lead"), ("NxD", "Product Manager"), ("NxE", "Backend Engineer")]).await;
    env.state.db.set_team_framework(&team_id, Some("spec-kit"), Some("never")).await.unwrap();
    behave("NxC", "Constitution written.\nDone: the constitution is in `.specify/memory/constitution.md`.");
    behave("NxC.next", "@NxD please write the spec for the search page.");
    behave("NxC.resume", "NxD wrote the spec.");
    behave("NxD", "Spec written for your read.");
    say_in(&env, &channel, "@NxC add a search page").await;
    wait_for("the spec writer's turn", || async { !prompts_of("NxD").is_empty() }).await;
    wait_for("the lead's resume", || async { lead_resumed("NxC") }).await;
    settle(&env, &channel).await;

    let next = next_prompts("NxC");
    assert_eq!(next.len(), 1, "one turn hands Specify on: {next:?}");
    assert!(next[0].contains("It's @NxD's: hand it on to @NxD"), "it names Specify's bot: {}", next[0]);
    let d = step_prompts("NxD");
    assert_eq!(d.len(), 1, "the spec writer gets the Specify block once: {d:?}");
    assert!(d[0].contains("step \"Specify\""), "{}", d[0]);
    assert!(delegation_to(&env, &ids[0], &ids[1]).await.is_some(), "the lead handed Specify on");
    assert_eq!(person_messages(&env, &channel).await, 1, "the person wrote once");
    let c = &changes(&env, &team_id).await[0];
    assert_eq!(statuses(c)[0], pair("constitution", "done"));
    assert!(c["closed_at"].is_null(), "{c}");
}

/// kwant default, "never": the lead's `Done:` on the Plan without handing it on moves the change to
/// the Build. The lead's next turn hands the Build to the builder, whose `Done:` with the tests'
/// result ends the change, and nothing starts after that.
#[tokio::test]
async fn after_the_plans_done_the_build_starts_and_nothing_starts_after_the_end() {
    let env = setup().await;
    let (team_id, channel, ids) = team(&env, "nx-kwant", &[("NxG", "Tech Lead"), ("NxH", "Backend Engineer")]).await;
    env.state.db.set_team_instructions(&team_id, &coding_instructions()).await.unwrap();
    env.state.db.set_team_framework(&team_id, None, Some("never")).await.unwrap();
    behave("NxG", "Plan: change the button's handler, then test it.\nDone: the plan is above.");
    behave("NxG.next", "@NxH please build it.");
    behave("NxG.resume", "NxH built it and the tests pass.");
    behave("NxH", "Built it.\ntest result: ok. 4 passed; 0 failed\nDone: the login button works.");
    say_in(&env, &channel, "@NxG fix the login button").await;
    wait_for("the builder's turn", || async { !prompts_of("NxH").is_empty() }).await;
    wait_for("the lead's resume", || async { lead_resumed("NxG") }).await;
    settle(&env, &channel).await;

    assert!(delegation_to(&env, &ids[0], &ids[1]).await.is_some(), "the lead handed the Build on");
    let be = step_prompts("NxH");
    assert_eq!(be.len(), 1, "the builder gets the Build block once: {be:?}");
    assert!(be[0].contains("step \"Build\""), "{}", be[0]);
    let c = &changes(&env, &team_id).await[0];
    assert_eq!(statuses(c), [pair("plan", "done"), pair("build", "done")]);
    assert!(!c["closed_at"].is_null(), "{c}");
    assert_eq!(next_prompts("NxG").len(), 1, "one turn for the Build, none after the change ended");
    assert_eq!(prompts_of("NxG").len(), 3, "the lead's turn, its hand-on turn and its results turn");
    assert!(next_prompts("NxH").is_empty());
}

/// BMad stopping at every step: the lead's `Done:` on the Brief holds it on the person's card, and
/// no turn starts for the Requirements while the card waits.
#[tokio::test]
async fn nothing_starts_while_the_card_waits() {
    let env = setup().await;
    let (team_id, channel, _) = team(&env, "nx-every", &[("NxI", "Tech Lead"), ("NxJ", "Backend Engineer")]).await;
    env.state.db.set_team_framework(&team_id, Some("bmad"), Some("every")).await.unwrap();
    behave("NxI", "Brief drafted for your read.\nDone: brief at `_bmad-output/brief-search/brief-search.md`.");
    behave("NxI.next", "Requirements drafted.");
    say_in(&env, &channel, "@NxI add a search page").await;
    wait_for("the lead's turn", || async { !prompts_of("NxI").is_empty() }).await;
    settle(&env, &channel).await;

    let c = &changes(&env, &team_id).await[0];
    assert_eq!(statuses(c)[..2], [pair("brief", "waiting"), pair("prd", "upcoming")]);
    assert_eq!(c["gate"]["step_id"], "brief", "{c}");
    assert_eq!(prompts_of("NxI").len(), 1, "only the Brief's turn ran");
    assert!(next_prompts("NxI").is_empty() && next_prompts("NxJ").is_empty());
}

/// A reply without `Done:` finishes nothing, so nothing starts after it.
#[tokio::test]
async fn a_reply_without_done_starts_nothing() {
    let env = setup().await;
    let (team_id, channel, _) = team(&env, "nx-open", &[("NxK", "Tech Lead"), ("NxL", "Backend Engineer")]).await;
    env.state.db.set_team_framework(&team_id, Some("bmad"), None).await.unwrap();
    behave("NxK", "Brief drafted, still checking two numbers.");
    behave("NxK.next", "Requirements drafted.");
    say_in(&env, &channel, "@NxK add a search page").await;
    wait_for("the lead's turn", || async { !prompts_of("NxK").is_empty() }).await;
    settle(&env, &channel).await;

    let c = &changes(&env, &team_id).await[0];
    assert_eq!(statuses(c)[..2], [pair("brief", "now"), pair("prd", "upcoming")]);
    assert_eq!(prompts_of("NxK").len(), 1, "only the Brief's turn ran");
    assert!(next_prompts("NxK").is_empty());
}

// --- fw-steps-stay-in-order: a turn or a hand-off never skips a step nobody ran ---

/// A Coding pack team as in the reports (Lead, Frontend, Backend, QA) with `n` after each name.
async fn four_bot_team(env: &Env, name: &str, n: &str) -> (String, String, Vec<String>) {
    let (l, fe, be, qa) = (format!("FwL{n}"), format!("FwFe{n}"), format!("FwBe{n}"), format!("FwQa{n}"));
    team(env, name, &[(&l, "Tech Lead"), (&fe, "Frontend Engineer"), (&be, "Backend Engineer"), (&qa, "QA & Test Engineer")]).await
}

/// The chat's "Not sent to …" lines.
async fn refusals(env: &Env, channel: &str) -> Vec<String> {
    messages(env, channel).await.into_iter().map(|m| m.text).filter(|t| t.starts_with("Not sent to")).collect()
}

/// The person approves the change's waiting step on its card.
async fn approve_gate(env: &Env, team_id: &str, change: &Value) -> Value {
    let uri = format!("/api/teams/{team_id}/changes/{}/gate", change["change_id"].as_str().unwrap());
    let (s, v) = call(&env.app, "POST", &uri, Some(json!({"action": "approve"}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v
}

/// The person says `ask` to `bot` and the chat goes quiet; returns the team's one change.
async fn turn_of(env: &Env, team_id: &str, channel: &str, bot: &str, ask: &str) -> Value {
    let before = prompts_of(bot).len();
    say_in(env, channel, &format!("@{bot} {ask}")).await;
    wait_for("the bot's turn", || async { prompts_of(bot).len() > before }).await;
    settle(env, channel).await;
    let list = changes(env, team_id).await;
    assert_eq!(list.len(), 1, "{list:?}");
    list[0].clone()
}

/// Spec Kit's all steps, each with its status from `done` (the first ones), `now` and the rest upcoming.
fn spec_kit(done: usize, now: &str) -> Vec<(String, String)> {
    let all = methods::get("spec-kit").unwrap().tracks.all.clone();
    all.iter()
        .enumerate()
        .map(|(i, id)| {
            let status = if i < done {
                "done"
            } else if i == done {
                now
            } else {
                "upcoming"
            };
            pair(id, status)
        })
        .collect()
}

/// A Spec Kit change of `team_id` made straight in the store: its first `done` steps done and the
/// next one now (the earlier steps' turns aren't what these tests are about).
async fn spec_kit_change_at(env: &Env, team_id: &str, channel: &str, lead: &str, stop_mode: &str, done: usize) {
    let steps = spec_kit(done, "now").into_iter().map(|(id, status)| StepState { id, status, file_path: None, since: None }).collect();
    env.state
        .db
        .create_framework_change(&NewChange {
            team_id: team_id.into(),
            lead_bot_id: lead.into(),
            context_id: channel.into(),
            message_id: None,
            title: "add a settings page and dark mode".into(),
            framework_id: "spec-kit".into(),
            stop_mode: stop_mode.into(),
            path: "all".into(),
            path_by: "person".into(),
            fallback_reason: None,
            steps,
        })
        .await
        .unwrap();
}

/// #1780: Spec Kit, before_build, all steps, Specify now. The lead hands the work to the backend
/// bot (it wears Implement): the hand-off is refused with the step that comes first, and no step
/// is skipped. The steps then still run in order: the lead's `Done:` on its Specify moves to Clarify.
#[tokio::test]
async fn a_handoff_to_the_builder_at_specify_skips_no_step() {
    let env = setup().await;
    let (team_id, channel, _) = four_bot_team(&env, "fw-order-a", "1").await;
    env.state.db.set_team_framework(&team_id, Some("spec-kit"), Some("before_build")).await.unwrap();
    // #1784: the turn kwnt starts for the next step by itself says no `Done:` and hands nothing on
    behave("FwL1.next", "On the next step now.");
    behave("FwL1", "Constitution drafted.\nDone: constitution at `.specify/memory/constitution.md`.");
    let c = turn_of(&env, &team_id, &channel, "FwL1", "add a todo command line app").await;
    assert_eq!(statuses(&c), spec_kit(1, "now"), "the lead's Done: on its Constitution moves to Specify");

    behave("FwL1", "@FwBe1 please write the spec and build the todo app.");
    behave("FwL1.resume", "FwBe1 is on it.");
    let c = turn_of(&env, &team_id, &channel, "FwL1", "go on").await;
    assert_eq!(statuses(&c), spec_kit(1, "now"), "a hand-off skips nothing: {c}");
    assert!(prompts_of("FwBe1").is_empty(), "the builder doesn't start while Specify..Analyze haven't run");
    assert_eq!(refusals(&env, &channel).await, ["Not sent to FwBe1: the Specify comes first (FwL1's step)"]);
    assert!(c["closed_at"].is_null(), "{c}");

    behave("FwL1", "Spec written.\nDone: spec at `specs/001-todo/spec.md`.");
    let c = turn_of(&env, &team_id, &channel, "FwL1", "go on with the spec").await;
    assert_eq!(statuses(&c), spec_kit(2, "now"), "Clarify runs next");
}

/// lead-hears-who-wasnt-sent: a hand-off refused because an earlier step comes first starts no turn
/// that tells the lead who wasn't sent, also with keep-going turns on.
#[tokio::test]
async fn a_handoff_held_for_an_earlier_step_starts_no_extra_turn() {
    let env = setup().await;
    env.state.db.set_setting("keep_going_turns", "2").await.unwrap();
    let (team_id, channel, _) = four_bot_team(&env, "fw-unsent", "70").await;
    env.state.db.set_team_framework(&team_id, Some("spec-kit"), Some("before_build")).await.unwrap();
    behave("FwL70.next", "On the next step now.");
    behave("FwL70", "Constitution drafted.\nDone: constitution at `.specify/memory/constitution.md`.");
    turn_of(&env, &team_id, &channel, "FwL70", "add a todo command line app").await;
    behave("FwL70", "@FwBe70 please write the spec and build the todo app.");
    turn_of(&env, &team_id, &channel, "FwL70", "go on").await;
    assert_eq!(refusals(&env, &channel).await, ["Not sent to FwBe70: the Specify comes first (FwL70's step)"]);
    assert!(prompts_of("FwL70").iter().all(|p| !p.contains("[kwnt: Not sent to ")), "the step's own turn goes on, not the lead");
}

/// #1780, a turn: Spec Kit, never, Specify now; the person asks the backend bot directly. Its turn
/// moves no step (Clarify..Analyze come first) and it gets no Implement block.
#[tokio::test]
async fn a_later_bots_turn_at_specify_skips_no_step() {
    let env = setup().await;
    let (team_id, channel, ids) = four_bot_team(&env, "fw-order-a2", "2").await;
    env.state.db.set_team_framework(&team_id, Some("spec-kit"), Some("never")).await.unwrap();
    spec_kit_change_at(&env, &team_id, &channel, &ids[0], "never", 1).await;
    behave("FwBe2", "Built the todo app.");
    let c = turn_of(&env, &team_id, &channel, "FwBe2", "add the todo app now").await;
    assert_eq!(statuses(&c), spec_kit(1, "now"), "a later step's turn skips nothing: {c}");
    assert!(step_prompts("FwBe2").is_empty(), "no Implement block before its turn: {:?}", step_prompts("FwBe2"));
}

/// #1781: OpenSpec, before_build, all steps. The person approves Propose: Apply is now, and the
/// lead's next turn (it wears Archive) neither marks Apply done nor skips Verify, nor gets an
/// Archive block. Apply is done once its builder did it, then Verify is now.
#[tokio::test]
async fn after_propose_is_approved_apply_runs_before_verify_and_archive() {
    let env = setup().await;
    let (team_id, channel, _) = four_bot_team(&env, "fw-order-b", "3").await;
    env.state.db.set_team_framework(&team_id, Some("openspec"), Some("before_build")).await.unwrap();
    let open_spec = |now: &str| {
        let ids = ["explore", "propose", "apply", "verify", "archive"];
        let at = ids.iter().position(|i| *i == now).unwrap();
        ids.iter().enumerate().map(|(i, id)| pair(id, if i < at { "done" } else if i == at { "now" } else { "upcoming" })).collect::<Vec<_>>()
    };
    // #1784: the turn kwnt starts for the next step by itself says no `Done:` and hands nothing on
    behave("FwL3.next", "On the next step now.");
    behave("FwL3", "Explored it with you.\nDone: explore notes above.");
    let c = turn_of(&env, &team_id, &channel, "FwL3", "add a dark mode").await;
    assert_eq!(statuses(&c), open_spec("propose"));
    behave("FwL3", "Proposal ready.\nDone: proposal at `openspec/changes/add-dark-mode/`.");
    let c = turn_of(&env, &team_id, &channel, "FwL3", "go on").await;
    assert_eq!(statuses(&c)[1], pair("propose", "waiting"), "{c}");

    // The lead carries on from the card and hands Apply to the builder
    behave("FwL3", "Approved, so: @FwBe3 please apply the proposal.");
    behave("FwBe3", "Applied it.\ntest result: ok. 3 passed; 0 failed\nDone: dark mode built.");
    behave("FwL3.resume", "FwBe3 applied it.");
    let v = approve_gate(&env, &team_id, &c).await;
    assert_eq!(statuses(&v), open_spec("apply"));
    wait_for("FwBe3's turn", || async { !prompts_of("FwBe3").is_empty() }).await;
    wait_for("the lead's resume", || async { lead_resumed("FwL3") }).await;
    settle(&env, &channel).await;

    let c = &changes(&env, &team_id).await[0];
    assert_eq!(statuses(c), open_spec("verify"), "Apply done by its builder, Verify next, nothing skipped: {c}");
    assert!(c["closed_at"].is_null(), "{c}");
    assert!(step_prompts("FwL3").iter().all(|p| !p.contains("step \"Archive\"")), "no Archive block before Apply and Verify ran");
    let be = step_prompts("FwBe3");
    assert!(!be.is_empty() && be[0].contains("step \"Apply\""), "the builder gets the Apply block: {be:?}");
}

/// #1783: Spec Kit, before_build, Analyze (the QA bot's step) now. The lead stands in and ends
/// with "Done: … The next step is Implement": Analyze waits for the person (before_build stops
/// after it), the change stays open, and the approval makes Implement now.
#[tokio::test]
async fn the_leads_done_on_analyze_keeps_the_change_open() {
    let env = setup().await;
    let (team_id, channel, ids) = four_bot_team(&env, "fw-order-c", "4").await;
    env.state.db.set_team_framework(&team_id, Some("spec-kit"), Some("before_build")).await.unwrap();
    spec_kit_change_at(&env, &team_id, &channel, &ids[0], "before_build", 6).await;
    // #1784: the turn kwnt starts for the next step by itself says no `Done:` and hands nothing on
    behave("FwL4.next", "On the next step now.");
    behave("FwL4", "Analysis complete.\nDone: analysis complete, no critical issues. The next step is Implement on `feature/dark-mode-settings`.");
    let c = turn_of(&env, &team_id, &channel, "FwL4", "where are we?").await;
    assert_eq!(statuses(&c), spec_kit(6, "waiting"), "the Analyze waits for the person: {c}");
    assert_eq!(c["gate"]["step_id"], "analyze", "{c}");
    assert!(c["closed_at"].is_null(), "the lead's Done: on Analyze doesn't end the change: {c}");

    behave("FwL4", "Approved: the build is next.");
    let v = approve_gate(&env, &team_id, &c).await;
    assert_eq!(statuses(&v), spec_kit(7, "now"), "Implement is now");
    settle(&env, &channel).await;
    let c = &changes(&env, &team_id).await[0];
    assert_eq!(statuses(c), spec_kit(7, "now"), "{c}");
    assert!(c["closed_at"].is_null(), "{c}");
}

/// #1783, no stop: Spec Kit, never, Checklist (the QA bot's step) now. The lead's `Done:` on it
/// finishes the Checklist and Tasks is now; the change stays open.
#[tokio::test]
async fn the_leads_done_on_a_step_it_stood_in_for_finishes_that_step() {
    let env = setup().await;
    let (team_id, channel, ids) = four_bot_team(&env, "fw-order-c2", "5").await;
    env.state.db.set_team_framework(&team_id, Some("spec-kit"), Some("never")).await.unwrap();
    spec_kit_change_at(&env, &team_id, &channel, &ids[0], "never", 4).await;
    // #1784: the turn kwnt starts for the next step by itself says no `Done:` and hands nothing on
    behave("FwL5.next", "On the next step now.");
    behave("FwL5", "Checklist written.\nDone: checklist at `specs/001-settings/checklists/ux.md`.");
    let c = turn_of(&env, &team_id, &channel, "FwL5", "where are we?").await;
    assert_eq!(statuses(&c), spec_kit(5, "now"), "{c}");
    assert!(c["closed_at"].is_null(), "{c}");
}

/// QA F1: Spec Kit, before_build, Specify now, with a Product Manager (it wears Specify and
/// Clarify). The lead hands Specify to it, it ends with `Done:` (Clarify now), and the lead's resume
/// recaps "Done: the spec is written": that recap finishes no step, Clarify stays now, and the
/// change stays open.
#[tokio::test]
async fn the_leads_recap_after_a_handoff_finishes_no_step() {
    let env = setup().await;
    let (team_id, channel, ids) =
        team(&env, "fw-order-f1", &[("FwL6", "Tech Lead"), ("FwPm6", "Product Manager"), ("FwBe6", "Backend Engineer"), ("FwQa6", "QA & Test Engineer")]).await;
    env.state.db.set_team_framework(&team_id, Some("spec-kit"), Some("before_build")).await.unwrap();
    spec_kit_change_at(&env, &team_id, &channel, &ids[0], "before_build", 1).await;
    // #1784: the turn kwnt starts for the next step by itself says no `Done:` and hands nothing on
    behave("FwL6.next", "On the next step now.");
    behave("FwL6", "@FwPm6 please write the spec for the todo app.");
    behave("FwPm6", "Spec written.\nDone: spec at `specs/001-todo/spec.md`.");
    behave("FwL6.resume", "FwPm6 wrote the spec.\nDone: the spec is written.");
    say_in(&env, &channel, "@FwL6 go on with the spec").await;
    wait_for("FwPm6's turn", || async { !prompts_of("FwPm6").is_empty() }).await;
    wait_for("the lead's resume", || async { lead_resumed("FwL6") }).await;
    settle(&env, &channel).await;

    let pm = step_prompts("FwPm6");
    assert!(!pm.is_empty() && pm[0].contains("step \"Specify\""), "the spec bot gets the Specify block: {pm:?}");
    assert!(refusals(&env, &channel).await.is_empty());
    let c = &changes(&env, &team_id).await[0];
    assert_eq!(statuses(c), spec_kit(2, "now"), "Specify done by its bot, Clarify still now after the lead's recap: {c}");
    assert!(c["closed_at"].is_null(), "the recap doesn't end the change: {c}");
}

// ── held-results-turn-keeps-its-mark ───────────────────────────────────────────

/// Spec Kit, before_build, Specify now: the lead `Hr<n>` hands the spec to the Product Manager
/// (`HrPm<n>`), who reports `spec` without a `Done:`, so Specify stays now. The lead's turn with that
/// result says `resume`. Returns the team, its channel and the lead's id.
async fn spec_handed_on(env: &Env, n: &str, spec: &str, resume: &str) -> (String, String, String) {
    let (lead, pm, be) = (format!("Hr{n}"), format!("HrPm{n}"), format!("HrBe{n}"));
    let (team_id, channel, ids) = team(env, &format!("held-{n}"), &[(&lead, "Tech Lead"), (&pm, "Product Manager"), (&be, "Backend Engineer")]).await;
    env.state.db.set_team_framework(&team_id, Some("spec-kit"), Some("before_build")).await.unwrap();
    spec_kit_change_at(env, &team_id, &channel, &ids[0], "before_build", 1).await;
    behave(&lead, &format!("@{pm} please write the spec for the boat page."));
    behave(&pm, spec);
    behave(&format!("{lead}.resume"), resume);
    say_in(env, &channel, &format!("@{lead} go on with the spec")).await;
    (team_id, channel, ids[0].clone())
}

/// How many turns `name` got with its hand-offs' results.
fn results_turns(name: &str) -> usize {
    prompts_of(name).iter().filter(|p| p.contains("finished the task you delegated")).count()
}

/// The one turn that waits in `env`.
async fn waiting_turn(env: &Env, reason: &str) -> kwnt::db::parked::ParkedTurn {
    let waits = || async { env.state.db.list_parked().await.unwrap().into_iter().filter(|p| p.status == "pending").collect::<Vec<_>>() };
    wait_for("the turn to wait", || async { !waits().await.is_empty() }).await;
    let rows = waits().await;
    assert_eq!(rows.iter().map(|p| p.reason.as_str()).collect::<Vec<_>>(), [reason], "{rows:?}");
    rows[0].clone()
}

/// The lead's results turn that waited runs now and says "Done: the spec is written.": that recaps the
/// teammate's work, so Specify is still now and the change still open.
async fn the_held_recap_finishes_no_step(env: &Env, n: &str, team_id: &str, channel: &str) {
    let lead = format!("Hr{n}");
    let before = prompts_of(&lead).len();
    let soon = chrono::Utc::now() + chrono::Duration::minutes(10);
    assert_eq!(kwnt::server::parked::run_due(&env.state, soon).await, 1, "the turn that waited runs");
    wait_for("the lead's turn after the wait", || async { prompts_of(&lead).len() > before }).await;
    settle(env, channel).await;
    let said = messages(env, channel).await;
    assert!(said.iter().rfind(|m| m.sender_role == "kwant").is_some_and(|m| m.text.contains("Done: the spec is written.")), "{said:?}");
    let c = &changes(env, team_id).await[0];
    assert_eq!(statuses(c), spec_kit(1, "now"), "the lead's recap finishes no step after a wait either: {c}");
    assert!(c["closed_at"].is_null(), "nor does it end the change: {c}");
}

/// The id of the lead's turn with the results, which its fake keeps running.
async fn running_results_turn(env: &Env, n: &str, lead_id: &str, channel: &str) -> String {
    let lead = format!("Hr{n}");
    wait_for("the lead's turn with the results", || async { results_turns(&lead) == 1 }).await;
    let turns = env.state.turns.active_turns();
    turns.into_iter().find(|t| t.kwant_id == lead_id && t.context_id == channel).expect("the lead's turn runs").turn_id
}

/// A usage limit stops the lead's results turn, and kwant itself restarts before the limit is over.
#[tokio::test]
async fn a_results_turn_a_limit_held_still_finishes_no_step() {
    let env = setup().await;
    let hit = env.data.join("limit-hit");
    let (team_id, channel, _) =
        spec_handed_on(&env, "1", "The spec is in the thread.", &format!("LIMIT:{}\nHrPm1 wrote it.\nDone: the spec is written.", hit.display())).await;
    let row = waiting_turn(&env, "usage_limit").await;
    settle(&env, &channel).await;
    let over = (row.retry_at - chrono::Utc::now()).to_std().unwrap_or_default() + Duration::from_millis(1200);
    tokio::time::sleep(over).await;

    let state = state_of(&env.data, Database::init(&env.data).await.unwrap());
    let restarted = Env { app: create_router(state.clone()), state, data: env.data.clone(), _tmp: tempfile::tempdir().unwrap() };
    the_held_recap_finishes_no_step(&restarted, "1", &team_id, &channel).await;
}

/// The lead's monthly budget is used up while its teammate works.
#[tokio::test]
async fn a_results_turn_a_budget_held_still_finishes_no_step() {
    let env = setup().await;
    let release = env.data.join("spec-written");
    let (team_id, channel, lead) =
        spec_handed_on(&env, "2", &format!("WAIT:{}\nThe spec is in the thread.", release.display()), "HrPm2 wrote it.\nDone: the spec is written.").await;
    wait_for("HrPm2's turn", || async { !prompts_of("HrPm2").is_empty() }).await;
    set_budget(&env, &lead, 1000).await;
    kwnt::server::bot_budget::book(&env.state, &lead, 1000, 0.0, true).await;
    std::fs::write(&release, "").unwrap();
    waiting_turn(&env, "bot_budget").await;
    settle(&env, &channel).await;

    set_budget(&env, &lead, 1_000_000).await;
    the_held_recap_finishes_no_step(&env, "2", &team_id, &channel).await;
}

async fn set_budget(env: &Env, bot: &str, tokens: u64) {
    let (s, v) = call(&env.app, "POST", &format!("/api/kwants/{bot}/budget"), Some(json!({"budget_tokens": tokens}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
}

/// kwant restarts in the middle of the lead's results turn.
#[tokio::test]
async fn a_results_turn_a_restart_cut_off_still_finishes_no_step() {
    let env = setup().await;
    let release = env.data.join("go-on");
    let resume = format!("WAIT:{}\nHrPm3 wrote it.\nDone: the spec is written.", release.display());
    let (team_id, channel, lead) = spec_handed_on(&env, "3", "The spec is in the thread.", &resume).await;
    let turn = running_results_turn(&env, "3", &lead, &channel).await;
    let record = env.state.db.running_turn(&turn).await.unwrap().expect("what a restart finds of the turn");
    std::fs::write(&release, "").unwrap();
    settle(&env, &channel).await;

    let _ = env.state.db.take_running_turns().await;
    env.state.db.add_running_turn(&record).await.unwrap();
    assert_eq!(kwnt::server::routes::interrupt_running_turns(&env.state).await, 1);
    waiting_turn(&env, "restart").await;
    the_held_recap_finishes_no_step(&env, "3", &team_id, &channel).await;
}

/// The lead's results turn ends on a browser step the busy browser refused.
#[tokio::test]
async fn a_results_turn_a_busy_browser_held_still_finishes_no_step() {
    let env = setup().await;
    let release = env.data.join("go-on");
    let resume = format!("WAIT:{}\nHrPm4 wrote it.\nDone: the spec is written.", release.display());
    let (team_id, channel, lead) = spec_handed_on(&env, "4", "The spec is in the thread.", &resume).await;
    let turn = running_results_turn(&env, "4", &lead, &channel).await;
    kwnt::server::busy_retry::note(&turn, "browser_act", &json!({"action": "scroll"}), true);
    std::fs::write(&release, "").unwrap();
    waiting_turn(&env, "browser_busy_1").await;
    settle(&env, &channel).await;
    the_held_recap_finishes_no_step(&env, "4", &team_id, &channel).await;
}

/// The lead's results turn ends by asking the person to pick, so it is decided first, and that second go
/// hits a usage limit.
#[tokio::test]
async fn a_results_turns_second_go_a_limit_held_still_finishes_no_step() {
    let env = setup().await;
    let hit = env.data.join("limit-hit");
    behave("Hr6.decide", &format!("LIMIT:{}\nI went with the short one.\nDone: the spec is written.", hit.display()));
    let ask = "HrPm6 wrote three versions.\n\nTwo decisions for you:\n1. A, B or C?\n2. Short or long?";
    let (team_id, channel, _) = spec_handed_on(&env, "6", "The spec is in the thread.", ask).await;
    let row = waiting_turn(&env, "usage_limit").await;
    assert!(row.prompt.contains("[Decide first]"), "it is the second go that waits: {}", row.prompt);
    settle(&env, &channel).await;
    let over = (row.retry_at - chrono::Utc::now()).to_std().unwrap_or_default() + Duration::from_millis(1200);
    tokio::time::sleep(over).await;
    the_held_recap_finishes_no_step(&env, "6", &team_id, &channel).await;
}

/// The person's own message waited: the lead's `Done:` to it finishes the step, as without the wait.
#[tokio::test]
async fn the_persons_own_message_a_limit_held_still_finishes_the_step() {
    let env = setup().await;
    let (team_id, channel, ids) = team(&env, "held-5", &[("Hr5", "Tech Lead"), ("HrBe5", "Backend Engineer"), ("HrQa5", "QA & Test Engineer")]).await;
    env.state.db.set_team_framework(&team_id, Some("spec-kit"), Some("never")).await.unwrap();
    spec_kit_change_at(&env, &team_id, &channel, &ids[0], "never", 4).await;
    let hit = env.data.join("limit-hit");
    // #1784: the turn kwnt starts for the next step by itself says no `Done:` and hands nothing on
    for bot in ["Hr5", "HrBe5", "HrQa5"] {
        behave(&format!("{bot}.next"), "On the next step now.");
    }
    behave("Hr5", &format!("LIMIT:{}\nChecklist written.\nDone: the checklist is written.", hit.display()));
    say_in(&env, &channel, "@Hr5 where are we?").await;
    let row = waiting_turn(&env, "usage_limit").await;
    settle(&env, &channel).await;
    assert_eq!(statuses(&changes(&env, &team_id).await[0]), spec_kit(4, "now"), "nothing moves while it waits");
    let over = (row.retry_at - chrono::Utc::now()).to_std().unwrap_or_default() + Duration::from_millis(1200);
    tokio::time::sleep(over).await;

    assert_eq!(kwnt::server::parked::run_due(&env.state, chrono::Utc::now() + chrono::Duration::minutes(10)).await, 1);
    wait_for("the lead's turn after the wait", || async { prompts_of("Hr5").len() >= 2 }).await;
    settle(&env, &channel).await;
    let c = &changes(&env, &team_id).await[0];
    assert_eq!(statuses(c), spec_kit(5, "now"), "{c}");
    assert!(c["closed_at"].is_null(), "{c}");
}

// ── a-lead-hands-on-after-a-wait ────────────────────────────────────────────────────────────

/// The hand-offs the lead `lead_id` started, oldest first.
async fn handed_on_by(env: &Env, lead_id: &str) -> Vec<kwnt::db::threads::Delegation> {
    let mut all = env.state.db.list_delegations(Some(lead_id), None, 20).await.unwrap();
    all.sort_by_key(|d| d.created_at);
    all
}

/// A team without a Framework: the lead `Ho<n>` and `HoBen<n>`, who answers "Built.". Returns the
/// channel and the lead's id.
async fn lead_and_ben(env: &Env, n: &str) -> (String, String) {
    let (lead, ben) = (format!("Ho{n}"), format!("HoBen{n}"));
    let (_, channel, ids) = team(env, &format!("hands-on-{n}"), &[(&lead, "Team Lead"), (&ben, "Web Developer")]).await;
    behave(&ben, "Built.");
    behave(&format!("{lead}.resume"), "The page is up.");
    (channel, ids[0].clone())
}

/// Runs what waits in `env` now.
async fn run_what_waits(env: &Env) {
    let soon = chrono::Utc::now() + chrono::Duration::minutes(10);
    assert_eq!(kwnt::server::parked::run_due(&env.state, soon).await, 1, "the turn that waited runs");
}

/// The lead's turn that waited runs now and says "@HoBen<n> please build it.": Ben gets that once,
/// with the person's own words and without what kwant wrote around them, and the lead hears of it.
async fn ben_gets_it_once(env: &Env, n: &str, channel: &str, lead_id: &str) {
    assert!(handed_on_by(env, lead_id).await.is_empty(), "nobody starts while it waits");
    run_what_waits(env).await;
    wait_for("the hand-off to Ben", || async { !handed_on_by(env, lead_id).await.is_empty() }).await;
    wait_for("the lead's turn with Ben's result", || async { lead_resumed(&format!("Ho{n}")) }).await;
    settle(env, channel).await;
    let tasks: Vec<String> = handed_on_by(env, lead_id).await.into_iter().map(|d| d.task).collect();
    assert_eq!(tasks.len(), 1, "Ben starts once: {tasks:?}");
    assert!(tasks[0].starts_with("The user asked in the team channel:\n@Ho") && tasks[0].contains("we need a page for the boat"), "{}", tasks[0]);
    assert!(tasks[0].contains("please build it") && !tasks[0].contains("[kwnt "), "{}", tasks[0]);
    assert_eq!(prompts_of(&format!("HoBen{n}")).len(), 1);
}

/// Waits until the usage limit `row` waits for is over.
async fn limit_over(row: &kwnt::db::parked::ParkedTurn) {
    let over = (row.retry_at - chrono::Utc::now()).to_std().unwrap_or_default() + Duration::from_millis(1200);
    tokio::time::sleep(over).await;
}

#[tokio::test]
async fn a_lead_hands_on_after_a_usage_limit() {
    let env = setup().await;
    let (channel, lead) = lead_and_ben(&env, "1").await;
    behave("Ho1", &format!("LIMIT:{}\n@HoBen1 please build it.", env.data.join("limit-hit").display()));
    say_in(&env, &channel, "@Ho1 we need a page for the boat").await;
    let row = waiting_turn(&env, "usage_limit").await;
    settle(&env, &channel).await;
    limit_over(&row).await;
    ben_gets_it_once(&env, "1", &channel, &lead).await;
}

#[tokio::test]
async fn a_lead_hands_on_after_its_budget() {
    let env = setup().await;
    let (channel, lead) = lead_and_ben(&env, "2").await;
    behave("Ho2", "@HoBen2 please build it.");
    set_budget(&env, &lead, 1000).await;
    kwnt::server::bot_budget::book(&env.state, &lead, 1000, 0.0, true).await;
    say_in(&env, &channel, "@Ho2 we need a page for the boat").await;
    waiting_turn(&env, "bot_budget").await;
    settle(&env, &channel).await;
    set_budget(&env, &lead, 1_000_000).await;
    ben_gets_it_once(&env, "2", &channel, &lead).await;
}

#[tokio::test]
async fn a_lead_hands_on_after_a_restart() {
    let env = setup().await;
    let (channel, lead) = lead_and_ben(&env, "3").await;
    let release = env.data.join("go-on");
    behave("Ho3", &format!("WAIT:{}\n@HoBen3 please build it.", release.display()));
    say_in(&env, &channel, "@Ho3 we need a page for the boat").await;
    wait_for("the lead's turn", || async { !prompts_of("Ho3").is_empty() }).await;
    let turn = env.state.turns.active_turns().into_iter().find(|t| t.kwant_id == lead).expect("the lead's turn runs").turn_id;
    let record = env.state.db.running_turn(&turn).await.unwrap().expect("what a restart finds of the turn");
    env.state.turns.cancel(Some(&channel));
    settle(&env, &channel).await;
    std::fs::write(&release, "").unwrap();

    let _ = env.state.db.take_running_turns().await;
    env.state.db.add_running_turn(&record).await.unwrap();
    let state = state_of(&env.data, Database::init(&env.data).await.unwrap());
    let restarted = Env { app: create_router(state.clone()), state, data: env.data.clone(), _tmp: tempfile::tempdir().unwrap() };
    assert_eq!(kwnt::server::routes::interrupt_running_turns(&restarted.state).await, 1);
    waiting_turn(&restarted, "restart").await;
    ben_gets_it_once(&restarted, "3", &channel, &lead).await;
}

/// The reply that ended on the busy step already handed work to Ben, who is on it. The run after the
/// wait says the same again: Ben still starts once.
#[tokio::test]
async fn a_busy_browsers_second_run_starts_nobody_twice() {
    let env = setup().await;
    let (channel, lead) = lead_and_ben(&env, "4").await;
    let (go_on, built) = (env.data.join("go-on"), env.data.join("built"));
    behave("Ho4", &format!("WAIT:{}\n@HoBen4 please build it.", go_on.display()));
    behave("HoBen4", &format!("WAIT:{}\nBuilt.", built.display()));
    say_in(&env, &channel, "@Ho4 we need a page for the boat").await;
    wait_for("the lead's turn", || async { !prompts_of("Ho4").is_empty() }).await;
    let turn = env.state.turns.active_turns().into_iter().find(|t| t.kwant_id == lead).expect("the lead's turn runs").turn_id;
    kwnt::server::busy_retry::note(&turn, "browser_act", &json!({"action": "scroll"}), true);
    std::fs::write(&go_on, "").unwrap();
    waiting_turn(&env, "browser_busy_1").await;
    wait_for("Ben's turn", || async { !prompts_of("HoBen4").is_empty() }).await;
    wait_for("the first reply's work to end", || async { !env.state.turns.has_job(&channel) }).await;

    run_what_waits(&env).await;
    wait_for("the lead's second run", || async { prompts_of("Ho4").len() == 2 }).await;
    wait_for("the second run to end", || async { !env.state.turns.has_job(&channel) }).await;
    std::fs::write(&built, "").unwrap();
    wait_for("the lead's turn with Ben's result", || async { lead_resumed("Ho4") }).await;
    settle(&env, &channel).await;
    assert_eq!(handed_on_by(&env, &lead).await.len(), 1);
    assert_eq!(prompts_of("HoBen4").len(), 1);
}

/// The lead's reply hands work to Ben and ends by asking the person to pick, so it is decided first. That
/// second go hits a usage limit: the reply goes out as it was, and Ben starts. When the second go runs
/// after the wait and names Ben again in other words, he gets no second task.
#[tokio::test]
async fn a_second_go_after_a_limit_starts_nobody_twice() {
    let env = setup().await;
    let (channel, lead) = lead_and_ben(&env, "8").await;
    behave("Ho8", "@HoBen8 please build it.\n\nTwo decisions for you:\n1. A, B or C?\n2. Short or long?");
    behave("Ho8.decide", &format!("LIMIT:{}\n@HoBen8 please build the short one.", env.data.join("limit-hit").display()));
    // Ben stays on it, so the lead's turn with his result doesn't drop what waits
    let built = env.data.join("built");
    behave("HoBen8", &format!("WAIT:{}\nBuilt.", built.display()));
    say_in(&env, &channel, "@Ho8 we need a page for the boat").await;
    let second_go = || async { env.state.db.list_parked().await.unwrap().into_iter().find(|p| p.prompt.contains("[Decide first]")) };
    wait_for("the second go to wait", || async { second_go().await.is_some() }).await;
    wait_for("the first reply's work to end", || async { !env.state.turns.has_job(&channel) }).await;
    assert_eq!(handed_on_by(&env, &lead).await.len(), 1, "the reply as it was hands on");
    limit_over(&second_go().await.unwrap()).await;

    // Ben's own turn may have met the same limit: it runs with the second go, or a moment later
    let soon = chrono::Utc::now() + chrono::Duration::minutes(10);
    wait_for("Ben's turn and the second go", || async {
        kwnt::server::parked::run_due(&env.state, soon).await;
        prompts_of("Ho8").len() == 3 && !prompts_of("HoBen8").is_empty()
    })
    .await;
    wait_for("the second go to end", || async { !env.state.turns.has_job(&channel) }).await;
    assert!(messages(&env, &channel).await.iter().any(|m| m.text.contains("please build the short one")), "it ran");
    std::fs::write(&built, "").unwrap();
    wait_for("the lead's turn with Ben's result", || async { lead_resumed("Ho8") }).await;
    settle(&env, &channel).await;
    assert_eq!(handed_on_by(&env, &lead).await.len(), 1);
    assert_eq!(prompts_of("HoBen8").len(), 1);
}

/// The person presses Stop while the lead's turn runs again: nobody starts.
#[tokio::test]
async fn a_lead_stopped_in_its_run_after_a_wait_starts_nobody() {
    let env = setup().await;
    let (channel, lead) = lead_and_ben(&env, "5").await;
    behave("Ho5", &format!("LIMIT:{}\n@HoBen5 please build it.", env.data.join("limit-hit").display()));
    say_in(&env, &channel, "@Ho5 we need a page for the boat").await;
    let row = waiting_turn(&env, "usage_limit").await;
    settle(&env, &channel).await;
    limit_over(&row).await;
    let release = env.data.join("go-on");
    behave("Ho5", &format!("WAIT:{}\n@HoBen5 please build it.", release.display()));
    run_what_waits(&env).await;
    wait_for("the lead's second run", || async { prompts_of("Ho5").len() == 2 }).await;
    assert!(env.state.turns.stop(&channel) > 0);
    std::fs::write(&release, "").unwrap();
    settle(&env, &channel).await;
    assert!(handed_on_by(&env, &lead).await.is_empty());
    assert!(prompts_of("HoBen5").is_empty());
}

/// The lead's turn with Ben's result waited, and its reply only says who did it: that starts nobody
/// again, as without the wait.
#[tokio::test]
async fn a_held_summary_that_credits_a_teammate_starts_nobody() {
    let env = setup().await;
    let (channel, lead) = lead_and_ben(&env, "6").await;
    behave("Ho6", "@HoBen6 please build it.");
    behave("Ho6.resume", &format!("LIMIT:{}\n@HoBen6 delivered the page.", env.data.join("limit-hit").display()));
    say_in(&env, &channel, "@Ho6 we need a page for the boat").await;
    let row = waiting_turn(&env, "usage_limit").await;
    settle(&env, &channel).await;
    limit_over(&row).await;
    run_what_waits(&env).await;
    wait_for("the summary", || async { messages(&env, &channel).await.iter().any(|m| m.text.contains("@HoBen6 delivered the page.")) }).await;
    settle(&env, &channel).await;
    assert_eq!(handed_on_by(&env, &lead).await.len(), 1);
    assert_eq!(prompts_of("HoBen6").len(), 1);
}

/// The lead's `Done:` after the wait finishes the step, and the next one starts by itself.
#[tokio::test]
async fn the_next_step_starts_after_a_wait() {
    let env = setup().await;
    let bots = ["Ho7", "HoBe7", "HoQa7"];
    let (team_id, channel, ids) = team(&env, "hands-on-7", &[(bots[0], "Tech Lead"), (bots[1], "Backend Engineer"), (bots[2], "QA & Test Engineer")]).await;
    env.state.db.set_team_framework(&team_id, Some("spec-kit"), Some("never")).await.unwrap();
    spec_kit_change_at(&env, &team_id, &channel, &ids[0], "never", 4).await;
    for bot in bots {
        behave(&format!("{bot}.next"), "On the next step now.");
    }
    behave("Ho7", &format!("LIMIT:{}\nChecklist written.\nDone: the checklist is written.", env.data.join("limit-hit").display()));
    say_in(&env, &channel, "@Ho7 where are we?").await;
    let row = waiting_turn(&env, "usage_limit").await;
    settle(&env, &channel).await;
    limit_over(&row).await;
    run_what_waits(&env).await;
    let next = || bots.iter().flat_map(|b| prompts_of(b)).filter(|p| p.contains(kwnt::server::stage_engine::NEXT_STEP)).count();
    wait_for("the next step's turn", || async { next() > 0 }).await;
    settle(&env, &channel).await;
    assert_eq!(next(), 1, "it starts once");
    assert_eq!(statuses(&changes(&env, &team_id).await[0]), spec_kit(5, "now"));
}

// ── framework-runs-itself ───────────────────────────────────────────────────────────────────

/// The prompts `name` got from the watchdog.
fn carry_ons(name: &str) -> Vec<String> {
    prompts_of(name).into_iter().filter(|p| p.contains("Carry on with the")).collect()
}

/// The day it broke (Dec 16, 16:31): a Superpowers lead on "never" ended Brainstorm with `Done:`
/// on its second line and about 1,000 characters after it. The Plan turn starts by itself, and the
/// Brainstorm block didn't ask the person to approve.
#[tokio::test]
async fn a_done_on_line_two_moves_the_brainstorm_on_by_itself() {
    let env = setup().await;
    let (team_id, channel, _) = team(&env, "fr-superpowers", &[("FrA", "Tech Lead"), ("FrB", "Backend Engineer")]).await;
    env.state.db.set_team_framework(&team_id, Some("superpowers"), Some("never")).await.unwrap();
    let tail = "The design covers the studio's track list, the mixer and the export flow. ".repeat(14);
    behave(
        "FrA",
        &format!(
            "I settled the open questions myself and wrote the design up.\n\
             Done: docs/superpowers/specs/2026-12-16-song-studio-ux-design.md approved\n\n{tail}\n\nNext I'll turn it into a plan."
        ),
    );
    behave("FrA.next", "Plan drafted: 6 tasks, tests first.");
    // It reads as a change (router::delivery::keyword_plan), so it opens one; "redesign the song studio" read as nothing and opened none
    say_in(&env, &channel, "@FrA update the song studio").await;
    wait_for("the lead's Plan turn", || async { step_prompts("FrA").len() >= 2 }).await;
    settle(&env, &channel).await;

    let tl = step_prompts("FrA");
    assert_eq!(tl.len(), 2, "one Brainstorm turn, then one Plan turn: {tl:?}");
    assert!(tl[0].contains("step \"Brainstorm\""), "{}", tl[0]);
    assert!(tl[0].contains("its stop choice is \\\"never\\\"") || tl[0].contains("its stop choice is \"never\""), "{}", tl[0]);
    assert!(!tl[0].contains("no Done line"), "never asks for no approval: {}", tl[0]);
    assert!(tl[1].contains("step \"Plan\"") && tl[1].contains("step is next"), "kwnt started it, nobody asked: {}", tl[1]);
    assert_eq!(person_messages(&env, &channel).await, 1, "the person wrote once");
    let c = &changes(&env, &team_id).await[0];
    assert_eq!(statuses(c)[..3], [pair("brainstorm", "done"), pair("plan", "now"), pair("build", "upcoming")]);
    assert!(c["closed_at"].is_null(), "{c}");
}

/// The watchdog: a step that sits "now" with nothing running gets a turn after 10 minutes, at most
/// 3, then the change shows Stuck in Needs attention and nudging stops. It reads the database only,
/// so the clock is passed in.
#[tokio::test]
async fn the_watchdog_carries_an_idle_step_on_then_marks_it_stuck() {
    let env = setup().await;
    let (team_id, channel, _) = team(&env, "fr-watchdog", &[("FwA", "Tech Lead"), ("FwB", "Backend Engineer")]).await;
    env.state.db.set_team_framework(&team_id, Some("superpowers"), Some("never")).await.unwrap();
    behave("FwA", "Here's what I have so far on the design.");
    say_in(&env, &channel, "@FwA update the song studio").await;
    wait_for("the lead's Brainstorm turn", || async { !step_prompts("FwA").is_empty() }).await;
    settle(&env, &channel).await;
    let open = env.state.db.open_framework_changes(50).await.unwrap();
    let change_id = open.iter().find(|c| c.team_id == team_id).expect("the change").change_id.clone();

    let t0 = chrono::Utc::now();
    let min = chrono::Duration::minutes;
    assert!(stage_engine::drive(&env.state, t0 + min(9)).await.is_empty(), "not idle for 10 minutes yet");
    for n in 1..=3usize {
        let nudged = stage_engine::drive(&env.state, t0 + min(11 * n as i64)).await;
        assert_eq!(nudged, std::slice::from_ref(&change_id), "nudge {n}");
        wait_for("the watchdog's turn", move || async move { carry_ons("FwA").len() >= n }).await;
        settle(&env, &channel).await;
    }
    let turns = carry_ons("FwA");
    assert!(turns[0].contains("Carry on with the Brainstorm for “update the song studio”"), "{}", turns[0]);
    assert!(turns[0].contains("end your reply with `Done:` when the step is done"), "{}", turns[0]);
    assert!(turns[0].contains("[Framework step]"), "the step's block comes with it: {}", turns[0]);

    assert!(stage_engine::drive(&env.state, t0 + min(44)).await.is_empty(), "the fourth time it is stuck, not nudged");
    let c = env.state.db.framework_change(&change_id).await.unwrap().unwrap();
    assert_eq!(c.drive.nudges, 3);
    assert!(c.drive.stuck_at.is_some());
    let line = "The Brainstorm step isn't done after 3 more tries. To go on, write in the chat what's missing.";
    assert_eq!(c.drive.stuck_line.as_deref(), Some(line));
    assert!(c.closed_at.is_none());
    let rows = env.state.db.away_failed(&SpaceId::default_space(), t0 - min(60), t0, 50).await.unwrap();
    let row = rows.iter().find(|r| r.id == change_id).expect("a Stuck row in Needs attention");
    assert_eq!((row.kind.as_str(), row.status.as_str(), row.channel_id.as_deref()), ("delegation", "stuck", Some(channel.as_str())));
    assert_eq!(row.body, c.drive.stuck_line);

    assert!(stage_engine::drive(&env.state, t0 + min(120)).await.is_empty(), "nudging stops");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(carry_ons("FwA").len(), 3);
    assert_eq!(person_messages(&env, &channel).await, 1, "the person wrote once");

    // The person dismisses the row; when the change gets stuck again later, it shows again
    env.state.db.close_attention("delegation", &change_id, None, "dismissed").await.unwrap();
    let rows = env.state.db.away_failed(&SpaceId::default_space(), t0 - min(60), t0, 50).await.unwrap();
    assert!(rows.iter().all(|r| r.id != change_id), "dismissed");
    env.state.db.set_framework_change_drive(&change_id, &Default::default()).await.unwrap();
    for n in 1..=3usize {
        let nudged = stage_engine::drive(&env.state, t0 + min(120 + 11 * n as i64)).await;
        assert_eq!(nudged, std::slice::from_ref(&change_id), "nudge {n} after the reset");
        wait_for("the watchdog's turn", move || async move { carry_ons("FwA").len() >= 3 + n }).await;
        settle(&env, &channel).await;
    }
    assert!(stage_engine::drive(&env.state, t0 + min(164)).await.is_empty(), "stuck again");
    let rows = env.state.db.away_failed(&SpaceId::default_space(), t0 - min(60), t0, 50).await.unwrap();
    assert!(rows.iter().any(|r| r.id == change_id), "the new Stuck row shows although the old one was dismissed");
}

// ── steps-honour-always-merge ───────────────────────────────────────────────────────────────

/// The person's Always allow on merging, as the floor card saves it (dev/floor.rs `grant_key`).
const MERGE_GRANT: (&str, &str, &str) = ("prod_floor", "spc_default:push_main", "mcp__github__merge_pull_request");

/// Dec 18 07:43: StudioLead had the person's Always allow on merging, yet its steps said "Never
/// merge … You merge." With the grant, bot-wide or team-wide, the step block says to merge once
/// the checks pass; without it, the never-merge line stays.
#[tokio::test]
async fn with_always_allow_on_merging_the_step_says_to_merge() {
    let env = setup().await;
    let merge_line = "Never force-push, delete branches or tag a release. The person has said to merge without asking";
    let never_line = "Never merge, push to the main branch, force-push, delete branches or tag a release. You merge.";

    // Bot-wide grant, Superpowers team without instructions: the pack rules come with the block
    let (team_id, channel, ids) = team(&env, "am-bot-wide", &[("AmA", "Tech Lead"), ("AmB", "Backend Engineer")]).await;
    env.state.db.set_team_framework(&team_id, Some("superpowers"), Some("never")).await.unwrap();
    let (kind, value, tool) = MERGE_GRANT;
    env.state.db.save_bot_wide_allowed(&ids[0], kind, value, tool).await.unwrap();
    behave("AmA", "Here's what I have so far on the design.");
    say_in(&env, &channel, "@AmA update the song studio").await;
    wait_for("the lead's Brainstorm turn", || async { !step_prompts("AmA").is_empty() }).await;
    settle(&env, &channel).await;
    let tl = step_prompts("AmA");
    assert!(tl[0].contains(merge_line), "bot-wide grant: {}", tl[0]);
    assert!(!tl[0].contains(never_line), "bot-wide grant: {}", tl[0]);

    // No grant: the same team shape keeps the never-merge line
    let (team_id, channel, _) = team(&env, "am-none", &[("AnA", "Tech Lead"), ("AnB", "Backend Engineer")]).await;
    env.state.db.set_team_framework(&team_id, Some("superpowers"), Some("never")).await.unwrap();
    behave("AnA", "Here's what I have so far on the design.");
    say_in(&env, &channel, "@AnA update the song studio").await;
    wait_for("the lead's Brainstorm turn", || async { !step_prompts("AnA").is_empty() }).await;
    settle(&env, &channel).await;
    let tl = step_prompts("AnA");
    assert!(tl[0].contains(never_line), "no grant: {}", tl[0]);
    assert!(!tl[0].contains(merge_line), "no grant: {}", tl[0]);

    // Team-wide grant on a Coding pack team whose pinned instructions say "Never merge": the block
    // says the person has since allowed it
    let bots = coding_pack("Amt");
    let pairs: Vec<(&str, &str)> = bots.iter().map(|(n, t)| (n.as_str(), *t)).collect();
    let (team_id, channel, ids) = team(&env, "am-team-wide", &pairs).await;
    env.state.db.set_team_instructions(&team_id, &coding_instructions()).await.unwrap();
    assert!(env.state.db.save_team_wide_allowed(&team_id, &ids[0], kind, value, tool).await.unwrap());
    behave("AmtLead", "Plan: a small CLI and its tests.");
    say_in_team(&env, &team_id, &channel, TODO_CLI).await;
    wait_for("the lead's Plan turn", || async { !step_prompts("AmtLead").is_empty() }).await;
    settle(&env, &channel).await;
    let tl = step_prompts("AmtLead");
    assert!(tl[0].contains("The person has since said to merge without asking"), "team-wide grant: {}", tl[0]);
}

/// Dec 18 07:47: "always merge your code" opened a new Superpowers change whose Plan step asked
/// "Which feature should the plan cover?". A standing rule starts no change.
/// landing-request-no-change (Dec 18 23:43): neither does "merge everythgin to main" (Ada reversed
/// #2368's call): it asks to land work already done.
#[tokio::test]
async fn always_merge_your_code_is_a_rule_and_merge_everything_to_main_is_no_change() {
    let env = setup().await;
    let bots = coding_pack("Ar");
    let pairs: Vec<(&str, &str)> = bots.iter().map(|(n, t)| (n.as_str(), *t)).collect();
    let names: Vec<String> = bots.iter().map(|(n, _)| n.clone()).collect();
    let (team_id, channel, _) = team(&env, "am-rule", &pairs).await;
    env.state.db.set_team_instructions(&team_id, &coding_instructions()).await.unwrap();
    behave("ArLead", "Noted: I'll merge my own pull requests once their checks pass.");

    who_gets(&env, &team_id, &channel, "always merge your code", &names).await;
    assert!(changes(&env, &team_id).await.is_empty(), "a standing rule starts no change");
    for n in &names {
        assert!(step_prompts(n).is_empty(), "{n} got no step: {:?}", step_prompts(n));
    }

    behave("ArLead", "Nothing to push: main is at 7fd5f7b.");
    who_gets(&env, &team_id, &channel, "merge everythgin to main", &names).await;
    assert!(changes(&env, &team_id).await.is_empty(), "a request to land done work starts no change");
    for n in &names {
        assert!(step_prompts(n).is_empty(), "{n} got no step: {:?}", step_prompts(n));
    }
}

/// The bots' replies in `channel` and the delivery plan each was given ([`delivery_plan::META_KEY`]).
async fn reply_plans(env: &Env, channel: &str) -> Vec<(String, Value)> {
    let plan = |m: &Message| {
        let meta: Value = m.meta.as_deref().and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default();
        meta[kwnt::server::delivery_plan::META_KEY].clone()
    };
    messages(env, channel).await.iter().filter(|m| m.sender_role == "kwant").map(|m| (m.text.clone(), plan(m))).collect()
}

/// landing-request-no-change, the replay of team-song-studio on Dec 18: at 23:43 "push everything
/// to main" came with no change open and opened change 22881b7e; StudioLead's right answer
/// (nothing to push, main at 7fd5f7b) was marked missing its PR link, and a continuation took the
/// change's Plan step and asked the person which thing to plan. Now it opens no change, starts no
/// step, and its plan has no link to check, so no continuation. With a change open (19:14) it
/// still joins it, and "fix the merge button" is still a change.
#[tokio::test]
async fn push_everything_to_main_opens_no_change_and_joins_an_open_one() {
    let env = setup().await;
    let bots = coding_pack("Lr");
    let pairs: Vec<(&str, &str)> = bots.iter().map(|(n, t)| (n.as_str(), *t)).collect();
    let names: Vec<String> = bots.iter().map(|(n, _)| n.clone()).collect();
    let (team_id, channel, _) = team(&env, "lr-land", &pairs).await;
    env.state.db.set_team_instructions(&team_id, &coding_instructions()).await.unwrap();
    // A git project, so the turn has a delivery plan to check
    std::fs::create_dir_all(team_folder(&env, "lr-land").join(".git")).unwrap();
    let nothing = "There was nothing left to push: everything is already on GitHub main at 7fd5f7b.";
    for n in &names {
        behave(n, nothing);
    }

    let got = who_gets(&env, &team_id, &channel, "push everything to main", &names).await;
    assert!(changes(&env, &team_id).await.is_empty(), "no change opens: {got:?}");
    for n in &names {
        assert!(step_prompts(n).is_empty(), "{n} got no step: {:?}", step_prompts(n));
        assert!(prompts_of(n).iter().all(|p| !p.contains("The reply was missing")), "{n} got no continuation");
    }
    let replies = reply_plans(&env, &channel).await;
    assert_eq!(replies.len(), 1, "one reply, no continuation: {replies:?}");
    let (text, plan) = &replies[0];
    assert_eq!(text, nothing);
    assert_eq!((plan["kind"].as_str(), plan["landing"].as_bool()), (Some("change"), Some(true)), "{plan}");
    assert!(plan["show"].as_array().is_some_and(|s| !s.iter().any(|x| x == "link")), "no link to check: {plan}");
    let asked = got.first().expect("a bot's turn");
    assert!(prompts_of(asked).last().is_some_and(|p| p.contains("Landing work that is already done")), "the landing hint");

    // A real request still opens a change, and "push everything to main" then joins it
    behave("LrLead", "Plan: give the merge button its label back.");
    let got = who_gets(&env, &team_id, &channel, "fix the merge button", &names).await;
    assert_eq!(got, ["LrLead"], "the request goes to the lead");
    let list = changes(&env, &team_id).await;
    assert_eq!(list.len(), 1, "fix the merge button is a change: {list:?}");
    assert!(list[0]["closed_at"].is_null(), "the change is open");
    let steps_before = step_prompts("LrLead").len();
    assert!(steps_before >= 1, "the lead starts the steps");

    // As at 19:14 Dec 18: the lead, inside the open change, is told to push; it keeps the change
    behave("LrLead", "Pushed the branch; the PR is open.");
    let got = who_gets(&env, &team_id, &channel, "@LrLead push everything to main", &names).await;
    assert_eq!(got, ["LrLead"]);
    let after = changes(&env, &team_id).await;
    assert_eq!(after.len(), 1, "no second change: {after:?}");
    assert_eq!(after[0]["change_id"], list[0]["change_id"], "the same change");
    assert!(after[0]["closed_at"].is_null(), "still open: {}", after[0]);
    assert!(step_prompts("LrLead").len() > steps_before, "the lead's turn is in the open change's step");
}

/// sent-back-only-when-something-is-missing: "just write instructions here" opened a change with
/// that title, the right answer was sent back for a PR link, and another feature was then built
/// under the title. It asks for words in the chat: one reply, no change, no step, no second go. An
/// open change stays as it is, and "write the instructions in the README" still opens one.
#[tokio::test]
async fn instructions_written_in_the_chat_open_no_change_and_leave_an_open_one() {
    let env = setup().await;
    let bots = coding_pack("Wi");
    let pairs: Vec<(&str, &str)> = bots.iter().map(|(n, t)| (n.as_str(), *t)).collect();
    let names: Vec<String> = bots.iter().map(|(n, _)| n.clone()).collect();
    let (team_id, channel, _) = team(&env, "wi-words", &pairs).await;
    env.state.db.set_team_instructions(&team_id, &coding_instructions()).await.unwrap();
    // A git project, so the turn has a delivery plan to check
    std::fs::create_dir_all(team_folder(&env, "wi-words").join(".git")).unwrap();
    let steps = "1. Unplug the lamp.\n2. Swap the bulb.\n3. Plug it back in.";
    for n in &names {
        behave(n, steps);
    }

    let got = who_gets(&env, &team_id, &channel, "just write instructions here", &names).await;
    assert!(changes(&env, &team_id).await.is_empty(), "no change opens: {got:?}");
    for n in &names {
        assert!(step_prompts(n).is_empty(), "{n} got no step: {:?}", step_prompts(n));
        assert!(prompts_of(n).iter().all(|p| !p.contains("The reply was missing")), "{n} got no second go");
    }
    let replies = reply_plans(&env, &channel).await;
    assert_eq!(replies.len(), 1, "one ask, one reply: {replies:?}");
    let (text, plan) = &replies[0];
    assert_eq!(text, steps);
    assert_eq!(plan["kind"].as_str(), Some("explain"), "{plan}");
    assert!(plan["show"].as_array().is_some_and(|s| !s.iter().any(|x| x == "link")), "no link to check: {plan}");

    // The same words with a place in the project are a change
    behave("WiLead", "Plan: a short section in the README.");
    let got = who_gets(&env, &team_id, &channel, "write the instructions in the README", &names).await;
    assert_eq!(got, ["WiLead"], "the request goes to the lead");
    let list = changes(&env, &team_id).await;
    assert_eq!(list.len(), 1, "the README is a change: {list:?}");
    assert!(list[0]["closed_at"].is_null(), "the change is open");

    // Words for the chat inside it neither end it nor open another
    behave("WiLead", steps);
    let got = who_gets(&env, &team_id, &channel, "@WiLead just write instructions here", &names).await;
    assert_eq!(got, ["WiLead"]);
    let after = changes(&env, &team_id).await;
    assert_eq!(after.len(), 1, "no second change: {after:?}");
    assert_eq!(after[0]["change_id"], list[0]["change_id"], "the same change");
    assert_eq!(after[0]["title"], list[0]["title"], "under its own title");
    assert!(after[0]["closed_at"].is_null(), "still open: {}", after[0]);
}

/// The open waits `kwant` has in `channel`.
async fn plain_waits(env: &Env, channel: &str, kwant: &str) -> Vec<kwnt::db::waiting::WaitingItem> {
    env.state.db.list_waiting(None).await.unwrap().into_iter().filter(|w| w.kwant_id == kwant && w.channel_id.as_deref() == Some(channel)).collect()
}

/// Dec 18: the Plan step of the change "always merge your code" opened asked "Which feature should
/// the plan cover?"; the lead ended the change at 07:58, but the wait stayed open and would have
/// reminded the person the next day. Closing a change closes the plain waits its lead opened in
/// that chat during it; another bot's wait there stays.
#[tokio::test]
async fn closing_a_change_closes_the_plan_steps_wait() {
    let env = setup().await;
    let (team_id, channel, ids) = team(&env, "am-wait", &[("AwA", "Tech Lead"), ("AwB", "Backend Engineer")]).await;
    env.state.db.set_team_framework(&team_id, Some("superpowers"), Some("never")).await.unwrap();
    behave("AwA", "Done: docs/superpowers/specs/2026-12-18-merge-rule-design.md written");
    behave("AwA.next", "I can't write the plan yet: there's no feature in the request.\n\nWhich feature should the plan cover?");
    say_in(&env, &channel, "@AwA update the song studio").await;
    wait_for("the lead's Plan turn", || async { step_prompts("AwA").len() >= 2 }).await;
    settle(&env, &channel).await;

    let lead_waits = plain_waits(&env, &channel, &ids[0]).await;
    assert_eq!(lead_waits.len(), 1, "the Plan step's question waits on the person: {lead_waits:?}");
    assert!(lead_waits[0].question.contains("Which feature should the plan cover?"), "{:?}", lead_waits[0]);
    let other = kwnt::db::waiting::NewWaitingItem {
        kwant_id: ids[1].clone(),
        channel_id: Some(channel.clone()),
        direct_kwant_id: None,
        thread_id: None,
        question_id: None,
        message_id: None,
        question: "Which port should the dev server use?".into(),
        due_at: None,
    };
    env.state.db.add_waiting(&other).await.unwrap().expect("another bot's wait");

    // The watchdog carries the Plan on; the lead ends the change: the request needs no steps
    let done = "That was a working rule, not a feature.\nDone: no steps left";
    behave("AwA", done);
    behave("AwA.next", done);
    let nudged = stage_engine::drive(&env.state, chrono::Utc::now() + chrono::Duration::minutes(11)).await;
    assert_eq!(nudged.len(), 1, "the idle Plan is carried on");
    wait_for("the watchdog's turn", || async { !carry_ons("AwA").is_empty() }).await;
    settle(&env, &channel).await;

    let c = &changes(&env, &team_id).await[0];
    assert!(!c["closed_at"].is_null(), "the lead's Done closed the change: {c}");
    assert!(plain_waits(&env, &channel, &ids[0]).await.is_empty(), "the Plan step's wait closed with the change");
    let theirs = plain_waits(&env, &channel, &ids[1]).await;
    assert_eq!(theirs.len(), 1, "another bot's wait in the chat stays: {theirs:?}");
}

// ── always-merge-in-every-turn ──────────────────────────────────────────────────────────────

/// The heading of an ordinary turn's merge block (stage_engine.rs `MERGE_ANY_TURN`).
const MERGING: &str = "[Merging]\nThe person has said to merge without asking.";

/// How the block ends when the instructions in `place` carry the Coding pack's "Never merge" line
/// (stage_engine.rs `merge_any_turn_over`).
fn merging_over(place: &str) -> String {
    format!("This holds whatever the ready-made \"Never merge\" line in {place} says. {OTHER_RULE_WINS}")
}

/// Said with the grant's words, in a turn and in a step (stage_engine.rs `OTHER_MERGE_RULE_WINS`).
const OTHER_RULE_WINS: &str = "If your own, the team's or the channel's instructions have any other rule about merging, \
    or about leaving pull requests open, in any language, that rule wins: follow it.";

/// Makes the team's folder a git repository, as far as kwant looks (`in_git_repo`). It is the
/// space's shared folder, so from here on every team of the test works in a repository.
fn make_repo(env: &Env, team: &str) {
    std::fs::create_dir_all(team_folder(env, team).join(".git")).unwrap();
}

/// How often the merge block is in `prompt`.
fn merge_blocks(prompt: &str) -> usize {
    prompt.matches(MERGING).count()
}

async fn allow_merging(env: &Env, bot: &str) {
    let (kind, value, tool) = MERGE_GRANT;
    env.state.db.save_bot_wide_allowed(bot, kind, value, tool).await.unwrap();
}

/// The person asks `bot` in the chat; returns the prompt of that turn, once the chat is quiet.
async fn asked(env: &Env, channel: &str, bot: &str, ask: &str) -> String {
    let before = prompts_of(bot).len();
    say_in(env, channel, &format!("@{bot} {ask}")).await;
    wait_for("the bot's turn", || async { prompts_of(bot).len() > before }).await;
    settle(env, channel).await;
    prompts_of(bot)[before].clone()
}

/// A bot with the person's Always allow on merging, asked for a fix in plain words, opened its pull
/// request and stopped: only a "[Framework step]" turn said to merge. An ordinary turn in a git
/// folder says it too, once, with the grant bot-wide or team-wide.
#[tokio::test]
async fn an_ordinary_turn_says_to_merge_with_always_allow() {
    let env = setup().await;
    let (_, channel, ids) = team(&env, "mt-bot", &[("MtA", "Writer"), ("MtB", "Editor")]).await;
    make_repo(&env, "mt-bot");
    allow_merging(&env, &ids[0]).await;
    let p = asked(&env, &channel, "MtA", "fix the login button").await;
    assert_eq!(merge_blocks(&p), 1, "bot-wide grant: {p}");
    assert!(!p.contains("This holds whatever"), "this team has no merge rule: {p}");
    assert!(p.contains(OTHER_RULE_WINS), "{p}");
    let p = asked(&env, &channel, "MtB", "fix the login button").await;
    assert!(!p.contains("[Merging]"), "the grant is the other bot's: {p}");

    // Team-wide, on a Coding pack team whose instructions say "Never merge", in a turn that starts
    // no change: the block says which of the two holds
    let bots = coding_pack("Mtt");
    let pairs: Vec<(&str, &str)> = bots.iter().map(|(n, t)| (n.as_str(), *t)).collect();
    let (team_id, channel, ids) = team(&env, "mt-team", &pairs).await;
    make_repo(&env, "mt-team");
    env.state.db.set_team_instructions(&team_id, &coding_instructions()).await.unwrap();
    let (kind, value, tool) = MERGE_GRANT;
    assert!(env.state.db.save_team_wide_allowed(&team_id, &ids[0], kind, value, tool).await.unwrap());
    let p = asked(&env, &channel, "MttLead", "push everything to main").await;
    assert!(changes(&env, &team_id).await.is_empty(), "no change, so no step");
    assert_eq!(merge_blocks(&p), 1, "team-wide grant: {p}");
    assert!(p.contains(&merging_over("the team's instructions")), "{p}");
}

/// Nothing is added without the grant, with a grant for another space, outside a git repository,
/// or in a turn with no tools.
#[tokio::test]
async fn an_ordinary_turn_says_nothing_about_merging_without_the_grant_a_repo_or_tools() {
    let env = setup().await;
    // Before any `make_repo`: teams with no folder of their own share the space's, so a repository
    // made for one is every team's
    let (_, channel, plain) = team(&env, "mn-plain", &[("MnC", "Writer"), ("MnD", "Editor")]).await;
    assert!(!kwnt::router::delivery::in_git_repo(&team_folder(&env, "mn-plain")), "the test's own folder is in a git repository");
    allow_merging(&env, &plain[0]).await;
    let p = asked(&env, &channel, "MnC", "fix the login button").await;
    assert!(!p.contains("[Merging]"), "not a git repository: {p}");

    let (_, channel, ids) = team(&env, "mn-repo", &[("MnA", "Writer"), ("MnB", "Editor")]).await;
    make_repo(&env, "mn-repo");
    let p = asked(&env, &channel, "MnA", "fix the login button").await;
    assert!(!p.contains("[Merging]"), "no grant: {p}");
    let (kind, _, tool) = MERGE_GRANT;
    env.state.db.save_bot_wide_allowed(&ids[1], kind, "spc_other:push_main", tool).await.unwrap();
    let p = asked(&env, &channel, "MnB", "fix the login button").await;
    assert!(!p.contains("[Merging]"), "another space's grant: {p}");

    // The first bot in its direct chat, now in a repository: the person's turn says it, a turn with
    // no tools there doesn't
    std::fs::create_dir_all(env.data.join(".git")).unwrap();
    let before = prompts_of("MnC").len();
    let (s, v) = call(&env.app, "POST", "/api/chat/send", Some(json!({"kwant_id": plain[0], "prompt": "fix the login button", "sender_id": "user"}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    wait_for("the direct chat's turn", || async { prompts_of("MnC").len() > before }).await;
    wait_for("the direct chat to end", || async { !env.state.turns.has_job(&plain[0]) }).await;
    assert_eq!(merge_blocks(&prompts_of("MnC")[before]), 1, "a direct chat: {}", prompts_of("MnC")[before]);

    let before = prompts_of("MnC").len();
    kwnt::server::parked::no_tools_turn_for_tests(&env.state, &plain[0], "sum up this text").await.unwrap();
    let after = prompts_of("MnC");
    assert!(after.len() > before, "the no-tools turn ran");
    assert!(after[before..].iter().all(|p| !p.contains("[Merging]")), "no tools: {after:?}");
}

/// While a Framework change is open its steps say when to merge: the step's own line, no second
/// block, and nothing at all for a bot outside the steps while the plan waits for the person's OK.
#[tokio::test]
async fn an_open_change_keeps_its_own_words_on_merging() {
    let env = setup().await;
    let (team_id, channel, ids) = team(&env, "mc-gate", &[("McA", "Tech Lead"), ("McB", "Backend Engineer"), ("McC", "Copywriter")]).await;
    make_repo(&env, "mc-gate");
    env.state.db.set_team_instructions(&team_id, &coding_instructions()).await.unwrap();
    env.state.db.set_team_framework(&team_id, None, Some("before_build")).await.unwrap();
    for id in &ids {
        allow_merging(&env, id).await;
    }
    behave("McA", "Plan: change the button's handler, then test it.\nDone: the plan is above.");
    let p = asked(&env, &channel, "McA", "fix the login button").await;
    assert!(p.contains("[Framework step]") && p.contains("The person has since said to merge without asking"), "the step's own words: {p}");
    assert!(!p.contains("[Merging]"), "no second block: {p}");

    let c = &changes(&env, &team_id).await[0];
    assert!(statuses(c).iter().any(|(_, s)| s == "waiting"), "the plan waits for the person: {c}");
    let p = asked(&env, &channel, "McC", "what does the button say now?").await;
    assert!(!p.contains("[Framework step]"), "no step of this bot's: {p}");
    assert!(!p.contains("[Merging]"), "the plan waits: {p}");
}

/// A teammate's hand-off and a routine's run work for the person too. In a chat a customer writes
/// in, a hand-off isn't surely the person's; a message a bot sent through the chat API never is.
#[tokio::test]
async fn who_started_the_turn_decides_whether_it_says_to_merge() {
    let env = setup().await;
    let (_, channel, ids) = team(&env, "mw-hand", &[("MwA", "Writer"), ("MwB", "Editor")]).await;
    make_repo(&env, "mw-hand");
    for id in &ids {
        allow_merging(&env, id).await;
    }
    behave("MwA", "On it.\n@MwB please fix the login button.");
    behave("MwA.resume", "MwB fixed it.");
    say_in(&env, &channel, "@MwA get the login button fixed").await;
    wait_for("the hand-off", || async { !prompts_of("MwB").is_empty() }).await;
    wait_for("the lead's resume", || async { lead_resumed("MwA") }).await;
    settle(&env, &channel).await;
    assert_eq!(merge_blocks(&prompts_of("MwB")[0]), 1, "a teammate's hand-off: {}", prompts_of("MwB")[0]);

    // The person's routine
    let routine = json!({"kwant_id": ids[1], "channel_id": channel, "name": "Tidy", "instructions": "Fix one small bug.",
        "schedule": {"type": "daily", "time": "09:00", "tz": "Europe/Kyiv"}});
    let (s, v) = call(&env.app, "POST", "/api/routines", Some(routine)).await;
    assert!(s.is_success(), "{s} {v}");
    let id = v["id"].as_str().or(v["routine"]["id"].as_str()).unwrap().to_string();
    let before = prompts_of("MwB").len();
    let (s, v) = call(&env.app, "POST", &format!("/api/routines/{id}/run"), None).await;
    assert!(s.is_success(), "{s} {v}");
    wait_for("the routine's turn", || async { prompts_of("MwB").len() > before }).await;
    settle(&env, &channel).await;
    assert_eq!(merge_blocks(&prompts_of("MwB")[before]), 1, "a routine's run: {}", prompts_of("MwB")[before]);

    // Another bot's message through the chat API
    let scope = kwnt::server::continuity::SelfScope { kwant_id: ids[0].clone(), kwant_name: "MwA".into(), ..Default::default() };
    env.state.self_tools.lock().await.insert("mw-turn-token".into(), scope);
    let before = prompts_of("MwB").len();
    let body = json!({"channel_id": channel, "prompt": "@MwB fix the header too", "sender_id": "user"});
    let req = Request::builder()
        .method("POST")
        .uri("/api/chat/send")
        .header("content-type", "application/json")
        .header("authorization", "Bearer mw-turn-token")
        .body(Body::from(body.to_string()))
        .unwrap();
    assert_eq!(env.app.clone().oneshot(req).await.unwrap().status(), StatusCode::OK);
    wait_for("the turn a bot asked for", || async { prompts_of("MwB").len() > before }).await;
    settle(&env, &channel).await;
    assert!(!prompts_of("MwB")[before].contains("[Merging]"), "a bot's message: {}", prompts_of("MwB")[before]);

    // A customer writes in the lead's chat: the person's own ask still counts, its hand-off doesn't
    let (_, channel, ids) = team(&env, "mw-guest", &[("MwC", "Writer"), ("MwD", "Editor")]).await;
    make_repo(&env, "mw-guest");
    for id in &ids {
        allow_merging(&env, id).await;
    }
    let theirs = kwnt::db::models::NewMessage {
        channel_id: Some(channel.clone()),
        direct_kwant_id: None,
        sender_role: "user".into(),
        sender_id: "customer".into(),
        text: "Please merge everything you have.".into(),
        reasoning_content: None,
        tool_calls: None,
        tokens_used: 0,
    };
    let extra = kwnt::db::models::MessageExtra { thread_id: None, meta: Some(json!({"from_customer": "Sam"})) };
    env.state.db.insert_message_with(&theirs, &extra).await.unwrap();
    behave("MwC", "On it.\n@MwD please fix the login button.");
    behave("MwC.resume", "MwD fixed it.");
    say_in(&env, &channel, "@MwC get the login button fixed").await;
    wait_for("the hand-off", || async { !prompts_of("MwD").is_empty() }).await;
    wait_for("the lead's resume", || async { lead_resumed("MwC") }).await;
    settle(&env, &channel).await;
    assert_eq!(merge_blocks(&prompts_of("MwC")[0]), 1, "the person's own ask: {}", prompts_of("MwC")[0]);
    assert!(!prompts_of("MwD")[0].contains("[Merging]"), "a customer writes there: {}", prompts_of("MwD")[0]);
}

// ── own-never-merge-yields ──────────────────────────────────────────────────────────────────

/// What a step says over a ready-made "Never merge" line in `place` (stage_engine.rs `merge_ok_over`).
fn step_over(place: &str) -> String {
    format!(
        "whatever the ready-made \"Never merge\" line in {place} says. Force-pushing, deleting branches and tagging a release still \
         need them. {OTHER_RULE_WINS}"
    )
}

/// The Coding pack's bots, in its order.
const PACK_BOTS: [&str; 4] = ["TechLead", "Frontend", "Backend", "QA"];

/// The Coding pack's own instructions for its bot `slot`, for a bot called `name`.
fn pack_persona(slot: &str, name: &str) -> String {
    let coding = templates::get("coding").expect("the coding template");
    let bot = coding.bots.iter().find(|b| b.name == slot).expect("the pack's bot");
    bot.persona.replace(&format!("You are {slot},"), &format!("You are {name},"))
}

async fn set_words(env: &Env, bot: &str, persona: &str, soul: &str) {
    let k = env.state.db.get_kwant(bot).await.unwrap().unwrap();
    let edit = kwnt::db::models::UpdateKwant {
        name: k.name,
        title: k.title,
        persona_prompt: persona.into(),
        soul: soul.into(),
        avatar_sprite: k.avatar_sprite,
        preferred_model: k.preferred_model,
    };
    env.state.db.update_kwant(bot, &edit).await.unwrap().unwrap();
}

async fn set_persona(env: &Env, bot: &str, persona: &str) {
    set_words(env, bot, persona, "").await;
}

/// `text` with its one "Never merge" line made the person's own, one way each: replaced, added to,
/// shortened, and followed by a rule on the next line.
fn made_theirs(text: &str) -> [(&'static str, String); 4] {
    let line = text.lines().find(|l| l.contains("Never merge")).expect("a ready-made line");
    [
        ("replaced", text.replace(line, "Never merge. I merge every pull request myself, also when Always allow is on.")),
        ("added to", text.replace(line, &format!("{line} This holds even with Always allow."))),
        ("shortened", text.replace(line, "Never merge. The person merges.")),
        ("the next line", text.replace(line, &format!("{line}\nThis holds even with Always allow."))),
    ]
}

/// Nothing in the prompt says that the person allowed merging, and "Never merge" is still there.
fn no_merge_words(what: &str, p: &str) {
    assert!(!p.contains("[Merging]") && !p.contains("said to merge without asking"), "{what}: {p}");
    assert!(p.contains("Never merge"), "{what}: {p}");
}

/// A team on Superpowers whose pinned instructions are `instructions` and whose lead has `persona`;
/// returns the lead's first step prompt.
async fn first_step(env: &Env, lead: &str, instructions: &str, persona: &str, grant: bool) -> String {
    first_step_in(env, lead, instructions, "", persona, grant).await
}

/// [`first_step`] in a channel whose pinned instructions are `channel_text`.
async fn first_step_in(env: &Env, lead: &str, instructions: &str, channel_text: &str, persona: &str, grant: bool) -> String {
    let dev = format!("{lead}Dev");
    let (team_id, channel, ids) = team(env, &format!("{}-step", lead.to_lowercase()), &[(lead, "Tech Lead"), (&dev, "Backend Engineer")]).await;
    env.state.db.set_team_framework(&team_id, Some("superpowers"), Some("never")).await.unwrap();
    env.state.db.set_team_instructions(&team_id, instructions).await.unwrap();
    assert!(env.state.db.set_channel_instructions(&channel, channel_text).await.unwrap());
    set_persona(env, &ids[0], persona).await;
    if grant {
        allow_merging(env, &ids[0]).await;
    }
    behave(lead, "Here's what I have so far on the design.");
    say_in(env, &channel, &format!("@{lead} update the song studio")).await;
    wait_for("the lead's first step", || async { !step_prompts(lead).is_empty() }).await;
    settle(env, &channel).await;
    step_prompts(lead)[0].clone()
}

/// A Coding pack team in a git repository whose four bots have the pack's own instructions and the
/// person's Always allow on merging. Returns the team's id, its chat, and the bots' names and ids.
async fn pack_team(env: &Env, name: &str, prefix: &str) -> (String, String, Vec<(String, String)>) {
    let bots = coding_pack(prefix);
    let pairs: Vec<(&str, &str)> = bots.iter().map(|(n, t)| (n.as_str(), *t)).collect();
    let (team_id, channel, ids) = team(env, name, &pairs).await;
    make_repo(env, name);
    for ((name, _), (id, slot)) in bots.iter().zip(ids.iter().zip(PACK_BOTS)) {
        set_persona(env, id, &pack_persona(slot, name)).await;
        allow_merging(env, id).await;
    }
    (team_id, channel, bots.into_iter().map(|(n, _)| n).zip(ids).collect())
}

/// The Coding pack's four bots each read "Never merge" in their own instructions. With the person's
/// Always allow, an ordinary turn says which of the two holds: in a team whose instructions don't
/// have the rule, in the untouched ready-made team, where both do, and in a direct chat.
#[tokio::test]
async fn an_ordinary_turn_overrules_a_bots_own_ready_made_never_merge() {
    let env = setup().await;
    let (team_id, channel, bots) = pack_team(&env, "mo-own", "Mo").await;
    for (instructions, place) in [("", "your own instructions"), (&coding_instructions(), "the team's and your own instructions")] {
        env.state.db.set_team_instructions(&team_id, instructions).await.unwrap();
        for (name, _) in &bots {
            let p = asked(&env, &channel, name, "push everything to main").await;
            assert!(p.contains("Never merge, "), "{name} still has its own line: {p}");
            assert_eq!(merge_blocks(&p), 1, "{name}: {p}");
            assert!(p.contains(&merging_over(place)), "{name}, {place}: {p}");
        }
    }
    assert!(changes(&env, &team_id).await.is_empty(), "no change, so no step");

    std::fs::create_dir_all(env.data.join(".git")).unwrap();
    let (name, id) = &bots[2];
    let before = prompts_of(name).len();
    let (s, v) = call(&env.app, "POST", "/api/chat/send", Some(json!({"kwant_id": id, "prompt": "fix the login button", "sender_id": "user"}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    wait_for("the direct chat's turn", || async { prompts_of(name).len() > before }).await;
    wait_for("the direct chat to end", || async { !env.state.turns.has_job(id) }).await;
    let p = &prompts_of(name)[before];
    assert!(merge_blocks(p) == 1 && p.contains(&merging_over("your own instructions")), "a direct chat: {p}");
}

/// A step says it too.
#[tokio::test]
async fn a_step_overrules_a_bots_own_ready_made_never_merge() {
    let env = setup().await;
    for (lead, instructions, place) in
        [("MoS", "", "your own instructions"), ("MoT", &coding_instructions(), "the team's and your own instructions")]
    {
        let p = first_step(&env, lead, instructions, &pack_persona("TechLead", lead), true).await;
        assert!(p.contains("tag a release. The person merges."), "the bot still has its own line: {p}");
        assert!(p.contains("The person has since said to merge without asking") && p.contains(&step_over(place)), "{place}: {p}");
    }
}

/// Round 2 (Rigel's F1 to F3, F5): a merge rule the person wrote, in one bot or in the team's
/// instructions, wins over Always allow although the other place still has the ready-made line. The
/// turn says nothing about merging.
#[tokio::test]
async fn an_ordinary_turn_says_nothing_over_the_persons_own_merge_rule() {
    let env = setup().await;
    let (team_id, channel, bots) = pack_team(&env, "mp-own", "Mp").await;
    env.state.db.set_team_instructions(&team_id, &coding_instructions()).await.unwrap();
    // In the bot's text: each way in another of the four bots
    for (i, (name, id)) in bots.iter().enumerate() {
        let (how, theirs) = made_theirs(&pack_persona(PACK_BOTS[i], name))[i].clone();
        set_persona(&env, id, &theirs).await;
        let p = asked(&env, &channel, name, "push everything to main").await;
        no_merge_words(&format!("{name}'s line, {how}"), &p);
        set_persona(&env, id, &pack_persona(PACK_BOTS[i], name)).await;
    }
    // In the team's text, the bots' own untouched
    for ((how, theirs), (name, _)) in made_theirs(&coding_instructions()).iter().zip(&bots) {
        env.state.db.set_team_instructions(&team_id, theirs).await.unwrap();
        let p = asked(&env, &channel, name, "push everything to main").await;
        no_merge_words(&format!("the team's line, {how}, for {name}"), &p);
    }
    // In the bot's personality
    env.state.db.set_team_instructions(&team_id, &coding_instructions()).await.unwrap();
    let (name, id) = &bots[0];
    set_words(&env, id, &pack_persona("TechLead", name), "Calm. You never merge: I do that myself.").await;
    let p = asked(&env, &channel, name, "push everything to main").await;
    no_merge_words("its personality", &p);
    assert!(changes(&env, &team_id).await.is_empty(), "no change, so no step");
}

/// The same in a step, which keeps its own "Never merge" text.
#[tokio::test]
async fn a_step_says_nothing_over_the_persons_own_merge_rule() {
    let env = setup().await;
    for i in 0..4 {
        let lead = format!("MqA{i}");
        let (how, theirs) = made_theirs(&pack_persona("TechLead", &lead))[i].clone();
        let p = first_step(&env, &lead, &coding_instructions(), &theirs, true).await;
        no_merge_words(&format!("the bot's line, {how}"), &p);
        let lead = format!("MqB{i}");
        let (how, theirs) = made_theirs(&coding_instructions())[i].clone();
        let p = first_step(&env, &lead, &theirs, &pack_persona("TechLead", &lead), true).await;
        no_merge_words(&format!("the team's line, {how}"), &p);
    }
}

/// A rule of the person's own where nothing is ready-made counts the same.
#[tokio::test]
async fn the_persons_own_merge_rule_in_a_plain_team_wins_over_always_allow() {
    let env = setup().await;
    let theirs = |name: &str| format!("You are {name}, who builds the app.\nAlways ask me before you merge a pull request.");
    let p = first_step(&env, "MrS", "", &theirs("MrS"), true).await;
    assert!(p.contains("Always ask me before you merge a pull request."), "{p}");
    no_merge_words("a step", &p);

    let (_, channel, ids) = team(&env, "mr-own", &[("MrA", "Writer"), ("MrB", "Editor")]).await;
    make_repo(&env, "mr-own");
    set_persona(&env, &ids[0], &theirs("MrA")).await;
    allow_merging(&env, &ids[0]).await;
    let p = asked(&env, &channel, "MrA", "fix the login button").await;
    assert!(p.contains("Always ask me before you merge a pull request."), "{p}");
    assert!(!p.contains("[Merging]"), "a turn: {p}");
}

/// What stays: without the grant a ready-made line stands and nothing about merging is added, and
/// with it a line about an "emergency" is no rule about merging.
#[tokio::test]
async fn no_grant_adds_nothing_and_an_emergency_is_no_merge_rule() {
    let env = setup().await;
    let p = first_step(&env, "MsN", "", &pack_persona("TechLead", "MsN"), false).await;
    assert!(p.contains("tag a release. The person merges."), "{p}");
    no_merge_words("no grant, on a step", &p);
    let calm = |name: &str| format!("You are {name}, who builds the app.\nIn an emergency, call me first.");
    let p = first_step(&env, "MsE", "In an emergency, stop.", &calm("MsE"), true).await;
    assert!(p.contains("The person has said to merge without asking"), "an emergency, on a step: {p}");

    let (team_id, channel, ids) = team(&env, "ms-own", &[("MsA", "Writer"), ("MsB", "Editor")]).await;
    make_repo(&env, "ms-own");
    set_persona(&env, &ids[1], &pack_persona("Backend", "MsB")).await;
    let p = asked(&env, &channel, "MsB", "fix the login button").await;
    no_merge_words("no grant", &p);
    env.state.db.set_team_instructions(&team_id, "In an emergency, stop.").await.unwrap();
    set_persona(&env, &ids[0], &calm("MsA")).await;
    allow_merging(&env, &ids[0]).await;
    let p = asked(&env, &channel, "MsA", "fix the login button").await;
    assert_eq!(merge_blocks(&p), 1, "an emergency: {p}");
}

/// Round 3 (Rigel's R1a): a rule to leave pull requests unmerged, which has no word that starts with
/// "merg".
const UNMERGED: &str = "When a pull request is ready, leave it unmerged and tell me.";

/// A merge rule in a channel's pinned instructions (R1b).
const CHANNEL_RULE: &str = "Never merge pull requests from this channel. I merge them myself.";

/// [`UNMERGED`] under the untouched ready-made line, in the bot's text or in the team's, wins over
/// Always allow.
#[tokio::test]
async fn an_ordinary_turn_says_nothing_over_a_rule_to_leave_it_unmerged() {
    let env = setup().await;
    let (team_id, channel, bots) = pack_team(&env, "mu-own", "Mu").await;
    env.state.db.set_team_instructions(&team_id, &coding_instructions()).await.unwrap();
    let (name, id) = &bots[2];
    set_persona(&env, id, &format!("{}\n{UNMERGED}", pack_persona("Backend", name))).await;
    let p = asked(&env, &channel, name, "push everything to main").await;
    assert!(p.contains(UNMERGED), "{p}");
    no_merge_words("the bot's text", &p);

    env.state.db.set_team_instructions(&team_id, &format!("{}\n- {UNMERGED}", coding_instructions())).await.unwrap();
    let p = asked(&env, &channel, &bots[1].0, "push everything to main").await;
    assert!(p.contains(UNMERGED), "{p}");
    no_merge_words("the team's text", &p);
    assert!(changes(&env, &team_id).await.is_empty(), "no change, so no step");
}

/// The same in a step, which keeps its own "Never merge" text.
#[tokio::test]
async fn a_step_says_nothing_over_a_rule_to_leave_it_unmerged() {
    let env = setup().await;
    let own = format!("{}\n{UNMERGED}", pack_persona("TechLead", "MuS"));
    let p = first_step(&env, "MuS", &coding_instructions(), &own, true).await;
    assert!(p.contains(UNMERGED), "{p}");
    no_merge_words("the bot's text", &p);
    let team_text = format!("{}\n- {UNMERGED}", coding_instructions());
    let p = first_step(&env, "MuT", &team_text, &pack_persona("TechLead", "MuT"), true).await;
    assert!(p.contains(UNMERGED), "{p}");
    no_merge_words("the team's text", &p);
}

/// A merge rule in the channel's pinned instructions wins too, with the team's and the bot's
/// ready-made lines untouched. A channel text about something else changes nothing.
#[tokio::test]
async fn an_ordinary_turn_says_nothing_over_the_channels_merge_rule() {
    let env = setup().await;
    let (team_id, channel, bots) = pack_team(&env, "mv-own", "Mv").await;
    env.state.db.set_team_instructions(&team_id, &coding_instructions()).await.unwrap();
    let name = &bots[0].0;
    assert!(env.state.db.set_channel_instructions(&channel, CHANNEL_RULE).await.unwrap());
    let p = asked(&env, &channel, name, "push everything to main").await;
    assert!(p.contains(CHANNEL_RULE), "the bot reads the channel's rule: {p}");
    no_merge_words("the channel's text", &p);

    assert!(env.state.db.set_channel_instructions(&channel, "English only.").await.unwrap());
    let p = asked(&env, &channel, name, "push everything to main").await;
    assert!(p.contains("English only."), "{p}");
    assert_eq!(merge_blocks(&p), 1, "no merge rule in the channel: {p}");
    assert!(p.contains(&merging_over("the team's and your own instructions")), "{p}");
    assert!(changes(&env, &team_id).await.is_empty(), "no change, so no step");
}

/// The same in a step.
#[tokio::test]
async fn a_step_says_nothing_over_the_channels_merge_rule() {
    let env = setup().await;
    let p = first_step_in(&env, "MvS", &coding_instructions(), CHANNEL_RULE, &pack_persona("TechLead", "MvS"), true).await;
    assert!(p.contains(CHANNEL_RULE), "the bot reads the channel's rule: {p}");
    no_merge_words("the channel's text", &p);
    let p = first_step_in(&env, "MvT", &coding_instructions(), "English only.", &pack_persona("TechLead", "MvT"), true).await;
    assert!(p.contains("English only."), "{p}");
    assert!(p.contains(&step_over("the team's and your own instructions")), "no merge rule in the channel: {p}");
}

/// Work handed off from a channel runs in a thread of its own; the channel's merge rule goes with it.
#[tokio::test]
async fn handed_off_work_keeps_to_the_merge_rule_of_its_channel() {
    let env = setup().await;
    let (_, channel, ids) = team(&env, "mx-hand", &[("MxA", "Writer"), ("MxB", "Editor")]).await;
    make_repo(&env, "mx-hand");
    for id in &ids {
        allow_merging(&env, id).await;
    }
    assert!(env.state.db.set_channel_instructions(&channel, CHANNEL_RULE).await.unwrap());
    behave("MxA", "On it.\n@MxB please fix the login button.");
    behave("MxA.resume", "MxB fixed it.");
    say_in(&env, &channel, "@MxA get the login button fixed").await;
    wait_for("the hand-off", || async { !prompts_of("MxB").is_empty() }).await;
    wait_for("the lead's resume", || async { lead_resumed("MxA") }).await;
    settle(&env, &channel).await;
    let d = delegation_to(&env, &ids[0], &ids[1]).await.expect("a hand-off");
    assert_eq!(d.origin_channel_id.as_deref(), Some(channel.as_str()));
    let p = &prompts_of("MxB")[0];
    assert!(p.contains(CHANNEL_RULE), "the hand-off brings the channel's rule: {p}");
    no_merge_words("a hand-off", p);
}

/// When the channel's instructions can't be read they may have a merge rule, so nothing about
/// merging is said, in a turn and in a step.
#[tokio::test]
async fn a_channel_text_that_cant_be_read_counts_as_a_merge_rule() {
    let env = setup().await;
    let (_, channel, ids) = team(&env, "my-own", &[("MyA", "Writer"), ("MyB", "Editor")]).await;
    make_repo(&env, "my-own");
    allow_merging(&env, &ids[0]).await;
    assert_eq!(merge_blocks(&asked(&env, &channel, "MyA", "fix the login button").await), 1, "as long as it can be read");
    let (team_id, step_channel, step_ids) = team(&env, "my-step", &[("MyS", "Tech Lead"), ("MySDev", "Backend Engineer")]).await;
    env.state.db.set_team_framework(&team_id, Some("superpowers"), Some("never")).await.unwrap();
    allow_merging(&env, &step_ids[0]).await;

    // Everything else about a channel can still be read
    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", env.data.join("kwnt.db").display())).await.unwrap();
    sqlx::query("ALTER TABLE channels RENAME COLUMN instructions TO instructions_gone").execute(&pool).await.unwrap();
    pool.close().await;
    assert!(env.state.db.channel_instructions(&channel).await.is_err());

    let p = asked(&env, &channel, "MyA", "fix the login button").await;
    assert!(!p.contains("[Merging]") && !p.contains("said to merge without asking"), "a turn: {p}");
    behave("MyS", "Here's what I have so far on the design.");
    say_in(&env, &step_channel, "@MyS update the song studio").await;
    wait_for("the lead's first step", || async { !step_prompts("MyS").is_empty() }).await;
    settle(&env, &step_channel).await;
    no_merge_words("a step", &step_prompts("MyS")[0]);
}

// --- two-quick-messages-one-bot: the person's next message goes to the bot still answering the last ---

/// Words only QA's work has, and words only the frontend's has.
const QA_ASK: &str = "Add more tests for the empty list case";
const FE_ASK: &str = "The save button on this page is too small, make the button bigger";

/// A team chat whose `<p>QA` has the person's first message and answers once `release` is called.
struct Quick {
    team_id: String,
    channel: String,
    ids: Vec<String>,
    p: String,
    file: PathBuf,
}

impl Quick {
    fn name(&self, role: &str) -> String {
        format!("{}{role}", self.p)
    }

    /// How many messages each of the four bots got: Lead, Fe, Be, QA.
    fn got(&self) -> [usize; 4] {
        ["Lead", "Fe", "Be", "QA"].map(|r| prompts_of(&self.name(r)).len())
    }

    /// Lets QA answer and waits for the chat to end. No other [`Quick`] chat's QA may be held then:
    /// [`running`] counts its turn too.
    async fn release(&self, env: &Env) {
        std::fs::write(&self.file, "").unwrap();
        settle(env, &self.channel).await;
    }

    /// Sends `prompt` in the team chat with `extra` fields on top.
    async fn say(&self, env: &Env, prompt: &str, extra: Value) -> Value {
        let mut body = json!({"channel_id": self.channel, "team_id": self.team_id, "prompt": prompt, "sender_id": "user"});
        body.as_object_mut().unwrap().extend(extra.as_object().cloned().unwrap_or_default());
        let (s, v) = call(&env.app, "POST", "/api/chat/send", Some(body)).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v
    }
}

/// A [`Quick`] chat nobody has written in yet; `coding` teams walk Framework steps (#1785).
async fn quick_chat(env: &Env, p: &str, coding: bool) -> Quick {
    let bots = coding_pack(p);
    let pairs: Vec<(&str, &str)> = bots.iter().map(|(n, t)| (n.as_str(), *t)).collect();
    let (team_id, channel, ids) = team(env, &format!("quick-{}", p.to_lowercase()), &pairs).await;
    let instructions = if coding { coding_instructions() } else { "Keep replies short.".to_string() };
    env.state.db.set_team_instructions(&team_id, &instructions).await.unwrap();
    let q = Quick { team_id, channel, ids, p: p.into(), file: env.data.join(format!("release-{p}")) };
    behave(&q.name("QA"), &format!("WAIT:{}\nI have both.", q.file.display()));
    q
}

/// A [`quick_chat`] with `first` on its way to QA.
async fn qa_answers(env: &Env, p: &str, coding: bool, first: &str) -> Quick {
    let q = quick_chat(env, p, coding).await;
    q.say(env, first, json!({})).await;
    wait_for("QA's turn", || async { q.got() == [0, 0, 0, 1] }).await;
    q
}

/// Who answered in the chat and why, oldest first: the bot's name and the reply's basis.
async fn answered_by(env: &Env, channel: &str) -> Vec<(String, String)> {
    let of = |m: &Message| {
        let meta: Value = serde_json::from_str(m.meta.as_deref()?).ok()?;
        Some((meta["routing"]["kwant_name"].as_str()?.to_string(), meta["routing"]["basis"].as_str()?.to_string()))
    };
    messages(env, channel).await.iter().filter(|m| m.sender_role == "kwant").filter_map(of).collect()
}

/// The case it was made for: "include this in the music…", then a long text seconds later about
/// the same thing. The second one's words alone fit another bot, and both built it.
#[tokio::test]
async fn a_text_pasted_right_after_a_message_goes_to_the_same_bot() {
    let env = setup().await;
    let bots = [("Tq1Lead", "Team Lead"), ("Tq1Music", "Music Producer"), ("Tq1Fe", "Frontend Engineer")];
    let (team_id, channel, _) = team(&env, "quick-music", &bots).await;
    env.state.db.set_team_instructions(&team_id, "Keep replies short.").await.unwrap();
    let release = env.data.join("release-music");
    behave("Tq1Music", &format!("WAIT:{}\nOne version with both.", release.display()));
    say_in_team(&env, &team_id, &channel, "Include this in the music").await;
    wait_for("the music bot's turn", || async { prompts_of("Tq1Music").len() == 1 }).await;
    let pasted = format!("Tide sounds follow the tempo. {}", "The page shows a button for each layer of sound. ".repeat(12));
    say_in_team(&env, &team_id, &channel, &pasted).await;
    std::fs::write(&release, "").unwrap();
    settle(&env, &channel).await;

    let got = ["Tq1Lead", "Tq1Music", "Tq1Fe"].map(|b| prompts_of(b).len());
    assert_eq!(got, [0, 2, 0], "one bot has both, so there is one version");
    assert!(prompts_of("Tq1Music")[1].contains("Tide sounds follow the tempo."), "it reads the second one after the first");
    let replies = answered_by(&env, &channel).await;
    assert_eq!(replies.iter().map(|(who, _)| who.as_str()).collect::<Vec<_>>(), ["Tq1Music", "Tq1Music"]);
    assert_eq!(replies[1].1, "followup");
}

/// It also wins over "a new request in a coding team goes to the lead" (#1785): the lead would be
/// the second bot on one request. "Who answers" says why, and names no bot.
#[tokio::test]
async fn a_quick_second_request_in_a_coding_team_stays_with_the_first_ones_bot() {
    let env = setup().await;
    let q = qa_answers(&env, "Tq2", true, "Which tests cover the empty list case?").await;
    let mut events = env.state.event_sender.subscribe();
    q.say(&env, TODO_CLI, json!({})).await;
    let reason = loop {
        if let kwnt::drivers::events::RuntimeEvent::RoutingDecided { reason, .. } = events.recv().await.unwrap().unscoped().clone() {
            break reason;
        }
    };
    assert_eq!(reason, "You sent this right after your last message, so the same bot answers both");
    q.release(&env).await;
    assert_eq!(q.got(), [0, 0, 0, 2], "QA has both, the lead starts nothing");
    assert_eq!(answered_by(&env, &q.channel).await[1], (q.name("QA"), "followup".to_string()));
}

/// The same in a channel with several bots and in #general, where the bot need not be a member the
/// words could have picked.
#[tokio::test]
async fn a_quick_second_message_stays_in_channels_and_general_too() {
    let env = setup().await;
    let bots = coding_pack("Tq3");
    let mut ids = Vec::new();
    for (name, title) in &bots {
        ids.push(add_bot(&env, name, title).await);
    }
    let (s, v) = call(&env.app, "POST", "/api/channels", Some(json!({"name": "quick-desk", "lead_kwant_id": ids[0], "member_kwants": ids}))).await;
    assert!(s.is_success(), "{v}");
    let (_, channels) = call(&env.app, "GET", "/api/channels", None).await;
    let id_of = |name: &str| channels.as_array().unwrap().iter().find(|c| c["name"] == name).unwrap()["id"].as_str().unwrap().to_string();
    for (n, channel) in [id_of("quick-desk"), id_of("general")].into_iter().enumerate() {
        let release = env.data.join(format!("release-tq3-{n}"));
        behave("Tq3QA", &format!("WAIT:{}\nI have both.", release.display()));
        say_in(&env, &channel, QA_ASK).await;
        wait_for("QA's turn", || async { prompts_of("Tq3QA").len() == 2 * n + 1 }).await;
        say_in(&env, &channel, FE_ASK).await;
        std::fs::write(&release, "").unwrap();
        settle(&env, &channel).await;
        assert_eq!(prompts_of("Tq3QA").len(), 2 * n + 2, "QA has both");
        assert!(prompts_of("Tq3Fe").is_empty());
        assert_eq!(answered_by(&env, &channel).await.last().unwrap(), &("Tq3QA".to_string(), "followup".to_string()));
    }
}

/// A bot the second message names gets it: @mentioned, by name, or by a reply to its message.
#[tokio::test]
async fn a_quick_second_message_that_names_a_bot_goes_to_that_bot() {
    let env = setup().await;
    for (p, how) in [("Tq4", "mention"), ("Tq5", "name"), ("Tq6", "reply")] {
        let q = qa_answers(&env, p, false, QA_ASK).await;
        let (text, extra) = match how {
            "mention" => (format!("@{} please look at this too", q.name("Be")), json!({})),
            "name" => (format!("{}, please look at this too", q.name("Be")), json!({})),
            _ => {
                let line = kwnt::db::models::NewMessage {
                    channel_id: Some(q.channel.clone()),
                    direct_kwant_id: None,
                    sender_role: "kwant".into(),
                    sender_id: q.name("Be"),
                    text: "The list is ready.".into(),
                    reasoning_content: None,
                    tool_calls: None,
                    tokens_used: 0,
                };
                let id = env.state.db.insert_message(&line).await.unwrap().id;
                ("please look at this too".to_string(), json!({"reply_to_message_id": id}))
            }
        };
        q.say(&env, &text, extra).await;
        wait_for("the named bot's turn", || async { q.got()[2] == 1 }).await;
        q.release(&env).await;
        assert_eq!(q.got(), [0, 0, 1, 1], "{how}");
    }
}

/// Another person, a bot that writes in the chat, and the same person in another chat are routed by
/// their own words.
#[tokio::test]
async fn only_the_same_persons_next_message_in_the_same_chat_follows() {
    let env = setup().await;
    let q = qa_answers(&env, "Tq7", false, QA_ASK).await;
    q.say(&env, FE_ASK, json!({"sender_id": "guest"})).await;
    wait_for("the frontend bot's turn for the other person", || async { q.got() == [0, 1, 0, 1] }).await;

    let body = json!({"channel_id": q.channel, "team_id": q.team_id, "prompt": FE_ASK, "sender_id": "user"});
    let request = Request::builder()
        .method("POST")
        .uri("/api/chat/send")
        .header("content-type", "application/json")
        .header("authorization", "Bearer turn-token-of-a-bot")
        .body(Body::from(body.to_string()))
        .unwrap();
    assert_eq!(env.app.clone().oneshot(request).await.unwrap().status(), StatusCode::OK);
    wait_for("the frontend bot's turn for the bot", || async { q.got() == [0, 2, 0, 1] }).await;

    // Not released here: the first chat's QA is still held, and a release waits for its turn too
    let other = quick_chat(&env, "Tq8", false).await;
    other.say(&env, FE_ASK, json!({})).await;
    wait_for("the frontend bot's turn in the other chat", || async { other.got() == [0, 1, 0, 0] }).await;

    // The person's own next one still follows: what the others wrote in between changes nothing
    q.say(&env, FE_ASK, json!({})).await;
    q.release(&env).await;
    assert_eq!(q.got(), [0, 2, 0, 2]);
}

/// Once the first bot has answered, or was stopped, the next message is routed by its own words.
#[tokio::test]
async fn after_the_first_reply_or_a_stop_the_words_pick_again() {
    let env = setup().await;
    let q = qa_answers(&env, "Tq9", false, QA_ASK).await;
    q.release(&env).await;
    q.say(&env, FE_ASK, json!({})).await;
    wait_for("the frontend bot's turn", || async { q.got() == [0, 1, 0, 1] }).await;
    settle(&env, &q.channel).await;

    let q = qa_answers(&env, "Tq10", false, QA_ASK).await;
    env.state.turns.stop(&q.channel);
    q.say(&env, FE_ASK, json!({})).await;
    wait_for("the frontend bot's turn after the stop", || async { q.got() == [0, 1, 0, 1] }).await;
    q.release(&env).await;
}

/// A typed answer to an open question card still closes the card, and isn't taken for a follow-up.
#[tokio::test]
async fn a_quick_answer_to_a_question_card_stays_the_cards() {
    let env = setup().await;
    let q = qa_answers(&env, "Tq11", false, QA_ASK).await;
    let place = kwnt::db::questions::QuestionPlace {
        kwant_id: q.ids[1].clone(),
        channel_id: Some(q.channel.clone()),
        direct_kwant_id: None,
        thread_id: None,
        turn_id: None,
    };
    let card = env.state.db.create_question(&place, "Which colour should it be?", &["Blue".into(), "Green".into()]).await.unwrap().id;
    q.say(&env, "Blue", json!({})).await;
    let card = env.state.db.get_question(&card).await.unwrap().unwrap();
    assert_eq!((card.status.as_str(), card.answer.as_deref()), ("answered", Some("Blue")));
    q.release(&env).await;
    assert_eq!(q.got()[3], 1, "not QA's");
}
