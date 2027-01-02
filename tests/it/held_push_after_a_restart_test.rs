//! kwant restarts while it still holds a bot's push for the pre-push check. The push never ran, so the
//! reply goes on by itself, once, and the bot hears that it can push again. A push kwant had let go may
//! have gone out: the person is asked, as before.
//!
//! claude's side is its call to the permission prompt; the reviewer is the fake claude, held by a
//! `HOLDTURN:` marker in the diff where the check has to go on.

use crate::common::*;
use base64::Engine;
use kwnt::db::continuity::RunningTurn;
use kwnt::db::dev_prepush::CHECKING;
use kwnt::db::models::McpServer;
use kwnt::db::waiting::STOPPED;
use kwnt::mcp::{Approvals, FixedApprover, McpTurnContext};
use kwnt::server::mcp_runtime::PermissionSession;
use kwnt::server::routes;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const REQUEST: &str = "build the widget page and publish it";
const TOKEN: &str = "held-push";
const TURN: &str = "held-push-turn";

fn git(dir: &Path, args: &[&str]) {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=Ben (kwant bot)", "-c", "user.email=ben-bot@users.noreply.example.com", "-c", "commit.gpgsign=false"])
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

fn commit(dir: &Path, file: &str, text: &str) {
    std::fs::write(dir.join(file), text).unwrap();
    git(dir, &["add", "--", file]);
    git(dir, &["commit", "-q", "-m", "Count widgets"]);
}

/// A file whose review comes back clean.
fn clean(tag: &str) -> String {
    let review = json!({"intent": {"asked": format!("Count widgets {tag}"), "rows": [{"state": "ok", "text": "Counts them"}]}, "findings": []});
    format!("// REPLYTEXT:{}\npub fn count() -> u32 {{ 4 }}\n", base64::engine::general_purpose::STANDARD.encode(review.to_string()))
}

/// A file whose review goes on until [`end_held`].
fn under_review(tag: &str) -> String {
    format!("// HOLDTURN:{tag}\n{}", clean(tag))
}

/// A running reply of bot A in a Dev mode space, with a repo on its own branch `widgets`.
struct Reply {
    env: Env,
    space: String,
    folder: PathBuf,
}

/// One step of the reply as its engine reported it: nothing has answered it yet.
fn open(id: &str, name: &str, args: Value) -> Value {
    json!({"id": id, "name": name, "args": args.to_string(), "read_only": false, "done": false})
}

fn push_step(id: &str, branch: &str) -> Value {
    open(id, "Bash", json!({"command": push(branch)}))
}

fn push(branch: &str) -> String {
    format!("cd . && timeout 110 git push origin {branch}")
}

impl Reply {
    async fn new(widgets: &str, steps: Value) -> Reply {
        let env = setup().await;
        let space = env.state.db.get_kwant(&env.a).await.unwrap().unwrap().space_id;
        let folder = env.tmp.path().join("folders").join("widget-page");
        std::fs::create_dir_all(&folder).unwrap();
        git(&folder, &["init", "-q", "-b", "main"]);
        commit(&folder, "README.md", "Widgets\n");
        git(&folder, &["checkout", "-q", "-b", "widgets"]);
        commit(&folder, "widgets.rs", widgets);
        env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();

        let github = McpServer {
            id: "id-github".into(),
            name: "github".into(),
            transport: "stdio".into(),
            command: Some("/usr/bin/true".into()),
            args: vec![],
            url: None,
            env: Default::default(),
            headers: Default::default(),
            enabled: true,
            timeout_secs: 10,
            created_at: None,
        };
        let ctx = McpTurnContext {
            servers: vec![github],
            approver: Arc::new(FixedApprover(true)),
            config_dir: env.tmp.path().join("mcp"),
            permission_url: None,
            gateway: None,
            max_tool_iterations: 8,
            approvals: Approvals::Ask,
            records: Default::default(),
            kwnt_only: false,
            media: None,
            sign_ins: None,
        };
        let session = PermissionSession::new(env.a.clone(), "Ben".into(), TURN.into(), ctx, Some(folder.clone()));
        env.state.mcp_sessions.lock().await.insert(TOKEN.into(), session);
        let reply = Reply { env, space, folder };
        reply.runs(steps, false).await;
        reply
    }

    /// The reply's record, as kwant keeps it while it runs.
    async fn runs(&self, steps: Value, resumed: bool) {
        let turn = RunningTurn {
            turn_id: TURN.into(),
            kwant_id: self.env.a.clone(),
            kwant_name: "Ben".into(),
            direct_kwant_id: Some(self.env.a.clone()),
            started_at: chrono::Utc::now(),
            asks: Some(true),
            prompt: Some(REQUEST.into()),
            steps: Some(steps.to_string()),
            resumed: Some(resumed),
            ..Default::default()
        };
        self.env.state.db.add_running_turn(&turn).await.unwrap();
    }

    /// claude asks whether it may make this call.
    fn asks(&self, id: &str, tool: &str, input: Value) -> tokio::task::JoinHandle<Value> {
        let (app, args) = (self.env.app.clone(), json!({"tool_name": tool, "input": input, "tool_use_id": id}));
        tokio::spawn(async move {
            let ask = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "approve", "arguments": args}});
            let (status, v) = call(&app, "POST", &format!("/api/mcp/permission/{TOKEN}"), Some(ask)).await;
            assert!(status.is_success(), "{status} {v}");
            serde_json::from_str(v["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
        })
    }

    fn pushes(&self, id: &str, branch: &str) -> tokio::task::JoinHandle<Value> {
        self.asks(id, "Bash", json!({"command": push(branch)}))
    }

    /// Waits until kwant checks a push: the call has no answer yet, and another bot reviews the diff.
    async fn is_checking(&self, call: &tokio::task::JoinHandle<Value>) {
        wait_for("the push to be checked", || async { self.env.state.db.prepush_cards(&self.space, 50).await.unwrap().iter().any(|c| c.status == CHECKING) }).await;
        self.reviews(1).await;
        assert!(!call.is_finished(), "kwant still holds the push");
    }

    /// Waits until the records of running turns are this reply's and those of `n` reviewers. A review is a
    /// turn of its own: its record comes a moment after the card, and goes a moment after the answer.
    async fn reviews(&self, n: usize) {
        let raw = self.raw().await;
        wait_for(&format!("{n} reviews beside the reply"), || async {
            let mut turns: Vec<(String, String)> = sqlx::query_as("SELECT turn_id, kwant_id FROM running_turns").fetch_all(&raw).await.unwrap();
            let all = turns.len();
            turns.retain(|(turn, _)| turn != TURN);
            all == n + 1 && turns.len() == n && turns.iter().all(|(_, bot)| *bot != self.env.a)
        })
        .await;
        raw.close().await;
    }

    /// kwant's database, past kwant.
    async fn raw(&self) -> sqlx::SqlitePool {
        sqlx::SqlitePool::connect(&format!("sqlite://{}", self.env.tmp.path().join("data").join("kwnt.db").display())).await.unwrap()
    }

    /// kwant stops and starts again while it checks a push: see [`Reply::restart_with`].
    async fn restart_held(&self) -> After {
        self.restart_with(1).await
    }

    /// kwant stops and starts again with no push being checked: see [`Reply::restart_with`].
    async fn restart(&self) -> After {
        self.restart_with(0).await
    }

    /// kwant stops and starts again with `reviews` under way: what the chat, the parked replies and Needs
    /// you hold then. The parked replies and Needs you are everybody's, so a reviewer's would show there.
    async fn restart_with(&self, reviews: usize) -> After {
        self.reviews(reviews).await;
        assert_eq!(routes::interrupt_running_turns(&self.env.state).await, reviews + 1, "the reply and its reviewers");
        let mut notes: Vec<_> = messages(&self.env, &self.env.a).await.into_iter().filter(|m| m.sender_role == "system").collect();
        assert_eq!(notes.len(), 1, "one note in the reply's chat: {:?}", notes.iter().map(|m| &m.text).collect::<Vec<_>>());
        let note = notes.remove(0);
        let items = self.env.state.db.list_waiting(None).await.unwrap();
        After {
            text: note.text,
            meta: note.meta.as_deref().map(|m| serde_json::from_str::<Value>(m).unwrap()).filter(|m| m["turn_id"] == TURN).expect("the reply's own note"),
            parked: self.env.state.db.list_parked().await.unwrap().into_iter().map(|p| p.prompt).collect(),
            asks: items.into_iter().filter(|i| i.kind.as_deref() == Some(STOPPED)).map(|i| i.question).collect(),
        }
    }
}

struct After {
    text: String,
    meta: Value,
    parked: Vec<String>,
    asks: Vec<String>,
}

impl After {
    /// The reply goes on, once, and nobody is asked: what the bot reads.
    fn goes_on(&self) -> &str {
        assert_eq!(self.meta["kind"], "turn_resumed_after_restart", "{}", self.text);
        assert!(self.asks.is_empty(), "nothing in Needs you: {:?}", self.asks);
        assert_eq!(self.parked.len(), 1, "{:?}", self.parked);
        assert!(self.parked[0].ends_with(REQUEST), "{}", self.parked[0]);
        &self.parked[0]
    }

    /// The person is asked about `step`, which may have gone out.
    fn asks_about(&self, step: &str) {
        assert!(self.parked.is_empty(), "not continued: {:?}", self.parked);
        assert_eq!((self.meta["kind"].as_str(), self.meta["outward_step"].as_str()), (Some("turn_interrupted"), Some(step)), "{}", self.text);
        assert!(self.text.contains("which may already have gone out"), "{}", self.text);
        assert_eq!(self.asks, std::slice::from_ref(&self.text), "one ask, the same words");
    }
}

/// The case this is about: a push, and three looks at the page in the same message.
#[tokio::test]
async fn a_reply_goes_on_after_a_restart_when_kwant_still_held_its_push() {
    let steps = json!([
        push_step("tu-push", "widgets"),
        open("tu-open", "mcp__kwnt_tools__browser_open", json!({"url": "http://127.0.0.1:4100/"})),
        open("tu-page", "mcp__kwnt_tools__browser_page", json!({})),
        open("tu-shot", "mcp__kwnt_tools__browser_screenshot", json!({})),
    ]);
    let reply = Reply::new(&under_review("heldreplay"), steps).await;
    let call = reply.pushes("tu-push", "widgets");
    reply.is_checking(&call).await;

    let after = reply.restart_held().await;
    let told = after.goes_on();
    let line = told.lines().find(|l| l.contains("git push origin widgets")).expect("a line about the push");
    assert!(line.contains("never ran") && !line.contains("may or may not"), "{line}");
    assert_eq!(told.matches("was cut off mid-call").count(), 3, "the three looks, as before: {told}");
    end_held("heldreplay", false);
    call.abort();
}

/// kwant is started a second time on the same data while the first still checks the push: that start
/// takes the reply's record and the bot reads that the push never ran. So the first one refuses it.
#[tokio::test]
async fn a_push_said_never_to_have_run_is_refused_when_its_check_ends() {
    let reply = Reply::new(&under_review("takenwhileheld"), json!([push_step("tu-push", "widgets")])).await;
    let call = reply.pushes("tu-push", "widgets");
    reply.is_checking(&call).await;
    let after = reply.restart_held().await;
    assert!(after.goes_on().contains("never ran"), "{}", after.goes_on());
    end_held("takenwhileheld", false);
    let answer = call.await.unwrap();
    assert_eq!(answer["behavior"], "deny", "{answer}");
    let why = answer["message"].as_str().unwrap();
    assert!(why.contains("kwant was started again meanwhile") && why.contains("Nothing was pushed"), "{why}");
}

/// The push went to claude and its answer never came: it may have gone out.
#[tokio::test]
async fn a_push_kwant_had_let_go_is_asked_about_after_a_restart() {
    let reply = Reply::new(&clean("letgo"), json!([push_step("tu-push", "widgets")])).await;
    let answer = reply.pushes("tu-push", "widgets").await.unwrap();
    assert_eq!(answer["behavior"], "allow", "{answer}");
    reply.restart().await.asks_about("Bash");
}

/// claude asks about a push twice (its first request got lost on the way back): the first answer let it
/// run, whatever becomes of the second.
#[tokio::test]
async fn a_push_let_go_once_stays_let_go() {
    let reply = Reply::new(&clean("asktwice"), json!([push_step("tu-push", "widgets")])).await;
    assert_eq!(reply.pushes("tu-push", "widgets").await.unwrap()["behavior"], "allow");
    reply.reviews(0).await;
    commit(&reply.folder, "more.rs", &under_review("asktwiceheld"));
    let call = reply.pushes("tu-push", "widgets");
    reply.is_checking(&call).await;
    reply.restart_held().await.asks_about("Bash");
    end_held("asktwiceheld", false);
    call.abort();
}

/// Without the note, a restart would take the push for one that never ran and the bot would push twice.
#[tokio::test]
async fn a_push_that_cant_be_noted_as_going_is_refused() {
    let reply = Reply::new(&clean("cantnote"), json!([push_step("tu-push", "widgets")])).await;
    let raw = reply.raw().await;
    let full = "CREATE TRIGGER full_disk BEFORE UPDATE ON running_turns BEGIN SELECT RAISE(ABORT, 'database or disk is full'); END";
    sqlx::query(full).execute(&raw).await.unwrap();
    let answer = reply.pushes("tu-push", "widgets").await.unwrap();
    assert_eq!(answer["behavior"], "deny", "{answer}");
    let why = answer["message"].as_str().unwrap();
    assert!(why.contains("Nothing was pushed") && why.contains("Run the same push again"), "{why}");
    // Any other command isn't held, so it needs no note
    let other = reply.asks("tu-test", "Bash", json!({"command": "cargo test"})).await.unwrap();
    assert_eq!(other["behavior"], "allow", "{other}");
    sqlx::query("DROP TRIGGER full_disk").execute(&raw).await.unwrap();
    assert_eq!(reply.pushes("tu-again", "widgets").await.unwrap()["behavior"], "allow");
}

/// A send in the browser that nobody answered may have gone out, whatever the push beside it did.
#[tokio::test]
async fn a_browser_send_beside_a_held_push_is_what_the_person_is_asked_about() {
    let reply = Reply::new(&under_review("besidesend"), json!([push_step("tu-push", "widgets")])).await;
    let click = json!({"id": "", "name": "browser_act", "args": "{\"action\":\"click\",\"text\":\"Send\"}", "read_only": false, "done": false});
    reply.env.state.db.set_running_browser_step(TURN, &click.to_string()).await.unwrap();
    let call = reply.pushes("tu-push", "widgets");
    reply.is_checking(&call).await;
    reply.restart_held().await.asks_about("browser_act");
    end_held("besidesend", false);
    call.abort();
}

/// Two pushes at once: the one that was let go may have gone out.
#[tokio::test]
async fn a_push_that_went_beside_a_held_one_is_asked_about() {
    let steps = json!([push_step("tu-first", "widgets"), push_step("tu-second", "gadgets")]);
    let reply = Reply::new(&clean("firstgoes"), steps).await;
    assert_eq!(reply.pushes("tu-first", "widgets").await.unwrap()["behavior"], "allow");
    reply.reviews(0).await;
    git(&reply.folder, &["checkout", "-q", "-b", "gadgets"]);
    commit(&reply.folder, "gadgets.rs", &under_review("secondheld"));
    let call = reply.pushes("tu-second", "gadgets");
    reply.is_checking(&call).await;
    reply.restart_held().await.asks_about("Bash");
    end_held("secondheld", false);
    call.abort();
}

const PUSH_FILES: &str = "mcp__github__push_files";

fn files(text: &str) -> Value {
    json!({"owner": "demo-org", "repo": "demo-app", "branch": "widgets", "message": "Count widgets", "files": [{"path": "widgets.rs", "content": text}]})
}

#[tokio::test]
async fn a_github_write_kwant_still_held_lets_the_reply_go_on() {
    let args = files(&under_review("writeheld"));
    let reply = Reply::new("pub fn count() {}\n", json!([open("tu-write", PUSH_FILES, args.clone())])).await;
    let call = reply.asks("tu-write", PUSH_FILES, args);
    reply.is_checking(&call).await;
    let after = reply.restart_held().await;
    assert!(after.goes_on().contains("never ran"), "{}", after.goes_on());
    end_held("writeheld", false);
    call.abort();
}

#[tokio::test]
async fn a_github_write_kwant_had_let_go_is_asked_about() {
    let args = files(&clean("writegoes"));
    let reply = Reply::new("pub fn count() {}\n", json!([open("tu-write", PUSH_FILES, args.clone())])).await;
    let answer = reply.asks("tu-write", PUSH_FILES, args).await.unwrap();
    assert_eq!(answer["behavior"], "allow", "{answer}");
    reply.restart().await.asks_about(PUSH_FILES);
}

/// kwant restarts again while the reply it continued has its push checked: it isn't continued a second
/// time, but nothing went out, so it is the ordinary notice with Retry.
#[tokio::test]
async fn a_second_restart_during_a_held_push_is_the_ordinary_notice() {
    let steps = json!([push_step("tu-push", "widgets")]);
    let reply = Reply::new(&under_review("heldtwice"), steps.clone()).await;
    reply.runs(steps, true).await;
    let call = reply.pushes("tu-push", "widgets");
    reply.is_checking(&call).await;
    let after = reply.restart_held().await;
    assert!(after.parked.is_empty(), "{:?}", after.parked);
    assert_eq!((after.meta["kind"].as_str(), &after.meta["outward_step"]), (Some("turn_interrupted"), &Value::Null), "{}", after.text);
    assert_eq!(after.text, "This reply from Ben was interrupted by a restart. Send your message again to retry.");
    assert_eq!(after.asks.len(), 1, "{:?}", after.asks);
    end_held("heldtwice", false);
    call.abort();
}
