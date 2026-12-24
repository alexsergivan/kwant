//! cut-off-turn-stops-its-program: some of kwant's own jobs give a bot a time limit by dropping its
//! turn when the limit passes (`tokio::time::timeout` around `turn_once`). The bot's program must
//! stop with it, what it started too, and the turn must be cleaned up and booked like any other.
//!
//! The limits in the app are 5 to 30 minutes, so these tests drop the turn themselves, the moment
//! the fake program is at work: to the turn that is the same as a limit that passed. Two of kwant's
//! own jobs stand for all: Work ahead (a turn with tools) and the idea jar (a turn with none).
//!
//! A fake claude CLI on PATH answers at once, unless `$KWNT_TEST_CUT_OFF/<bot>.hangs` exists: then
//! it reports [`FRESH_SO_FAR`] fresh tokens and works on for 40 seconds, with a child process of
//! its own, each adding a line to a file as long as it lives. Its own test binary: it changes PATH.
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
    db::{models::Kwant, spaces::SpaceId, Database},
    drivers::events::RuntimeEvent,
    router::LayaRouter,
    server::{create_router, idea_jar, plan_lock, work_ahead, AppState},
    teams::templates,
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;
use tokio::sync::broadcast::error::TryRecvError;
use tower::ServiceExt;

const FAKE_CLAUDE: &str = r#"#!/bin/sh
case "$1" in
  auth) echo '{"loggedIn":true}'; exit 0 ;;
esac
me=$(printf '%s\n' "$@" | sed -n 's/.*You are \([A-Za-z0-9]*\), .*/\1/p' | head -n 1)
file="$KWNT_TEST_CUT_OFF/$me"
if [ -f "$file.hangs" ]; then
  echo '{"type":"stream_event","event":{"type":"message_start","message":{"id":"m1","usage":{"input_tokens":5,"cache_creation_input_tokens":100,"cache_read_input_tokens":9000,"output_tokens":1}}}}'
  echo '{"type":"stream_event","event":{"type":"message_delta","usage":{"output_tokens":40}}}'
  (i=0; while [ $i -lt 400 ]; do echo c >> "$file.child"; sleep 0.1; i=$((i+1)); done) &
  i=0
  while [ $i -lt 400 ]; do echo p >> "$file.program"; sleep 0.1; i=$((i+1)); done
fi
printf '%s\n' '{"type":"result","is_error":false,"num_turns":1,"result":"Plan: change the handler, then test it.\nDone: the plan is above.","usage":{"input_tokens":12,"cache_creation_input_tokens":8211,"cache_read_input_tokens":83544,"output_tokens":487}}'
"#;

/// What the hanging program reports before it is cut off.
const FRESH_SO_FAR: u64 = 5 + 100 + 40;
/// What a turn that ends by itself reports.
const FRESH_PER_TURN: u64 = 12 + 8_211 + 487;

fn dir() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let root = tempfile::tempdir().unwrap().keep();
        let bin = root.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        exe::write_executable(bin.join("claude"), FAKE_CLAUDE);
        std::env::set_var("KWNT_TEST_CUT_OFF", &root);
        std::env::set_var("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()));
        root
    })
}

fn size(file: &str) -> u64 {
    std::fs::metadata(dir().join(file)).map_or(0, |m| m.len())
}

async fn call(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let req = Request::builder().method(method).uri(uri).header("content-type", "application/json");
    let body = body.map(|v| Body::from(v.to_string())).unwrap_or_else(Body::empty);
    let resp = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let s = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (s, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn ok(app: &Router, method: &str, uri: &str, body: Option<Value>) -> Value {
    let (s, v) = call(app, method, uri, body).await;
    assert!(s.is_success(), "{method} {uri}: {s} {v}");
    v
}

async fn wait_for<F, Fut>(what: &str, mut check: F)
where
    F: FnMut() -> Fut,
    Fut: Future<Output = bool>,
{
    for _ in 0..300 {
        if check().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("timed out waiting for {what}");
}

struct Env {
    app: Router,
    state: AppState,
    bot: Kwant,
    /// The coding team's chat, where a plan waits for the person (see [`Env::plan_waits`]).
    channel: Option<String>,
    _tmp: tempfile::TempDir,
}

async fn add_bot(app: &Router, name: &str, title: &str) -> String {
    let bot = json!({"name": name, "title": title, "persona_prompt": "", "soul": "", "avatar_sprite": "s",
        "driver_type": "cli", "preferred_model": "claude"});
    ok(app, "POST", "/api/kwants", Some(bot)).await["id"].as_str().unwrap().to_string()
}

/// `name`, a bot on the fake claude with approvals off: what the plan lock doesn't refuse runs.
async fn setup(name: &str) -> Env {
    dir();
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    db.set_setting("mission_board", "false").await.unwrap();
    db.set_setting("keep_going_turns", "0").await.unwrap();
    let config = Config {
        data_dir: tmp.path().to_path_buf(),
        laya_url: "http://127.0.0.1:9".into(),
        browser_cdp_url: Some("http://127.0.0.1:9".into()),
        ..Config::default()
    };
    let state = AppState::new(
        config.clone(),
        db,
        ToolRunner::new(tmp.path().join("workspace")),
        PermissionBroker::new(),
        LayaRouter::new(config.laya_url.clone()),
    );
    let app = create_router(state.clone());
    let id = add_bot(&app, name, "Tech Lead").await;
    state.db.set_kwant_approvals(&id, "off").await.unwrap();
    let bot = state.db.get_kwant(&id).await.unwrap().unwrap();
    Env { app, state, bot, channel: None, _tmp: tmp }
}

/// The running turn of the bot, as the test needs it after the turn is gone.
struct Turn {
    id: String,
    token: String,
}

impl Env {
    /// Puts the bot at the head of a coding team whose change waits for the person's OK on its
    /// plan, so every turn in the team's chat is plan locked. The plan's own turn is booked.
    async fn plan_waits(&mut self) {
        let name = format!("cut-off-{}", self.bot.name).to_lowercase();
        let builder = add_bot(&self.app, &format!("{}dev", self.bot.name), "Backend Engineer").await;
        let team = json!({"name": name, "lead_kwant_id": self.bot.id, "member_kwants": [self.bot.id, builder]});
        let team = ok(&self.app, "POST", "/api/teams", Some(team)).await;
        let team_id = team["id"].as_str().or(team["team"]["id"].as_str()).expect("the team's id").to_string();
        let channels = ok(&self.app, "GET", "/api/channels", None).await;
        let channel = channels.as_array().unwrap().iter().find(|c| c["name"] == format!("team-{name}").as_str()).expect("the team's chat");
        let channel = channel["id"].as_str().unwrap().to_string();
        let db = &self.state.db;
        db.set_team_instructions(&team_id, &templates::get("coding").expect("the coding template").instructions).await.unwrap();
        db.set_team_framework(&team_id, None, Some("before_build")).await.unwrap();
        let ask = json!({"channel_id": channel, "prompt": format!("@{} fix the login button", self.bot.name), "sender_id": "user"});
        ok(&self.app, "POST", "/api/chat/send", Some(ask)).await;
        let changes = format!("/api/teams/{team_id}/changes");
        wait_for("the plan to wait for the person", || async {
            ok(&self.app, "GET", &changes, None).await[0]["steps"][0]["status"] == "waiting"
        })
        .await;
        wait_for("the plan's turn to end", || async { self.state.turns.active_turns().is_empty() && !self.state.turns.has_job(&channel) }).await;
        wait_for("the plan's turn to be booked", || async { self.booked().await == (FRESH_PER_TURN, 1) }).await;
        self.channel = Some(channel);
    }

    /// One Work ahead run of the bot in the team's chat, or in its own.
    async fn work_ahead(&self) {
        let context_id = self.channel.clone().unwrap_or_else(|| self.bot.id.clone());
        let space = SpaceId::new(&self.bot.space_id);
        let row = self.state.db.start_work_ahead_run(&space, &context_id, &self.bot.id, "2026-12-23").await.unwrap();
        let c = work_ahead::Candidate { context_id, channel_id: self.channel.clone(), thread_id: None, lead: self.bot.clone(), space, quiet_hours: 2 };
        work_ahead::run(&self.state, c, row).await;
    }

    /// Runs `job` until the bot's hanging program and its child are at work and kwant has heard
    /// what they used, then drops it, as a time limit does. Returns the turn that was cut off.
    async fn cut_off(&self, job: impl Future<Output = ()>) -> Turn {
        let mut job = Box::pin(job);
        let at_work = wait_for("the bot's program to be at work", || async {
            size(&format!("{}.program", self.bot.name)) > 0
                && size(&format!("{}.child", self.bot.name)) > 0
                && self.running().is_some_and(|id| self.state.turns.usage_seen(&id) == FRESH_SO_FAR)
        });
        tokio::select! {
            _ = &mut job => panic!("the bot's turn ended before it was cut off"),
            _ = at_work => {}
        }
        let id = self.running().expect("the running turn");
        let token = self.token_of(&id).await.unwrap_or_default();
        if let Some(channel) = &self.channel {
            assert!(plan_lock::of(&id).is_some(), "the turn in {channel} is plan locked while it runs");
        }
        drop(job);
        Turn { id, token }
    }

    fn running(&self) -> Option<String> {
        self.state.turns.active_turns().into_iter().find(|t| t.kwant_id == self.bot.id).map(|t| t.turn_id)
    }

    async fn token_of(&self, turn_id: &str) -> Option<String> {
        self.state.mcp_sessions.lock().await.iter().find(|(_, s)| s.turn_id == turn_id).map(|(t, _)| t.clone())
    }

    /// What kwant answers a program that shows `token` when it asks about a tool call.
    async fn answer_to(&self, token: &str) -> StatusCode {
        let ask = json!({"jsonrpc": "2.0", "id": 1, "method": "ping"});
        call(&self.app, "POST", &format!("/api/mcp/permission/{token}"), Some(ask)).await.0
    }

    /// Fresh tokens in the bot's month, and how many turns they were booked for.
    async fn booked(&self) -> (u64, i64) {
        let used = self.state.db.bot_use(&self.bot.id, "").await.unwrap();
        (used.tokens as u64, used.reported_turns + used.unreported_turns)
    }

    /// Fresh tokens in today's spending.
    async fn today(&self) -> u64 {
        ok(&self.app, "GET", "/api/usage/today", None).await["today_tokens"].as_u64().unwrap()
    }

    /// The program and its child stopped: their files don't grow any more.
    async fn program_is_gone(&self) {
        let files = [format!("{}.program", self.bot.name), format!("{}.child", self.bot.name)];
        tokio::time::sleep(Duration::from_secs(1)).await;
        let before = files.each_ref().map(|f| size(f));
        tokio::time::sleep(Duration::from_secs(2)).await;
        assert_eq!(files.each_ref().map(|f| size(f)), before, "the bot's program and its child kept running after the limit");
    }
}

fn hangs(name: &str) {
    std::fs::write(dir().join(format!("{name}.hangs")), "").unwrap();
}

#[tokio::test]
async fn a_cut_off_turns_program_and_its_child_stop() {
    let env = setup("Cuda").await;
    hangs("Cuda");
    env.cut_off(env.work_ahead()).await;
    env.program_is_gone().await;
}

/// The token is what the program shows kwant to use the bot's tools, and the plan lock is what
/// refuses its code edits: both end with the turn.
#[tokio::test]
async fn a_cut_off_turns_token_and_plan_lock_end() {
    let mut env = setup("Cudb").await;
    env.plan_waits().await;
    hangs("Cudb");
    let turn = env.cut_off(env.work_ahead()).await;
    assert!(!turn.token.is_empty(), "the turn had a token");
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(env.answer_to(&turn.token).await, StatusCode::NOT_FOUND, "the token still works after the limit");
    assert!(!env.state.self_tools.lock().await.contains_key(&turn.token), "the token still opens kwant's own tools");
    assert!(plan_lock::of(&turn.id).is_none(), "the plan lock is still held");
}

#[tokio::test]
async fn a_cut_off_turn_books_what_it_used_once() {
    let env = setup("Cudc").await;
    hangs("Cudc");
    env.cut_off(env.work_ahead()).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(env.booked().await, (FRESH_SO_FAR, 1), "the bot's month");
    assert_eq!(env.today().await, FRESH_SO_FAR, "today's spending");
}

/// The idea jar's turn has no tools, so it has no token to end; the rest is the same.
#[tokio::test]
async fn a_cut_off_turn_without_tools_stops_and_is_booked_once() {
    let env = setup("Cudd").await;
    hangs("Cudd");
    let db = &env.state.db;
    let idea = db.create_idea(&SpaceId::new(&env.bot.space_id), "a dark mode").await.unwrap();
    assert!(db.claim_idea(&idea.id, &["new"], &env.bot.id).await.unwrap());
    let take = db.start_idea_take(&idea, &env.bot.id, "2026-12-23", "scan").await.unwrap().unwrap();
    let idea = db.get_idea(&idea.id).await.unwrap().unwrap();
    let turn = env
        .cut_off(async {
            idea_jar::run(&env.state, idea, env.bot.clone(), take.id).await;
        })
        .await;
    assert_eq!(turn.token, "", "a turn without tools has no token");
    env.program_is_gone().await;
    assert_eq!((env.booked().await, env.today().await), ((FRESH_SO_FAR, 1), FRESH_SO_FAR));
}

/// The other side: a turn that ends by itself is cleaned up and booked as before, once.
#[tokio::test]
async fn a_turn_that_ends_by_itself_is_cleaned_up_and_booked_once() {
    let mut env = setup("Cude").await;
    env.plan_waits().await;
    let mut events = env.state.event_sender.subscribe();
    env.work_ahead().await;
    let mut turn_id = None;
    loop {
        match events.try_recv() {
            Ok(RuntimeEvent::TurnStarted { turn_id: Some(id), .. }) => turn_id = Some(id),
            Ok(_) | Err(TryRecvError::Lagged(_)) => {}
            Err(_) => break,
        }
    }
    let turn_id = turn_id.expect("the turn that ran");
    assert!(plan_lock::of(&turn_id).is_none(), "the plan lock is still held");
    assert!(env.state.mcp_sessions.lock().await.is_empty() && env.state.self_tools.lock().await.is_empty(), "a token was left");
    // The plan's turn and this one
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(env.booked().await, (2 * FRESH_PER_TURN, 2), "the bot's month");
    assert_eq!(env.today().await, 2 * FRESH_PER_TURN, "today's spending");
}
