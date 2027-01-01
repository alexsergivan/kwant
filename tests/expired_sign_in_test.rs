//! expired-sign-in-says-so: a Claude sign-in whose own time is up is a lost sign-in. The next
//! account answers; without one the chat says to sign in again, and so does every later turn until
//! someone does. Claude Code's own sentence is never a reply, and a quiet overnight run says
//! nothing. Fake claude and codex CLIs on PATH, no real login. Its own test binary: it changes
//! PATH, HOME and the process env.
//!
//! signed-out-found-by-the-check: the same when kwnt's own check finds the sign-in gone before any
//! turn was refused, for an account that worked before.
//!
//! removed-key-forgets-its-refusal: a refusal goes with the key it was about.
//!
//! claude-401-is-signed-out: Claude refuses the sign-in with a 401 while its own sign-in check still
//! says signed in. The same, but only while the turn did nothing yet.

#[path = "common/exe.rs"]
mod exe;

use axum::{
    body::{to_bytes, Body},
    http::Request,
    Router,
};
use chrono::{Duration as Span, Utc};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{
        models::{Message, NewMessage},
        spaces::SpaceId,
        Database,
    },
    drivers::{
        engines::{api_refusal, EngineId, DISABLED_SETTING},
        RuntimeEvent,
    },
    profiles::{
        classify::{FailClass, ProviderFailure},
        Engine,
    },
    router::LayaRouter,
    server::{create_router, engine_routes, profile_turn, AppState},
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;
use tokio::sync::{broadcast, Mutex, MutexGuard};
use tower::ServiceExt;

/// `$FAKE_DIR/login` holds the state of the sign-in: `good`, `expired` (the next turn is refused and
/// Claude Code drops the saved login, so it becomes `out`), `out`, `unreadable` (the sign-in check
/// gives no clear answer), `revoked` (every turn is refused with a 401, the check still says signed
/// in) or `revoked-midway` (the same, once a turn has run a tool: a line in `$FAKE_DIR/tool-runs`). An account with its own sign-in folder has its own `login` file there.
const FAKE_CLAUDE: &str = r#"#!/bin/sh
# An account's claude gets kwnt's provider overrides first, as `claude --settings <json> auth …`
if [ "$1" = --settings ]; then shift 2; fi
file="${CLAUDE_CONFIG_DIR:-$FAKE_DIR}/login"
login=$(cat "$file")
case "$1" in
  --version) echo "2.1.358 (Claude Code)"; exit 0 ;;
  auth)
    if [ "$login" = out ]; then echo '{"loggedIn":false}'; exit 1; fi
    if [ "$login" = unreadable ]; then echo 'Error: could not read the settings file'; exit 1; fi
    echo '{"loggedIn":true,"authMethod":"claude.ai"}'; exit 0 ;;
esac
case "$login" in revoked*)
  turns=1
  if [ "$login" = revoked-midway ]; then
    turns=2
    echo ran >> "$FAKE_DIR/tool-runs"
    echo '{"type":"assistant","message":{"content":[{"type":"tool_use","id":"tu_1","name":"Bash","input":{"command":"./send.sh"}}]}}'
    echo '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"tu_1","content":"sent"}]}}'
  fi
  echo '{"type":"result","subtype":"success","is_error":true,"num_turns":'$turns',"api_error_status":401,"result":"Failed to authenticate. API Error: 401 OAuth access token is invalid.","usage":{"input_tokens":0,"output_tokens":0}}'
  exit 1 ;;
esac
if [ "$login" != good ]; then
  echo out > "$file"
  echo '{"type":"result","subtype":"success","is_error":true,"num_turns":1,"result":"Failed to authenticate: this login reached its time limit and cannot be renewed. Run `claude auth login` to sign in again, or use `claude setup-token` and set CLAUDE_CODE_OAUTH_TOKEN for unattended jobs","usage":{"input_tokens":0,"output_tokens":0}}'
  exit 1
fi
echo '{"type":"result","is_error":false,"num_turns":1,"result":"hello from fake claude","usage":{"input_tokens":3,"output_tokens":4}}'
"#;

/// Codex on this computer is always signed in; in an account's own folder, `login` decides.
const FAKE_CODEX: &str = r#"#!/bin/sh
login=good
if [ -n "$CODEX_HOME" ]; then login=$(cat "$CODEX_HOME/login"); fi
case "$1 $2 $login" in
  "login status out") echo "Not logged in"; exit 1 ;;
  "login status unreadable") echo "Error loading configuration: invalid value" >&2; exit 1 ;;
esac
case "$1 $2" in
  "--version "*) echo "codex-cli 0.162.1"; exit 0 ;;
  "login status") echo "Logged in using ChatGPT"; exit 0 ;;
  "debug models") echo '{"models":[{"slug":"gpt-6.1-sol","display_name":"GPT-6.1 Sol","description":"Latest workhorse model","visibility":"list","priority":1}]}'; exit 0 ;;
  "mcp list") echo '[]'; exit 0 ;;
esac
out=""
prev=""
for a in "$@"; do
  if [ "$prev" = "-o" ]; then out="$a"; fi
  prev="$a"
done
[ -n "$out" ] && echo "hello from fake codex" > "$out"
exit 0
"#;

/// Pieces of Claude Code's own sentence, which no kwnt text has.
const NOT_ALLOWED: [&str; 3] = ["reached its time limit", "setup-token", "Failed to authenticate"];

struct Env {
    app: Router,
    state: AppState,
    ann: String,
    login: PathBuf,
    _tmp: tempfile::TempDir,
    _one_at_a_time: MutexGuard<'static, ()>,
}

/// Ann on Claude, with the sign-in in state `login` and only the engines `on` turned on.
async fn setup(login: &str, on: &[EngineId]) -> Env {
    static ONE: Mutex<()> = Mutex::const_new(());
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    let one_at_a_time = ONE.lock().await;
    let dir = DIR.get_or_init(|| {
        let dir = tempfile::tempdir().unwrap().keep();
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        for (name, script) in [("claude", FAKE_CLAUDE), ("codex", FAKE_CODEX)] {
            exe::write_executable(bin.join(name), script);
        }
        std::env::set_var("PATH", format!("{}:/usr/bin:/bin", bin.display()));
        std::env::set_var("HOME", &dir);
        std::env::set_var("FAKE_DIR", &dir);
        for var in [
            "ANTHROPIC_API_KEY", "OPENAI_API_KEY", "XAI_API_KEY", "MISTRAL_API_KEY", "OLLAMA_MODEL", "CLAUDE_CONFIG_DIR",
            "CLAUDE_CODE_OAUTH_TOKEN", "CODEX_HOME",
        ] {
            std::env::remove_var(var);
        }
        std::env::set_var("OLLAMA_URL", "http://127.0.0.1:9");
        // The check of a made-up key never reaches its provider
        for var in ["HTTPS_PROXY", "https_proxy"] {
            std::env::set_var(var, "http://127.0.0.1:9");
        }
        for var in ["NO_PROXY", "no_proxy"] {
            std::env::remove_var(var);
        }
        dir
    });
    let file = dir.join("login");
    std::fs::write(&file, login).unwrap();

    let tmp = tempfile::tempdir().unwrap();
    let (app, state) = start(tmp.path()).await;
    only_on(&state, on).await;
    ok(&app, "POST", "/api/engines/recheck", None).await;
    for (id, priority) in [("prf_system_claude", 10), ("prf_system_codex", 20)] {
        ok(&app, "PATCH", &format!("/api/profiles/{id}"), Some(json!({"priority": priority}))).await;
    }
    let bot = json!({"name": "Ann", "title": "Ann the tester", "persona_prompt": "Test persona", "avatar_sprite": "s",
        "driver_type": "cli", "preferred_model": "claude"});
    let ann = ok(&app, "POST", "/api/kwants", Some(bot)).await["id"].as_str().unwrap().to_string();
    Env { app, state, ann, login: file, _tmp: tmp, _one_at_a_time: one_at_a_time }
}

/// kwnt on the data in `dir`, as a start finds it: nothing checked yet.
async fn start(dir: &Path) -> (Router, AppState) {
    let db = Database::init(dir).await.unwrap();
    let config = Config {
        data_dir: dir.to_path_buf(),
        laya_url: "http://127.0.0.1:9".into(),
        browser_cdp_url: Some("http://127.0.0.1:9".into()),
        ..Config::default()
    };
    let state = AppState::new(
        config.clone(),
        db,
        ToolRunner::new(dir.join("workspace")),
        PermissionBroker::new(),
        LayaRouter::new(config.laya_url.clone()),
    );
    (create_router(state.clone()), state)
}

/// Turns every engine but `on` off as Settings does: saved, so a re-check keeps them off.
async fn only_on(state: &AppState, on: &[EngineId]) {
    let off: Vec<&str> = EngineId::ALL.into_iter().filter(|e| !on.contains(e)).map(EngineId::as_str).collect();
    state.db.set_setting(DISABLED_SETTING, &json!(off).to_string()).await.unwrap();
    engine_routes::load_disabled(state).await;
    for e in EngineId::ALL {
        assert_eq!(state.engines.is_enabled(e), on.contains(&e), "{e:?}");
    }
}

async fn ok(app: &Router, method: &str, uri: &str, body: Option<Value>) -> Value {
    let req = Request::builder().method(method).uri(uri).header("content-type", "application/json");
    let body = body.map(|v| Body::from(v.to_string())).unwrap_or_else(Body::empty);
    let resp = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let s = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    let v = serde_json::from_slice(&bytes).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into()));
    assert!(s.is_success(), "{method} {uri}: {s} {v}");
    v
}

fn meta(m: &Message) -> Value {
    m.meta.as_deref().and_then(|s| serde_json::from_str(s).ok()).unwrap_or(Value::Null)
}

impl Env {
    /// Ann's reply to "hi": its saved text and meta. What was streamed never had Claude's sentence.
    async fn turn(&self) -> (String, Value) {
        self.turn_of(&self.ann).await
    }

    /// The same for another bot.
    async fn turn_of(&self, bot: &str) -> (String, Value) {
        let streamed = self.send_to(bot).await;
        for raw in NOT_ALLOWED {
            assert!(!streamed.contains(raw), "{streamed}");
        }
        let chat = self.chat_of(bot).await;
        let last = chat.iter().rev().find(|m| m.sender_role == "kwant").expect("a saved reply");
        (last.text.clone(), meta(last))
    }

    /// Sends "hi" to a bot and waits for its turn to end: what was streamed.
    async fn send_to(&self, bot: &str) -> String {
        let mut rx = self.state.event_sender.subscribe();
        ok(&self.app, "POST", "/api/chat/send", Some(json!({"kwant_id": bot, "prompt": "hi", "sender_id": "user"}))).await;
        let mut streamed = String::new();
        tokio::time::timeout(Duration::from_secs(60), async {
            loop {
                let e = rx.recv().await.unwrap();
                if let RuntimeEvent::TextDelta(t) = e.unscoped() {
                    streamed.push_str(t);
                }
                if matches!(&e, RuntimeEvent::TurnEnded { kwant_id, .. } if kwant_id == bot) {
                    break;
                }
            }
        })
        .await
        .expect("the turn ends in 60 s");
        streamed
    }

    async fn last_error(&self, profile: &str) -> Value {
        let profiles = ok(&self.app, "GET", "/api/profiles", None).await;
        profiles.as_array().unwrap().iter().find(|p| p["id"] == profile).expect("the account")["last_error"].clone()
    }

    /// Ann's chat, which never has Claude Code's own sentence in it.
    async fn chat(&self) -> Vec<Message> {
        self.chat_of(&self.ann).await
    }

    async fn chat_of(&self, bot: &str) -> Vec<Message> {
        let chat = self.state.db.list_messages(bot, 100).await.unwrap();
        for m in &chat {
            assert!(!NOT_ALLOWED.iter().any(|raw| m.text.contains(raw)), "{}", m.text);
        }
        chat
    }

    /// Someone signs in or out outside kwnt (`login`), and kwnt's own check sees it.
    async fn check_finds(&self, login: &str) {
        std::fs::write(&self.login, login).unwrap();
        ok(&self.app, "POST", "/api/engines/recheck", None).await;
    }

    /// The same for an account with its own sign-in folder, once its last check is a minute old.
    async fn check_finds_in(&self, account: &str, login: &str) {
        let profile = self.state.db.get_profile(account).await.unwrap().expect("the account");
        let home = self.state.profiles.home_of(&profile).expect("its own folder");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("login"), login).unwrap();
        self.state.profiles.invalidate(account);
        ok(&self.app, "POST", "/api/engines/recheck", None).await;
    }

    /// kwnt stops and starts again on the same data, with its check at the start.
    async fn restart(&mut self) {
        let (app, state) = start(&self.state.config.data_dir).await;
        engine_routes::load_disabled(&state).await;
        ok(&app, "POST", "/api/engines/recheck", None).await;
        (self.app, self.state) = (app, state);
    }

    /// Another space, where This machine is on or off, with a Claude bot of its own.
    async fn other_space(&self, this_machine: bool) -> (SpaceId, String) {
        let space = ok(&self.app, "POST", "/api/spaces", Some(json!({"name": "Side", "this_machine_enabled": this_machine}))).await;
        let space = space["id"].as_str().unwrap().to_string();
        let bot = json!({"name": "Ben", "title": "Ben the tester", "persona_prompt": "Test persona", "avatar_sprite": "s",
            "driver_type": "cli", "preferred_model": "claude"});
        let ben = ok(&self.app, "POST", &format!("/api/kwants?space={space}"), Some(bot)).await["id"].as_str().unwrap().to_string();
        ok(&self.app, "POST", "/api/engines/recheck", None).await;
        (SpaceId::new(&space), ben)
    }

    /// An account of the Default space with its own sign-in folder, signed in.
    async fn own_folder_account(&self, engine: &str) -> String {
        self.own_folder_account_named(engine, "Work").await
    }

    async fn own_folder_account_named(&self, engine: &str, name: &str) -> String {
        let account = json!({"engine": engine, "name": name, "kind": "cli_home", "priority": 1});
        let id = ok(&self.app, "POST", "/api/profiles", Some(account)).await["id"].as_str().unwrap().to_string();
        self.check_finds_in(&id, "good").await;
        id
    }

    /// A Claude account of the Default space whose API key was refused `hours` ago.
    async fn refused_key_account(&self, name: &str, hours: i64) -> String {
        let account = json!({"engine": "claude", "name": name, "kind": "api_key", "api_key": "made-up-key-1", "priority": 1});
        let id = ok(&self.app, "POST", "/api/profiles", Some(account)).await["id"].as_str().unwrap().to_string();
        self.refused(&id, hours).await;
        id
    }

    /// A turn on this account was refused `hours` ago.
    async fn refused(&self, id: &str, hours: i64) {
        self.state.db.record_profile_failure(id, "auth", None).await.unwrap();
        self.set_time("UPDATE llm_profile_state SET updated_at = datetime(?) WHERE profile_id = ?", hours, id).await;
    }

    /// The failure stored for an account of any space.
    async fn stored(&self, id: &str) -> Option<String> {
        self.state.db.list_profile_states().await.unwrap().remove(id).and_then(|s| s.last_error)
    }

    /// Waits until no failure is stored for `id`: a new key for this computer is checked first.
    async fn is_forgotten(&self, id: &str) -> bool {
        for _ in 0..200 {
            if self.stored(id).await.is_none() {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        false
    }

    /// The account the chat would name in the Default space.
    async fn named(&self) -> Option<String> {
        profile_turn::lost_sign_in(&self.state, &SpaceId::default_space()).await.map(|(p, _)| p.id)
    }

    /// A question and its answer in Ann's chat from this afternoon, so work ahead may run there.
    async fn quiet_chat(&self) {
        for (role, sender, text, hours) in [("user", "user", "Draft the note.", 8), ("kwant", "Ann", "Outline is ready.", 7)] {
            let m = NewMessage {
                channel_id: None,
                direct_kwant_id: Some(self.ann.clone()),
                sender_role: role.into(),
                sender_id: sender.into(),
                text: text.into(),
                reasoning_content: None,
                tool_calls: None,
                tokens_used: 0,
            };
            let saved = self.state.db.insert_message(&m).await.unwrap();
            self.set_time("UPDATE messages SET created_at = ? WHERE id = ?", hours, &saved.id).await;
        }
    }

    /// Runs `sql` with the time `hours` ago and `id`.
    async fn set_time(&self, sql: &str, hours: i64, id: &str) {
        let url = format!("sqlite://{}", self.state.config.data_dir.join("kwnt.db").display());
        let pool = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect(&url).await.unwrap();
        sqlx::query(sql).bind(Utc::now() - Span::hours(hours)).bind(id).execute(&pool).await.unwrap();
        pool.close().await;
    }

    /// One work-ahead run in Ann's chat, to its end: its status and the notifications it sent.
    async fn overnight(&self) -> (String, Vec<String>) {
        let mut rx = self.state.event_sender.subscribe();
        let started = ok(&self.app, "POST", "/api/work-ahead/run", None).await["started"].as_array().unwrap().len();
        assert_eq!(started, 1, "the chat is quiet, so a run starts");
        let mut last = None;
        for _ in 0..400 {
            last = self.state.db.last_work_ahead_run(&self.ann).await.unwrap().map(|r| r.status);
            if last.as_deref().is_some_and(|s| s != "running") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let mut kinds = Vec::new();
        loop {
            match rx.try_recv() {
                Ok(e) => {
                    if let RuntimeEvent::Notify { kind, .. } = e.unscoped() {
                        kinds.push(kind.clone());
                    }
                }
                Err(broadcast::error::TryRecvError::Lagged(n)) => panic!("missed {n} events"),
                Err(_) => break,
            }
        }
        (last.expect("a run"), kinds)
    }
}

#[tokio::test]
async fn an_expired_sign_in_moves_the_turn_to_the_next_account() {
    let env = setup("expired", &[EngineId::Claude, EngineId::Codex]).await;
    let (reply, meta) = env.turn().await;
    assert_eq!(reply.trim(), "hello from fake codex");
    assert_eq!(meta["ran_on"]["engine"], "codex", "{meta}");
    assert_eq!(env.last_error("prf_system_claude").await, "auth");
}

#[tokio::test]
async fn with_no_other_account_the_chat_says_to_sign_in_again_until_someone_does() {
    let env = setup("expired", &[EngineId::Claude]).await;
    // The turn the sign-in ran out in: the notice with "Sign in again"
    let (reply, meta) = env.turn().await;
    assert!(reply.contains("Claude on this computer is signed out"), "{reply}");
    assert_eq!((&meta["gave_up"], &meta["account"]["fix"]), (&json!(true), &json!("sign_in")), "{meta}");

    // Every later turn has nothing to run on: it names the account, not "no account yet"
    let (reply, meta) = env.turn().await;
    assert_eq!(
        reply,
        "⚠️ [Ann] The Claude sign-in on this computer no longer works. Sign in again in Settings › This space › Apps & accounts."
    );
    assert_eq!(
        card(meta),
        json!({
            "kind": "setup_needed", "reason": "signed_out", "line": "The Claude sign-in on this computer no longer works.",
            "account": {"profile_id": "prf_system_claude", "name": "This machine", "engine": "Claude", "fix": "sign_in"},
        })
    );

    // Signed in again: the next turn is answered
    std::fs::write(&env.login, "good").unwrap();
    ok(&env.app, "POST", "/api/engines/recheck", None).await;
    let (reply, _) = env.turn().await;
    assert_eq!(reply.trim(), "hello from fake claude");
    assert_eq!(env.last_error("prf_system_claude").await, Value::Null, "an answered turn forgets the lost sign-in");
}

#[tokio::test]
async fn a_sign_in_claude_refuses_moves_the_turn_to_the_next_account() {
    let env = setup("revoked", &[EngineId::Claude, EngineId::Codex]).await;
    let (reply, meta) = env.turn().await;
    assert_eq!(reply.trim(), "hello from fake codex");
    assert_eq!(meta["ran_on"]["engine"], "codex", "{meta}");
    assert_eq!(env.last_error("prf_system_claude").await, "auth");
}

#[tokio::test]
async fn a_sign_in_claude_refuses_is_named_until_someone_signs_in() {
    let env = setup("revoked", &[EngineId::Claude]).await;
    let (reply, meta) = env.turn().await;
    assert!(reply.contains("Claude on this computer is signed out"), "{reply}");
    assert_eq!((&meta["gave_up"], &meta["account"]["fix"]), (&json!(true), &json!("sign_in")), "{meta}");
    assert_eq!(card(env.turn().await.1), claude_here("prf_system_claude"));

    env.check_finds("good").await;
    assert_eq!(env.turn().await.0.trim(), "hello from fake claude");
    assert_eq!(env.last_error("prf_system_claude").await, Value::Null, "an answered turn forgets the lost sign-in");
}

/// Guard: a 401 once a tool ran never runs the work again, here or on the next account.
#[tokio::test]
async fn a_sign_in_refused_midway_runs_nothing_again() {
    let env = setup("revoked-midway", &[EngineId::Claude, EngineId::Codex]).await;
    let runs = env.login.with_file_name("tool-runs");
    let _ = std::fs::remove_file(&runs);
    let streamed = env.send_to(&env.ann).await;
    assert!(!streamed.contains("hello from fake codex"), "{streamed}");
    assert_eq!(std::fs::read_to_string(&runs).unwrap(), "ran\n", "the tool ran once");
    let chat = env.state.db.list_messages(&env.ann, 100).await.unwrap();
    assert_eq!(chat.iter().filter(|m| m.sender_role == "kwant").count(), 1, "one answer to one message");
}

/// Guard: a space where no account ever worked is still asked to add one.
#[tokio::test]
async fn a_space_that_never_had_an_account_is_asked_to_add_one() {
    let env = setup("out", &[EngineId::Claude]).await;
    let (reply, meta) = env.turn().await;
    assert!(reply.contains(kwnt::drivers::engines::NO_ENGINE_MESSAGE), "{reply}");
    assert_eq!(meta, json!({"kind": "setup_needed", "reason": "no_account"}));
}

/// Guards on which account is named: only one whose sign-in was lost, and only while its engine is on.
#[tokio::test]
async fn only_a_lost_sign_in_that_can_be_fixed_is_named() {
    let env = setup("out", &[EngineId::Claude]).await;
    // Another failure than a lost sign-in
    env.state.db.record_profile_failure("prf_system_claude", "transient", None).await.unwrap();
    assert_eq!(env.turn().await.1["reason"], "no_account");
    env.state.db.record_profile_failure("prf_system_claude", "auth", None).await.unwrap();
    assert_eq!(env.turn().await.1["reason"], "signed_out");
    // Claude turned off in Settings since: signing in again wouldn't help
    only_on(&env.state, &[]).await;
    assert_eq!(env.turn().await.1["reason"], "no_account");
}

/// With more than one lost sign-in, the newest is the one named.
#[tokio::test]
async fn the_newest_lost_sign_in_is_named() {
    let env = setup("out", &[EngineId::Claude, EngineId::Codex]).await;
    let auth = ProviderFailure { class: FailClass::Auth, retry_at: None, detail: String::new() };
    env.state.engines.record_failure(EngineId::Codex, &auth);
    for id in ["prf_system_claude", "prf_system_codex"] {
        env.state.db.record_profile_failure(id, "auth", None).await.unwrap();
    }
    for (older, named) in [("prf_system_claude", "Codex"), ("prf_system_codex", "Claude")] {
        env.set_time("UPDATE llm_profile_state SET updated_at = datetime(?) WHERE profile_id = ?", if named == "Codex" { 2 } else { 3 }, older).await;
        let (reply, meta) = env.turn().await;
        assert_eq!(meta["reason"], "signed_out", "{meta}");
        assert_eq!(meta["account"]["engine"], named, "{meta}");
        assert!(reply.contains(&format!("The {named} sign-in on this computer")), "{reply}");
    }
}

/// signed-out-asks-per-account, guard: of several lost sign-ins the space still names the newest
/// refusal, whatever the engine, and without one the first that the check found.
#[tokio::test]
async fn of_several_lost_sign_ins_the_same_one_is_named_as_before() {
    let env = setup("good", &[EngineId::Claude, EngineId::Codex]).await;
    let work = env.own_folder_account("claude").await;
    let codex = env.own_folder_account_named("codex", "Second").await;
    assert_eq!(env.named().await, None, "every account is signed in");
    env.check_finds_in(&codex, "out").await;
    env.check_finds_in(&work, "out").await;
    env.check_finds("out").await;
    assert_eq!(env.named().await.as_deref(), Some("prf_system_claude"), "nothing refused: the first one the check found");
    env.refused(&codex, 2).await;
    assert_eq!(env.named().await.as_ref(), Some(&codex), "a refusal goes before what the check found");
    env.refused("prf_system_claude", 3).await;
    assert_eq!(env.named().await.as_ref(), Some(&codex), "an older refusal changes nothing");
    env.refused(&work, 1).await;
    assert_eq!(env.named().await.as_ref(), Some(&work), "the newest refusal");
}

/// The night the sign-in runs out: the run fails, and nobody reads or hears about it.
#[tokio::test]
async fn an_overnight_run_on_an_expired_sign_in_posts_and_sends_nothing() {
    let env = setup("expired", &[EngineId::Claude]).await;
    env.quiet_chat().await;
    assert_eq!(env.overnight().await, ("failed".to_string(), vec![]));
    assert_eq!(env.chat().await.len(), 2, "only the seeded messages");
}

/// ...and so does a run that finds no account to run on.
#[tokio::test]
async fn an_overnight_run_with_no_account_posts_and_sends_nothing() {
    let env = setup("out", &[EngineId::Claude]).await;
    env.quiet_chat().await;
    assert_eq!(env.overnight().await, ("failed".to_string(), vec![]));
    let chat = env.chat().await;
    assert_eq!(chat.len(), 2, "only the seeded messages: {:?}", chat.iter().map(|m| &m.text).collect::<Vec<_>>());
}

const NO_ACCOUNT: &str = "no_account";

/// A sign-in card's meta without what it says about its waiting message (its own test:
/// message_answered_after_sign_in_test).
fn card(mut meta: Value) -> Value {
    assert_eq!(meta["parked"], "waiting", "{meta}");
    let keys = meta.as_object_mut().unwrap();
    keys.remove("parked");
    keys.remove("parked_id");
    meta
}

/// The card's meta for Claude's sign-in on this computer, in the space whose account is `id`.
fn claude_here(id: &str) -> Value {
    json!({
        "kind": "setup_needed", "reason": "signed_out", "line": "The Claude sign-in on this computer no longer works.",
        "account": {"profile_id": id, "name": "This machine", "engine": "Claude", "fix": "sign_in"},
    })
}

/// It answered, then the check finds the sign-in gone: the first message after says to sign in again.
#[tokio::test]
async fn a_sign_in_the_check_finds_gone_is_named_with_no_turn_refused() {
    let env = setup("good", &[EngineId::Claude]).await;
    assert_eq!(env.turn().await.0.trim(), "hello from fake claude");
    env.check_finds("out").await;
    assert_eq!(env.last_error("prf_system_claude").await, Value::Null, "no turn was refused");
    let (reply, meta) = env.turn().await;
    assert_eq!(
        reply,
        "⚠️ [Ann] The Claude sign-in on this computer no longer works. Sign in again in Settings › This space › Apps & accounts."
    );
    assert_eq!(card(meta), claude_here("prf_system_claude"));
}

/// ...also when kwnt was restarted in between, which forgets every check.
#[tokio::test]
async fn a_sign_in_found_gone_is_still_named_after_a_restart() {
    let mut env = setup("good", &[EngineId::Claude]).await;
    assert_eq!(env.turn().await.0.trim(), "hello from fake claude");
    env.check_finds("out").await;
    env.restart().await;
    assert_eq!(card(env.turn().await.1), claude_here("prf_system_claude"));
}

/// Signed in on one check and out on a later one is enough, with no turn ever run on it.
#[tokio::test]
async fn a_sign_in_seen_working_by_the_check_alone_is_named() {
    let env = setup("good", &[EngineId::Claude]).await;
    env.check_finds("out").await;
    assert_eq!(card(env.turn().await.1), claude_here("prf_system_claude"));
}

/// Guard: an account that was never signed in is still "add an account", after a restart too.
#[tokio::test]
async fn an_account_never_signed_in_is_not_named_after_a_restart() {
    let mut env = setup("out", &[EngineId::Claude]).await;
    env.restart().await;
    assert_eq!(env.turn().await.1["reason"], NO_ACCOUNT);
    assert_eq!(env.turn().await.1["reason"], NO_ACCOUNT, "nor after a turn that couldn't run");
}

/// Guard: a check that gives no clear answer is no sign-out, though the account worked before.
#[tokio::test]
async fn a_check_without_a_clear_answer_names_nobody() {
    let env = setup("good", &[EngineId::Claude]).await;
    assert_eq!(env.turn().await.0.trim(), "hello from fake claude");
    env.check_finds("unreadable").await;
    assert_eq!(env.turn().await.1["reason"], NO_ACCOUNT);
}

/// ...nor for Codex in its own folder, whose unreadable answer failover treats as signed out.
#[tokio::test]
async fn an_own_folder_check_without_a_clear_answer_names_nobody() {
    let env = setup("out", &[EngineId::Codex]).await;
    let work = env.own_folder_account("codex").await;
    env.check_finds_in(&work, "unreadable").await;
    assert_eq!(env.named().await, None);
}

/// ...and its clear one does name it.
#[tokio::test]
async fn an_own_folder_sign_in_found_gone_is_named() {
    let env = setup("out", &[EngineId::Codex]).await;
    let work = env.own_folder_account("codex").await;
    env.check_finds_in(&work, "out").await;
    assert_eq!(env.named().await, Some(work));
}

/// This computer's sign-in is one for every space: found gone, each names its own account for it.
#[tokio::test]
async fn a_sign_in_found_gone_is_named_in_every_space_that_uses_it() {
    let mut env = setup("good", &[EngineId::Claude]).await;
    let (side, ben) = env.other_space(true).await;
    // It only ever answered in the Default space
    assert_eq!(env.turn().await.0.trim(), "hello from fake claude");
    env.check_finds("out").await;
    env.restart().await;
    assert_eq!(card(env.turn().await.1), claude_here("prf_system_claude"));
    assert_eq!(card(env.turn_of(&ben).await.1), claude_here(&format!("prf_system_claude_{side}")));
}

/// ...and so does a turn refused in one of them.
#[tokio::test]
async fn a_sign_in_refused_in_one_space_is_named_in_the_other() {
    let env = setup("expired", &[EngineId::Claude]).await;
    let (side, ben) = env.other_space(true).await;
    assert_eq!(env.turn().await.1["gave_up"], true);
    assert_eq!(card(env.turn_of(&ben).await.1), claude_here(&format!("prf_system_claude_{side}")));
}

/// Guard: a space that keeps its turns off this computer's sign-in doesn't hear that it is gone.
#[tokio::test]
async fn a_space_with_this_machine_off_does_not_name_it() {
    let env = setup("good", &[EngineId::Claude]).await;
    let (side, ben) = env.other_space(false).await;
    assert_eq!(env.turn().await.0.trim(), "hello from fake claude");
    env.check_finds("out").await;
    assert_eq!(env.turn_of(&ben).await.1["reason"], "host_off");
    assert!(profile_turn::lost_sign_in(&env.state, &side).await.is_none());
}

/// An account with its own folder belongs to one space: only that one names it.
#[tokio::test]
async fn an_own_folder_account_is_named_only_in_its_space() {
    let env = setup("out", &[EngineId::Claude]).await;
    let (side, ben) = env.other_space(true).await;
    let work = env.own_folder_account("claude").await;
    let (reply, meta) = env.turn().await;
    assert_eq!((reply.trim(), &meta["ran_on"]["profile_id"]), ("hello from fake claude", &json!(work)), "{meta}");
    env.check_finds_in(&work, "out").await;
    assert_eq!(env.turn_of(&ben).await.1["reason"], NO_ACCOUNT, "never another space's account");
    assert!(profile_turn::lost_sign_in(&env.state, &side).await.is_none());
    let (reply, meta) = env.turn().await;
    assert_eq!(meta["account"]["profile_id"], json!(work), "{meta}");
    assert!(reply.contains("The sign-in for the Claude account \"Work\" no longer works."), "{reply}");
}

/// Signed in again, it isn't named any more, before any turn ran, and turns run.
#[tokio::test]
async fn once_signed_in_again_it_is_not_named() {
    let env = setup("good", &[EngineId::Claude]).await;
    assert_eq!(env.turn().await.0.trim(), "hello from fake claude");
    env.check_finds("out").await;
    assert_eq!(env.named().await.as_deref(), Some("prf_system_claude"));
    env.check_finds("good").await;
    assert_eq!(env.named().await, None);
    assert_eq!(env.turn().await.0.trim(), "hello from fake claude");
}

/// ...and neither is one a turn was refused on, though that refusal is still stored.
#[tokio::test]
async fn a_refused_sign_in_made_again_is_not_named() {
    let env = setup("expired", &[EngineId::Claude]).await;
    assert_eq!(env.turn().await.1["gave_up"], true);
    assert_eq!(env.named().await.as_deref(), Some("prf_system_claude"));
    env.check_finds("good").await;
    assert_eq!(env.last_error("prf_system_claude").await, "auth");
    assert_eq!(env.named().await, None);
}

/// Guard: while another account works there is no card, its turn runs.
#[tokio::test]
async fn a_sign_in_found_gone_leaves_the_turn_to_another_account() {
    let env = setup("good", &[EngineId::Claude, EngineId::Codex]).await;
    assert_eq!(env.turn().await.0.trim(), "hello from fake claude");
    env.check_finds("out").await;
    let (reply, meta) = env.turn().await;
    assert_eq!(reply.trim(), "hello from fake codex", "{meta}");
}

/// The key is gone, so is what was said about it: the chat asks for an account.
#[tokio::test]
async fn a_removed_key_takes_its_refusal_with_it() {
    let env = setup("out", &[EngineId::AnthropicApi]).await;
    let work = env.refused_key_account("Work", 1).await;
    assert_eq!(env.named().await.as_ref(), Some(&work));
    ok(&env.app, "DELETE", &format!("/api/profiles/{work}/key"), None).await;
    assert_eq!(env.turn().await.1, json!({"kind": "setup_needed", "reason": NO_ACCOUNT}));
    assert_eq!(env.stored(&work).await, None);
}

/// Guard: another account's refused key is still named.
#[tokio::test]
async fn a_removed_key_leaves_another_accounts_refusal() {
    let env = setup("out", &[EngineId::AnthropicApi]).await;
    let (removed, other) = (env.refused_key_account("Work", 3).await, env.refused_key_account("Extra", 2).await);
    ok(&env.app, "DELETE", &format!("/api/profiles/{removed}/key"), None).await;
    assert_eq!(env.stored(&other).await.as_deref(), Some("auth"));
    assert_eq!(env.named().await, Some(other));
}

/// Guard: an account with a sign-in has no key to remove, so its refusal stays.
#[tokio::test]
async fn removing_a_key_that_is_not_there_leaves_a_lost_sign_in() {
    let env = setup("out", &[EngineId::Claude]).await;
    let work = env.own_folder_account("claude").await;
    env.check_finds_in(&work, "out").await;
    env.refused(&work, 1).await;
    ok(&env.app, "DELETE", &format!("/api/profiles/{work}/key"), None).await;
    assert_eq!(env.stored(&work).await.as_deref(), Some("auth"));
    assert_eq!(env.named().await, Some(work));
}

/// This computer's key is one for every space: a new one ends the old one's refusal in each.
#[tokio::test]
async fn a_new_key_for_this_computer_ends_the_old_refusal_in_every_space() {
    let env = setup("out", &[EngineId::AnthropicApi]).await;
    let (side, _) = env.other_space(true).await;
    let there = format!("prf_system_claude_{side}");
    env.state.db.set_setting("anthropic_api_key", "made-up-old-key").await.unwrap();
    for id in ["prf_system_claude", &there] {
        env.refused(id, 1).await;
    }
    assert_eq!(env.named().await.as_deref(), Some("prf_system_claude"));
    ok(&env.app, "POST", "/api/settings", Some(json!({"anthropic_api_key": "made-up-new-key"}))).await;
    for id in ["prf_system_claude", &there] {
        assert!(env.is_forgotten(id).await, "{id} still has the old key's refusal");
    }
    assert_eq!(env.named().await, None);
    assert!(profile_turn::lost_sign_in(&env.state, &side).await.is_none());
}

/// Only what the replaced key can have caused is forgotten. Codex is the one that is: its key was
/// replaced and its sign-in works.
#[tokio::test]
async fn a_new_key_leaves_what_can_be_a_lost_sign_in() {
    let env = setup("good", &[EngineId::Claude, EngineId::Codex]).await;
    env.check_finds("out").await;
    // Claude had a key too, but its sign-in worked and is gone: either can be what was refused
    for key in ["anthropic_api_key", "openai_api_key"] {
        env.state.db.set_setting(key, "made-up-old-key").await.unwrap();
    }
    // Grok gets no new key
    env.state.db.set_setting("xai_api_key", "made-up-old-key").await.unwrap();
    for id in ["prf_system_claude", "prf_system_codex", "prf_system_grok"] {
        env.refused(id, 1).await;
    }
    let keys = json!({"anthropic_api_key": "made-up-new-key", "openai_api_key": "made-up-new-key"});
    ok(&env.app, "POST", "/api/settings", Some(keys)).await;
    assert!(env.is_forgotten("prf_system_codex").await, "Codex still has the old key's refusal");
    for id in ["prf_system_claude", "prf_system_grok"] {
        assert_eq!(env.stored(id).await.as_deref(), Some("auth"), "{id}");
    }
}

/// ...and a first key replaces none: what was refused before it was the sign-in.
#[tokio::test]
async fn a_first_key_leaves_the_refused_sign_in() {
    let env = setup("out", &[EngineId::Codex]).await;
    env.state.db.set_setting("openai_api_key", "made-up-old-key").await.unwrap();
    for id in ["prf_system_claude", "prf_system_codex"] {
        env.refused(id, 1).await;
    }
    let keys = json!({"anthropic_api_key": "made-up-new-key", "openai_api_key": "made-up-new-key"});
    ok(&env.app, "POST", "/api/settings", Some(keys)).await;
    assert!(env.is_forgotten("prf_system_codex").await, "Codex still has the old key's refusal");
    assert_eq!(env.stored("prf_system_claude").await.as_deref(), Some("auth"));
}

/// Two accounts of one kind are signed out: the newest is named, then the other once that one works.
#[tokio::test]
async fn of_two_signed_out_accounts_the_other_is_named_once_the_newest_works() {
    let env = setup("out", &[EngineId::Claude]).await;
    let (work, extra) = (env.own_folder_account_named("claude", "Work").await, env.own_folder_account_named("claude", "Extra").await);
    for (newest, other) in [(&work, &extra), (&extra, &work)] {
        for (id, hours) in [(newest, 2), (other, 3)] {
            env.check_finds_in(id, "out").await;
            env.refused(id, hours).await;
        }
        assert_eq!(env.named().await.as_ref(), Some(newest));
        env.check_finds_in(newest, "good").await;
        assert_eq!(env.named().await.as_ref(), Some(other));
    }
}

/// A new key that is refused too: the refusal is still true, so the chat keeps asking for a key.
#[tokio::test]
async fn a_new_key_that_is_refused_too_keeps_the_refusal() {
    let env = setup("out", &[EngineId::AnthropicApi]).await;
    env.state.db.set_setting("anthropic_api_key", "made-up-new-key").await.unwrap();
    env.refused("prf_system_claude", 1).await;
    let auth = ProviderFailure { class: FailClass::Auth, retry_at: None, detail: String::new() };
    env.state.engines.record_failure(EngineId::AnthropicApi, &auth);
    profile_turn::forget_replaced_keys(&env.state, &[Engine::Claude]).await;
    assert_eq!(env.named().await.as_deref(), Some("prf_system_claude"));
    // A key nothing says is bad
    env.state.engines.store(vec![(EngineId::AnthropicApi, api_refusal(500, ""))]);
    profile_turn::forget_replaced_keys(&env.state, &[Engine::Claude]).await;
    assert_eq!(env.named().await, None);
}
