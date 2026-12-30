//! Work ahead: a quiet chat's lead gets one hidden run and posts one "While you were away"
//! message; `[NOTHING]` posts nothing; the daily cap, the switch, a chat that isn't quiet yet, a
//! chat only a routine wrote in and a second run before the person writes again all start nothing. A fake claude CLI answers by
//! keyword. Its own test binary: it changes PATH.

#[path = "common/exe.rs"]
mod exe;

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use chrono::{DateTime, Duration as Hours, Utc};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{models::{Message, NewMessage}, spaces::SpaceId, Database},
    router::LayaRouter,
    server::{create_router, AppState},
    tools::ToolRunner,
    RuntimeEvent,
};
use serde_json::{json, Value};
use sqlx::sqlite::{SqlitePool, SqlitePoolOptions};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;
use tower::ServiceExt;

/// - a work-ahead run in a chat that says QUIETNOTHING: `[NOTHING]`;
/// - one that says QUIETFAILS: the model fails after a few steps, so the result is its error (three
///   model calls: the turn's result, not a refusal);
/// - one that says QUIETDECIDE: a report ending in a `[DECISIONS]` block on one line;
/// - one in a chat that says QUIETLIMIT: Claude's usage-limit error, which resets in 2 s;
/// - any other work-ahead run: a short report with a prediction;
/// - anything else: "answer".
const FAKE_CLAUDE: &str = r#"#!/bin/sh
case "$1" in
  auth) echo '{"loggedIn":true}'; exit 0 ;;
esac
for a; do last="$a"; done
case "$last" in
  *"[Work ahead]"*)
    case "$last" in
      *QUIETFAILS*)
        printf '%s\n' '{"type":"result","is_error":true,"num_turns":3,"result":"API Error: 500 Internal server error","usage":{"input_tokens":10,"cache_creation_input_tokens":0,"cache_read_input_tokens":0,"output_tokens":90}}'
        exit 0 ;;
      *QUIETNOTHING*) out='[NOTHING]' ;;
      *QUIETLIMIT*)
        printf '%s\n' "{\"type\":\"result\",\"is_error\":true,\"num_turns\":1,\"result\":\"Claude AI usage limit reached|$(($(date +%s) + 2))\"}"
        exit 1 ;;
      *QUIETDECIDE*) out='I updated the daily overview with a leave-by line.\n\n[DECISIONS] question: Arrival buffer | options: 5 min; 10 min; 15 min | picked: 10 min | why: time to park question: Traffic on days off | options: Run Maps anyway; One-line note | picked: One-line note | why: noise [/DECISIONS]' ;;
      *) out='While you were away I ran the pricing page link check: all 14 links work.\nNext I expect you will want the press note draft.' ;;
    esac ;;
  *) out="answer" ;;
esac
printf '%s\n' "{\"type\":\"result\",\"is_error\":false,\"num_turns\":1,\"result\":\"$out\",\"usage\":{\"input_tokens\":10,\"cache_creation_input_tokens\":0,\"cache_read_input_tokens\":0,\"output_tokens\":90}}"
"#;

fn fake_cli() {
    static DONE: OnceLock<PathBuf> = OnceLock::new();
    DONE.get_or_init(|| {
        let bin = tempfile::tempdir().unwrap().keep().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let fake = bin.join("claude");
        exe::write_executable(&fake, FAKE_CLAUDE);
        std::env::set_var("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()));
        bin
    });
}

async fn call(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let req = Request::builder().method(method).uri(uri).header("content-type", "application/json");
    let body = body.map(|v| Body::from(v.to_string())).unwrap_or_else(Body::empty);
    let resp = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let s = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (s, serde_json::from_slice(&bytes).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into())))
}

async fn ok(app: &Router, method: &str, uri: &str, body: Option<Value>) -> Value {
    let (s, v) = call(app, method, uri, body).await;
    assert!(s.is_success(), "{method} {uri}: {s} {v}");
    v
}

struct Env {
    app: Router,
    state: AppState,
    channel: String,
    ann: String,
    bob: String,
    _tmp: tempfile::TempDir,
}

/// Ann and Bob on the fake claude in one channel; Ann leads.
async fn setup() -> Env {
    fake_cli();
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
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
    let bot = |name: &str| {
        json!({"name": name, "title": format!("{name} the tester"), "persona_prompt": "Test persona",
            "avatar_sprite": "s", "driver_type": "cli", "preferred_model": "claude"})
    };
    let ann = ok(&app, "POST", "/api/kwants", Some(bot("Ann"))).await["id"].as_str().unwrap().to_string();
    let bob = ok(&app, "POST", "/api/kwants", Some(bot("Bob"))).await["id"].as_str().unwrap().to_string();
    let c = ok(&app, "POST", "/api/channels", Some(json!({"name": "desk", "lead_kwant_id": ann, "member_kwants": [bob]}))).await;
    Env { app, state, channel: c["id"].as_str().unwrap().to_string(), ann, bob, _tmp: tmp }
}

async fn pool(state: &AppState) -> SqlitePool {
    SqlitePoolOptions::new()
        .max_connections(1)
        .connect(&format!("sqlite://{}", state.config.data_dir.join("kwnt.db").display()))
        .await
        .unwrap()
}

/// Sets when a message was sent, in the format kwnt saves it in, so comparisons line up.
async fn set_time(state: &AppState, id: &str, t: DateTime<Utc>) {
    let pool = pool(state).await;
    sqlx::query("UPDATE messages SET created_at = datetime(?) WHERE id = ?").bind(t).bind(id).execute(&pool).await.unwrap();
    pool.close().await;
}

fn meta(m: &Message) -> Value {
    m.meta.as_deref().and_then(|s| serde_json::from_str(s).ok()).unwrap_or(Value::Null)
}

impl Env {
    /// Puts `(role, sender, text, hours ago)` into `chat` (a channel id, or a bot's direct chat).
    async fn seed(&self, chat: &str, direct: bool, rows: &[(&str, &str, &str, i64)]) {
        for (role, sender, text, hours) in rows {
            let m = NewMessage {
                channel_id: (!direct).then(|| chat.to_string()),
                direct_kwant_id: direct.then(|| chat.to_string()),
                sender_role: role.to_string(),
                sender_id: sender.to_string(),
                text: text.to_string(),
                reasoning_content: None,
                tool_calls: None,
                tokens_used: 0,
            };
            let saved = self.state.db.insert_message(&m).await.unwrap();
            set_time(&self.state, &saved.id, Utc::now() - Hours::hours(*hours)).await;
        }
    }

    async fn quiet_channel(&self, text: &str) {
        self.seed(&self.channel, false, &[("user", "user", text, 7), ("kwant", "Ann", "Plan is in place. Open items: link check not run.", 6)]).await;
    }

    /// A daily routine's text and its bot's answer, 7 and 6 h ago.
    async fn routine_ran(&self, chat: &str, direct: bool) {
        let rows = [("user", "Routine: Daily overview", "Write today's overview.", 7), ("kwant", "Ann", "Today's overview: nothing new.", 6)];
        self.seed(chat, direct, &rows).await;
    }

    /// A work-ahead run in `chat` that ended as `status` `hours` ago, on yesterday's date.
    async fn past_run(&self, chat: &str, status: &str, hours: i64) {
        let space = SpaceId::new(self.state.db.get_kwant(&self.ann).await.unwrap().unwrap().space_id);
        let yesterday = (Utc::now() - Hours::days(1)).format("%Y-%m-%d").to_string();
        let run = self.state.db.start_work_ahead_run(&space, chat, &self.ann, &yesterday).await.unwrap();
        self.state.db.finish_work_ahead_run(&run.id, status, None, 100).await.unwrap();
        let pool = pool(&self.state).await;
        sqlx::query("UPDATE work_ahead_runs SET started_at = ? WHERE id = ?")
            .bind(Utc::now() - Hours::hours(hours))
            .bind(&run.id)
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;
    }

    async fn run_now(&self) -> Vec<Value> {
        ok(&self.app, "POST", "/api/work-ahead/run", None).await["started"].as_array().unwrap().clone()
    }

    async fn work_ahead_in(&self, chat: &str) -> Vec<Message> {
        self.state.db.list_messages(chat, 100).await.unwrap().into_iter().filter(|m| meta(m)["kind"] == "work_ahead").collect()
    }

    /// Waits until the work-ahead run in `chat` has finished, then until no turn is going, and
    /// returns the run's final status ("posted", "nothing" or "failed"). The run's row is the
    /// signal: `scan` writes it as "running" before `/api/work-ahead/run` answers, and `run`
    /// finishes it only after the post is saved. `/api/turns` alone isn't enough: it is empty
    /// before the run's turn starts and again after it ends, while the post is still being
    /// saved, so a slow machine saw 0 posts (CI on #860, Nov 19).
    async fn settle_run(&self, chat: &str) -> String {
        let mut last = None;
        for _ in 0..400 {
            last = self.state.db.last_work_ahead_run(chat).await.unwrap().map(|r| r.status);
            if last.as_deref().is_some_and(|s| s != "running") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let status = match last {
            Some(s) if s != "running" => s,
            other => panic!("the work-ahead run in {chat} didn't finish in 20 s (last status: {other:?})"),
        };
        // Nothing still running bleeds into the next step
        for _ in 0..200 {
            let turns = ok(&self.app, "GET", "/api/turns", None).await;
            if turns["turns"].as_array().is_none_or(|t| t.is_empty()) {
                return status;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("turns were still going 20 s after the run in {chat} finished");
    }
}

#[tokio::test]
async fn a_quiet_chat_gets_one_run_and_one_message_with_a_prediction() {
    let env = setup().await;
    env.quiet_channel("Plan the launch week.").await;
    let started = env.run_now().await;
    assert_eq!(started.len(), 1, "{started:?}");
    assert_eq!(started[0]["kwant_id"], env.ann.as_str(), "the channel's lead works ahead");
    assert_eq!(started[0]["context_id"], env.channel.as_str());
    assert_eq!(env.settle_run(&env.channel).await, "posted");
    let posted = env.work_ahead_in(&env.channel).await;
    assert_eq!(posted.len(), 1);
    let m = &posted[0];
    assert_eq!(m.sender_id, "Ann", "kwant messages carry the bot's name");
    assert!(m.text.starts_with("While you were away I ran the pricing page link check"), "{}", m.text);
    assert!(m.text.contains("Next I expect"));
    let meta = meta(m);
    assert_eq!(meta["date"], Utc::now().format("%Y-%m-%d").to_string());
    assert!(meta["run_id"].is_string());

    // Not again before the person writes, even on a later scan
    assert!(env.run_now().await.is_empty());
    assert_eq!(env.work_ahead_in(&env.channel).await.len(), 1);
}

#[tokio::test]
async fn a_work_ahead_post_keeps_its_choices_as_chips_not_text() {
    let env = setup().await;
    env.quiet_channel("Plan the school run. QUIETDECIDE").await;
    assert_eq!(env.run_now().await.len(), 1);
    assert_eq!(env.settle_run(&env.channel).await, "posted");
    let posted = env.work_ahead_in(&env.channel).await;
    assert_eq!(posted.len(), 1);
    assert_eq!(posted[0].text, "I updated the daily overview with a leave-by line.");
    let d = &meta(&posted[0])["decisions"];
    // P3: at most one "Decided:" card per post
    assert_eq!(d.as_array().map(Vec::len), Some(1), "{d}");
    assert_eq!(d[0]["picked"].as_str(), Some("10 min"));
    assert_eq!(meta(&posted[0])["kind"], "work_ahead");
}

#[tokio::test]
async fn nothing_worth_doing_posts_nothing_and_isnt_retried_today() {
    let env = setup().await;
    env.quiet_channel("Plan the launch week. QUIETNOTHING").await;
    assert_eq!(env.run_now().await.len(), 1);
    assert_eq!(env.settle_run(&env.channel).await, "nothing");
    assert!(env.work_ahead_in(&env.channel).await.is_empty());
    let all = env.state.db.list_messages(&env.channel, 100).await.unwrap();
    assert_eq!(all.len(), 2, "only the seeded messages");
    assert!(env.run_now().await.is_empty(), "one run per chat per day");
}

/// The kinds of the notifications sent since the last look.
fn notified(rx: &mut tokio::sync::broadcast::Receiver<RuntimeEvent>) -> Vec<String> {
    let mut kinds = Vec::new();
    loop {
        match rx.try_recv() {
            Ok(e) => {
                if let RuntimeEvent::Notify { kind, .. } = e.unscoped() {
                    kinds.push(kind.clone());
                }
            }
            Err(tokio::sync::broadcast::error::TryRecvError::Lagged(n)) => panic!("missed {n} events"),
            Err(_) => return kinds,
        }
    }
}

/// background-posts-skip-model-errors: the model's error is a failed run. Nothing is posted and
/// nobody is notified; the run still counts, for its chat and toward the daily cap.
#[tokio::test]
async fn a_run_whose_model_failed_posts_nothing_and_counts_toward_the_cap() {
    let env = setup().await;
    let mut rx = env.state.event_sender.subscribe();
    env.quiet_channel("Plan the launch week. QUIETFAILS").await;
    assert_eq!(env.run_now().await.len(), 1);
    assert_eq!(env.settle_run(&env.channel).await, "failed");
    let all = env.state.db.list_messages(&env.channel, 100).await.unwrap();
    assert_eq!(all.len(), 2, "only the seeded messages: {:?}", all.iter().map(|m| &m.text).collect::<Vec<_>>());
    assert_eq!(notified(&mut rx), Vec::<String>::new());
    assert!(env.run_now().await.is_empty(), "one run per chat per day, also after a failed one");

    // A cap of 1 is used up by the failed run; one more run fits under a cap of 2
    env.seed(&env.bob, true, &[("user", "user", "Check the links.", 8), ("kwant", "Bob", "Started.", 7)]).await;
    ok(&env.app, "POST", "/api/settings", Some(json!({"work_ahead_daily_cap": 1}))).await;
    assert!(env.run_now().await.is_empty(), "the failed run counts toward the cap");
    ok(&env.app, "POST", "/api/settings", Some(json!({"work_ahead_daily_cap": 2}))).await;
    let started = env.run_now().await;
    assert_eq!(started.len(), 1, "{started:?}");
    assert_eq!(started[0]["context_id"], env.bob.as_str());
    assert_eq!(env.settle_run(&env.bob).await, "posted");
}

/// ...and an ordinary answer is still posted, with its one notification.
#[tokio::test]
async fn a_run_that_answers_still_posts_and_notifies_once() {
    let env = setup().await;
    let mut rx = env.state.event_sender.subscribe();
    env.quiet_channel("Plan the launch week.").await;
    assert_eq!(env.run_now().await.len(), 1);
    // The notification is sent after the run's row is finished: wait for it, not for the row
    let kind = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            if let RuntimeEvent::Notify { kind, .. } = rx.recv().await.unwrap().unscoped() {
                return kind.clone();
            }
        }
    });
    assert_eq!(kind.await.expect("a notification in 20 s"), "work_ahead");
    assert_eq!(env.settle_run(&env.channel).await, "posted");
    assert_eq!(env.work_ahead_in(&env.channel).await.len(), 1);
    assert_eq!(notified(&mut rx), Vec::<String>::new(), "just the one");
}

#[tokio::test]
async fn the_daily_cap_the_switch_and_a_chat_that_isnt_quiet_start_nothing() {
    let env = setup().await;
    // Not quiet yet: the last message is an hour old
    env.seed(&env.channel, false, &[("user", "user", "Plan the launch week.", 3), ("kwant", "Ann", "On it.", 1)]).await;
    assert!(env.run_now().await.is_empty());

    // Two quiet direct chats, a cap of 1: one run
    env.seed(&env.ann, true, &[("user", "user", "Draft the note.", 8), ("kwant", "Ann", "Outline is ready.", 7)]).await;
    env.seed(&env.bob, true, &[("user", "user", "Check the links.", 8), ("kwant", "Bob", "Started.", 7)]).await;
    let (s, v) = call(&env.app, "POST", "/api/settings", Some(json!({"work_ahead_daily_cap": 1}))).await;
    assert!(s.is_success(), "{v}");
    let started = env.run_now().await;
    assert_eq!(started.len(), 1, "{started:?}");
    let chat = started[0]["context_id"].as_str().unwrap();
    assert_eq!(env.settle_run(chat).await, "posted");
    assert!(env.run_now().await.is_empty(), "cap reached");

    // Off: nothing, and the route says so
    let env = setup().await;
    env.quiet_channel("Plan the launch week.").await;
    let (s, v) = call(&env.app, "POST", "/api/settings", Some(json!({"work_ahead": false}))).await;
    assert!(s.is_success(), "{v}");
    let v = ok(&env.app, "POST", "/api/work-ahead/run", None).await;
    assert_eq!(v, json!({"enabled": false, "started": []}));
}

/// one-nudge-per-message: a daily routine keeps a chat fresh without the person ever writing there.
#[tokio::test]
async fn a_chat_only_a_routine_wrote_in_gets_no_run() {
    let env = setup().await;
    env.routine_ran(&env.channel, false).await;
    env.routine_ran(&env.ann, true).await;
    let started = env.run_now().await;
    assert!(started.is_empty(), "{started:?}");
    for chat in [&env.channel, &env.ann] {
        assert!(env.state.db.last_work_ahead_run(chat).await.unwrap().is_none());
    }
}

/// one-nudge-per-message: a run that found nothing leaves no message, so the next night's scan
/// started another one after each routine run. One run answers one message of the person.
#[tokio::test]
async fn a_run_isnt_repeated_after_a_routine_until_the_person_writes_again() {
    let env = setup().await;
    for (chat, direct, status) in [(&env.channel, false, "nothing"), (&env.ann, true, "posted")] {
        env.seed(chat, direct, &[("user", "user", "Plan the launch week.", 30), ("kwant", "Ann", "Plan is in place.", 29)]).await;
        env.past_run(chat, status, 20).await;
        env.routine_ran(chat, direct).await;
    }
    let started = env.run_now().await;
    assert!(started.is_empty(), "{started:?}");

    // The person writes again in the channel: one run there, none in the other chat
    env.seed(&env.channel, false, &[("user", "user", "Add a press note.", 4), ("kwant", "Ann", "Noted, draft to follow.", 3)]).await;
    let started = env.run_now().await;
    assert_eq!(started.len(), 1, "{started:?}");
    assert_eq!(started[0]["context_id"], env.channel.as_str());
    assert_eq!(env.settle_run(&env.channel).await, "posted");
    assert!(env.run_now().await.is_empty());
}

/// A failed run did no work: the chat gets another try the next day, also after a routine ran.
#[tokio::test]
async fn a_failed_run_is_tried_again_the_next_day() {
    let env = setup().await;
    env.seed(&env.channel, false, &[("user", "user", "Plan the launch week.", 30), ("kwant", "Ann", "Plan is in place.", 29)]).await;
    env.past_run(&env.channel, "failed", 20).await;
    env.routine_ran(&env.channel, false).await;
    assert_eq!(env.run_now().await.len(), 1);
    assert_eq!(env.settle_run(&env.channel).await, "posted");
}

/// A run a usage limit stopped is over, as any failed run: it doesn't come back as an ordinary
/// turn in the chat when the limit resets.
#[tokio::test]
async fn a_run_a_usage_limit_stopped_is_not_run_again_when_it_resets() {
    let env = setup().await;
    env.quiet_channel("Plan the launch week. QUIETLIMIT").await;
    assert_eq!(env.run_now().await.len(), 1);
    assert_eq!(env.settle_run(&env.channel).await, "failed");
    let waiting: Vec<String> = env.state.db.list_parked().await.unwrap().into_iter().map(|p| p.reason).collect();
    assert!(waiting.is_empty(), "nothing waits for the limit: {waiting:?}");
    assert_eq!(kwnt::server::parked::run_due(&env.state, Utc::now() + Hours::minutes(10)).await, 0);
    let all = env.state.db.list_messages(&env.channel, 100).await.unwrap();
    assert_eq!(all.len(), 2, "only the seeded messages");
}
