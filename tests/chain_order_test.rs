//! One reply that hands on to several bots (F4) and a chain where several bots ask the person
//! something (F5). A fake claude CLI on PATH answers as the bot named in its system prompt
//! ("You are <name>, …"), from files under `$KWNT_TEST_BEHAVE`: `<name>` for a turn, `<name>.list`
//! for the turn that gathers the person's questions and `<name>.resume` for a lead resumed with
//! results. A first line "FAIL" fails the turn and "WAIT:<file>" holds it until that file exists.
//! Every prompt is saved as `$KWNT_TEST_PROMPTS/<name>-<ns>`. Its own test binary: it changes PATH.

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
    db::{models::Message, Database},
    router::LayaRouter,
    server::{create_router, AppState},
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
printf '%s' "$last" > "$KWNT_TEST_PROMPTS/$me-$(date +%s%N)"
file="$KWNT_TEST_BEHAVE/$me"
case "$last" in
  *"as one numbered list"*) [ -f "$file.list" ] && file="$file.list" ;;
  *"finished the task you delegated"*|*"tasks you delegated have ended"*) [ -f "$file.resume" ] && file="$file.resume" ;;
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
  *) out=$(sed -e ':a' -e 'N' -e '$!ba' -e 's/\n/\\n/g' "$file") ;;
esac
printf '{"type":"result","is_error":false,"num_turns":1,"result":"%s"}\n' "$out"
"#;

struct Dirs {
    prompts: PathBuf,
    behave: PathBuf,
    root: PathBuf,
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
        Dirs { prompts, behave, root }
    })
}

/// What bot `name` replies (see the module doc); names are unique per test.
fn behave(name: &str, reply: &str) {
    std::fs::write(dirs().behave.join(name), reply).unwrap();
}

/// A file a "WAIT:" turn waits for.
fn release_file(name: &str) -> PathBuf {
    dirs().root.join(name)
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

/// When bot `name` got its first prompt (ns).
fn first_prompt_at(name: &str) -> Option<u128> {
    std::fs::read_dir(&dirs().prompts)
        .unwrap()
        .filter_map(|e| e.ok()?.file_name().into_string().ok()?.strip_prefix(&format!("{name}-"))?.parse().ok())
        .min()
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
    // Laya is unreachable: turns use the kwant's preferred model, the fake claude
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
    Env { app: create_router(state.clone()), state, _tmp: tmp }
}

async fn add_bot(env: &Env, name: &str) -> String {
    let (s, v) = call(&env.app, "POST", "/api/kwants", Some(json!({"name": name, "title": "Specialist", "persona_prompt": "", "soul": "", "avatar_sprite": "default", "driver_type": "cli", "preferred_model": "claude"}))).await;
    assert!(s.is_success(), "{s} {v}");
    v["id"].as_str().or(v["kwant"]["id"].as_str()).unwrap().to_string()
}

/// A team led by the first of `names` with all of them in it; returns the channel and the bot ids.
async fn team(env: &Env, team: &str, names: &[&str]) -> (String, Vec<String>) {
    let mut ids = Vec::new();
    for n in names {
        ids.push(add_bot(env, n).await);
    }
    let (s, v) = call(&env.app, "POST", "/api/teams", Some(json!({"name": team, "lead_kwant_id": ids[0], "member_kwants": ids}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (_, channels) = call(&env.app, "GET", "/api/channels", None).await;
    let channel = channels.as_array().unwrap().iter().find(|c| c["name"] == format!("team-{team}").as_str()).unwrap()["id"].as_str().unwrap().to_string();
    (channel, ids)
}

async fn say_in(env: &Env, channel: &str, prompt: &str) {
    let (s, v) = call(&env.app, "POST", "/api/chat/send", Some(json!({"channel_id": channel, "prompt": prompt, "sender_id": "user"}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
}

async fn messages(env: &Env, channel: &str) -> Vec<Message> {
    env.state.db.list_messages(channel, 200).await.unwrap()
}

fn meta(m: &Message) -> Value {
    m.meta.as_deref().and_then(|s| serde_json::from_str(s).ok()).unwrap_or(Value::Null)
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

/// What still runs for `channel`: a turn, or a job holding the chat or one of its hand-offs.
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
    wait_for("the chat's dispatches to end", || async { running(env, channel).await.is_empty() }).await;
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

// --- F4: handoffs (a teammate who isn't the lead hands on) ---

#[tokio::test]
async fn a_handoff_that_waits_for_another_gets_its_result() {
    let env = setup().await;
    let (channel, _) = team(&env, "f4-hand", &["Ld1", "Hub1", "Wr1", "An1"]).await;
    behave("Hub1", "Splitting it up. @Wr1, once @An1 has the numbers, write the summary. @An1 please crunch the numbers.");
    behave("An1", "Revenue is 42k ANRESULT1.");
    behave("Wr1", "Summary written.");
    say_in(&env, &channel, "@Hub1 plan the report").await;
    wait_for("Wr1's turn", || async { !prompts_of("Wr1").is_empty() }).await;
    settle(&env, &channel).await;

    assert!(first_prompt_at("An1") < first_prompt_at("Wr1"), "An1, mentioned second, runs first");
    let p = &prompts_of("Wr1")[0];
    assert!(p.contains("asked you to wait for An1's result") && p.contains("ANRESULT1"), "Wr1 gets An1's result: {p}");
    assert_eq!(prompts_of("An1").len(), 1);
}

#[tokio::test]
async fn a_handoff_waiting_for_a_failed_or_asking_teammate_does_not_start() {
    let env = setup().await;
    let (channel, _) = team(&env, "f4-fail", &["Ld2", "Hub2", "Wr2", "An2", "Sc2"]).await;
    behave("Hub2", "Splitting it up. @Wr2, once @An2 has the numbers, write the summary. @An2 please crunch the numbers. @Sc2 please scan the market.");
    behave("An2", "FAIL");
    behave("Sc2", "Market scanned.");
    say_in(&env, &channel, "@Hub2 plan the report").await;
    wait_for("Sc2's turn", || async { !prompts_of("Sc2").is_empty() }).await;
    settle(&env, &channel).await;
    assert!(prompts_of("Wr2").is_empty(), "Wr2 waited for An2, which failed");
    let msgs = messages(&env, &channel).await;
    assert!(msgs.iter().any(|m| m.text.contains("Wr2") && m.text.contains("An2")), "the chain says Wr2 didn't start: {:?}", msgs.iter().map(|m| &m.text).collect::<Vec<_>>());

    // A prerequisite that asks the person something holds its dependent too
    let (channel, _) = team(&env, "f4-ask", &["Ld7", "Hub7", "Wr7", "An7"]).await;
    behave("Hub7", "Splitting it up. @Wr7, once @An7 has the numbers, write the summary. @An7 please crunch the numbers.");
    behave("An7", "I can pull them.\nWhich quarter should I use?");
    say_in(&env, &channel, "@Hub7 plan the report").await;
    wait_for("An7's turn", || async { !prompts_of("An7").is_empty() }).await;
    settle(&env, &channel).await;
    assert!(prompts_of("Wr7").is_empty(), "Wr7 waits for the person's answer to An7");
}

// --- F4: a lead's delegations ---

#[tokio::test]
async fn a_leads_dependent_delegation_waits_while_independent_ones_run_in_parallel() {
    let env = setup().await;
    let (channel, ids) = team(&env, "f4-lead", &["Ld3", "Wr3", "An3", "Sc3"]).await;
    let (lead, wr, an, sc) = (&ids[0], &ids[1], &ids[2], &ids[3]);
    let release = release_file("an3-release");
    behave("Ld3", "On it. @Wr3, once @An3 has the numbers, write the summary. @An3 please crunch the numbers. @Sc3 please scan the market.");
    behave("Ld3.resume", "All three parts are in.");
    behave("An3", &format!("WAIT:{}\nRevenue is 42k ANRESULT3.", release.display()));
    behave("Sc3", "Market scanned.");
    behave("Wr3", "Summary written WRRESULT3.");
    say_in(&env, &channel, "@Ld3 get me the report").await;

    // Sc3 finishes while An3 still works: independent mentions run at once
    wait_for("Sc3's result", || async { delegation_to(&env, lead, sc).await.is_some_and(|d| d.status == "completed") }).await;
    let a = delegation_to(&env, lead, an).await.unwrap();
    assert!(a.is_open(), "An3 still works: {a:?}");
    let w = delegation_to(&env, lead, wr).await.expect("Wr3's task exists");
    assert_eq!(w.status, "queued");
    assert_eq!(w.after_delegation_id.as_deref(), Some(a.id.as_str()));
    assert!(prompts_of("Wr3").is_empty(), "Wr3 hasn't started");
    assert!(prompts_of("Ld3").iter().all(|p| !p.contains("tasks you delegated have ended")), "the lead isn't resumed while Wr3 waits");

    std::fs::write(&release, "").unwrap();
    wait_for("Wr3's result", || async { delegation_to(&env, lead, wr).await.is_some_and(|d| d.status == "completed") }).await;
    let p = &prompts_of("Wr3")[0];
    assert!(p.contains("ANRESULT3"), "Wr3 gets An3's result: {p}");
    wait_for("the lead's resume", || async { prompts_of("Ld3").iter().any(|p| p.contains("WRRESULT3")) }).await;
    settle(&env, &channel).await;
    let resumes: Vec<_> = prompts_of("Ld3").into_iter().filter(|p| p.contains("WRRESULT3")).collect();
    assert_eq!(resumes.len(), 1, "one resume with every result");
    assert!(resumes[0].contains("ANRESULT3"), "{}", resumes[0]);
}

#[tokio::test]
async fn a_leads_delegation_waiting_for_a_failed_or_asking_one_does_not_start() {
    let env = setup().await;
    let (channel, ids) = team(&env, "f4-lead-fail", &["Ld4", "Wr4", "An4"]).await;
    behave("Ld4", "On it. @Wr4, once @An4 has the numbers, write the summary. @An4 please crunch the numbers.");
    behave("Ld4.resume", "An4 failed, so nothing was written.");
    behave("An4", "FAIL");
    say_in(&env, &channel, "@Ld4 get me the report").await;
    wait_for("Wr4's task to end", || async { delegation_to(&env, &ids[0], &ids[1]).await.is_some_and(|d| !d.is_open()) }).await;
    wait_for("the lead's resume", || async { lead_resumed("Ld4") }).await;
    settle(&env, &channel).await;
    let w = delegation_to(&env, &ids[0], &ids[1]).await.unwrap();
    assert_eq!(w.status, "failed");
    assert!(prompts_of("Wr4").is_empty(), "Wr4 never ran");
    assert!(messages(&env, &channel).await.iter().any(|m| m.text.contains("Wr4 didn't start")), "the channel says so");

    let (channel, ids) = team(&env, "f4-lead-ask", &["Ld5", "Wr5", "An5"]).await;
    behave("Ld5", "On it. @Wr5, once @An5 has the numbers, write the summary. @An5 please crunch the numbers.");
    behave("An5", "I can pull them.\nWhich quarter should I use?");
    say_in(&env, &channel, "@Ld5 get me the report").await;
    wait_for("Wr5's task to end", || async { delegation_to(&env, &ids[0], &ids[1]).await.is_some_and(|d| !d.is_open()) }).await;
    wait_for("the lead's resume", || async { lead_resumed("Ld5") }).await;
    settle(&env, &channel).await;
    assert!(prompts_of("Wr5").is_empty(), "Wr5 never ran");
    let w = delegation_to(&env, &ids[0], &ids[1]).await.unwrap();
    assert!(w.error.as_deref().is_some_and(|e| e.contains("asked you something first")), "{w:?}");
}

/// late-hand-off-check-waits-for-the-database: An12's task can't be read while the lead's round is
/// created, so Wr12, who is to wait for it, isn't sent (it used to start at once, without the
/// numbers). The chat says so, and the other two go out.
#[tokio::test]
async fn a_leads_delegation_whose_wait_cant_be_read_is_named_as_not_sent() {
    let env = setup().await;
    let (channel, ids) = team(&env, "f4-lead-unread", &["Ld12", "Wr12", "An12", "Sc12"]).await;
    let (lead, wr, an, sc) = (&ids[0], &ids[1], &ids[2], &ids[3]);
    // An12's row holds something that isn't text, so reading it is an error, until Sc12's is saved
    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", env._tmp.path().join("data/kwnt.db").display())).await.unwrap();
    for sql in [
        format!("CREATE TRIGGER garble AFTER INSERT ON delegations WHEN NEW.specialist_kwant_id = '{an}' BEGIN UPDATE delegations SET error = x'ff' WHERE id = NEW.id; END"),
        format!("CREATE TRIGGER mend AFTER INSERT ON delegations WHEN NEW.specialist_kwant_id = '{sc}' BEGIN UPDATE delegations SET error = NULL; END"),
    ] {
        sqlx::query(&sql).execute(&pool).await.unwrap();
    }
    pool.close().await;
    behave("Ld12", "On it. @Wr12, once @An12 has the numbers, write the summary. @An12 please crunch the numbers. @Sc12 please scan the market.");
    behave("Ld12.resume", "The numbers and the market are in.");
    behave("An12", "Revenue is 42k.");
    behave("Sc12", "Market scanned.");
    say_in(&env, &channel, "@Ld12 get me the report").await;

    // Said once Sc12's row is saved, so every row can be read again
    wait_for("Sc12 to be asked", || async { messages(&env, &channel).await.iter().any(|m| m.text.starts_with("Ld12 asked Sc12 to work on")) }).await;
    wait_for("the lead's resume", || async { lead_resumed("Ld12") }).await;
    settle(&env, &channel).await;
    for other in [an, sc] {
        assert_eq!(delegation_to(&env, lead, other).await.unwrap().status, "completed");
    }
    let msgs = messages(&env, &channel).await;
    assert!(msgs.iter().any(|m| m.text == "Not sent to Wr12: database error"), "the chat names Wr12: {:?}", texts(&msgs));
    assert!(!msgs.iter().any(|m| m.text.starts_with("Ld12 asked Wr12")), "and doesn't say it was asked: {:?}", texts(&msgs));
    assert!(delegation_to(&env, lead, wr).await.is_none(), "no half hand-off");
    assert!(prompts_of("Wr12").is_empty(), "Wr12 never ran");
}

// --- 32i: something the person adds while a teammate works waits for that teammate's task ---

/// Delegations from `lead` to `to`, newest first.
async fn delegations_to(env: &Env, lead: &str, to: &str) -> Vec<kwnt::db::threads::Delegation> {
    env.state.db.list_delegations(Some(lead), None, 50).await.unwrap().into_iter().filter(|d| d.specialist_kwant_id == to).collect()
}

fn texts(msgs: &[Message]) -> Vec<&str> {
    msgs.iter().map(|m| m.text.as_str()).collect()
}

#[tokio::test]
async fn a_leads_add_on_for_a_busy_teammate_waits_for_its_earlier_task() {
    let env = setup().await;
    let (channel, ids) = team(&env, "f4-addon", &["Ld10", "Wr10"]).await;
    let (lead, wr) = (&ids[0], &ids[1]);
    let release = release_file("wr10-release");
    behave("Ld10", "On it. @Wr10 please draft the launch email.");
    behave("Ld10.resume", "The email is ready.");
    behave("Wr10", &format!("WAIT:{}\nDraft written WRDRAFT10.", release.display()));
    say_in(&env, &channel, "@Ld10 write the launch email").await;
    wait_for("Wr10's first task to run", || async { !prompts_of("Wr10").is_empty() }).await;
    let first = delegations_to(&env, lead, wr).await.pop().unwrap();
    assert!(first.is_open(), "{first:?}");

    // The person adds something while the Writer works; the lead passes it on
    behave("Ld10", "Added to the plan. @Wr10, add the free shipping line ADDON10 under the button.");
    say_in(&env, &channel, "@Ld10 also mention free shipping over EUR 40").await;
    let not_sent = |msgs: &[Message]| msgs.iter().any(|m| m.text.starts_with("Not sent to Wr10"));
    // The add-on's row is saved (and linked to the first task) before its chat line is posted, so
    // wait for that line too: two "asked Wr10" lines, whatever the second one says
    let asked = |msgs: &[Message]| msgs.iter().filter(|m| m.text.starts_with("Ld10 asked Wr10 to work on")).count();
    wait_for("the add-on to be handed on or refused", || async {
        let msgs = messages(&env, &channel).await;
        (delegations_to(&env, lead, wr).await.len() == 2 && asked(&msgs) == 2) || not_sent(&msgs)
    })
    .await;
    let msgs = messages(&env, &channel).await;
    assert!(!not_sent(&msgs), "the add-on isn't dropped: {:?}", texts(&msgs));
    let add_on = delegations_to(&env, lead, wr).await.into_iter().next().unwrap();
    assert_ne!(add_on.id, first.id);
    assert_eq!(add_on.status, "queued", "it waits: {add_on:?}");
    assert_eq!(add_on.after_delegation_id.as_deref(), Some(first.id.as_str()), "behind Wr10's earlier task");
    assert!(add_on.task.contains("ADDON10"), "{}", add_on.task);
    assert!(msgs.iter().any(|m| m.text.contains("once Wr10 has finished")), "the chat says it waits: {:?}", texts(&msgs));
    assert_eq!(prompts_of("Wr10").len(), 1, "Wr10 is still on the first task");

    // The same line again is not an add-on: still refused while Wr10 is on it
    behave("Ld10", "On it. @Wr10 please draft the launch email.");
    say_in(&env, &channel, "@Ld10 is the email on its way?").await;
    wait_for("the repeat's notice", || async {
        messages(&env, &channel).await.iter().any(|m| m.text == "Not sent to Wr10: still working on an earlier task from this chat")
    })
    .await;
    assert_eq!(delegations_to(&env, lead, wr).await.len(), 2, "no third task");

    std::fs::write(&release, "").unwrap();
    wait_for("the add-on's result", || async { env.state.db.get_delegation(&add_on.id).await.unwrap().is_some_and(|d| d.status == "completed") }).await;
    let prompts = prompts_of("Wr10");
    assert_eq!(prompts.len(), 2, "the add-on ran once, after the first");
    assert!(prompts[1].contains("ADDON10") && prompts[1].contains("WRDRAFT10"), "Wr10 gets the add-on with its own earlier result: {}", prompts[1]);
    wait_for("the lead's resume", || async { lead_resumed("Ld10") }).await;
    settle(&env, &channel).await;
    let resumes: Vec<_> = prompts_of("Ld10").into_iter().filter(|p| p.contains("tasks you delegated have ended") || p.contains("finished the task you delegated")).collect();
    assert_eq!(resumes.len(), 1, "one resume with both results: {resumes:?}");
}

#[tokio::test]
async fn a_teammates_result_still_does_not_hand_work_to_a_busy_teammate() {
    let env = setup().await;
    let (channel, ids) = team(&env, "f4-addon-relay", &["Ld11", "Wr11", "An11"]).await;
    let (lead, wr) = (&ids[0], &ids[1]);
    let release = release_file("wr11-release");
    behave("Wr11", &format!("WAIT:{}\nIntro written.", release.display()));
    // Wr11 is on a task the lead gave it from this chat with the delegate tool
    let (s, v) = call(
        &env.app,
        "POST",
        "/api/delegations",
        Some(json!({"lead_kwant_id": lead, "specialist_kwant_id": wr, "task": "Draft the intro.", "channel_id": channel, "continue_lead": false})),
    )
    .await;
    assert!(s.is_success(), "{s} {v}");
    wait_for("Wr11's task to run", || async { !prompts_of("Wr11").is_empty() }).await;

    behave("Ld11", "On it. @An11 please crunch the numbers.");
    behave("Ld11.resume", "The numbers are in.");
    behave("An11", "Numbers done. @Wr11 please add the chart.");
    say_in(&env, &channel, "@Ld11 get me the numbers").await;
    wait_for("the relay's notice", || async {
        messages(&env, &channel).await.iter().any(|m| m.text == "Not sent to Wr11: still working on an earlier task from this chat")
    })
    .await;
    assert_eq!(delegations_to(&env, lead, wr).await.len(), 1, "a teammate's result doesn't queue work for a busy teammate");
    wait_for("the lead's resume", || async { lead_resumed("Ld11") }).await;

    std::fs::write(&release, "").unwrap();
    wait_for("Wr11's result", || async { delegations_to(&env, lead, wr).await.iter().all(|d| !d.is_open()) }).await;
    settle(&env, &channel).await;
    assert_eq!(prompts_of("Wr11").len(), 1, "Wr11 ran only its own task");
}

/// A teammate's result mentions one teammate the lead has working alongside it and a free one,
/// while the lead's hand-offs can't be read: neither is handed the work, and one line names both.
#[tokio::test]
async fn a_teammates_result_hands_nothing_on_when_the_hand_offs_cant_be_read() {
    let env = setup().await;
    let (channel, ids) = team(&env, "f4-unread-relay", &["Ld22", "Bo22", "An22", "Wr22"]).await;
    let (lead, bo, an, wr) = (&ids[0], &ids[1], &ids[2], &ids[3]);
    let (bo_release, an_release) = (release_file("bo22-release"), release_file("an22-release"));
    behave("Ld22", "On it. @Bo22 please draw the chart. @An22 please crunch the numbers.");
    behave("Ld22.resume", "Both are in.");
    behave("Bo22", &format!("WAIT:{}\nChart drawn.", bo_release.display()));
    behave("An22", &format!("WAIT:{}\nNumbers done. @Bo22 please add a legend. @Wr22 please write the caption.", an_release.display()));
    say_in(&env, &channel, "@Ld22 get me the numbers and a chart").await;
    wait_for("both tasks to run", || async { !prompts_of("Bo22").is_empty() && !prompts_of("An22").is_empty() }).await;

    on_db(&env, &format!("UPDATE delegations SET error = x'ff' WHERE specialist_kwant_id = '{bo}'")).await;
    on_db(
        &env,
        "CREATE TRIGGER mend AFTER INSERT ON messages WHEN NEW.text LIKE 'Not sent to %' OR NEW.text LIKE '%asked Wr22 to work on%' \
         BEGIN UPDATE delegations SET error = NULL WHERE error = x'ff'; END",
    )
    .await;
    std::fs::write(&an_release, "").unwrap();
    wait_for("the relay's notice", || async { lines_starting(&env, &channel, "Not sent to").await + lines_starting(&env, &channel, "Ld22 asked Wr22").await > 0 }).await;
    let msgs = messages(&env, &channel).await;
    let refused: Vec<&str> = texts(&msgs).into_iter().filter(|t| t.starts_with("Not sent to")).collect();
    assert_eq!(refused.len(), 1, "{:?}", texts(&msgs));
    assert!(refused[0].contains("Bo22") && refused[0].contains("Wr22") && refused[0].ends_with(": database error"), "{refused:?}");

    std::fs::write(&bo_release, "").unwrap();
    wait_for("the lead's resume", || async { lead_resumed("Ld22") }).await;
    settle(&env, &channel).await;
    assert_eq!(lines_starting(&env, &channel, "Not sent to").await, 1, "named once");
    assert_eq!((delegations_to(&env, lead, bo).await.len(), delegations_to(&env, lead, an).await.len()), (1, 1), "each ran only its own task");
    assert!(delegation_to(&env, lead, wr).await.is_none(), "nothing went to Wr22");
}

// --- mentions-need-the-earlier-hand-offs: a list that can't be read isn't an empty one ---

/// Runs `sql` on the test's database, beside the server.
async fn on_db(env: &Env, sql: &str) {
    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", env._tmp.path().join("data/kwnt.db").display())).await.unwrap();
    sqlx::query(sql).execute(&pool).await.unwrap();
    pool.close().await;
}

/// How many of the chat's lines start with `start`, without reading the rest of the rows.
async fn lines_starting(env: &Env, channel: &str, start: &str) -> i64 {
    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", env._tmp.path().join("data/kwnt.db").display())).await.unwrap();
    let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM messages WHERE channel_id = ? AND text LIKE ? || '%'")
        .bind(channel)
        .bind(start)
        .fetch_one(&pool)
        .await
        .unwrap();
    pool.close().await;
    n
}

/// Once `lead` first says `reply` in the chat, reading `table`'s rows that match `rows` is an error
/// (their `column` holds something that isn't text), until the chat says whether `to` got the work.
/// So only what kwnt reads to hand that reply's mentions on fails, not the turn itself. Matched on
/// the chat and the whole reply: a hand-off's task is also saved under the lead's name, in the
/// teammate's thread.
async fn unreadable_after(env: &Env, channel: &str, (lead, reply): (&str, &str), to: &str, (table, column, rows): (&str, &str, &str)) {
    on_db(
        env,
        &format!(
            "CREATE TRIGGER garble AFTER INSERT ON messages WHEN NEW.channel_id = '{channel}' AND NEW.sender_id = '{lead}' AND NEW.text = '{reply}' \
             AND (SELECT COUNT(*) FROM messages WHERE channel_id = '{channel}' AND sender_id = '{lead}' AND text = '{reply}') = 1 \
             BEGIN UPDATE {table} SET {column} = x'ff' WHERE {rows}; END"
        ),
    )
    .await;
    on_db(
        env,
        &format!(
            "CREATE TRIGGER mend AFTER INSERT ON messages WHEN NEW.text LIKE 'Not sent to {to}%' OR NEW.text LIKE '{lead} asked {to} to work on%' \
             BEGIN UPDATE {table} SET {column} = NULL WHERE {column} = x'ff'; END"
        ),
    )
    .await;
}

/// The lead's earlier hand-offs can't be read while An13 is still on one of them: Wr13, who is to
/// wait for An13, isn't sent (it used to start at once, without the numbers). Asked again once they
/// can be read, it waits for An13 and runs once with the result.
#[tokio::test]
async fn a_mention_isnt_handed_on_when_the_earlier_hand_offs_cant_be_read() {
    let env = setup().await;
    let (channel, ids) = team(&env, "f4-unread-list", &["Ld13", "Wr13", "An13"]).await;
    let (lead, wr, an) = (&ids[0], &ids[1], &ids[2]);
    let release = release_file("an13-release");
    behave("Ld13", "On it. @An13 please crunch the numbers.");
    behave("Ld13.resume", "The report is ready.");
    behave("An13", &format!("WAIT:{}\nRevenue is 42k ANRESULT13.", release.display()));
    behave("Wr13", "Summary written.");
    let add_on = "On it. @Wr13, once An13 has the numbers, write the summary.";
    unreadable_after(&env, &channel, ("Ld13", add_on), "Wr13", ("delegations", "error", &format!("specialist_kwant_id = '{an}'"))).await;
    say_in(&env, &channel, "@Ld13 get me the numbers").await;
    wait_for("An13's task to run", || async { !prompts_of("An13").is_empty() }).await;
    let first = delegation_to(&env, lead, an).await.unwrap();

    behave("Ld13", add_on);
    say_in(&env, &channel, "@Ld13 I also need a summary of them").await;
    let asked = || lines_starting(&env, &channel, "Ld13 asked Wr13 to work on");
    wait_for("Wr13 to be handed the work or refused", || async { asked().await + lines_starting(&env, &channel, "Not sent to Wr13").await > 0 }).await;
    let msgs = messages(&env, &channel).await;
    assert!(msgs.iter().any(|m| m.text == "Not sent to Wr13: database error"), "the chat names Wr13: {:?}", texts(&msgs));
    assert_eq!(asked().await, 0, "and doesn't say it was asked: {:?}", texts(&msgs));
    assert!(delegation_to(&env, lead, wr).await.is_none(), "no half hand-off");
    assert!(prompts_of("Wr13").is_empty(), "Wr13 hasn't started");
    assert!(delegation_to(&env, lead, an).await.unwrap().is_open(), "An13 goes on");

    // The same request again, now that the list can be read
    say_in(&env, &channel, "@Ld13 please try the summary again").await;
    wait_for("Wr13 to be asked", || async { asked().await == 1 }).await;
    let second = delegation_to(&env, lead, wr).await.unwrap();
    assert_eq!((second.status.as_str(), second.after_delegation_id.as_deref()), ("queued", Some(first.id.as_str())), "it waits for An13");
    assert!(prompts_of("Wr13").is_empty(), "Wr13 hasn't started");
    std::fs::write(&release, "").unwrap();
    wait_for("the lead's resume", || async { lead_resumed("Ld13") }).await;
    settle(&env, &channel).await;
    for to in [an, wr] {
        let ds = delegations_to(&env, lead, to).await;
        assert_eq!(ds.iter().map(|d| d.status.as_str()).collect::<Vec<_>>(), ["completed"]);
    }
    let prompts = prompts_of("Wr13");
    assert_eq!(prompts.len(), 1, "Wr13 ran once");
    assert!(prompts[0].contains("ANRESULT13"), "with An13's result: {}", prompts[0]);
}

/// The chat's messages can't be read while the lead, resumed with Wr14's result, asks it for
/// the same again. kwnt can't tell that this request already asked that, so it hands nothing on (it
/// used to count from zero and send the task a second time).
#[tokio::test]
async fn a_task_isnt_sent_twice_when_the_chats_messages_cant_be_read() {
    let env = setup().await;
    let (channel, ids) = team(&env, "f4-unread-chat", &["Ld14", "Wr14"]).await;
    let (lead, wr) = (&ids[0], &ids[1]);
    behave("Ld14", "On it. @Wr14 please draft the launch email.");
    // The same line but for its capitals: the same request to `repeat_key`, while the check for the
    // very same task within a minute (delegation.rs `DEDUPE_SECS`) doesn't stop it
    let again = "On it. @Wr14 please draft the launch EMAIL.";
    behave("Ld14.resume", again);
    behave("Wr14", "Draft written.");
    unreadable_after(&env, &channel, ("Ld14", again), "Wr14", ("messages", "reasoning_content", "sender_role = 'user'")).await;
    say_in(&env, &channel, "@Ld14 write the launch email").await;

    // Counted without reading the rows: `messages` would fail too until the chat has said it
    let asked = || lines_starting(&env, &channel, "Ld14 asked Wr14 to work on");
    wait_for("the repeat to be handed on or refused", || async { asked().await > 1 || lines_starting(&env, &channel, "Not sent to Wr14").await > 0 }).await;
    let msgs = messages(&env, &channel).await;
    assert!(msgs.iter().any(|m| m.text == "Not sent to Wr14: database error"), "the chat names Wr14: {:?}", texts(&msgs));
    settle(&env, &channel).await;
    assert_eq!(asked().await, 1, "it was asked once: {:?}", texts(&msgs));
    let ds = delegations_to(&env, lead, wr).await;
    assert_eq!(ds.iter().map(|d| d.status.as_str()).collect::<Vec<_>>(), ["completed"], "its first task is untouched");
    assert_eq!(prompts_of("Wr14").len(), 1, "Wr14 ran once");
}

/// Continue on a "Paused after … hand-offs" notice while the lead's earlier hand-offs can't be read:
/// only the teammate it was to send is named, not the others the lead's message mentions.
#[tokio::test]
async fn a_continue_that_cant_read_the_earlier_hand_offs_names_only_who_was_waiting() {
    let env = setup().await;
    let (channel, ids) = team(&env, "f4-unread-continue", &["Ld15", "Wr15", "An15", "Sc15"]).await;
    let (lead, wr, an, sc) = (&ids[0], &ids[1], &ids[2], &ids[3]);
    let release = release_file("an15-release");
    behave("An15", &format!("WAIT:{}\nRevenue is 42k.", release.display()));
    let task = json!({"lead_kwant_id": lead, "specialist_kwant_id": an, "task": "Crunch the numbers.", "channel_id": channel, "continue_lead": false});
    let (s, v) = call(&env.app, "POST", "/api/delegations", Some(task)).await;
    assert!(s.is_success(), "{s} {v}");
    wait_for("An15's task to run", || async { !prompts_of("An15").is_empty() }).await;
    let notice = json!({
        "kind": kwnt::server::budget::CAPPED_KIND, "lead": lead, "waiting": ["Wr15"], "waiting_ids": [wr], "sent": 64,
        "text": "On it. @Sc15 please scan the market. @Wr15, once An15 has the numbers, write the summary.",
        "user_prompt": "get me the report", "resumed": false,
    });
    on_db(&env, &format!("INSERT INTO messages (id, channel_id, sender_role, sender_id, text, tokens_used, meta) VALUES ('notice15', '{channel}', 'system', 'kwnt', 'Paused', 0, '{notice}')")).await;
    on_db(&env, &format!("UPDATE delegations SET error = x'ff' WHERE specialist_kwant_id = '{an}'")).await;

    let (s, v) = call(&env.app, "POST", "/api/chains/notice15/continue", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let said = |start: &'static str| lines_starting(&env, &channel, start);
    wait_for("Wr15 to be handed the work or refused", || async { said("Not sent to").await + said("Ld15 asked Wr15 to work on").await > 0 }).await;
    on_db(&env, "UPDATE delegations SET error = NULL").await;
    std::fs::write(&release, "").unwrap();
    wait_for("An15's result", || async { delegation_to(&env, lead, an).await.is_some_and(|d| d.status == "completed") }).await;
    settle(&env, &channel).await;
    let msgs = messages(&env, &channel).await;
    let refused: Vec<&str> = texts(&msgs).into_iter().filter(|t| t.starts_with("Not sent to")).collect();
    assert_eq!(refused, ["Not sent to Wr15: database error"], "{:?}", texts(&msgs));
    for other in [wr, sc] {
        assert!(delegation_to(&env, lead, other).await.is_none(), "nothing is handed on: {:?}", texts(&msgs));
    }
}

// --- F5: one list of what the team needs from the person ---

#[tokio::test]
async fn two_askers_get_one_list_from_the_lead_and_the_answer_goes_to_it() {
    let env = setup().await;
    let (channel, _) = team(&env, "f5-two", &["Ld6", "Hub6", "As6", "Bs6"]).await;
    behave("Hub6", "Splitting it. @As6 please check the dates. @Bs6 please check the venues.");
    behave("As6", "Dates look tight.\nWhich month do you prefer?");
    behave("Bs6", "Venues found.\nWhat budget should I use?");
    behave("Ld6.list", "To go on we need:\n1. As6: which month\n2. Bs6: the budget");
    behave("Ld6", "Thanks, passing it on.");
    say_in(&env, &channel, "@Hub6 plan the offsite").await;
    wait_for("the list", || async { messages(&env, &channel).await.iter().any(|m| meta(m).get("consolidated_asks").is_some()) }).await;
    settle(&env, &channel).await;

    let gathering: Vec<_> = prompts_of("Ld6").into_iter().filter(|p| p.contains("as one numbered list")).collect();
    assert_eq!(gathering.len(), 1, "one extra turn");
    assert!(gathering[0].contains("Which month") && gathering[0].contains("What budget"), "{}", gathering[0]);
    let msgs = messages(&env, &channel).await;
    let list = msgs.iter().find(|m| meta(m).get("consolidated_asks").is_some()).unwrap();
    assert_eq!(list.sender_id, "Ld6");
    for asker in ["As6", "Bs6"] {
        let m = msgs.iter().find(|m| m.sender_id == asker).unwrap();
        assert_eq!(meta(m)["consolidated_into"], json!(list.id), "{asker}'s question links to the list");
    }

    let before = (prompts_of("As6").len(), prompts_of("Bs6").len());
    say_in(&env, &channel, "May, and 5000 EUR ANSWER6").await;
    wait_for("the lead's turn with the answer", || async { prompts_of("Ld6").iter().any(|p| p.contains("ANSWER6")) }).await;
    settle(&env, &channel).await;
    assert_eq!((prompts_of("As6").len(), prompts_of("Bs6").len()), before, "the answer went to the lead, not an asker");
    let p = prompts_of("Ld6").into_iter().find(|p| p.contains("ANSWER6")).unwrap();
    assert!(p.contains("Pass the part that answers") && p.contains("As6, Bs6"), "the lead is told whom to pass it to: {p}");
    assert_eq!(prompts_of("Ld6").iter().filter(|p| p.contains("as one numbered list")).count(), 1, "no second list");
}

#[tokio::test]
async fn one_asker_or_none_gets_no_extra_turn() {
    let env = setup().await;
    let (channel, _) = team(&env, "f5-one", &["Ld8", "Hub8", "As8", "Bs8"]).await;
    behave("Hub8", "Splitting it. @As8 please check the dates. @Bs8 please check the venues.");
    behave("As8", "Dates look tight.\nWhich month do you prefer?");
    behave("Bs8", "Venues found: three options.");
    say_in(&env, &channel, "@Hub8 plan the offsite").await;
    wait_for("Bs8's turn", || async { !prompts_of("Bs8").is_empty() }).await;
    settle(&env, &channel).await;
    assert!(prompts_of("Ld8").iter().all(|p| !p.contains("as one numbered list")), "one asker: no list");
    assert!(messages(&env, &channel).await.iter().all(|m| meta(m).get("consolidated_asks").is_none()));

    let (channel, _) = team(&env, "f5-none", &["Ld9", "Hub9", "As9"]).await;
    behave("Hub9", "Splitting it. @As9 please check the dates.");
    behave("As9", "Dates are fine.");
    say_in(&env, &channel, "@Hub9 plan the offsite").await;
    wait_for("As9's turn", || async { !prompts_of("As9").is_empty() }).await;
    settle(&env, &channel).await;
    assert!(prompts_of("Ld9").is_empty(), "nobody asked: the lead isn't woken");
}
