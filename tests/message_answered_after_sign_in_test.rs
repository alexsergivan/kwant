//! message-answered-after-sign-in: a person's message that met a signed-out account is kept, and the
//! bot answers it by itself once an account works again: once, and never when the person moved on.
//! The real scheduler loop and a fake claude on PATH, no real login. Its own test binary: it changes
//! PATH, HOME and the process env.

#[path = "common/exe.rs"]
mod exe;

use axum::{
    body::{to_bytes, Body},
    http::Request,
    Router,
};
use chrono::{DateTime, Duration as Span, Utc};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{questions::QuestionPlace, spaces::SpaceId, waiting::WaitingItem, Database},
    drivers::{
        engines::{EngineId, DISABLED_SETTING},
        events::RuntimeEvent,
    },
    router::LayaRouter,
    server::{bot_budget, continuity, create_router, delegation::pause_release, engine_routes, scheduler, sign_in_hold, spend_stop, AppState},
    tools::ToolRunner,
};
use kwnt::server::{continuity::SelfScope, scheduler_heartbeat::Heartbeat, turns::Slot};
use serde_json::{json, Value};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;
use tokio::sync::{Mutex, MutexGuard};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

/// `$FAKE_DIR/login` is the state of the sign-in: `good`, `out`, or `expired` (the check still says
/// signed in, the next turn is refused and the sign-in becomes `out`). A turn that ran leaves what it
/// was asked in `$FAKE_DIR/prompts`. A work-ahead run answers with `$FAKE_DIR/ahead`. While
/// `$FAKE_DIR/hold` is there, a turn stops before it answers or is refused, and leaves `$FAKE_DIR/held`.
/// (`exe::write_executable` makes the prompt its last argument.)
const FAKE_CLAUDE: &str = r#"#!/bin/sh
login=$(cat "$FAKE_DIR/login")
case "$1" in
  --version) echo "2.1.358 (Claude Code)"; exit 0 ;;
  auth)
    if [ "$login" = out ]; then echo '{"loggedIn":false}'; exit 1; fi
    echo '{"loggedIn":true,"authMethod":"claude.ai"}'; exit 0 ;;
esac
for asked in "$@"; do :; done
while [ -e "$FAKE_DIR/hold" ]; do : > "$FAKE_DIR/held"; sleep 0.05; done
if [ "$login" != good ]; then
  echo out > "$FAKE_DIR/login"
  echo '{"type":"result","subtype":"success","is_error":true,"num_turns":1,"result":"Not logged in · Please run /login","usage":{"input_tokens":0,"output_tokens":0}}'
  exit 1
fi
reply="here is your answer"
case "$asked" in *"[NOTHING]"*) reply=$(cat "$FAKE_DIR/ahead") ;; esac
n=$(ls "$FAKE_DIR/prompts" | wc -l)
printf '%s' "$asked" > "$FAKE_DIR/prompts/$(printf '%03d' "$n")-$$"
echo '{"type":"result","is_error":false,"num_turns":1,"result":"'"$reply"'","usage":{"input_tokens":3,"output_tokens":4}}'
"#;

struct Env {
    app: Router,
    state: AppState,
    ann: String,
    fake: PathBuf,
    /// The running scheduler loop.
    scheduler: (CancellationToken, JoinHandle<()>),
    tmp: tempfile::TempDir,
    _one_at_a_time: MutexGuard<'static, ()>,
}

/// A Claude bot called `name`.
async fn bot(app: &Router, name: &str) -> String {
    let bot = json!({"name": name, "title": format!("{name} the tester"), "persona_prompt": "Test persona", "avatar_sprite": "s",
        "driver_type": "cli", "preferred_model": "claude"});
    id(&ok(app, "POST", "/api/kwants", Some(bot)).await)
}

/// kwant on `dir`, as a start of the app opens it, with its scheduler running.
async fn kwant_on(dir: &Path) -> (AppState, Router, (CancellationToken, JoinHandle<()>)) {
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
    let app = create_router(state.clone());
    let stop = CancellationToken::new();
    let running = scheduler::spawn(state.clone(), stop.clone());
    (state, app, (stop, running))
}

/// Ann on Claude, the only engine, with the sign-in in state `login`. `worked`: it worked before.
async fn setup(login: &str, worked: bool) -> Env {
    static ONE: Mutex<()> = Mutex::const_new(());
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    let one_at_a_time = ONE.lock().await;
    let fake = DIR.get_or_init(|| {
        let dir = tempfile::tempdir().unwrap().keep();
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        exe::write_executable(bin.join("claude"), FAKE_CLAUDE);
        std::env::set_var("PATH", format!("{}:/usr/bin:/bin", bin.display()));
        std::env::set_var("HOME", &dir);
        std::env::set_var("FAKE_DIR", &dir);
        for var in [
            "ANTHROPIC_API_KEY", "OPENAI_API_KEY", "XAI_API_KEY", "MISTRAL_API_KEY", "OLLAMA_MODEL", "CLAUDE_CONFIG_DIR",
            "CLAUDE_CODE_OAUTH_TOKEN",
        ] {
            std::env::remove_var(var);
        }
        std::env::set_var("OLLAMA_URL", "http://127.0.0.1:9");
        dir
    });
    std::fs::write(fake.join("login"), login).unwrap();
    std::fs::write(fake.join("ahead"), "[NOTHING]").unwrap();
    for gate in ["hold", "held"] {
        let _ = std::fs::remove_file(fake.join(gate));
    }
    let _ = std::fs::remove_dir_all(fake.join("prompts"));
    std::fs::create_dir_all(fake.join("prompts")).unwrap();

    let tmp = tempfile::tempdir().unwrap();
    let (state, app, scheduler) = kwant_on(tmp.path()).await;
    only_engines(&state, &[EngineId::Claude]).await;
    ok(&app, "POST", "/api/engines/recheck", None).await;
    if worked && login == "out" {
        state.db.record_profile_failure("prf_system_claude", "auth", None).await.unwrap();
    }
    let ann = bot(&app, "Ann").await;
    Env { app, state, ann, fake: fake.clone(), scheduler, tmp, _one_at_a_time: one_at_a_time }
}

/// Turns every engine off but `on`.
async fn only_engines(state: &AppState, on: &[EngineId]) {
    let off: Vec<&str> = EngineId::ALL.into_iter().filter(|e| !on.contains(e)).map(EngineId::as_str).collect();
    state.db.set_setting(DISABLED_SETTING, &json!(off).to_string()).await.unwrap();
    engine_routes::load_disabled(state).await;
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

fn id(v: &Value) -> String {
    v["id"].as_str().expect("an id").to_string()
}

async fn wait_for<F: Future<Output = bool>>(what: &str, mut done: impl FnMut() -> F) {
    let end = tokio::time::Instant::now() + Duration::from_secs(30);
    while !done().await {
        assert!(tokio::time::Instant::now() < end, "waited 30 s for {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Whether a scheduler pass that started after `asked` is over. Its end must be later than its start:
/// with both in the same millisecond, that end can be the pass before's, while this one has only begun.
fn a_pass_is_over(heartbeat: &Heartbeat, asked: DateTime<Utc>) -> bool {
    let time = |t: Option<String>| t.and_then(|t| DateTime::parse_from_rfc3339(&t).ok());
    let s = heartbeat.status_at(Utc::now().timestamp_millis());
    matches!((time(s.pass_started_at), time(s.last_tick_at)), (Some(started), Some(ended)) if started > asked && ended > started)
}

impl Env {
    /// One whole scheduler pass that started after this call.
    async fn pass(&self) {
        let asked = Utc::now();
        wait_for("a scheduler pass", || async {
            let over = a_pass_is_over(&self.state.scheduler_heartbeat, asked);
            if !over {
                self.state.scheduler_wake.notify_one();
            }
            over
        })
        .await;
    }

    /// Two passes, and every turn they started in `chat` to its end.
    async fn settled(&self, chat: &str) {
        for _ in 0..2 {
            self.pass().await;
            self.idle(chat).await;
        }
    }

    async fn idle(&self, chat: &str) {
        wait_for("the chat to be idle", || async { !self.state.turns.has_job(chat) }).await;
    }

    async fn stop_scheduler(&mut self) {
        self.scheduler.0.cancel();
        (&mut self.scheduler.1).await.unwrap();
    }

    fn start_scheduler(&mut self) {
        let stop = CancellationToken::new();
        self.scheduler = (stop.clone(), scheduler::spawn(self.state.clone(), stop));
    }

    /// kwant stops and starts again on the same data.
    async fn restart(mut self) -> Env {
        self.stop_scheduler().await;
        let (state, app, scheduler) = kwant_on(self.tmp.path()).await;
        Env { app, state, scheduler, ..self }
    }

    /// The person writes `text` to `bot`, and its turn ends.
    async fn write_to(&self, bot: &str, text: &str) {
        ok(&self.app, "POST", "/api/chat/send", Some(json!({"kwant_id": bot, "prompt": text, "sender_id": "user"}))).await;
        self.idle(bot).await;
    }

    async fn write(&self, text: &str) {
        self.write_to(&self.ann, text).await;
    }

    async fn sign_in(&self) {
        self.sign_in_as("good").await;
    }

    async fn sign_in_as(&self, login: &str) {
        std::fs::write(self.fake.join("login"), login).unwrap();
        ok(&self.app, "POST", "/api/engines/recheck", None).await;
    }

    /// The next turn stops in the middle, with no answer and no card, until [`Self::let_go`].
    fn hold_turns(&self) {
        std::fs::write(self.fake.join("hold"), "").unwrap();
    }

    async fn a_turn_is_held(&self) {
        wait_for("a turn to be held", || async { self.fake.join("held").exists() }).await;
    }

    fn let_go(&self) {
        std::fs::remove_file(self.fake.join("hold")).unwrap();
    }

    /// Posts `body` to `uri` and runs one whole pass while the request stands still: `text` is saved in
    /// `chat`, and its turn has no job yet. Then the request goes on, and its turn ends. The request
    /// stops itself there, at kwant's test hook for `at`: the chat, or the question that is answered.
    async fn send_with_a_pass_once_saved(&self, uri: &str, body: Value, at: &str, chat: &str, text: &str) {
        let (stopped, go_on) = pause_release(at);
        let req = Request::builder().method("POST").uri(uri).header("content-type", "application/json");
        let sent = tokio::spawn(self.app.clone().oneshot(req.body(Body::from(body.to_string())).unwrap()));
        tokio::time::timeout(Duration::from_secs(30), stopped.notified()).await.expect("the request stops once its message is saved");
        assert!(self.state.db.list_messages(chat, 100).await.unwrap().iter().any(|m| m.text == text), "the message is saved");
        assert!(!self.state.turns.has_job(chat), "its turn has no job yet");
        self.pass().await;
        assert!(!self.state.turns.has_job(chat), "the whole pass ran before its turn had a job");
        go_on.notify_one();
        assert!(sent.await.unwrap().unwrap().status().is_success());
        self.idle(chat).await;
    }

    /// What each turn that ran was asked, oldest first.
    fn asked(&self) -> Vec<String> {
        let mut files: Vec<PathBuf> = std::fs::read_dir(self.fake.join("prompts")).unwrap().map(|f| f.unwrap().path()).collect();
        files.sort();
        files.iter().map(|f| std::fs::read_to_string(f).unwrap()).collect()
    }

    /// The replies in `chat`, oldest first, without kwant's own notices.
    async fn replies(&self, chat: &str) -> Vec<String> {
        let all = self.state.db.list_messages(chat, 100).await.unwrap();
        all.into_iter().filter(|m| m.sender_role == "kwant" && m.text.contains("here is")).map(|m| m.text.trim().to_string()).collect()
    }

    /// The sign-in cards in Ann's chat, oldest first: what each says about its message.
    async fn cards(&self) -> Vec<Value> {
        self.cards_in(&self.ann).await
    }

    /// Both kinds: the turn was refused before it started (`setup_needed`), or in the middle
    /// (`turn_failed`).
    async fn cards_in(&self, chat: &str) -> Vec<Value> {
        self.on_cards(chat, "parked").await
    }

    /// What each card in `chat` has under `key`, oldest first.
    async fn on_cards(&self, chat: &str, key: &str) -> Vec<Value> {
        let all = self.state.db.list_messages(chat, 100).await.unwrap();
        let metas = all.iter().filter_map(|m| serde_json::from_str::<Value>(m.meta.as_deref()?).ok());
        metas.filter(|m| m["kind"] == "setup_needed" || m["kind"] == "turn_failed").map(|m| m[key].clone()).collect()
    }

    /// Ann's message is kept behind `hold`, signed out or not, and her card says so. Once `ended`
    /// has ended the hold, she answers the message once, and her card says nothing of it any more.
    async fn assert_waits_for(&self, hold: &str, ended: impl Future<Output = ()>) {
        for signed_in in [false, true] {
            if signed_in {
                self.sign_in().await;
            }
            self.assert_nothing_runs(&self.ann).await;
            assert_eq!(self.cards().await, ["waiting"], "signed in: {signed_in}");
            assert_eq!(self.on_cards(&self.ann, "parked_for").await, [hold], "signed in: {signed_in}");
        }
        ended.await;
        self.assert_answered_once(&self.ann).await;
        assert_eq!(self.asked().len(), 1);
        assert_eq!(self.cards().await, ["ran"]);
        assert_eq!(self.on_cards(&self.ann, "parked_for").await, [Value::Null]);
    }

    /// The kept messages are 24 hours old.
    async fn a_day_passes(&self) {
        self.set_time("UPDATE parked_turns SET retry_at = ?", Utc::now() - Span::minutes(1)).await;
    }

    /// The kept messages are 24 hours old, and kwant looks at them.
    async fn a_day_later(&self) {
        self.a_day_passes().await;
        self.pass().await;
        assert_eq!(self.cards().await, [Value::Null], "the card offers Send again");
    }

    /// What Needs you asks the person.
    async fn needs_you(&self) -> Vec<WaitingItem> {
        self.state.db.list_waiting(None).await.unwrap()
    }

    /// The title and body of the notification that Ann's turn on a new message ends with.
    async fn notice(&self) -> (String, String) {
        let mut events = self.state.event_sender.subscribe();
        let notifier = continuity::spawn_notifier(self.state.clone());
        self.write("The BLUE list.").await;
        let said = tokio::time::timeout(Duration::from_secs(30), async {
            loop {
                if let RuntimeEvent::Notify { kind, title, body, .. } = events.recv().await.unwrap() {
                    assert_eq!(kind, "turn_stopped", "{title}: {body}");
                    return (title, body);
                }
            }
        })
        .await
        .expect("a notification");
        notifier.abort();
        said
    }

    /// Runs `sql` on the database file, with `time` as its one value.
    async fn set_time(&self, sql: &str, time: DateTime<Utc>) {
        let url = format!("sqlite://{}", self.tmp.path().join("kwnt.db").display());
        let pool = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect(&url).await.unwrap();
        sqlx::query(sql).bind(time).execute(&pool).await.unwrap();
        pool.close().await;
    }

    /// One work-ahead run in Ann's chat, whose messages are hours old, to its end. The scheduler is
    /// stopped, so the run is first to look at the chat after the sign-in.
    async fn work_ahead(&self, says: &str) {
        std::fs::write(self.fake.join("ahead"), says).unwrap();
        // Shifted in SQL, which keeps the column's own format. A bound time is written with a `T`,
        // which sorts after the space: on the same day these would count as newer than the reply.
        let sql = "UPDATE messages SET created_at = datetime(created_at, '-7 hours')";
        self.state.db.exec_raw_for_test(sql).await.unwrap();
        let started = ok(&self.app, "POST", "/api/work-ahead/run", None).await;
        assert_eq!(started["started"].as_array().unwrap().len(), 1, "the chat is quiet, so a run starts: {started}");
        wait_for("the work-ahead run to end", || async {
            self.state.db.last_work_ahead_run(&self.ann).await.unwrap().is_some_and(|r| r.status != "running")
        })
        .await;
        self.idle(&self.ann).await;
    }

    /// The team chat of a new team led by Ann, and the team.
    async fn team_chat(&self) -> (String, String) {
        let team = json!({"name": "sales", "description": "x", "lead_kwant_id": self.ann, "member_kwants": [self.ann]});
        let team = id(&ok(&self.app, "POST", "/api/teams", Some(team)).await);
        let chats = ok(&self.app, "GET", "/api/channels", None).await;
        (id(chats.as_array().unwrap().iter().find(|c| c["name"] == "team-sales").expect("the team's chat")), team)
    }

    /// Asserts that `chat` got exactly one answer by itself, and that more passes start nothing.
    async fn assert_answered_once(&self, chat: &str) {
        self.settled(chat).await;
        assert_eq!(self.replies(chat).await, ["here is your answer"]);
        self.settled(chat).await;
        assert_eq!(self.replies(chat).await.len(), 1, "a later pass starts nothing");
    }

    /// Asserts that the two messages in `chat` both wait, and that after the sign-in one turn answers
    /// both: `blue`, then `green`.
    async fn assert_both_wait_for_one_answer(&self, chat: &str, blue: &str, green: &str) {
        assert_eq!(self.cards_in(chat).await, ["waiting", "waiting"]);
        self.sign_in().await;
        self.assert_answered_once(chat).await;
        let asked = self.asked();
        assert_eq!(asked.len(), 1, "{asked:?}");
        let (blue, green) = (asked[0].find(blue), asked[0].find(green));
        assert!(blue.is_some() && blue < green, "both, in order: {}", asked[0]);
        assert_eq!(self.cards_in(chat).await, ["ran", "ran"]);
    }

    /// An open question of Ann's in her chat.
    async fn question(&self) -> String {
        let place = QuestionPlace {
            kwant_id: self.ann.clone(),
            channel_id: None,
            direct_kwant_id: Some(self.ann.clone()),
            thread_id: None,
            turn_id: None,
        };
        self.state.db.create_question(&place, "Which day suits you?", &[]).await.unwrap().id
    }

    /// Asserts that no turn runs by itself.
    async fn assert_nothing_runs(&self, chat: &str) {
        let before = self.asked().len();
        self.settled(chat).await;
        assert_eq!(self.asked().len(), before, "{:?}", self.asked());
    }
}

#[tokio::test]
async fn a_message_sent_while_signed_out_is_answered_once_after_the_sign_in() {
    let env = setup("out", true).await;
    env.write("What is on the BLUE list?").await;
    env.assert_nothing_runs(&env.ann).await;
    env.sign_in().await;
    env.assert_answered_once(&env.ann).await;
    let asked = env.asked();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(asked[0].contains("What is on the BLUE list?"), "{}", asked[0]);
}

/// The sign-in runs out during the turn, before the model did anything.
#[tokio::test]
async fn a_message_whose_own_turn_lost_the_sign_in_is_answered_once_after_the_next() {
    let env = setup("expired", true).await;
    env.write("What is on the BLUE list?").await;
    env.assert_nothing_runs(&env.ann).await;
    env.sign_in().await;
    env.assert_answered_once(&env.ann).await;
    assert_eq!(env.asked().len(), 1);
}

#[tokio::test]
async fn two_messages_in_one_chat_get_one_turn_with_both() {
    let env = setup("out", true).await;
    env.write("First, the BLUE list.").await;
    env.write("Then the GREEN list.").await;
    env.sign_in().await;
    env.assert_answered_once(&env.ann).await;
    let asked = env.asked();
    assert_eq!(asked.len(), 1, "{asked:?}");
    let (blue, green) = (asked[0].find("First, the BLUE list."), asked[0].find("Then the GREEN list."));
    assert!(blue.is_some() && blue < green, "both, in order: {}", asked[0]);
}

#[tokio::test]
async fn messages_in_two_chats_get_one_answer_each() {
    let env = setup("out", true).await;
    let ben = bot(&env.app, "Ben").await;
    env.write("The BLUE list.").await;
    env.write_to(&ben, "The GREEN list.").await;
    env.sign_in().await;
    env.assert_answered_once(&env.ann).await;
    env.assert_answered_once(&ben).await;
    assert_eq!(env.asked().len(), 2);
}

#[tokio::test]
async fn a_message_is_still_answered_once_when_kwant_restarted_before_the_sign_in() {
    let env = setup("out", true).await;
    env.write("The BLUE list.").await;
    let env = env.restart().await;
    env.assert_nothing_runs(&env.ann).await;
    env.sign_in().await;
    env.assert_answered_once(&env.ann).await;
    let env = env.restart().await;
    env.assert_nothing_runs(&env.ann).await;
}

/// An answer on a question card is not in the chat, so without this the bot never learns it.
#[tokio::test]
async fn an_answer_to_a_question_card_reaches_the_bot_after_the_sign_in() {
    let env = setup("out", true).await;
    let q = env.question().await;
    ok(&env.app, "POST", &format!("/api/questions/{q}/answer"), Some(json!({"text": "TUESDAY"}))).await;
    env.idle(&env.ann).await;
    env.sign_in().await;
    env.assert_answered_once(&env.ann).await;
    let asked = env.asked();
    assert!(asked.len() == 1 && asked[0].contains("Which day suits you?") && asked[0].contains("TUESDAY"), "{asked:?}");
}

/// Work ahead looked at the chat first and had nothing to say: the message still gets its answer.
#[tokio::test]
async fn a_work_ahead_run_with_nothing_to_say_does_not_eat_the_message() {
    let mut env = setup("out", true).await;
    env.write("The BLUE list.").await;
    env.stop_scheduler().await;
    env.sign_in().await;
    env.work_ahead("[NOTHING]").await;
    env.start_scheduler();
    env.assert_answered_once(&env.ann).await;
}

/// The card says the bot answers by itself only while that is true: "waiting" with the message kept,
/// "ran" once it was answered, nothing when it is too old and "Send again" is the way.
#[tokio::test]
async fn the_card_says_whether_the_message_waits() {
    let env = setup("out", true).await;
    env.write("The BLUE list.").await;
    env.write("The GREEN list.").await;
    assert_eq!(env.cards().await, ["waiting", "waiting"]);
    env.sign_in().await;
    env.assert_answered_once(&env.ann).await;
    assert_eq!(env.cards().await, ["ran", "ran"]);
}

#[tokio::test]
async fn a_message_older_than_a_day_never_runs_by_itself() {
    let env = setup("out", true).await;
    env.write("The BLUE list.").await;
    env.set_time("UPDATE parked_turns SET retry_at = ?", Utc::now() - Span::minutes(1)).await;
    env.pass().await;
    assert_eq!(env.cards().await, [Value::Null], "the card offers Send again");
    env.sign_in().await;
    env.assert_nothing_runs(&env.ann).await;
}

/// The person wrote again before kwant could look: only that message is answered.
#[tokio::test]
async fn a_message_the_person_wrote_again_after_the_sign_in_gets_one_answer() {
    let mut env = setup("out", true).await;
    env.write("The BLUE list.").await;
    env.stop_scheduler().await;
    env.sign_in().await;
    env.write("The BLUE list, again.").await;
    env.start_scheduler();
    env.assert_answered_once(&env.ann).await;
    let asked = env.asked();
    assert!(asked.len() == 1 && asked[0].contains("The BLUE list, again."), "{asked:?}");
}

/// The new message and the release start together: the new message is answered once whoever is
/// first, and the old one never after it.
#[tokio::test]
async fn a_new_message_that_races_the_release_is_answered_once() {
    let mut env = setup("out", true).await;
    env.write("The BLUE list.").await;
    env.stop_scheduler().await;
    env.sign_in().await;
    env.start_scheduler();
    env.write("Now the GREEN list.").await;
    env.settled(&env.ann).await;
    let asked = env.asked();
    assert_eq!(asked.iter().filter(|a| a.contains("Now the GREEN list.")).count(), 1, "{asked:?}");
    assert!(asked.len() <= 2 && asked.last().unwrap().contains("Now the GREEN list."), "{asked:?}");
}

#[tokio::test]
async fn a_message_work_ahead_already_answered_never_runs() {
    let mut env = setup("out", true).await;
    env.write("The BLUE list.").await;
    env.stop_scheduler().await;
    env.sign_in().await;
    env.work_ahead("While you were away I made the list.").await;
    assert_eq!(env.asked().len(), 1);
    env.start_scheduler();
    env.assert_nothing_runs(&env.ann).await;
}

#[tokio::test]
async fn a_message_in_an_archived_channel_or_to_a_deleted_bot_never_runs() {
    let env = setup("out", true).await;
    let (chat, team) = env.team_chat().await;
    ok(&env.app, "POST", "/api/chat/send", Some(json!({"channel_id": chat, "prompt": "The BLUE list.", "sender_id": "user"}))).await;
    env.idle(&chat).await;
    let ben = bot(&env.app, "Ben").await;
    env.write_to(&ben, "The GREEN list.").await;
    ok(&env.app, "DELETE", &format!("/api/teams/{team}"), None).await;
    ok(&env.app, "DELETE", &format!("/api/kwants/{ben}"), None).await;
    env.sign_in().await;
    env.assert_nothing_runs(&chat).await;
    env.assert_nothing_runs(&ben).await;
}

// bots-stop-keeps-a-waiting-message: only the person's own Stop ends a kept message whose turn stands
// in line.

impl Env {
    /// An account works again while a reply of Ann's in `chat` still runs (the returned place), so
    /// the turn with the message kept there stands in line. The scheduler is stopped then.
    async fn sign_in_behind_a_reply(&mut self, chat: &str) -> Slot {
        let Ok(place) = self.state.turns.limiter.try_acquire_in(&self.ann, Some(chat)) else { panic!("the chat is quiet") };
        self.sign_in().await;
        if self.scheduler.0.is_cancelled() {
            self.start_scheduler();
        }
        self.pass().await;
        wait_for("the kept message's turn to be in line", || async { self.state.turns.limiter.load("").2 == 1 }).await;
        self.stop_scheduler().await;
        place
    }

    /// Stops what `body` names, everything without one: by the person, or by a bot with its turn token.
    async fn stop(&self, by_a_bot: bool, body: Option<Value>) {
        let mut req = Request::builder().method("POST").uri("/api/chat/cancel").header("content-type", "application/json");
        if by_a_bot {
            let bot = SelfScope { kwant_id: self.ann.clone(), kwant_name: "Ann".into(), ..Default::default() };
            self.state.self_tools.lock().await.insert("a-bots-turn".into(), bot);
            req = req.header("authorization", "Bearer a-bots-turn");
        }
        let body = body.map(|v| Body::from(v.to_string())).unwrap_or_else(Body::empty);
        let resp = self.app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
        assert!(resp.status().is_success(), "{}", resp.status());
        let v: Value = serde_json::from_slice(&to_bytes(resp.into_body(), usize::MAX).await.unwrap()).unwrap();
        assert_eq!(v["cancelled"], 1, "the waiting turn is stopped: {v}");
    }

    /// Asserts that Ann's message still waits after its turn in line was ended, and is answered once
    /// when `place` is free.
    async fn assert_waits_and_is_answered(&mut self, place: Slot) {
        let ann = self.ann.clone();
        self.idle(&ann).await;
        assert_eq!(self.cards().await, ["waiting"], "the card still says that it waits");
        drop(place);
        self.start_scheduler();
        self.assert_answered_once(&ann).await;
        let asked = self.asked();
        assert!(asked.len() == 1 && asked[0].contains("The BLUE list."), "{asked:?}");
        assert_eq!(self.cards().await, ["ran"]);
    }

    /// Asserts that Ann's message is over after its turn in line was ended.
    async fn assert_over(&mut self, place: Slot) {
        let ann = self.ann.clone();
        self.idle(&ann).await;
        assert_eq!(self.cards().await, [Value::Null], "the card offers Send again");
        drop(place);
        self.start_scheduler();
        self.assert_nothing_runs(&ann).await;
        self.stop_scheduler().await;
    }
}

#[tokio::test]
async fn a_bots_stop_in_the_chat_leaves_the_message_waiting() {
    let mut env = setup("out", true).await;
    env.write("The BLUE list.").await;
    let place = env.sign_in_behind_a_reply(&env.ann.clone()).await;
    env.stop(true, Some(json!({"kwant_id": env.ann}))).await;
    env.assert_waits_and_is_answered(place).await;
}

#[tokio::test]
async fn a_bots_stop_all_leaves_the_message_waiting() {
    let mut env = setup("out", true).await;
    env.write("The BLUE list.").await;
    let place = env.sign_in_behind_a_reply(&env.ann.clone()).await;
    env.stop(true, None).await;
    env.assert_waits_and_is_answered(place).await;
}

/// The sweep only ends turns that run, so its cancel is called here directly.
#[tokio::test]
async fn the_silent_turn_sweep_leaves_the_message_waiting() {
    let mut env = setup("out", true).await;
    env.write("The BLUE list.").await;
    let place = env.sign_in_behind_a_reply(&env.ann.clone()).await;
    assert_eq!(env.state.turns.cancel_lost(&env.ann), 1);
    env.assert_waits_and_is_answered(place).await;
}

/// Each Stop comes in the moment the turn gets its place, so it ends some in line and some just
/// before they start.
#[tokio::test]
async fn a_bot_that_stops_the_chat_again_and_again_only_delays_the_answer() {
    let mut env = setup("out", true).await;
    env.write("The BLUE list.").await;
    let ann = env.ann.clone();
    for round in 0..10 {
        let place = env.sign_in_behind_a_reply(&ann).await;
        drop(place);
        assert_eq!(env.state.turns.cancel(Some(&ann)), 1);
        env.idle(&ann).await;
        assert_eq!(env.cards().await, ["waiting"], "after Stop {round}");
    }
    env.start_scheduler();
    env.assert_answered_once(&ann).await;
    assert_eq!(env.asked().len(), 1);
}

#[tokio::test]
async fn the_persons_stop_ends_a_message_in_line() {
    for in_the_chat in [true, false] {
        let mut env = setup("out", true).await;
        env.write("The BLUE list.").await;
        let place = env.sign_in_behind_a_reply(&env.ann.clone()).await;
        env.stop(false, in_the_chat.then(|| json!({"kwant_id": env.ann}))).await;
        env.assert_over(place).await;
    }
}

/// Both before the turn can end.
#[tokio::test]
async fn the_persons_stop_wins_over_a_bots_in_either_order() {
    for person_first in [true, false] {
        let mut env = setup("out", true).await;
        env.write("The BLUE list.").await;
        let place = env.sign_in_behind_a_reply(&env.ann.clone()).await;
        let turns = &env.state.turns;
        let stopped = match person_first {
            true => (turns.stop(&env.ann), turns.cancel(Some(&env.ann))),
            false => (turns.cancel(Some(&env.ann)), turns.stop(&env.ann)),
        };
        assert_eq!(stopped, (1, 1));
        env.assert_over(place).await;
    }
}

#[tokio::test]
async fn a_message_in_line_in_a_channel_that_is_archived_is_over() {
    let mut env = setup("out", true).await;
    let (chat, team) = env.team_chat().await;
    ok(&env.app, "POST", "/api/chat/send", Some(json!({"channel_id": chat, "prompt": "The BLUE list.", "sender_id": "user"}))).await;
    env.idle(&chat).await;
    let kept = env.state.db.kept_messages().await.unwrap();
    assert_eq!(kept.len(), 1);
    let place = env.sign_in_behind_a_reply(&chat).await;
    ok(&env.app, "DELETE", &format!("/api/teams/{team}"), None).await;
    env.idle(&chat).await;
    drop(place);
    env.start_scheduler();
    env.assert_nothing_runs(&chat).await;
    assert_eq!(env.state.db.kept_message_status(&kept[0].id).await.unwrap().as_deref(), Some("dropped"));
}

/// No account ever worked here: that card stays as it is, and nothing waits.
#[tokio::test]
async fn a_message_with_no_account_at_all_is_not_kept() {
    let env = setup("out", false).await;
    env.write("The BLUE list.").await;
    assert_eq!(env.state.db.list_parked().await.unwrap().len(), 0);
    env.sign_in().await;
    env.assert_nothing_runs(&env.ann).await;
}

/// A turn in an outside person's thread needs options a kept row doesn't have, so none waits there.
#[tokio::test]
async fn only_a_thread_of_the_person_keeps_its_message() {
    let env = setup("out", true).await;
    let own = env.state.db.create_thread(&env.ann, "Own", "chat", None, "user").await.unwrap().id;
    let customer = env.state.db.create_thread(&env.ann, "Customer", "chat", None, "telegram-customer").await.unwrap().id;
    for (thread, text) in [(&customer, "The BLUE list."), (&own, "The GREEN list.")] {
        ok(&env.app, "POST", "/api/chat/send", Some(json!({"thread_id": thread, "prompt": text, "sender_id": "user"}))).await;
        env.idle(thread).await;
    }
    env.sign_in().await;
    env.assert_answered_once(&own).await;
    env.assert_nothing_runs(&customer).await;
    assert_eq!(env.asked().len(), 1, "{:?}", env.asked());
}

// kept-message-survives-a-check-in-between: kwant's regular check runs while the person's next
// message has no answer and no card yet. Each test stops that message at a gate, runs one whole pass
// there, and lets it go on.

/// The message is saved, and its turn has no job yet.
#[tokio::test]
async fn a_check_right_after_the_next_message_is_saved_leaves_the_first_waiting() {
    let env = setup("out", true).await;
    env.write("The BLUE list.").await;
    let body = json!({"kwant_id": env.ann, "prompt": "The GREEN list.", "sender_id": "user"});
    env.send_with_a_pass_once_saved("/api/chat/send", body, &env.ann, &env.ann, "The GREEN list.").await;
    env.assert_both_wait_for_one_answer(&env.ann, "The BLUE list.", "The GREEN list.").await;
}

#[tokio::test]
async fn a_check_right_after_the_next_message_is_saved_in_a_thread_leaves_the_first_waiting() {
    let env = setup("out", true).await;
    let own = env.state.db.create_thread(&env.ann, "Own", "chat", None, "user").await.unwrap().id;
    let body = |text: &str| json!({"thread_id": own, "prompt": text, "sender_id": "user"});
    ok(&env.app, "POST", "/api/chat/send", Some(body("The BLUE list."))).await;
    env.idle(&own).await;
    env.send_with_a_pass_once_saved("/api/chat/send", body("The GREEN list."), &own, &own, "The GREEN list.").await;
    env.assert_both_wait_for_one_answer(&own, "The BLUE list.", "The GREEN list.").await;
}

#[tokio::test]
async fn a_check_right_after_an_answer_to_a_question_is_saved_leaves_the_first_waiting() {
    let env = setup("out", true).await;
    env.write("The BLUE list.").await;
    let q = env.question().await;
    let uri = format!("/api/questions/{q}/answer");
    env.send_with_a_pass_once_saved(&uri, json!({"text": "TUESDAY"}), &q, &env.ann, "TUESDAY").await;
    env.assert_both_wait_for_one_answer(&env.ann, "The BLUE list.", "TUESDAY").await;
}

/// The next message's turn is running, and is refused after the check.
#[tokio::test]
async fn a_check_while_the_next_messages_turn_runs_leaves_the_first_waiting() {
    let mut env = setup("out", true).await;
    env.write("The BLUE list.").await;
    env.stop_scheduler().await;
    env.sign_in_as("expired").await;
    env.hold_turns();
    let body = json!({"kwant_id": env.ann, "prompt": "The GREEN list.", "sender_id": "user"});
    ok(&env.app, "POST", "/api/chat/send", Some(body)).await;
    env.a_turn_is_held().await;
    env.start_scheduler();
    env.pass().await;
    env.let_go();
    env.idle(&env.ann).await;
    env.assert_both_wait_for_one_answer(&env.ann, "The BLUE list.", "The GREEN list.").await;
}

#[tokio::test]
async fn a_check_while_the_turn_with_an_answer_to_a_question_runs_leaves_the_first_waiting() {
    let mut env = setup("out", true).await;
    env.write("The BLUE list.").await;
    let q = env.question().await;
    env.stop_scheduler().await;
    env.sign_in_as("expired").await;
    env.hold_turns();
    ok(&env.app, "POST", &format!("/api/questions/{q}/answer"), Some(json!({"text": "TUESDAY"}))).await;
    env.a_turn_is_held().await;
    env.start_scheduler();
    env.pass().await;
    env.let_go();
    env.idle(&env.ann).await;
    env.assert_both_wait_for_one_answer(&env.ann, "The BLUE list.", "TUESDAY").await;
}

/// The first message's turn is already in line when the person writes again. It looks at the chat once
/// more when its turn comes, and makes way: it neither waits for itself nor is lost.
#[tokio::test]
async fn a_kept_message_whose_turn_comes_before_the_next_ones_makes_way_and_waits_on() {
    let env = setup("out", true).await;
    env.write("The BLUE list.").await;
    let Ok(place) = env.state.turns.limiter.try_acquire_in(&env.ann, Some(&env.ann)) else { panic!("the chat is quiet") };
    let in_line = |n: usize| {
        let limiter = env.state.turns.limiter.clone();
        async move { limiter.load("").2 == n }
    };
    env.sign_in_as("expired").await;
    env.pass().await;
    wait_for("the kept message's turn to be in line", || in_line(1)).await;
    let body = json!({"kwant_id": env.ann, "prompt": "The GREEN list.", "sender_id": "user"});
    ok(&env.app, "POST", "/api/chat/send", Some(body)).await;
    wait_for("the next message's turn to be in line", || in_line(2)).await;
    drop(place);
    env.idle(&env.ann).await;
    env.assert_both_wait_for_one_answer(&env.ann, "The BLUE list.", "The GREEN list.").await;
}

/// The other way round: the next message gets its answer, so the first one is over.
#[tokio::test]
async fn a_check_while_the_next_message_is_being_answered_does_not_answer_the_first_as_well() {
    let mut env = setup("out", true).await;
    env.write("The BLUE list.").await;
    env.stop_scheduler().await;
    env.sign_in().await;
    env.hold_turns();
    let body = json!({"kwant_id": env.ann, "prompt": "The BLUE list, again.", "sender_id": "user"});
    ok(&env.app, "POST", "/api/chat/send", Some(body)).await;
    env.a_turn_is_held().await;
    env.start_scheduler();
    env.pass().await;
    env.let_go();
    env.assert_answered_once(&env.ann).await;
    let asked = env.asked();
    assert!(asked.len() == 1 && asked[0].contains("The BLUE list, again."), "{asked:?}");
    assert_eq!(env.cards().await, [Value::Null], "the card offers Send again");
}

/// A stop or a move holds a kept message as it holds any other: the card says so, not that the bot
/// answers next.
#[tokio::test]
async fn a_message_kept_behind_the_spending_stop_says_so_and_is_answered_once_it_lifts() {
    let env = setup("out", true).await;
    env.write("The BLUE list.").await;
    spend_stop::book(&env.state, 1500, None).await;
    ok(&env.app, "POST", "/api/settings", Some(json!({"daily_spend_stop_tokens": 1000}))).await;
    env.assert_waits_for("spend_stopped", async {
        ok(&env.app, "POST", "/api/usage/today/continue", None).await;
    })
    .await;
}

#[tokio::test]
async fn a_message_kept_behind_the_bots_budget_says_so_and_is_answered_once_it_may_go_on() {
    let env = setup("out", true).await;
    env.write("The BLUE list.").await;
    bot_budget::book(&env.state, &env.ann, 1500, 0.0, true).await;
    let budget = format!("/api/kwants/{}/budget", env.ann);
    ok(&env.app, "POST", &budget, Some(json!({"budget_tokens": 1000}))).await;
    env.assert_waits_for("bot_budget", async {
        ok(&env.app, "POST", &format!("{budget}/continue"), None).await;
    })
    .await;
}

/// While the move runs, and once the space is on the other computer.
#[tokio::test]
async fn a_message_kept_in_a_moved_space_says_so_and_is_answered_once_it_is_back() {
    for (there, hold) in [("", "space_moving"), ("spc_there", "space_moved")] {
        let env = setup("out", true).await;
        env.write("The BLUE list.").await;
        let space = SpaceId::default_space();
        env.state.db.set_space_moved(&space, "http://127.0.0.1:9", there).await.unwrap();
        env.assert_waits_for(hold, async {
            assert!(env.state.db.clear_space_moved(&space).await.unwrap());
        })
        .await;
    }
}

/// The hold ends while the person is still signed out: the card asks for the sign-in alone again.
#[tokio::test]
async fn a_card_drops_the_hold_that_ended_before_the_sign_in() {
    let env = setup("out", true).await;
    env.write("The BLUE list.").await;
    let space = SpaceId::default_space();
    env.state.db.set_space_moved(&space, "http://127.0.0.1:9", "spc_there").await.unwrap();
    env.pass().await;
    assert_eq!(env.on_cards(&env.ann, "parked_for").await, ["space_moved"]);
    env.state.db.clear_space_moved(&space).await.unwrap();
    env.pass().await;
    assert_eq!(env.cards().await, ["waiting"]);
    assert_eq!(env.on_cards(&env.ann, "parked_for").await, [Value::Null]);
}

const SIGN_IN_NOTICE: (&str, &str) =
    ("Ann is waiting for a sign-in", "Open kwant and sign in again. Ann answers your message after that.");

/// The message is kept, so the notification doesn't say that Ann stopped: refused before the turn
/// started, and in the middle of it.
#[tokio::test]
async fn the_notification_of_a_kept_message_asks_for_the_sign_in() {
    for login in ["out", "expired"] {
        let env = setup(login, true).await;
        let (title, body) = env.notice().await;
        assert_eq!((title.as_str(), body.as_str()), SIGN_IN_NOTICE, "{login}");
        assert_eq!(env.cards().await, ["waiting"], "{login}");
    }
}

/// Guard: with no account at all the message isn't kept, so Ann did stop.
#[tokio::test]
async fn the_notification_of_a_message_that_is_not_kept_says_the_bot_stopped() {
    let env = setup("out", false).await;
    let (title, body) = env.notice().await;
    assert_eq!(title, "Ann stopped");
    assert!(body.starts_with("Ann couldn't finish in ") && body.ends_with(" Open kwant to retry."), "{body}");
    assert_eq!(env.cards().await, [Value::Null]);
}

/// Nothing else tells the person that no answer comes: Needs you asks once, until they write there.
#[tokio::test]
async fn a_message_nothing_answered_within_a_day_asks_once_in_needs_you() {
    for login in ["out", "good"] {
        let env = setup("out", true).await;
        env.write("The BLUE list.").await;
        assert!(env.needs_you().await.is_empty(), "it waits, so there is nothing to do but sign in");
        env.a_day_later().await;
        let asks = env.needs_you().await;
        assert_eq!(asks.len(), 1, "{asks:?}");
        assert_eq!((asks[0].kind.as_deref(), asks[0].direct_kwant_id.as_ref()), (Some("stopped"), Some(&env.ann)));
        assert_eq!(asks[0].question, "Your message waited 24 hours without an answer. Send it again in the chat.");
        env.pass().await;
        assert_eq!(env.needs_you().await.len(), 1, "it asks once");
        // Send again and a new message both go this way, signed in or not
        env.sign_in_as(login).await;
        env.write("The BLUE list.").await;
        assert!(env.needs_you().await.is_empty(), "{login}: {:?}", env.needs_you().await);
    }
}

/// Guard: in a space that moved, sending it again from here would be refused.
#[tokio::test]
async fn a_message_too_old_in_a_moved_space_asks_nothing() {
    let env = setup("out", true).await;
    env.write("The BLUE list.").await;
    env.state.db.set_space_moved(&SpaceId::default_space(), "http://127.0.0.1:9", "spc_there").await.unwrap();
    env.a_day_later().await;
    assert!(env.needs_you().await.is_empty());
}

/// The pass can't tell yet whether the next message gets an answer. It is refused too, so the first
/// one waits on with it, and nothing is lost.
#[tokio::test]
async fn a_day_old_message_waits_while_the_next_ones_turn_runs() {
    let mut env = setup("out", true).await;
    env.write("The BLUE list.").await;
    env.stop_scheduler().await;
    env.a_day_passes().await;
    env.sign_in_as("expired").await;
    env.hold_turns();
    let body = json!({"kwant_id": env.ann, "prompt": "The GREEN list.", "sender_id": "user"});
    ok(&env.app, "POST", "/api/chat/send", Some(body)).await;
    env.a_turn_is_held().await;
    env.start_scheduler();
    env.pass().await;
    assert_eq!(env.cards().await, ["waiting"], "not given up without a word");
    env.let_go();
    env.idle(&env.ann).await;
    env.assert_both_wait_for_one_answer(&env.ann, "The BLUE list.", "The GREEN list.").await;
    assert!(env.needs_you().await.is_empty());
}

/// A database that can't be read for one pass decides nothing: the next pass asks, once.
#[tokio::test]
async fn a_day_old_message_asks_once_the_database_can_be_read_again() {
    let env = setup("out", true).await;
    env.write("The BLUE list.").await;
    env.state.db.exec_raw_for_test("ALTER TABLE spaces RENAME COLUMN moved_to TO moved_to_gone").await.unwrap();
    env.a_day_passes().await;
    env.pass().await;
    assert_eq!(env.cards().await, ["waiting"], "not given up without a word");
    assert!(env.needs_you().await.is_empty());
    env.state.db.exec_raw_for_test("ALTER TABLE spaces RENAME COLUMN moved_to_gone TO moved_to").await.unwrap();
    env.pass().await;
    assert_eq!(env.cards().await, [Value::Null], "the card offers Send again");
    env.pass().await;
    assert_eq!(env.needs_you().await.len(), 1, "it asks once");
}

// a-routine-isnt-the-person-writing: a routine saves its text as the person's message. That says nothing
// about a message they sent before it, which still gets its answer.

/// How the prompt of the turn that answers a kept message begins.
const KEPT: &str = "[kwnt kept this while";
const REPORT: &str = "Write the report.";

impl Env {
    /// A daily routine of Ann's in her own chat, twelve hours from its time.
    async fn routine(&self) -> String {
        let time = (Utc::now() + Span::hours(12)).format("%H:%M").to_string();
        let body = json!({"kwant_id": self.ann, "name": "Report", "instructions": REPORT, "schedule": {"type": "daily", "time": time, "tz": "UTC"}});
        id(&ok(&self.app, "POST", "/api/routines", Some(body)).await)
    }

    /// Waits until `routine` has `runs` runs in its History and none is running, and its text is in the chat.
    async fn routine_ran(&self, routine: &str, runs: usize) {
        wait_for("the routine's run to end", || async {
            let all = self.state.db.list_routine_runs(routine, 10).await.unwrap();
            all.len() == runs && all.iter().all(|r| r.status != "running")
        })
        .await;
        self.idle(&self.ann).await;
        let all = self.state.db.list_messages(&self.ann, 100).await.unwrap();
        assert!(all.iter().any(|m| m.sender_role == "user" && m.text == REPORT), "the routine wrote in the chat");
    }

    /// The turns that answered a kept message.
    fn answers(&self) -> Vec<String> {
        self.asked().into_iter().filter(|a| a.contains(KEPT)).collect()
    }
}

/// The routine came due while signed out too, and runs first after the sign-in. Its run is over before
/// kwant looks at the kept message, as the scheduler is stopped until then.
#[tokio::test]
async fn a_routine_that_waited_for_the_same_sign_in_leaves_the_message_its_answer() {
    let mut env = setup("out", true).await;
    env.write("The BLUE list.").await;
    let routine = env.routine().await;
    env.state.db.set_routine_schedule_state(&routine, Some(Utc::now() - Span::seconds(5)), true, None).await.unwrap();
    env.pass().await;
    assert_eq!(env.state.db.sign_in_held_routines().await.unwrap().len(), 1, "the routine waits for the sign-in");
    env.stop_scheduler().await;
    env.sign_in().await;
    sign_in_hold::release_due(&env.state).await;
    env.routine_ran(&routine, 2).await;
    assert_eq!((env.asked().len(), env.answers().len()), (1, 0), "only the routine ran: {:?}", env.asked());
    env.start_scheduler();
    env.settled(&env.ann).await;
    env.settled(&env.ann).await;
    let answers = env.answers();
    assert!(answers.len() == 1 && answers[0].contains("The BLUE list."), "{answers:?}");
    assert_eq!(env.asked().len(), 2, "the routine ran once, and the message was answered once");
    assert_eq!(env.cards().await, ["ran"]);
}

/// A run that doesn't wait for the sign-in (Run now, a web call, new mail) fails, and its text stands in
/// the chat all the same.
#[tokio::test]
async fn a_routine_that_failed_while_signed_out_leaves_the_message_waiting() {
    let env = setup("out", true).await;
    env.write("The BLUE list.").await;
    let routine = env.routine().await;
    ok(&env.app, "POST", &format!("/api/routines/{routine}/run"), None).await;
    env.routine_ran(&routine, 1).await;
    env.assert_nothing_runs(&env.ann).await;
    assert_eq!(env.cards().await[0], "waiting");
    env.sign_in().await;
    env.settled(&env.ann).await;
    env.settled(&env.ann).await;
    let answers = env.answers();
    assert!(answers.len() == 1 && answers[0].contains("The BLUE list."), "{answers:?}");
}

/// Nor does a routine's text keep a day-old message from asking.
#[tokio::test]
async fn a_day_old_message_still_asks_after_a_routine_ran() {
    let mut env = setup("out", true).await;
    env.write("The BLUE list.").await;
    let routine = env.routine().await;
    env.stop_scheduler().await;
    ok(&env.app, "POST", &format!("/api/routines/{routine}/run"), None).await;
    env.routine_ran(&routine, 1).await;
    env.a_day_passes().await;
    env.start_scheduler();
    env.pass().await;
    env.pass().await;
    assert!(env.state.db.kept_messages().await.unwrap().is_empty());
    let asks = env.needs_you().await;
    assert_eq!(asks.iter().filter(|a| a.question.starts_with("Your message waited 24 hours")).count(), 1, "{asks:?}");
}

/// A guard, green before the change too: the person's own next message still ends the first.
#[tokio::test]
async fn the_persons_next_message_still_ends_the_first_when_a_routine_ran_in_between() {
    let mut env = setup("out", true).await;
    env.write("The BLUE list.").await;
    let routine = env.routine().await;
    env.stop_scheduler().await;
    env.sign_in().await;
    ok(&env.app, "POST", &format!("/api/routines/{routine}/run"), None).await;
    env.routine_ran(&routine, 1).await;
    env.write("The BLUE list, again.").await;
    env.start_scheduler();
    env.assert_nothing_runs(&env.ann).await;
    assert!(env.answers().is_empty(), "{:?}", env.asked());
    assert_eq!(env.asked().len(), 2, "the routine and the newer message");
    assert_eq!(env.cards().await, [Value::Null]);
}

/// These tests read what a pass did once it is over. One that began in the millisecond in which the
/// pass before ended isn't over: a card can have changed while Needs you doesn't ask yet.
#[test]
fn a_pass_that_began_as_the_one_before_ended_is_not_over() {
    let asked = DateTime::from_timestamp_millis(1_700_000_000_000).unwrap();
    let ms = asked.timestamp_millis();
    let heartbeat = Heartbeat::default();
    heartbeat.set_for_tests(ms - 9, ms + 5, ms + 5);
    assert!(!a_pass_is_over(&heartbeat, asked), "that end is the pass before's");
    heartbeat.set_for_tests(ms - 9, ms + 5, ms + 6);
    assert!(a_pass_is_over(&heartbeat, asked));
}
