//! One reply that hands on to several bots (F4) and a chain where several bots ask the person
//! something (F5). A fake claude CLI on PATH answers as the bot named in its system prompt
//! ("You are <name>, …"), from files under `$KWNT_TEST_BEHAVE`: `<name>` for a turn, `<name>.list`
//! for the turn that gathers the person's questions, `<name>.resume` for a lead resumed with
//! results and `<name>.unsent` for a lead told who wasn't sent. A first line "FAIL" fails the turn and "WAIT:<file>" holds it until that file exists.
//! Every prompt is saved as `$KWNT_TEST_PROMPTS/<name>-<ns>`, once that turn has read its reply: what a
//! test writes after it saw the prompt is for the next turn. Its own test binary: it changes PATH.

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
file="$KWNT_TEST_BEHAVE/$me"
case "$last" in
  *"[kwnt: Not sent to "*) [ -f "$file.unsent" ] && file="$file.unsent" ;;
  *"as one numbered list"*) [ -f "$file.list" ] && file="$file.list" ;;
  *"finished the task you delegated"*|*"tasks you delegated have ended"*|*"The task you delegated to "*" ended without a result"*) [ -f "$file.resume" ] && file="$file.resume" ;;
esac
# Read before the prompt is saved: a test that sees the prompt may write the next reply already
reply=$(cat "$file" 2>/dev/null) || reply="Done."
printf '%s' "$last" > "$KWNT_TEST_PROMPTS/$me-$(date +%s%N)"
first=$(printf '%s\n' "$reply" | head -n 1)
case "$first" in
  FAIL) echo "boom" >&2; exit 1 ;;
  WAIT:*)
    release="${first#WAIT:}"
    i=0
    while [ ! -f "$release" ] && [ $i -lt 600 ]; do sleep 0.1; i=$((i+1)); done
    reply=$(printf '%s\n' "$reply" | tail -n +2) ;;
esac
out=$(printf '%s\n' "$reply" | sed -e ':a' -e 'N' -e '$!ba' -e 's/\n/\\n/g')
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
    let state = boot(&tmp).await;
    // These turns predate the mission board, which is now on by default; keep it off here.
    state.db.set_setting("mission_board", "false").await.unwrap();
    // These chains predate keep-going turns; a stalled lead isn't nudged here.
    state.db.set_setting("keep_going_turns", "0").await.unwrap();
    Env { app: create_router(state.clone()), state, _tmp: tmp }
}

/// kwnt on what `tmp` holds, as a start finds it.
async fn boot(tmp: &tempfile::TempDir) -> AppState {
    let data = tmp.path().join("data");
    let db = Database::init(&data).await.unwrap();
    // Laya is unreachable: turns use the kwant's preferred model, the fake claude
    let config = Config {
        data_dir: data.clone(),
        laya_url: "http://127.0.0.1:9".into(),
        browser_cdp_url: Some("http://127.0.0.1:9".into()),
        ..Config::default()
    };
    AppState::new(
        config.clone(),
        db,
        ToolRunner::new(data.join("workspace")),
        PermissionBroker::new(),
        LayaRouter::new(config.laya_url.clone()),
    )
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
/// numbers). Ed12, who is to wait for Wr12, isn't sent either. The chat says why for both, and the
/// other two go out.
#[tokio::test]
async fn a_leads_delegation_whose_wait_cant_be_read_is_named_as_not_sent() {
    let env = setup().await;
    let (channel, ids) = team(&env, "f4-lead-unread", &["Ld12", "Wr12", "An12", "Sc12", "Ed12"]).await;
    let (lead, wr, an, sc, ed) = (&ids[0], &ids[1], &ids[2], &ids[3], &ids[4]);
    // An12's row holds something that isn't text, so reading it is an error, until Sc12's is saved
    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", env._tmp.path().join("data/kwnt.db").display())).await.unwrap();
    for sql in [
        format!("CREATE TRIGGER garble AFTER INSERT ON delegations WHEN NEW.specialist_kwant_id = '{an}' BEGIN UPDATE delegations SET error = x'ff' WHERE id = NEW.id; END"),
        format!("CREATE TRIGGER mend AFTER INSERT ON delegations WHEN NEW.specialist_kwant_id = '{sc}' BEGIN UPDATE delegations SET error = NULL; END"),
    ] {
        sqlx::query(&sql).execute(&pool).await.unwrap();
    }
    pool.close().await;
    behave("Ld12", "On it. @Ed12, once @Wr12 has the draft, polish it. @Wr12, once @An12 has the numbers, write the summary. @An12 please crunch the numbers. @Sc12 please scan the market.");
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
    let refused = "Not sent to Wr12: database error; Ed12: it was to wait for Wr12's result, and Wr12 wasn't sent the task";
    assert!(msgs.iter().any(|m| m.text == refused), "the chat names Wr12 and Ed12: {:?}", texts(&msgs));
    for (name, id) in [("Wr12", wr), ("Ed12", ed)] {
        assert!(!msgs.iter().any(|m| m.text.starts_with(&format!("Ld12 asked {name}"))), "and doesn't say {name} was asked: {:?}", texts(&msgs));
        assert!(delegation_to(&env, lead, id).await.is_none(), "no half hand-off to {name}");
        assert!(prompts_of(name).is_empty(), "{name} never ran");
    }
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
/// nothing changes, and the button says why. It used to use Continue up, "Not sent to Wr15: database
/// error". Pressed again once they can be read, Wr15 waits for An15 and runs once with its result.
#[tokio::test]
async fn a_continue_that_cant_read_the_earlier_hand_offs_can_be_pressed_again() {
    let env = setup().await;
    let (channel, ids) = team(&env, "f4-unread-continue", &["Ld15", "Wr15", "An15", "Sc15"]).await;
    let (lead, wr, an, sc) = (&ids[0], &ids[1], &ids[2], &ids[3]);
    let release = release_file("an15-release");
    behave("An15", &format!("WAIT:{}\nRevenue is 42k ANRESULT15.", release.display()));
    behave("Ld15.resume", "The report is ready.");
    let task = json!({"lead_kwant_id": lead, "specialist_kwant_id": an, "task": "Crunch the numbers.", "channel_id": channel, "continue_lead": false});
    let (s, v) = call(&env.app, "POST", "/api/delegations", Some(task)).await;
    assert!(s.is_success(), "{s} {v}");
    wait_for("An15's task to run", || async { !prompts_of("An15").is_empty() }).await;
    let first = delegation_to(&env, lead, an).await.unwrap();
    let notice = json!({
        "kind": kwnt::server::budget::CAPPED_KIND, "lead": lead, "waiting": ["Wr15"], "waiting_ids": [wr], "sent": 64,
        "text": "On it. @Sc15 please scan the market. @Wr15, once An15 has the numbers, write the summary.",
        "user_prompt": "get me the report", "resumed": false,
    });
    on_db(&env, &format!("INSERT INTO messages (id, channel_id, sender_role, sender_id, text, tokens_used, meta) VALUES ('notice15', '{channel}', 'system', 'kwnt', 'Paused', 0, '{notice}')")).await;
    env.state.db.add_stopped(lead, Some(&channel), None, None, Some("notice15"), "Paused", Some(r#"{"type":"continue"}"#)).await.unwrap();
    let before = messages(&env, &channel).await.len();
    on_db(&env, &format!("UPDATE delegations SET error = x'ff' WHERE specialist_kwant_id = '{an}'")).await;

    let (s, v) = call(&env.app, "POST", "/api/chains/notice15/continue", None).await;
    assert_eq!((s, &v["error"]), (StatusCode::INTERNAL_SERVER_ERROR, &json!("not everyone has their work yet: database error. Press Continue again.")), "{v}");
    on_db(&env, "UPDATE delegations SET error = NULL").await;
    let msgs = messages(&env, &channel).await;
    assert_eq!(msgs.len(), before, "the chat says nothing: {:?}", texts(&msgs));
    assert!(needs_you(&env, "notice15").await, "it still needs the person");
    assert!(delegation_to(&env, lead, wr).await.is_none(), "nothing is sent by itself");

    assert_eq!(press_continue(&env, "notice15").await, StatusCode::OK);
    assert!(!needs_you(&env, "notice15").await, "and now it is answered");
    let second = delegation_to(&env, lead, wr).await.expect("Wr15 has its task");
    assert_eq!((second.status.as_str(), second.after_delegation_id.as_deref()), ("queued", Some(first.id.as_str())), "it waits for An15");
    std::fs::write(&release, "").unwrap();
    wait_for("the lead's resume", || async { lead_resumed("Ld15") }).await;
    settle(&env, &channel).await;
    assert_eq!(not_sent(&env, &channel).await, [""; 0]);
    let prompts = prompts_of("Wr15");
    assert_eq!((prompts.len(), delegations_to(&env, lead, wr).await.len()), (1, 1), "Wr15 ran once");
    assert!(prompts[0].contains("ANRESULT15"), "with An15's result: {}", prompts[0]);
    assert!(delegation_to(&env, lead, sc).await.is_none(), "Sc15 wasn't waiting");
    assert_eq!(press_continue(&env, "notice15").await, StatusCode::CONFLICT, "once it is done, it is done");
}

// --- one-odd-hand-off-stops-only-its-chat: a lead's mentions go by this chat's hand-offs only ---

/// Bot `lead` leads two team chats: one with An`n`, one with Bo`n` and Wr`n`. Returns both chats and
/// the ids of the lead, An, Bo and Wr.
async fn two_chats(env: &Env, n: u32) -> ([String; 2], [String; 4]) {
    let [ld, an, bo, wr] = ["Ld", "An", "Bo", "Wr"].map(|who| format!("{who}{n}"));
    let (first, ids) = team(env, &format!("f4-one-{n}"), &[&ld, &an]).await;
    let (bo, wr) = (add_bot(env, &bo).await, add_bot(env, &wr).await);
    let name = format!("f4-two-{n}");
    let body = json!({"name": name, "lead_kwant_id": ids[0], "member_kwants": [ids[0], bo, wr]});
    let (s, v) = call(&env.app, "POST", "/api/teams", Some(body)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (_, channels) = call(&env.app, "GET", "/api/channels", None).await;
    let second = channels.as_array().unwrap().iter().find(|c| c["name"] == format!("team-{name}").as_str()).unwrap()["id"].as_str().unwrap().to_string();
    ([first, second], [ids[0].clone(), ids[1].clone(), bo, wr])
}

/// Hands `to` a task from `channel` as the lead's delegate tool does; the lead isn't resumed with it.
async fn hand_over(env: &Env, channel: &str, lead: &str, to: &str) {
    let task = json!({"lead_kwant_id": lead, "specialist_kwant_id": to, "task": "Crunch the numbers.", "channel_id": channel, "continue_lead": false});
    let (s, v) = call(&env.app, "POST", "/api/delegations", Some(task)).await;
    assert!(s.is_success(), "{s} {v}");
}

/// The lead's hand-off to `an` in the first chat, done and over. Before anything runs in the second one:
/// [`settle`] waits for every chat's turns.
async fn done_in_the_first(env: &Env, first: &str, lead: &str, an: &str) {
    hand_over(env, first, lead, an).await;
    wait_for("the first chat's task to end", || async { delegation_to(env, lead, an).await.is_some_and(|d| d.status == "completed") }).await;
    settle(env, first).await;
}

/// That hand-off can't be read from now on, until [`MEND`].
async fn garble(env: &Env, lead: &str, an: &str) {
    on_db(env, &format!("UPDATE delegations SET error = x'ff' WHERE specialist_kwant_id = '{an}'")).await;
    assert!(env.state.db.list_delegations(Some(lead), None, 20).await.is_err(), "the lead's whole list can't be read");
}

const MEND: &str = "UPDATE delegations SET error = NULL WHERE error = x'ff'";

/// A hand-off in one chat can't be read: in the lead's other chat its mention is handed on, and so is
/// the one in that teammate's result, once each.
#[tokio::test]
async fn an_unreadable_hand_off_in_one_chat_doesnt_stop_mentions_in_another() {
    let env = setup().await;
    let ([first, second], [lead, an, bo, wr]) = two_chats(&env, 40).await;
    done_in_the_first(&env, &first, &lead, &an).await;
    garble(&env, &lead, &an).await;
    let release = release_file("wr40-release");
    behave("Ld40", "On it. @Bo40 please crunch the numbers.");
    behave("Ld40.resume", "The report is ready.");
    behave("Bo40", "Numbers done. @Wr40 please write the summary.");
    behave("Wr40", &format!("WAIT:{}\nSummary written.", release.display()));
    say_in(&env, &second, "@Ld40 get me the report").await;
    let refused = || lines_starting(&env, &second, "Not sent to");
    wait_for("Wr40 to run, or a refusal", || async { !prompts_of("Wr40").is_empty() || refused().await > 0 }).await;
    let msgs = messages(&env, &second).await;
    assert_eq!(refused().await, 0, "nobody is refused: {:?}", texts(&msgs));
    assert!(env.state.db.list_delegations(Some(&lead), None, 20).await.is_err(), "the first chat's row is still unreadable");

    on_db(&env, MEND).await;
    std::fs::write(&release, "").unwrap();
    wait_for("the lead's resume", || async { lead_resumed("Ld40") }).await;
    settle(&env, &second).await;
    for (name, id) in [("Bo40", &bo), ("Wr40", &wr)] {
        let ds = delegations_to(&env, &lead, id).await;
        assert_eq!(ds.iter().map(|d| d.status.as_str()).collect::<Vec<_>>(), ["completed"], "{name} has one task");
        assert_eq!(prompts_of(name).len(), 1, "{name} ran once");
    }
}

/// In the chat that hand-off is from, the lead's mentions are still refused, with the same line.
#[tokio::test]
async fn an_unreadable_hand_off_still_stops_mentions_in_its_own_chat() {
    let env = setup().await;
    let ([first, _], [lead, an, ..]) = two_chats(&env, 41).await;
    done_in_the_first(&env, &first, &lead, &an).await;
    garble(&env, &lead, &an).await;
    behave("Ld41", "On it. @An41 please check the numbers again.");
    say_in(&env, &first, "@Ld41 are the numbers right?").await;
    // The first one is the task handed over above
    let asked = || lines_starting(&env, &first, "Ld41 asked An41 to work on");
    wait_for("An41 to be handed the work or refused", || async { asked().await > 1 || lines_starting(&env, &first, "Not sent to").await > 0 }).await;
    on_db(&env, MEND).await;
    settle(&env, &first).await;
    let msgs = messages(&env, &first).await;
    let refused: Vec<&str> = texts(&msgs).into_iter().filter(|t| t.starts_with("Not sent to")).collect();
    assert_eq!(refused, ["Not sent to An41: database error"], "{:?}", texts(&msgs));
    assert_eq!(delegations_to(&env, &lead, &an).await.len(), 1, "nothing is handed on");
    assert_eq!(prompts_of("An41").len(), 1, "An41 ran only its first task");
}

/// Bo`n` is still on a task in the second chat when the lead asks Wr`n` there for something that needs
/// its result: Wr waits for Bo and runs once, with the result. `tidy` undoes what the test did to the
/// first chat's hand-offs, before anything else reads the lead's whole list.
async fn waits_for_bo(env: &Env, n: u32, second: &str, [lead, _, bo, wr]: &[String; 4], tidy: &str) {
    let (ld, wr_name) = (format!("Ld{n}"), format!("Wr{n}"));
    behave(&ld, &format!("On it. @{wr_name}, once Bo{n} has the numbers, write the summary."));
    behave(&format!("{ld}.resume"), "The report is ready.");
    behave(&wr_name, "Summary written.");
    say_in(env, second, &format!("@{ld} I also need a summary")).await;
    let asked = format!("{ld} asked {wr_name} to work on");
    wait_for("Wr to be handed the work or refused", || async { lines_starting(env, second, &asked).await + lines_starting(env, second, "Not sent to").await > 0 }).await;
    let msgs = messages(env, second).await;
    let line = texts(&msgs).into_iter().find(|t| t.starts_with(&asked));
    assert!(line.is_some_and(|l| l.contains(&format!("once Bo{n} has finished"))), "Wr waits for Bo: {:?}", texts(&msgs));
    on_db(env, tidy).await;
    let (b, w) = (delegation_to(env, lead, bo).await.unwrap(), delegation_to(env, lead, wr).await.unwrap());
    assert_eq!((w.status.as_str(), w.after_delegation_id.as_deref()), ("queued", Some(b.id.as_str())));
    assert!(prompts_of(&wr_name).is_empty(), "Wr hasn't started");

    std::fs::write(release_file(&format!("bo{n}-release")), "").unwrap();
    wait_for("the lead's resume", || async { lead_resumed(&ld) }).await;
    settle(env, second).await;
    let prompts = prompts_of(&wr_name);
    assert_eq!(prompts.len(), 1, "Wr ran once");
    assert!(prompts[0].contains(&format!("BORESULT{n}")), "with Bo's result: {}", prompts[0]);
}

/// Bo`n` works on a task from the second chat until its release file exists (see [`waits_for_bo`]).
async fn bo_is_busy(env: &Env, n: u32, second: &str, [lead, _, bo, _]: &[String; 4]) {
    behave(&format!("Bo{n}"), &format!("WAIT:{}\nRevenue is 42k BORESULT{n}.", release_file(&format!("bo{n}-release")).display()));
    hand_over(env, second, lead, bo).await;
    wait_for("Bo's task to run", || async { !prompts_of(&format!("Bo{n}")).is_empty() }).await;
}

#[tokio::test]
async fn a_busy_teammate_is_waited_for_while_another_chats_hand_off_cant_be_read() {
    let env = setup().await;
    let ([first, second], ids) = two_chats(&env, 42).await;
    done_in_the_first(&env, &first, &ids[0], &ids[1]).await;
    bo_is_busy(&env, 42, &second, &ids).await;
    garble(&env, &ids[0], &ids[1]).await;
    waits_for_bo(&env, 42, &second, &ids, MEND).await;
}

/// The lead handed on 256 more in its other chat since: they don't push Bo's open task out of what its
/// mentions here go by.
#[tokio::test]
async fn a_busy_teammate_is_waited_for_after_many_hand_offs_in_another_chat() {
    let env = setup().await;
    let ([first, second], ids) = two_chats(&env, 43).await;
    let [lead, an, bo, _] = &ids;
    done_in_the_first(&env, &first, lead, an).await;
    bo_is_busy(&env, 43, &second, &ids).await;
    // Copies of the first chat's hand-off, saved after Bo's and as new as it
    let same = "thread_id, lead_kwant_id, specialist_kwant_id, origin_channel_id, task, title, status, continue_lead, depth, followed_up, started_at, ended_at";
    on_db(
        &env,
        &format!(
            "INSERT INTO delegations (id, {same}, created_at) WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 256) \
             SELECT 'copy-' || i, {same}, (SELECT created_at FROM delegations WHERE specialist_kwant_id = '{bo}') \
             FROM delegations, n WHERE specialist_kwant_id = '{an}'"
        ),
    )
    .await;
    waits_for_bo(&env, 43, &second, &ids, "DELETE FROM delegations WHERE id LIKE 'copy-%'").await;
}

// --- chain-of-four-says-who-waits: everybody starts after the one they wait for ---

/// What a message says to four teammates at once: `waits[i]` is the one the i-th of `names` waits for.
/// That one is named without an @: teammates are asked in the order of their first @, and an @ there
/// would move it forward, into an order that never came out wrong.
fn ask_four(names: &[String; 4], waits: [Option<usize>; 4]) -> String {
    let asks = names.iter().zip(waits).map(|(name, wait)| match wait {
        Some(p) => format!("@{name}, once {} has the data, do your part.", names[p]),
        None => format!("@{name}, pull the data."),
    });
    format!("On it. {}", asks.collect::<Vec<_>>().join(" "))
}

/// Four names no other test uses; each replies with its own result.
fn four(n: u32) -> [String; 4] {
    ["Aa", "Bb", "Cc", "Dd"].map(|who| {
        let name = format!("{who}{n}");
        behave(&name, &format!("Part done RESULTOF{name}."));
        name
    })
}

/// A lead's message hands work to four teammates who wait for each other as in `waits`: all four are
/// asked, each runs once, after the one it waits for and with its result.
async fn a_leads_four(n: u32, waits: [Option<usize>; 4]) {
    let env = setup().await;
    let (lead, names) = (format!("Ld{n}"), four(n));
    let all: Vec<&str> = std::iter::once(&lead).chain(&names).map(String::as_str).collect();
    let (channel, ids) = team(&env, &format!("f4-four-{n}"), &all).await;
    behave(&lead, &ask_four(&names, waits));
    behave(&format!("{lead}.resume"), "The report is ready.");
    say_in(&env, &channel, &format!("@{lead} get me the report")).await;
    wait_for("the lead's resume", || async { lead_resumed(&lead) }).await;
    settle(&env, &channel).await;

    let msgs = messages(&env, &channel).await;
    assert!(!msgs.iter().any(|m| m.text.starts_with("Not sent to")), "{waits:?}: all four are asked: {:?}", texts(&msgs));
    for (i, name) in names.iter().enumerate() {
        let d = delegation_to(&env, &ids[0], &ids[i + 1]).await.unwrap_or_else(|| panic!("{waits:?}: {name} has a task"));
        assert_eq!(d.status, "completed", "{waits:?}: {name}");
        let prompts = prompts_of(name);
        assert_eq!(prompts.len(), 1, "{waits:?}: {name} ran once");
        // Not `after_delegation_id`: a task that waited forgets whom for once it starts.
        let Some(p) = waits[i] else {
            assert!(!prompts[0].contains("which this task waited for"), "{waits:?}: {name} waits for nobody: {}", prompts[0]);
            continue;
        };
        assert!(prompts[0].contains(&format!("{}'s result, which this task waited for", names[p])), "{waits:?}: {name} waits for {}: {}", names[p], prompts[0]);
        assert!(first_prompt_at(&names[p]) < first_prompt_at(name), "{waits:?}: {} runs before {name}", names[p]);
        assert!(prompts[0].contains(&format!("RESULTOF{}", names[p])), "{waits:?}: {name} gets its result: {}", prompts[0]);
    }
}

/// Each waits for the next one mentioned. The second and the first weren't sent, "it was to wait for
/// Cc16's result, and Cc16 wasn't sent the task", though it was.
#[tokio::test]
async fn a_leads_chain_of_four_runs_from_the_last_one_back() {
    a_leads_four(16, [Some(1), Some(2), Some(3), None]).await;
}

/// The other two ways four teammates can wait for each other that came out wrong.
#[tokio::test]
async fn a_leads_four_who_wait_in_another_order_are_all_asked() {
    a_leads_four(17, [Some(2), Some(0), Some(3), None]).await;
    a_leads_four(18, [Some(2), Some(2), Some(3), None]).await;
}

/// The same chain from a teammate who isn't the lead: they take turns in the chat. The second one
/// used to go first, without the result it was to wait for.
#[tokio::test]
async fn a_teammates_chain_of_four_runs_from_the_last_one_back() {
    let env = setup().await;
    let names = four(19);
    let all: Vec<&str> = ["Ld19", "Hub19"].into_iter().chain(names.iter().map(String::as_str)).collect();
    let (channel, _) = team(&env, "f4-four-turns", &all).await;
    behave("Hub19", &ask_four(&names, [Some(1), Some(2), Some(3), None]));
    say_in(&env, &channel, "@Hub19 plan the report").await;
    wait_for("all four turns", || async { names.iter().all(|n| !prompts_of(n).is_empty()) }).await;
    settle(&env, &channel).await;

    for pair in names.windows(2) {
        let (name, waits_for) = (&pair[0], &pair[1]);
        let prompts = prompts_of(name);
        assert_eq!(prompts.len(), 1, "{name} ran once");
        assert!(prompts[0].contains(&format!("asked you to wait for {waits_for}'s result")), "{name} gets {waits_for}'s result: {}", prompts[0]);
        assert!(first_prompt_at(waits_for) < first_prompt_at(name), "{waits_for} runs before {name}");
    }
}

/// An20 is still on an older task when the lead's message asks it for the numbers, and that can't be
/// saved. Wr20, who is to wait for those numbers, isn't sent (it used to wait for the older task and
/// get that result instead).
#[tokio::test]
async fn nobody_waits_for_an_older_task_when_the_new_one_wasnt_sent() {
    let env = setup().await;
    let (channel, ids) = team(&env, "f4-older-task", &["Ld20", "Wr20", "An20", "Sc20"]).await;
    let (lead, wr, an, sc) = (&ids[0], &ids[1], &ids[2], &ids[3]);
    let release = release_file("an20-release");
    behave("An20", &format!("WAIT:{}\nThe office plants are watered.", release.display()));
    let task = json!({"lead_kwant_id": lead, "specialist_kwant_id": an, "task": "Water the office plants.", "channel_id": channel, "continue_lead": false});
    let (s, v) = call(&env.app, "POST", "/api/delegations", Some(task)).await;
    assert!(s.is_success(), "{s} {v}");
    wait_for("An20's older task to run", || async { !prompts_of("An20").is_empty() }).await;
    on_db(&env, &format!("CREATE TRIGGER refuse BEFORE INSERT ON delegations WHEN NEW.specialist_kwant_id = '{an}' BEGIN SELECT RAISE(ABORT, 'not now'); END")).await;

    behave("Ld20", "On it. @Wr20, once @An20 has the numbers, write the summary. @An20 please crunch the numbers. @Sc20 please scan the market.");
    behave("Ld20.resume", "The market is in.");
    behave("Sc20", "Market scanned.");
    say_in(&env, &channel, "@Ld20 get me the report").await;
    let refused = |msgs: &[Message]| msgs.iter().find(|m| m.text.starts_with("Not sent to")).map(|m| m.text.clone());
    wait_for("the chat to say who wasn't sent", || async { refused(&messages(&env, &channel).await).is_some() }).await;
    let msgs = messages(&env, &channel).await;
    assert_eq!(
        refused(&msgs).as_deref(),
        Some("Not sent to An20: database error; Wr20: it was to wait for An20's result, and An20 wasn't sent the task"),
        "{:?}",
        texts(&msgs)
    );
    assert!(delegation_to(&env, lead, wr).await.is_none(), "Wr20 has no task");

    std::fs::write(&release, "").unwrap();
    wait_for("An20's older task to end", || async { delegation_to(&env, lead, an).await.is_some_and(|d| d.status == "completed") }).await;
    wait_for("the lead's resume", || async { lead_resumed("Ld20") }).await;
    settle(&env, &channel).await;
    assert_eq!(delegation_to(&env, lead, sc).await.unwrap().status, "completed", "Sc20 goes out");
    assert!(prompts_of("Wr20").is_empty(), "Wr20 never ran");
}

/// The lead says the same line to An21 again while it is still on it: not sent, and that task is the
/// one Wr21 is to wait for.
#[tokio::test]
async fn a_teammate_still_on_the_same_task_is_waited_for() {
    let env = setup().await;
    let (channel, ids) = team(&env, "f4-same-task", &["Ld21", "Wr21", "An21"]).await;
    let (lead, wr, an) = (&ids[0], &ids[1], &ids[2]);
    let release = release_file("an21-release");
    behave("Ld21", "On it.\n@An21 please crunch the numbers.");
    behave("Ld21.resume", "The report is ready.");
    behave("An21", &format!("WAIT:{}\nRevenue is 42k ANRESULT21.", release.display()));
    behave("Wr21", "Summary written.");
    say_in(&env, &channel, "@Ld21 get me the numbers").await;
    wait_for("An21's task to run", || async { !prompts_of("An21").is_empty() }).await;
    let first = delegation_to(&env, lead, an).await.unwrap();

    behave("Ld21", "On it.\n@An21 please crunch the numbers.\n@Wr21, once An21 has the numbers, write the summary.");
    say_in(&env, &channel, "@Ld21 I also need a summary of them").await;
    wait_for("the chat to say An21 wasn't sent it again", || async { messages(&env, &channel).await.iter().any(|m| m.text.starts_with("Not sent to")) }).await;
    let msgs = messages(&env, &channel).await;
    let refused: Vec<&str> = texts(&msgs).into_iter().filter(|t| t.starts_with("Not sent to")).collect();
    assert_eq!(refused, ["Not sent to An21: still working on an earlier task from this chat"], "{:?}", texts(&msgs));
    let second = delegation_to(&env, lead, wr).await.expect("Wr21 has a task");
    assert_eq!((second.status.as_str(), second.after_delegation_id.as_deref()), ("queued", Some(first.id.as_str())), "it waits for An21");

    std::fs::write(&release, "").unwrap();
    wait_for("the lead's resume", || async { lead_resumed("Ld21") }).await;
    settle(&env, &channel).await;
    let prompts = prompts_of("Wr21");
    assert_eq!(prompts.len(), 1, "Wr21 ran once");
    assert!(prompts[0].contains("ANRESULT21"), "with An21's result: {}", prompts[0]);
    assert_eq!(delegations_to(&env, lead, an).await.len(), 1, "An21 has the one task");
}

// --- continue-knows-who-finished: what a held-back teammate waits for may be over by the time of Continue ---

/// The prompts that resumed lead `name` with how its hand-offs ended, oldest first. One that ended
/// alone without a result has an opening of its own.
fn resumed_with(name: &str) -> Vec<String> {
    let openings = ["tasks you delegated have ended", "finished the task you delegated", "ended without a result"];
    prompts_of(name).into_iter().filter(|p| openings.iter().any(|o| p.contains(o))).collect()
}

/// How often lead `name` was resumed with results.
fn resumes(name: &str) -> usize {
    resumed_with(name).len()
}

/// The person asks `names[0]`, the lead, for something, and it answers with `reply` when this request
/// may start only `left` more hand-offs: the ones before went to the last of `names` and are over.
/// Checks that `held` are the ones held back and returns the notice to press Continue on.
async fn paused(env: &Env, channel: &str, (names, ids): (&[&str], &[String]), reply: &str, left: usize, held: &[&str]) -> String {
    let lead = names[0];
    let release = release_file(&format!("{lead}-release"));
    behave(lead, &format!("WAIT:{}\n{reply}", release.display()));
    behave(&format!("{lead}.resume"), "The report is ready.");
    say_in(env, channel, &format!("@{lead} get me the report")).await;
    wait_for("the lead's turn", || async { !prompts_of(lead).is_empty() }).await;
    // After the person's message and before the reply is handed on, so they count for this request
    for i in left..kwnt::server::routes::MAX_DELEGATIONS_PER_REQUEST {
        let earlier = kwnt::db::threads::NewDelegation {
            lead_kwant_id: ids[0].clone(),
            specialist_kwant_id: ids[ids.len() - 1].clone(),
            origin_channel_id: Some(channel.to_string()),
            origin_kwant_id: None,
            origin_thread_id: None,
            team_id: None,
            task: format!("earlier round {i}"),
            title: "Earlier round".into(),
            continue_lead: true,
            depth: 1,
            follow_up_at: None,
        };
        let (_, d) = env.state.db.create_delegation(&earlier).await.unwrap();
        assert!(env.state.db.finish_delegation(&d.id, "completed", None, None).await.unwrap());
    }
    std::fs::write(&release, "").unwrap();
    let notice = || async { messages(env, channel).await.into_iter().find(|m| meta(m)["kind"] == kwnt::server::budget::CAPPED_KIND) };
    wait_for("the pause", || async { notice().await.is_some() }).await;
    let notice = notice().await.unwrap();
    let mut waiting: Vec<String> = serde_json::from_value(meta(&notice)["waiting"].clone()).unwrap();
    waiting.sort();
    assert_eq!(waiting, held, "who is held back");
    notice.id
}

/// Whether the notice still stands in Needs you.
async fn needs_you(env: &Env, notice: &str) -> bool {
    env.state.db.list_waiting(None).await.unwrap().iter().any(|w| w.message_id.as_deref() == Some(notice))
}

async fn press_continue(env: &Env, notice: &str) -> StatusCode {
    call(&env.app, "POST", &format!("/api/chains/{notice}/continue"), None).await.0
}

/// The chat's lines that say who wasn't sent something.
async fn not_sent(env: &Env, channel: &str) -> Vec<String> {
    messages(env, channel).await.into_iter().map(|m| m.text).filter(|t| t.starts_with("Not sent to")).collect()
}

/// Waits until `to` has a task or the chat says it wasn't sent one.
async fn handed_or_refused(env: &Env, channel: &str, lead: &str, to: &str) {
    wait_for("the held-back task to be handed on or refused", || async {
        delegation_to(env, lead, to).await.is_some() || !not_sent(env, channel).await.is_empty()
    })
    .await;
}

/// A task straight from the person to `to`, for lead `lead`'s chat.
async fn older_task(env: &Env, channel: &str, lead: &str, to: &str) {
    let task = json!({"lead_kwant_id": lead, "specialist_kwant_id": to, "task": "Water the office plants.", "channel_id": channel, "continue_lead": false});
    let (s, v) = call(&env.app, "POST", "/api/delegations", Some(task)).await;
    assert!(s.is_success(), "{s} {v}");
}

/// An23 got the last hand-off before the pause and finished before the person pressed Continue.
/// Wr23 starts with that result; it used not to be sent, "An23 wasn't sent the task".
#[tokio::test]
async fn a_continue_hands_on_the_result_of_one_that_finished_during_the_pause() {
    let env = setup().await;
    let names = ["Ld23", "Wr23", "An23", "Fi23"];
    let (channel, ids) = team(&env, "f4-paused-done", &names).await;
    let (lead, wr, an) = (&ids[0], &ids[1], &ids[2]);
    behave("An23", "Revenue is 42k ANRESULT23.");
    behave("Wr23", "Summary written WRRESULT23.");
    let reply = "On it. @An23 please crunch the numbers. @Wr23, once An23 has the numbers, write the summary.";
    let notice = paused(&env, &channel, (&names, &ids), reply, 1, &["Wr23"]).await;
    wait_for("the lead to hear from An23", || async { resumes("Ld23") == 1 }).await;
    settle(&env, &channel).await;
    assert_eq!(delegation_to(&env, lead, an).await.unwrap().status, "completed");
    assert!(prompts_of("Wr23").is_empty(), "Wr23 is held back");

    assert_eq!(press_continue(&env, &notice).await, StatusCode::OK);
    handed_or_refused(&env, &channel, lead, wr).await;
    assert_eq!(not_sent(&env, &channel).await, [""; 0], "Wr23 is sent its task");
    wait_for("the lead to hear from Wr23", || async { resumes("Ld23") == 2 }).await;
    settle(&env, &channel).await;
    let prompts = prompts_of("Wr23");
    assert_eq!(prompts.len(), 1, "Wr23 ran once");
    assert!(prompts[0].contains("An23's result, which this task waited for") && prompts[0].contains("ANRESULT23"), "with An23's result: {}", prompts[0]);
    assert_eq!(delegation_to(&env, lead, wr).await.unwrap().status, "completed");
    assert_eq!(delegations_to(&env, lead, an).await.len(), 1, "An23 isn't asked again");

    assert_eq!(press_continue(&env, &notice).await, StatusCode::CONFLICT, "once");
    settle(&env, &channel).await;
    assert_eq!((prompts_of("Wr23").len(), prompts_of("An23").len()), (1, 1));
}

/// Four who each wait for the next one, paused after `left` of them were sent. Those finish, kwnt
/// restarts, and the person presses Continue: the others run in order, each with the result it
/// waited for.
async fn a_paused_four_go_on_after_a_restart(n: u32, left: usize) {
    let mut env = setup().await;
    let (lead, fill, four) = (format!("Ld{n}"), format!("Fi{n}"), four(n));
    let mut names = vec![lead.as_str()];
    names.extend(four.iter().map(String::as_str));
    names.push(&fill);
    let (channel, ids) = team(&env, &format!("f4-paused-four-{n}"), &names).await;
    let held: Vec<&str> = names[1..5 - left].to_vec();
    let notice = paused(&env, &channel, (&names, &ids), &ask_four(&four, [Some(1), Some(2), Some(3), None]), left, &held).await;
    let before = usize::from(left > 0);
    wait_for("the lead to hear from who was sent", || async { resumes(&lead) == before }).await;
    settle(&env, &channel).await;

    env.state = boot(&env._tmp).await;
    env.app = create_router(env.state.clone());
    kwnt::server::delegation::interrupt_open(&env.state).await;
    assert_eq!(press_continue(&env, &notice).await, StatusCode::OK);
    handed_or_refused(&env, &channel, &ids[0], &ids[4 - left]).await;
    assert_eq!(not_sent(&env, &channel).await, [""; 0], "everybody held back is sent their task");
    wait_for("the last of the four", || async { delegation_to(&env, &ids[0], &ids[1]).await.is_some_and(|d| !d.is_open()) }).await;
    wait_for("the lead to hear from the others", || async { resumes(&lead) > before }).await;
    settle(&env, &channel).await;
    for (i, name) in four.iter().enumerate() {
        let prompts = prompts_of(name);
        assert_eq!(prompts.len(), 1, "{name} ran once");
        assert_eq!(delegation_to(&env, &ids[0], &ids[i + 1]).await.unwrap().status, "completed", "{name}");
        let Some(p) = four.get(i + 1) else { continue };
        assert!(first_prompt_at(p) < first_prompt_at(name), "{p} runs before {name}");
        assert!(
            prompts[0].contains(&format!("{p}'s result, which this task waited for")) && prompts[0].contains(&format!("RESULTOF{p}")),
            "{name} gets {p}'s result: {}",
            prompts[0]
        );
    }
}

/// The first of the chain was sent before the pause and is done: the three behind it used not to be
/// sent at all.
#[tokio::test]
async fn a_chain_goes_on_in_order_when_its_first_finished_during_the_pause() {
    a_paused_four_go_on_after_a_restart(24, 1).await;
}

/// None of the four was sent before the pause.
#[tokio::test]
async fn a_chain_held_back_whole_goes_on_in_order_after_a_restart() {
    a_paused_four_go_on_after_a_restart(25, 0).await;
}

/// The one they wait for failed during the pause: as after any wait, nobody starts, each task says
/// why, and the lead hears it once.
#[tokio::test]
async fn a_continue_doesnt_start_who_waits_for_one_that_failed_during_the_pause() {
    let env = setup().await;
    let names = ["Ld26", "Wr26", "An26", "Sc26", "Fi26"];
    let (channel, ids) = team(&env, "f4-paused-failed", &names).await;
    let (lead, wr, an, sc) = (&ids[0], &ids[1], &ids[2], &ids[3]);
    behave("An26", "FAIL");
    let reply = "On it. @An26 please crunch the numbers. @Wr26, once An26 has the numbers, write the summary. @Sc26, once Wr26 has the summary, send it out.";
    let notice = paused(&env, &channel, (&names, &ids), reply, 1, &["Sc26", "Wr26"]).await;
    wait_for("the lead to hear from An26", || async { resumes("Ld26") == 1 }).await;
    settle(&env, &channel).await;
    assert_eq!(delegation_to(&env, lead, an).await.unwrap().status, "failed");

    assert_eq!(press_continue(&env, &notice).await, StatusCode::OK);
    handed_or_refused(&env, &channel, lead, wr).await;
    assert_eq!(not_sent(&env, &channel).await, [""; 0], "An26 was sent its task, so the chat doesn't say it wasn't");
    wait_for("the lead to hear of the others", || async { resumes("Ld26") == 2 }).await;
    settle(&env, &channel).await;
    for (id, name, why) in [(wr, "Wr26", "it waited for An26's result, and An26's task was failed"), (sc, "Sc26", "it waited for Wr26's result, and Wr26's task was failed")] {
        let d = delegation_to(&env, lead, id).await.unwrap();
        assert_eq!(d.status, "failed", "{name}");
        assert!(d.error.as_deref().is_some_and(|e| e.contains(why)), "{name}: {:?}", d.error);
        assert!(prompts_of(name).is_empty(), "{name} never ran");
    }
    assert_eq!(resumes("Ld26"), 2, "the lead hears of both at once");
}

/// An27 still works when the person presses Continue, twice: Wr27 waits for it and runs once.
#[tokio::test]
async fn a_continue_pressed_twice_sends_one_task_that_waits_for_who_still_works() {
    let env = setup().await;
    let names = ["Ld27", "Wr27", "An27", "Fi27"];
    let (channel, ids) = team(&env, "f4-paused-open", &names).await;
    let (lead, wr, an) = (&ids[0], &ids[1], &ids[2]);
    let release = release_file("an27-release");
    behave("An27", &format!("WAIT:{}\nRevenue is 42k ANRESULT27.", release.display()));
    behave("Wr27", "Summary written.");
    let reply = "On it. @An27 please crunch the numbers. @Wr27, once An27 has the numbers, write the summary.";
    let notice = paused(&env, &channel, (&names, &ids), reply, 1, &["Wr27"]).await;

    assert_eq!(press_continue(&env, &notice).await, StatusCode::OK);
    assert_eq!(press_continue(&env, &notice).await, StatusCode::CONFLICT);
    handed_or_refused(&env, &channel, lead, wr).await;
    let first = delegation_to(&env, lead, an).await.unwrap();
    assert!(first.is_open(), "An27 still works");
    let second = delegation_to(&env, lead, wr).await.expect("Wr27 has a task");
    assert_eq!((second.status.as_str(), second.after_delegation_id.as_deref()), ("queued", Some(first.id.as_str())), "it waits for An27");
    assert!(prompts_of("Wr27").is_empty(), "Wr27 hasn't started");

    std::fs::write(&release, "").unwrap();
    wait_for("the lead's resume", || async { lead_resumed("Ld27") }).await;
    settle(&env, &channel).await;
    let prompts = prompts_of("Wr27");
    assert_eq!(prompts.len(), 1, "Wr27 ran once");
    assert!(prompts[0].contains("ANRESULT27"), "with An27's result: {}", prompts[0]);
    assert_eq!((delegations_to(&env, lead, wr).await.len(), delegations_to(&env, lead, an).await.len()), (1, 1), "one task each");
}

/// The task An was asked for couldn't be saved before the pause, and An has an older one, from
/// before this request: `on_it` still, or over. Who waits for the new one isn't sent on Continue.
async fn a_refusal_before_the_pause_stays_one(n: u32, on_it: bool) {
    let env = setup().await;
    let [lead_name, wr_name, an_name, sc_name, fill] = ["Ld", "Wr", "An", "Sc", "Fi"].map(|who| format!("{who}{n}"));
    let names = [lead_name.as_str(), &wr_name, &an_name, &sc_name, &fill];
    let (channel, ids) = team(&env, &format!("f4-paused-refused-{n}"), &names).await;
    let (lead, wr, an) = (&ids[0], &ids[1], &ids[2]);
    let release = release_file(&format!("an{n}-release"));
    behave(&an_name, &format!("WAIT:{}\nThe office plants are watered.", release.display()));
    if !on_it {
        std::fs::write(&release, "").unwrap();
    }
    older_task(&env, &channel, lead, an).await;
    wait_for("the older task to run", || async { !prompts_of(&an_name).is_empty() }).await;
    // By its id: after the pause it isn't among the newest that `delegation_to` looks through
    let older = delegation_to(&env, lead, an).await.unwrap().id;
    let older_ended = || async { env.state.db.get_delegation(&older).await.unwrap().unwrap().status == "completed" };
    if !on_it {
        wait_for("the older task to end", older_ended).await;
    }
    on_db(&env, &format!("CREATE TRIGGER refuse BEFORE INSERT ON delegations WHEN NEW.specialist_kwant_id = '{an}' BEGIN SELECT RAISE(ABORT, 'not now'); END")).await;
    let reply = format!("On it. @{an_name} please crunch the numbers. @{sc_name} please scan the market. @{wr_name}, once {an_name} has the numbers, write the summary.");
    let notice = paused(&env, &channel, (&names, &ids), &reply, 1, &[&wr_name]).await;
    let refused = format!("Not sent to {an_name}: database error");
    assert_eq!(not_sent(&env, &channel).await, std::slice::from_ref(&refused));
    wait_for("the lead to hear from the one that was sent", || async { lead_resumed(&lead_name) }).await;

    assert_eq!(press_continue(&env, &notice).await, StatusCode::OK);
    wait_for("the held-back task to be handed on or refused", || async {
        delegation_to(&env, lead, wr).await.is_some() || not_sent(&env, &channel).await.len() > 1
    })
    .await;
    assert_eq!(
        not_sent(&env, &channel).await,
        [refused, format!("Not sent to {wr_name}: it was to wait for {an_name}'s result, and {an_name} wasn't sent the task")]
    );
    std::fs::write(&release, "").unwrap();
    wait_for("the older task to end", older_ended).await;
    settle(&env, &channel).await;
    assert!(delegation_to(&env, lead, wr).await.is_none() && prompts_of(&wr_name).is_empty(), "{wr_name} never ran");
}

/// An28 did something for another request: that isn't the result Wr28 waits for.
#[tokio::test]
async fn a_continue_never_takes_an_older_result_for_one_that_wasnt_sent() {
    a_refusal_before_the_pause_stays_one(28, false).await;
}

/// An29 is still on a task from another request: Wr29 used to wait for that one and get its result.
#[tokio::test]
async fn a_continue_never_waits_for_an_older_task_when_the_new_one_wasnt_sent() {
    a_refusal_before_the_pause_stays_one(29, true).await;
}

/// The message only names An30, who finished something for another request. Wr30 has nothing to wait
/// for, as before the pause, and doesn't get that older result.
#[tokio::test]
async fn a_continue_hands_on_no_result_of_another_request() {
    let env = setup().await;
    let names = ["Ld30", "Wr30", "An30", "Sc30", "Fi30"];
    let (channel, ids) = team(&env, "f4-paused-older", &names).await;
    let (lead, wr, an) = (&ids[0], &ids[1], &ids[2]);
    behave("An30", "The office plants are watered OLDRESULT30.");
    behave("Wr30", "Summary written.");
    older_task(&env, &channel, lead, an).await;
    wait_for("the older task to end", || async { delegation_to(&env, lead, an).await.is_some_and(|d| d.status == "completed") }).await;
    let reply = "On it. @Sc30 please scan the market. @Wr30, once An30 has the numbers, write the summary.";
    let notice = paused(&env, &channel, (&names, &ids), reply, 1, &["Wr30"]).await;
    wait_for("the lead to hear from Sc30", || async { resumes("Ld30") == 1 }).await;
    settle(&env, &channel).await;

    assert_eq!(press_continue(&env, &notice).await, StatusCode::OK);
    wait_for("Wr30's result", || async { delegation_to(&env, lead, wr).await.is_some_and(|d| d.status == "completed") }).await;
    wait_for("the lead to hear from Wr30", || async { resumes("Ld30") == 2 }).await;
    settle(&env, &channel).await;
    let prompts = prompts_of("Wr30");
    assert_eq!(prompts.len(), 1, "Wr30 ran once");
    assert!(!prompts[0].contains("which this task waited for") && !prompts[0].contains("OLDRESULT30"), "{}", prompts[0]);
}

/// A notice an older version saved doesn't say what Wr31 waits for: Continue works as it did then.
#[tokio::test]
async fn a_continue_on_an_older_versions_notice_works_as_before() {
    let env = setup().await;
    let (channel, ids) = team(&env, "f4-paused-old", &["Ld31", "Wr31", "An31", "Sc31"]).await;
    let (lead, wr, an, sc) = (&ids[0], &ids[1], &ids[2], &ids[3]);
    older_task(&env, &channel, lead, an).await;
    wait_for("An31's task to end", || async { delegation_to(&env, lead, an).await.is_some_and(|d| d.status == "completed") }).await;
    let notice = json!({
        "kind": kwnt::server::budget::CAPPED_KIND, "lead": lead, "waiting": ["Wr31", "Sc31"], "waiting_ids": [wr, sc], "sent": 64,
        "text": "On it. @An31 please crunch the numbers. @Wr31, once An31 has the numbers, write the summary. @Sc31 please scan the market.",
        "user_prompt": "get me the report", "resumed": false,
    });
    on_db(&env, &format!("INSERT INTO messages (id, channel_id, sender_role, sender_id, text, tokens_used, meta) VALUES ('notice31', '{channel}', 'system', 'kwnt', 'Paused', 0, '{notice}')")).await;

    assert_eq!(press_continue(&env, "notice31").await, StatusCode::OK);
    wait_for("the lead's resume", || async { lead_resumed("Ld31") }).await;
    settle(&env, &channel).await;
    assert_eq!(not_sent(&env, &channel).await, ["Not sent to Wr31: it was to wait for An31's result, and An31 wasn't sent the task"]);
    assert_eq!(delegation_to(&env, lead, sc).await.unwrap().status, "completed", "Sc31 is sent");
    assert!(delegation_to(&env, lead, wr).await.is_none(), "Wr31 isn't");
}

/// Wr is still on an older task when it is asked for one that waits for An's numbers: it starts that
/// one after both, whichever ends first, with An's result.
async fn starts_after_both(n: u32, own_ends_first: bool) {
    let env = setup().await;
    let [lead_name, wr_name, an_name] = ["Ld", "Wr", "An"].map(|who| format!("{who}{n}"));
    let (channel, ids) = team(&env, &format!("f4-both-{n}"), &[&lead_name, &wr_name, &an_name]).await;
    let (lead, wr, an) = (&ids[0], &ids[1], &ids[2]);
    let (wr_release, an_release) = (release_file(&format!("wr{n}-release")), release_file(&format!("an{n}-release")));
    behave(&wr_name, &format!("WAIT:{}\nPart done WRRESULT{n}.", wr_release.display()));
    behave(&an_name, &format!("WAIT:{}\nRevenue is 42k ANRESULT{n}.", an_release.display()));
    older_task(&env, &channel, lead, wr).await;
    wait_for("the older task to run", || async { !prompts_of(&wr_name).is_empty() }).await;
    let own = delegation_to(&env, lead, wr).await.unwrap();

    behave(&lead_name, &format!("On it. @{wr_name}, once {an_name} has the numbers, write the summary. @{an_name} please crunch the numbers."));
    behave(&format!("{lead_name}.resume"), "The report is ready.");
    say_in(&env, &channel, &format!("@{lead_name} get me the report")).await;
    wait_for("both to be asked", || async { !prompts_of(&an_name).is_empty() && delegations_to(&env, lead, wr).await.len() == 2 }).await;
    let new = delegations_to(&env, lead, wr).await.into_iter().find(|d| d.id != own.id).unwrap();
    assert_eq!(not_sent(&env, &channel).await, [""; 0]);

    let awaited = delegation_to(&env, lead, an).await.unwrap();
    let (first, first_release, second_release) = if own_ends_first { (&own, &wr_release, &an_release) } else { (&awaited, &an_release, &wr_release) };
    std::fs::write(first_release, "").unwrap();
    wait_for("the first of them to end", || async { env.state.db.get_delegation(&first.id).await.unwrap().unwrap().status == "completed" }).await;
    // What would start it follows right after that end
    tokio::time::sleep(Duration::from_millis(1000)).await;
    assert_eq!(prompts_of(&wr_name).len(), 1, "{wr_name} waits for the other one too");
    let parked = env.state.db.get_delegation(&new.id).await.unwrap().unwrap();
    assert_eq!(parked.status, "queued");
    if !own_ends_first {
        // Saved, so a restart now loses neither the result nor what it still waits for
        assert!(parked.task.contains(&format!("ANRESULT{n}")), "it has the result: {}", parked.task);
        assert_eq!(parked.after_delegation_id.as_deref(), Some(own.id.as_str()));
        // The older task isn't part of this request, so it doesn't hold the numbers back from the lead,
        // which hears that the summary still comes
        wait_for("the lead to hear from the first", || async { resumes(&lead_name) == 1 }).await;
        let told = &resumed_with(&lead_name)[0];
        assert!(told.contains(&format!("Not started yet: {wr_name} has {an_name}'s result")) && told.contains("don't hand it on again"), "{told}");
    }

    std::fs::write(second_release, "").unwrap();
    let reports = if own_ends_first { 1 } else { 2 };
    wait_for("the lead to hear of the new task", || async { resumes(&lead_name) == reports }).await;
    settle(&env, &channel).await;
    let prompts = prompts_of(&wr_name);
    assert_eq!(prompts.len(), 2, "{wr_name} ran each task once");
    for (who, result) in [(&an_name, format!("ANRESULT{n}")), (&wr_name, format!("WRRESULT{n}"))] {
        assert!(prompts[1].contains(&format!("{who}'s result, which this task waited for")) && prompts[1].contains(&result), "with {who}'s result: {}", prompts[1]);
    }
    assert_eq!(env.state.db.get_delegation(&new.id).await.unwrap().unwrap().status, "completed");
    assert_eq!(resumes(&lead_name), reports, "how often the lead hears");
    let last = resumed_with(&lead_name).pop().unwrap();
    assert!(last.contains(&format!("### {wr_name}:")) && !last.contains("Not started yet"), "{last}");
}

/// It used to start right after its own older task, without An32's numbers.
#[tokio::test]
async fn one_on_an_older_task_waits_for_its_teammate_after_that_ended() {
    starts_after_both(32, true).await;
}

/// It used to wait for its own older task only, and never got An33's numbers.
#[tokio::test]
async fn one_on_an_older_task_keeps_its_teammates_result_until_that_ends() {
    starts_after_both(33, false).await;
}

// --- waiting-job-follows-the-newer-hand-off: what waits for an answer goes on with the teammate's newer task ---

/// Wr{n}'s task waits for An{n}'s, which completed with a question to the person still open.
struct Stuck {
    env: Env,
    n: u32,
    channel: String,
    lead: String,
    wr: String,
    an: String,
    /// An's completed task, its open question and Wr's task parked behind it.
    old: String,
    question: String,
    parked: String,
}

/// An asks the person `text` in the thread of its hand-off `id`.
async fn ask_in(env: &Env, an: &str, id: &str, text: &str) -> String {
    let thread_id = Some(env.state.db.get_delegation(id).await.unwrap().unwrap().thread_id);
    let place = kwnt::db::questions::QuestionPlace { kwant_id: an.to_string(), thread_id, ..Default::default() };
    env.state.db.create_question(&place, text, &[]).await.unwrap().id
}

async fn stuck(n: u32) -> Stuck {
    let s = stuck_with(n, false).await;
    s.settled().await;
    s
}

/// [`stuck`], with Wr{n} still on an older task of its own when `busy`, until its file "wr" exists.
async fn stuck_with(n: u32, busy: bool) -> Stuck {
    let env = setup().await;
    let (channel, ids) = team(&env, &format!("f4-newer-{n}"), &[&format!("Ld{n}"), &format!("Wr{n}"), &format!("An{n}"), &format!("Sc{n}")]).await;
    let (lead, wr, an) = (ids[0].clone(), ids[1].clone(), ids[2].clone());
    let release = release_file(&format!("an{n}-old"));
    behave(&format!("Ld{n}"), &format!("On it. @Wr{n}, once @An{n} has the numbers, write the summary. @An{n} please crunch the numbers."));
    behave(&format!("Ld{n}.resume"), "Thanks, noted.");
    behave(&format!("An{n}"), &format!("WAIT:{}\nRevenue is 42k OLDRESULT{n}.", release.display()));
    if busy {
        behave(&format!("Wr{n}"), &format!("WAIT:{}\nWritten WRRESULT{n}.", release_file(&format!("wr{n}")).display()));
        older_task(&env, &channel, &lead, &wr).await;
        wait_for("the older task to run", || async { !prompts_of(&format!("Wr{n}")).is_empty() }).await;
    } else {
        behave(&format!("Wr{n}"), &format!("Summary written WRRESULT{n}."));
    }
    say_in(&env, &channel, &format!("@Ld{n} get me the report")).await;
    wait_for("An's turn", || async { !prompts_of(&format!("An{n}")).is_empty() }).await;
    let old = delegation_to(&env, &lead, &an).await.unwrap().id;
    let question = ask_in(&env, &an, &old, "Does the first version look right?").await;
    std::fs::write(&release, "").unwrap();
    wait_for("the lead to hear from An", || async { resumes(&format!("Ld{n}")) == 1 }).await;
    wait_for("the lead's turn to end", || async { !env.state.turns.has_job(&channel) }).await;
    let parked = delegation_to(&env, &lead, &wr).await.unwrap();
    assert_eq!((parked.status.as_str(), parked.after_delegation_id.as_deref()), ("queued", Some(old.as_str())), "Wr waits for the answer");
    Stuck { env, n, channel, lead, wr, an, old, question, parked: parked.id }
}

impl Stuck {
    fn file(&self, what: &str) -> PathBuf {
        release_file(&format!("{what}{}", self.n))
    }

    fn an_replies(&self, reply: &str) {
        behave(&format!("An{}", self.n), reply);
    }

    /// The person asks the lead for something else, and it hands work on with `reply`.
    async fn lead_says(&self, reply: &str) {
        let n = self.n;
        behave(&format!("Ld{n}"), &format!("On it.\n{reply}"));
        say_in(&self.env, &self.channel, &format!("@Ld{n} go on with the second version")).await;
    }

    /// The lead gives An newer work; returns its hand-off.
    async fn newer(&self) -> String {
        self.lead_says(&format!("@An{} please use the second version.", self.n)).await;
        self.next_to(&self.an, 2).await
    }

    /// The newest hand-off to `to` once it has `count` of them.
    async fn next_to(&self, to: &str, count: usize) -> String {
        wait_for("the next hand-off", || async { delegations_to(&self.env, &self.lead, to).await.len() == count }).await;
        delegations_to(&self.env, &self.lead, to).await.into_iter().max_by_key(|d| d.created_at).unwrap().id
    }

    async fn row(&self, id: &str) -> kwnt::db::threads::Delegation {
        self.env.state.db.get_delegation(id).await.unwrap().unwrap()
    }

    async fn waits_for(&self, id: &str, after: &str) {
        wait_for("the task to wait for the newer one", || async { self.row(id).await.after_delegation_id.as_deref() == Some(after) }).await;
    }

    /// `id` waits for `after` right now; if not, says what it waits for instead.
    async fn is_behind(&self, id: &str, after: &str, what: &str) {
        let now = self.row(id).await.after_delegation_id;
        let instead = match &now {
            Some(other) => Some(self.row(other).await),
            None => None,
        };
        assert_eq!(now.as_deref(), Some(after), "{what}; it waits for {:?}", instead.map(|d| (d.title, d.status, d.task)));
    }

    async fn ended(&self, id: &str) -> kwnt::db::threads::Delegation {
        wait_for("the hand-off to end", || async { !self.row(id).await.is_open() }).await;
        self.row(id).await
    }

    async fn answer(&self, question: &str) {
        let (s, v) = call(&self.env.app, "POST", &format!("/api/questions/{question}/answer"), Some(json!({"text": "Yes, it does."}))).await;
        assert_eq!(s, StatusCode::OK, "{v}");
    }

    async fn said(&self, what: &str) {
        wait_for(what, || async { texts(&messages(&self.env, &self.channel).await).iter().any(|t| t.contains(what)) }).await;
    }

    async fn settled(&self) {
        settle(&self.env, &self.channel).await;
    }

    fn wr_prompts(&self) -> Vec<String> {
        prompts_of(&format!("Wr{}", self.n))
    }

    /// kwnt stops and starts again on the same data.
    async fn restart(&mut self) {
        self.env.state = boot(&self.env._tmp).await;
        self.env.app = create_router(self.env.state.clone());
        kwnt::server::delegation::interrupt_open(&self.env.state).await;
    }

    /// Wr ran once, with both of An's results, the older first.
    async fn ran_once_with_both(&self) {
        assert_eq!(self.ended(&self.parked).await.status, "completed");
        self.settled().await;
        let (n, prompts) = (self.n, self.wr_prompts());
        assert_eq!(prompts.len(), 1, "Wr ran once: {prompts:#?}");
        let (old, new) = (prompts[0].find(&format!("OLDRESULT{n}")), prompts[0].find(&format!("NEWRESULT{n}")));
        assert!(old.is_some() && old < new, "both results, the older first: {}", prompts[0]);
    }
}

/// The newer work settles it: the waiting task starts, and an answer given later doesn't start it again.
#[tokio::test]
async fn a_waiting_task_starts_when_its_teammates_newer_task_ends() {
    let s = stuck(51).await;
    s.an_replies("Revenue is 43k NEWRESULT51.");
    let newer = s.newer().await;
    s.ran_once_with_both().await;
    assert_eq!(s.row(&newer).await.status, "completed");
    assert_eq!(s.env.state.db.get_question(&s.question).await.unwrap().unwrap().status, "open", "the question isn't touched");

    s.an_replies("Then it stays at 42k LATERESULT51.");
    s.answer(&s.question).await;
    s.said("LATERESULT51").await;
    wait_for("the lead to hear of the late answer", || async { prompts_of("Ld51").iter().any(|p| p.contains("got the person's reply")) }).await;
    s.settled().await;
    assert_eq!(s.wr_prompts().len(), 1, "Wr isn't started again");
}

#[tokio::test]
async fn a_waiting_task_waits_for_the_answer_its_teammates_newer_task_asks_for() {
    let s = stuck(52).await;
    let release = s.file("an-new");
    s.an_replies(&format!("WAIT:{}\nRevenue is 43k NEWRESULT52.", release.display()));
    let newer = s.newer().await;
    s.waits_for(&s.parked, &newer).await;
    wait_for("An's newer turn", || async { prompts_of("An52").len() == 2 }).await;
    let question = ask_in(&s.env, &s.an, &newer, "And the second version?").await;
    std::fs::write(&release, "").unwrap();
    s.said("And the second version?").await;
    s.settled().await;
    assert!(s.wr_prompts().is_empty(), "Wr waits for the new answer");
    assert_eq!(s.row(&s.parked).await.after_delegation_id.as_deref(), Some(newer.as_str()));

    s.an_replies("Good, 43k it is NEWRESULT52.");
    s.answer(&question).await;
    s.ran_once_with_both().await;
}

#[tokio::test]
async fn a_waiting_task_ends_when_its_teammates_newer_task_fails() {
    let s = stuck(53).await;
    s.an_replies("FAIL");
    let newer = s.newer().await;
    assert_eq!(s.ended(&newer).await.status, "failed");
    let parked = s.ended(&s.parked).await;
    s.settled().await;
    assert_eq!(parked.status, "failed");
    assert_eq!(parked.error.as_deref(), Some("not started: it waited for An53's result, and An53's task was failed"));
    assert!(s.wr_prompts().is_empty());
}

#[tokio::test]
async fn a_waiting_task_is_stopped_with_its_teammates_newer_task() {
    let s = stuck(43).await;
    s.an_replies(&format!("WAIT:{}\nNever said.", s.file("an-new").display()));
    let newer = s.newer().await;
    s.waits_for(&s.parked, &newer).await;
    let (status, v) = call(&s.env.app, "POST", &format!("/api/delegations/{newer}/cancel"), None).await;
    assert!(status.is_success(), "{v}");
    let parked = s.ended(&s.parked).await;
    s.settled().await;
    assert_eq!((parked.status.as_str(), parked.error.as_deref()), ("cancelled", Some("not started: An43's task was stopped")));
    assert!(s.wr_prompts().is_empty());
}

/// The old question is answered while the newer work runs: that result comes in, and the waiting task
/// still starts once, when the newer work ends.
#[tokio::test]
async fn an_answer_during_the_newer_task_doesnt_start_the_waiting_one_twice() {
    let s = stuck(44).await;
    let release = s.file("an-new");
    let newer_reply = format!("WAIT:{}\nRevenue is 43k NEWRESULT44.", release.display());
    s.an_replies(&newer_reply);
    let newer = s.newer().await;
    s.waits_for(&s.parked, &newer).await;
    wait_for("An's newer turn", || async { prompts_of("An44").len() == 2 }).await;

    s.an_replies("Then it stays at 42k LATERESULT44.");
    s.answer(&s.question).await;
    s.said("LATERESULT44").await;
    let late = || prompts_of("Ld44").into_iter().find(|p| p.contains("got the person's reply"));
    wait_for("the lead to hear of the late answer", || async { late().is_some() }).await;
    let told = late().unwrap();
    assert!(told.contains("Not started yet: Wr44 has An44's result for") && told.contains("waits for An44's newer task too"), "the lead hears why Wr waits: {told}");
    assert!(s.wr_prompts().is_empty(), "Wr waits for the newer work");
    assert_eq!(s.row(&newer).await.status, "running");

    s.an_replies(&newer_reply);
    std::fs::write(&release, "").unwrap();
    s.ran_once_with_both().await;
}

/// Wr is still on an older task of its own when the newer work ends: its waiting task has that result
/// and starts after the older one. The lead's report on the newer work says so, though the waiting
/// task was handed on to wait for the first one.
#[tokio::test]
async fn the_newer_tasks_report_names_a_moved_task_that_still_waits() {
    let s = stuck_with(54, true).await;
    let own = delegations_to(&s.env, &s.lead, &s.wr).await.into_iter().find(|d| d.id != s.parked).unwrap();
    assert_eq!(own.status, "running", "Wr is on its older task");
    s.an_replies("Revenue is 43k NEWRESULT54.");
    let newer = s.newer().await;
    assert_eq!(s.ended(&newer).await.status, "completed");
    s.waits_for(&s.parked, &own.id).await;
    let task = s.row(&s.parked).await.task;
    assert!(task.contains("OLDRESULT54") && task.contains("NEWRESULT54"), "it has both results: {task}");

    wait_for("the lead to hear of the newer work", || async { resumes("Ld54") == 2 }).await;
    let told = resumed_with("Ld54").pop().unwrap();
    assert!(told.contains("NEWRESULT54"), "{told}");
    assert!(
        told.contains("Not started yet: Wr54 has An54's result for") && told.contains("first finishes an earlier task of its own"),
        "the lead hears that the summary still comes: {told}"
    );

    std::fs::write(s.file("wr"), "").unwrap();
    assert_eq!(s.ended(&s.parked).await.status, "completed");
    wait_for("the lead to hear from Wr", || async { resumes("Ld54") == 3 }).await;
    s.settled().await;
    let prompts = s.wr_prompts();
    assert_eq!(prompts.len(), 2, "Wr ran each task once");
    let (old, new) = (prompts[1].find("OLDRESULT54"), prompts[1].find("NEWRESULT54"));
    assert!(old.is_some() && old < new, "both results, the older first: {}", prompts[1]);
}

/// The answer comes between reading what the waiting task needs and moving it: the answer starts it,
/// and the newer work goes out without it.
#[tokio::test]
async fn an_answer_just_before_the_move_starts_the_waiting_task_once() {
    let s = stuck(45).await;
    s.an_replies("Then it stays at 42k LATERESULT45.");
    let (reached, go) = kwnt::server::delegation::pause_release(&s.parked);
    let newer = s.newer().await;
    tokio::time::timeout(Duration::from_secs(30), reached.notified()).await.expect("the waiting task is about to be moved");
    s.answer(&s.question).await;
    assert_eq!(s.ended(&s.parked).await.status, "completed");
    go.notify_one();
    assert_eq!(s.ended(&newer).await.status, "completed");
    s.settled().await;
    let prompts = s.wr_prompts();
    assert_eq!(prompts.len(), 1, "Wr ran once");
    assert!(prompts[0].contains("LATERESULT45"), "with what the answer brought: {}", prompts[0]);
}

/// Newer work that waits for the parked task itself, directly or only later through an older task of
/// its own bot, doesn't get it behind itself: they would wait for each other for good.
#[tokio::test]
async fn a_waiting_task_never_waits_for_work_that_waits_for_it() {
    let s = stuck(46).await;
    s.an_replies("Fine.");
    // Without an @, Wr isn't handed anything new: what An waits for is Wr's parked task itself
    s.lead_says("@An46, once Wr46 has the summary, check it.").await;
    let check = s.next_to(&s.an, 2).await;
    s.settled().await;
    s.is_behind(&check, &s.parked, "An's new task waits for Wr's parked one").await;
    s.is_behind(&s.parked, &s.old, "Wr's task stays where it was").await;

    let release = s.file("sc");
    behave("Sc46", &format!("WAIT:{}\nMarket scanned.", release.display()));
    s.lead_says("@Sc46 please scan the market. @An46, once @Sc46 has the scan, list the sources.").await;
    let sources = s.next_to(&s.an, 3).await;
    wait_for("Sc's turn", || async { !prompts_of("Sc46").is_empty() }).await;
    s.is_behind(&s.parked, &s.old, "Wr's task stays where it was").await;
    std::fs::write(&release, "").unwrap();
    s.waits_for(&sources, &check).await;

    s.answer(&s.question).await;
    for id in [&s.parked, &check, &sources] {
        assert_eq!(s.ended(id).await.status, "completed");
    }
    s.settled().await;
    assert_eq!((s.wr_prompts().len(), prompts_of("An46").len()), (1, 4), "each ran once, and An took the answer");
}

/// The same one step further: "once @Wr50 has…" hands Wr a second task, which waits behind its parked
/// one, and An's newer work waits for that second task.
#[tokio::test]
async fn a_waiting_task_never_waits_for_work_that_waits_for_its_second_try() {
    let s = stuck(50).await;
    s.an_replies("Fine.");
    s.lead_says("@An50, once @Wr50 has the summary, check it.").await;
    let check = s.next_to(&s.an, 2).await;
    let again = s.next_to(&s.wr, 2).await;
    s.settled().await;
    s.is_behind(&check, &again, "An's new task waits for Wr's second one").await;
    s.is_behind(&again, &s.parked, "Wr's second task waits for its first").await;
    s.is_behind(&s.parked, &s.old, "Wr's first task stays where it was").await;

    s.answer(&s.question).await;
    for id in [&s.parked, &again, &check] {
        assert_eq!(s.ended(id).await.status, "completed");
    }
    s.settled().await;
    assert_eq!((s.wr_prompts().len(), prompts_of("An50").len()), (2, 3), "each ran once, and An took the answer");
}

/// Handing the work to Wr again doesn't help while its first task waits: the second waits behind it.
/// Newer work for An lets both go on, in order.
#[tokio::test]
async fn a_second_try_waits_behind_the_waiting_task_and_goes_on_with_it() {
    let s = stuck(47).await;
    s.lead_says("@Wr47 please try the summary again.").await;
    let again = s.next_to(&s.wr, 2).await;
    s.settled().await;
    let row = s.row(&again).await;
    assert_eq!((row.status.as_str(), row.after_delegation_id.as_deref()), ("queued", Some(s.parked.as_str())), "the second try waits too");
    assert!(s.wr_prompts().is_empty(), "neither runs");

    s.an_replies("Revenue is 43k NEWRESULT47.");
    s.newer().await;
    assert_eq!(s.ended(&s.parked).await.status, "completed");
    assert_eq!(s.ended(&again).await.status, "completed");
    s.settled().await;
    let prompts = s.wr_prompts();
    assert_eq!(prompts.len(), 2, "each ran once");
    assert!(prompts[0].contains("NEWRESULT47") && prompts[1].contains("try the summary again"), "in order: {prompts:?}");
}

/// A restart while the newer work runs: that is tried again, and the waiting task goes on after it.
#[tokio::test]
async fn a_waiting_task_goes_on_with_the_newer_one_after_a_restart() {
    let mut s = stuck(48).await;
    s.an_replies(&format!("WAIT:{}\nCut short.", s.file("never").display()));
    let newer = s.newer().await;
    s.waits_for(&s.parked, &newer).await;
    wait_for("An's newer turn", || async { prompts_of("An48").len() == 2 }).await;

    s.an_replies("Revenue is 43k NEWRESULT48.");
    s.restart().await;
    s.ran_once_with_both().await;
    assert_eq!(s.row(&newer).await.status, "completed");
}

/// The move can't be saved, and kwnt restarts before it could be: the newer work still goes out, and
/// the waiting task waits for the answer as before.
#[tokio::test]
async fn a_waiting_task_stays_where_it_was_when_it_cant_be_moved() {
    let mut s = stuck(49).await;
    let before = s.row(&s.parked).await;
    on_db(
        &s.env,
        "CREATE TRIGGER no_move BEFORE UPDATE OF after_delegation_id ON delegations WHEN NEW.after_delegation_id IS NOT NULL \
         BEGIN SELECT RAISE(ABORT, 'disk trouble'); END",
    )
    .await;
    s.an_replies("Revenue is 43k NEWRESULT49.");
    let newer = s.newer().await;
    assert_eq!(s.ended(&newer).await.status, "completed", "the newer work goes out");
    s.settled().await;
    assert_eq!(s.row(&s.parked).await, before, "nothing of it changed");

    s.restart().await;
    s.settled().await;
    assert_eq!(s.row(&s.parked).await, before, "nor after a restart");
    on_db(&s.env, "DROP TRIGGER no_move").await;
    s.an_replies("Then it stays at 42k LATERESULT49.");
    s.answer(&s.question).await;
    assert_eq!(s.ended(&s.parked).await.status, "completed");
    s.settled().await;
    let prompts = s.wr_prompts();
    assert_eq!(prompts.len(), 1, "Wr ran once");
    assert!(prompts[0].contains("LATERESULT49"), "with what the answer brought: {}", prompts[0]);
}

// --- continue-loose-ends: one press wins, and a restart loses nothing ---

/// kwnt stopped and started again.
async fn restart(env: &mut Env) {
    env.state = boot(&env._tmp).await;
    env.app = create_router(env.state.clone());
    kwnt::server::delegation::interrupt_open(&env.state).await;
}

/// `kwnt serve` on what `env` holds, stopped where its scheduler takes up what the last run left
/// open: the page is up by then. `then` gets kwnt's address, and lets the scheduler go on.
async fn served<F, Fut>(env: &Env, then: F)
where
    F: FnOnce(String, std::sync::Arc<tokio::sync::Notify>) -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    let free = || std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let config = Config { host: "127.0.0.1".into(), port: free(), pocket_port: Some(free()), laya_managed: false, ..env.state.config.clone() };
    let url = format!("http://127.0.0.1:{}", config.port);
    let (reached, go) = kwnt::server::delegation::pause_release(&format!("startup:{}", config.data_dir.display()));
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let kwnt = kwnt::serve::run(config, async move {
        let _ = stopped.await;
    });
    let test = async {
        tokio::time::timeout(Duration::from_secs(30), reached.notified()).await.expect("the scheduler starts");
        wait_for("kwnt to answer", || async { reqwest::get(format!("{url}/api/health")).await.is_ok() }).await;
        then(url.clone(), go).await;
        let _ = stop.send(());
    };
    let (served, ()) = tokio::join!(kwnt, test);
    served.unwrap();
}

/// A task as [`left_open`](kwnt::db::Database::left_open_delegations) by a kwnt that stopped.
async fn cut_short(env: &Env, lead: &str, to: &str, title: &str) -> String {
    let task = kwnt::db::threads::NewDelegation {
        lead_kwant_id: lead.into(),
        specialist_kwant_id: to.into(),
        origin_channel_id: None,
        origin_kwant_id: Some(lead.into()),
        origin_thread_id: None,
        team_id: None,
        task: title.into(),
        title: title.into(),
        continue_lead: false,
        depth: 1,
        follow_up_at: None,
    };
    env.state.db.create_delegation(&task).await.unwrap().1.id
}

/// Work handed on while kwnt still starts isn't taken for work the last run left open: it runs once.
/// It used to be started a second time, told that a restart had cut it short. What the last run did
/// leave is tried again.
#[tokio::test]
async fn work_handed_on_while_kwnt_starts_runs_once() {
    let env = setup().await;
    let (lead, wr, an) = (add_bot(&env, "Ld83").await, add_bot(&env, "Wr83").await, add_bot(&env, "An83").await);
    let left = cut_short(&env, &lead, &an, "Crunch the numbers").await;
    let release = release_file("wr83");
    behave("Wr83", &format!("WAIT:{}\nSummary written.", release.display()));
    let ended = |id: String| {
        let db = env.state.db.clone();
        move || {
            let (db, id) = (db.clone(), id.clone());
            async move { !db.get_delegation(&id).await.unwrap().unwrap().is_open() }
        }
    };
    served(&env, |url, go| async move {
        let work = json!({"lead_kwant_id": lead, "specialist_kwant_id": wr, "kwant_id": lead, "task": "Write the summary", "continue_lead": false});
        let sent = reqwest::Client::new().post(format!("{url}/api/delegations")).json(&work).send().await.unwrap();
        assert_eq!(sent.status().as_u16(), 202);
        let new: Value = sent.json().await.unwrap();
        wait_for("Wr83's turn", || async { !prompts_of("Wr83").is_empty() }).await;
        go.notify_one();
        // Tried again once the scheduler has looked at every open one
        wait_for("the task left open to end", ended(left)).await;
        std::fs::write(&release, "").unwrap();
        wait_for("the new task to end", ended(new["id"].as_str().unwrap().into())).await;
        tokio::time::sleep(Duration::from_millis(500)).await;
    })
    .await;
    let (wr, an) = (prompts_of("Wr83"), prompts_of("An83"));
    assert_eq!(wr.len(), 1, "the new work ran once: {wr:#?}");
    assert!(an.len() == 1 && an[0].contains(kwnt::server::delegation::RESTARTED_NOTE), "what was left open ran again: {an:#?}");
}

/// The person stops a task the last run left open before kwnt has started it again: it stays stopped.
#[tokio::test]
async fn work_left_open_and_stopped_while_kwnt_starts_stays_stopped() {
    let env = setup().await;
    let (lead, wr, an) = (add_bot(&env, "Ld84").await, add_bot(&env, "Wr84").await, add_bot(&env, "An84").await);
    let (stopped, left) = (cut_short(&env, &lead, &wr, "Write the summary").await, cut_short(&env, &lead, &an, "Crunch the numbers").await);
    let db = env.state.db.clone();
    let (id, db_then) = (stopped.clone(), db.clone());
    served(&env, |url, go| async move {
        let sent = reqwest::Client::new().post(format!("{url}/api/delegations/{id}/cancel")).send().await.unwrap();
        assert_eq!(sent.status().as_u16(), 200);
        go.notify_one();
        wait_for("the other task to end", || async { !db_then.get_delegation(&left).await.unwrap().unwrap().is_open() }).await;
        tokio::time::sleep(Duration::from_millis(500)).await;
    })
    .await;
    assert_eq!(db.get_delegation(&stopped).await.unwrap().unwrap().status, "cancelled");
    assert_eq!((prompts_of("Wr84").len(), prompts_of("An84").len()), (0, 1), "only the other one ran again");
}

/// Two presses at the same moment: the database is busy until both have read the notice. One
/// carries the work on, the other is told so and changes nothing. Both used to be told yes.
#[tokio::test]
async fn of_two_continues_at_the_same_moment_one_wins() {
    let env = setup().await;
    let names = ["Ld34", "Wr34", "An34", "Fi34"];
    let (channel, ids) = team(&env, "f4-two-presses", &names).await;
    let (lead, wr, an) = (&ids[0], &ids[1], &ids[2]);
    let reply = "On it. @An34 please crunch the numbers. @Wr34, once An34 has the numbers, write the summary.";
    let notice = paused(&env, &channel, (&names, &ids), reply, 0, &["An34", "Wr34"]).await;
    settle(&env, &channel).await;

    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", env._tmp.path().join("data/kwnt.db").display())).await.unwrap();
    let mut busy = pool.acquire().await.unwrap();
    sqlx::query("BEGIN IMMEDIATE").execute(&mut *busy).await.unwrap();
    let free = async {
        tokio::time::sleep(Duration::from_millis(700)).await;
        sqlx::query("COMMIT").execute(&mut *busy).await.unwrap();
    };
    let (one, two, ()) = tokio::join!(press_continue(&env, &notice), press_continue(&env, &notice), free);
    let mut answers = [one, two];
    answers.sort();
    assert_eq!(answers, [StatusCode::OK, StatusCode::CONFLICT]);
    wait_for("the lead's resume", || async { resumes("Ld34") == 1 }).await;
    settle(&env, &channel).await;
    assert_eq!((delegations_to(&env, lead, an).await.len(), delegations_to(&env, lead, wr).await.len()), (1, 1), "one task each");
    assert_eq!((prompts_of("An34").len(), prompts_of("Wr34").len()), (1, 1), "each ran once");
    assert_eq!(not_sent(&env, &channel).await, [""; 0], "and the chat has nothing to explain");
}

/// The button and a typed "continue" at the same moment. The slower one is held right before it is
/// saved, until the other one was told yes.
async fn a_button_and_a_typed_continue(n: u32, typed_is_slower: bool) {
    let env = setup().await;
    let [lead_name, wr_name, fill] = ["Ld", "Wr", "Fi"].map(|who| format!("{who}{n}"));
    let names = [lead_name.as_str(), &wr_name, &fill];
    let (channel, ids) = team(&env, &format!("f4-typed-{n}"), &names).await;
    let notice = paused(&env, &channel, (&names, &ids), &format!("On it. @{wr_name} please write the summary."), 0, &[&wr_name]).await;
    settle(&env, &channel).await;

    let button = |app: Router| {
        let uri = format!("/api/chains/{notice}/continue");
        async move { call(&app, "POST", &uri, None).await }
    };
    let typed = |app: Router| {
        let said = json!({"channel_id": channel, "prompt": "continue", "sender_id": "user"});
        async move { call(&app, "POST", "/api/chat/send", Some(said)).await }
    };
    let (held, go) = kwnt::server::delegation::pause_release(&notice);
    let slower = if typed_is_slower { tokio::spawn(typed(env.app.clone())) } else { tokio::spawn(button(env.app.clone())) };
    tokio::time::timeout(Duration::from_secs(15), held.notified()).await.expect("the slower one is held before it is saved");
    let (s, v) = if typed_is_slower { button(env.app.clone()).await } else { typed(env.app.clone()).await };
    assert_eq!((s, &v["status"]), (StatusCode::OK, &json!("continued")), "{v}");
    go.notify_one();
    let (s, v) = slower.await.unwrap();
    if typed_is_slower {
        // What it asks for is under way, so it isn't a new request for the lead
        assert_eq!((s, &v["status"], &v["notice_id"]), (StatusCode::OK, &json!("continued"), &json!(notice)), "{v}");
    } else {
        assert_eq!(s, StatusCode::CONFLICT, "{v}");
    }
    wait_for("the lead's resume", || async { resumes(&lead_name) == 1 }).await;
    settle(&env, &channel).await;
    assert_eq!(delegations_to(&env, &ids[0], &ids[1]).await.len(), 1, "one task");
    assert_eq!(prompts_of(&wr_name).len(), 1, "it ran once");
    assert_eq!(prompts_of(&lead_name).len(), 2, "the lead's reply and its one report");
    assert_eq!(not_sent(&env, &channel).await, [""; 0]);
}

#[tokio::test]
async fn a_button_wins_over_a_typed_continue_at_the_same_moment() {
    a_button_and_a_typed_continue(35, true).await;
}

#[tokio::test]
async fn a_typed_continue_wins_over_a_button_at_the_same_moment() {
    a_button_and_a_typed_continue(36, false).await;
}

/// kwnt stops right after it saved that the person said "continue", before any task exists. After
/// the start Continue works again; it used to say "already continued", and the work was lost.
#[tokio::test]
async fn a_continue_cut_short_before_its_tasks_can_be_pressed_again() {
    let mut env = setup().await;
    let names = ["Ld37", "Wr37", "An37", "Fi37"];
    let (channel, ids) = team(&env, "f4-cut-short", &names).await;
    let (lead, wr, an) = (&ids[0], &ids[1], &ids[2]);
    behave("An37", "Revenue is 42k ANRESULT37.");
    behave("Wr37", "Summary written.");
    let reply = "On it. @An37 please crunch the numbers. @Wr37, once An37 has the numbers, write the summary.";
    let notice = paused(&env, &channel, (&names, &ids), reply, 0, &["An37", "Wr37"]).await;
    settle(&env, &channel).await;

    // A kwnt of its own that is gone, with all it was doing, as soon as it answered
    std::thread::scope(|s| {
        s.spawn(|| {
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            rt.block_on(async {
                let app = create_router(boot(&env._tmp).await);
                let (s, v) = call(&app, "POST", "/api/chat/send", Some(json!({"channel_id": channel, "prompt": "continue", "sender_id": "user"}))).await;
                assert_eq!((s, &v["status"]), (StatusCode::OK, &json!("continued")), "{v}");
            });
        });
    });
    for id in [wr, an] {
        assert!(delegation_to(&env, lead, id).await.is_none(), "it stopped before the tasks were saved");
    }

    restart(&mut env).await;
    assert_eq!(press_continue(&env, &notice).await, StatusCode::OK, "Continue works again");
    wait_for("the lead's resume", || async { resumes("Ld37") == 1 }).await;
    settle(&env, &channel).await;
    assert_eq!((delegations_to(&env, lead, an).await.len(), delegations_to(&env, lead, wr).await.len()), (1, 1), "one task each");
    assert_eq!((prompts_of("An37").len(), prompts_of("Wr37").len()), (1, 1), "each ran once");
    assert!(prompts_of("Wr37")[0].contains("ANRESULT37"), "Wr37 has An37's result");
    assert_eq!(press_continue(&env, &notice).await, StatusCode::CONFLICT, "once it is done, it is done");
}

/// kwnt stopped with one of two tasks saved. Continue after the start sends only the other one,
/// which gets the result of the first.
#[tokio::test]
async fn a_continue_cut_short_between_its_tasks_sends_only_the_missing_one() {
    let mut env = setup().await;
    let names = ["Ld38", "Wr38", "An38", "Fi38"];
    let (channel, ids) = team(&env, "f4-cut-between", &names).await;
    let (lead, wr, an) = (&ids[0], &ids[1], &ids[2]);
    behave("An38", "Revenue is 42k ANRESULT38.");
    behave("Wr38", "Summary written.");
    let reply = "On it. @An38 please crunch the numbers. @Wr38, once An38 has the numbers, write the summary.";
    let notice = paused(&env, &channel, (&names, &ids), reply, 0, &["An38", "Wr38"]).await;
    settle(&env, &channel).await;

    // Wr38's task can't be saved, so the notice isn't done yet, as after a stop in between
    on_db(&env, &format!("CREATE TRIGGER refuse BEFORE INSERT ON delegations WHEN NEW.specialist_kwant_id = '{wr}' BEGIN SELECT RAISE(ABORT, 'not now'); END")).await;
    assert_eq!(press_continue(&env, &notice).await, StatusCode::INTERNAL_SERVER_ERROR);
    wait_for("the lead to hear from An38", || async { resumes("Ld38") == 1 }).await;
    settle(&env, &channel).await;
    let before = not_sent(&env, &channel).await;
    assert_eq!(before, ["Not sent to Wr38: database error"]);
    on_db(&env, "DROP TRIGGER refuse").await;

    restart(&mut env).await;
    assert_eq!(press_continue(&env, &notice).await, StatusCode::OK);
    wait_for("Wr38 to be handed the work or refused", || async {
        delegation_to(&env, lead, wr).await.is_some() || not_sent(&env, &channel).await.len() > 1
    })
    .await;
    assert_eq!(not_sent(&env, &channel).await, before, "nobody is refused");
    wait_for("the lead to hear from Wr38", || async { resumes("Ld38") == 2 }).await;
    settle(&env, &channel).await;
    assert_eq!((delegations_to(&env, lead, an).await.len(), delegations_to(&env, lead, wr).await.len()), (1, 1), "one task each");
    let prompts = prompts_of("Wr38");
    assert_eq!((prompts_of("An38").len(), prompts.len()), (1, 1), "each ran once");
    assert!(prompts[0].contains("An38's result, which this task waited for") && prompts[0].contains("ANRESULT38"), "with An38's result: {}", prompts[0]);
}

/// Wr and Sc wait for An, who works, when kwnt stops: An's task ended as `failed` right before, or
/// the start cuts it short for the second time. They don't start, and the lead hears of all three
/// in one turn.
async fn the_lead_hears_who_gave_up_after_a_restart(n: u32, failed_before: bool) {
    let mut env = setup().await;
    let [lead_name, wr_name, an_name, sc_name] = ["Ld", "Wr", "An", "Sc"].map(|who| format!("{who}{n}"));
    let (channel, ids) = team(&env, &format!("f4-gave-up-{n}"), &[&lead_name, &wr_name, &an_name, &sc_name]).await;
    let (lead, wr, an, sc) = (&ids[0], &ids[1], &ids[2], &ids[3]);
    behave(&an_name, &format!("WAIT:{}\nToo late.", release_file(&format!("an{n}-never")).display()));
    behave(
        &lead_name,
        &format!("On it. @{an_name} please crunch the numbers. @{wr_name}, once {an_name} has the numbers, write the summary. @{sc_name}, once {an_name} has the numbers, check the market."),
    );
    behave(&format!("{lead_name}.resume"), "The numbers didn't come.");
    say_in(&env, &channel, &format!("@{lead_name} get me the report")).await;
    let parked = |d: Option<kwnt::db::threads::Delegation>| d.is_some_and(|d| d.after_delegation_id.is_some());
    wait_for("An to work and the others to wait", || async {
        !prompts_of(&an_name).is_empty() && parked(delegation_to(&env, lead, wr).await) && parked(delegation_to(&env, lead, sc).await)
    })
    .await;
    wait_for("the lead's turn to end", || async { !env.state.turns.has_job(&channel) }).await;
    let awaited = delegation_to(&env, lead, an).await.unwrap();
    if failed_before {
        assert!(env.state.db.finish_delegation(&awaited.id, "failed", Some("boom"), None).await.unwrap());
    } else {
        on_db(&env, &format!("UPDATE delegations SET retries = 1 WHERE id = '{}'", awaited.id)).await;
    }

    restart(&mut env).await;
    wait_for("the lead to hear of them", || async { resumes(&lead_name) > 0 }).await;
    settle(&env, &channel).await;
    let told = resumed_with(&lead_name);
    assert_eq!(told.len(), 1, "in one turn");
    for (name, id) in [(&wr_name, wr), (&sc_name, sc)] {
        assert_eq!(delegation_to(&env, lead, id).await.unwrap().status, "failed", "{name}");
        assert!(prompts_of(name).is_empty(), "{name} never ran");
        assert!(told[0].contains(&format!("### {name}:")), "the lead hears of {name}: {}", told[0]);
    }
}

/// The lead used to hear nothing.
#[tokio::test]
async fn the_lead_hears_of_those_whose_teammate_failed_before_a_restart() {
    the_lead_hears_who_gave_up_after_a_restart(39, true).await;
}

#[tokio::test]
async fn the_lead_hears_once_of_those_whose_teammate_the_restart_cut_short() {
    the_lead_hears_who_gave_up_after_a_restart(40, false).await;
}

/// The person stops An41 during the pause: Wr41, who waits for it, ends as stopped too, and the lead
/// is told not to restart it.
#[tokio::test]
async fn a_continue_doesnt_start_who_waits_for_one_stopped_during_the_pause() {
    let env = setup().await;
    let names = ["Ld41", "Wr41", "An41", "Sc41", "Fi41"];
    let (channel, ids) = team(&env, "f4-paused-stopped", &names).await;
    let (lead, wr, an, sc) = (&ids[0], &ids[1], &ids[2], &ids[3]);
    behave("An41", &format!("WAIT:{}\nToo late.", release_file("an41-never").display()));
    behave("Sc41", "Market scanned.");
    let reply = "On it. @An41 please crunch the numbers. @Wr41, once An41 has the numbers, write the summary. @Sc41 please scan the market.";
    let notice = paused(&env, &channel, (&names, &ids), reply, 1, &["Sc41", "Wr41"]).await;
    wait_for("An41's task to run", || async { !prompts_of("An41").is_empty() }).await;
    let stopped = delegation_to(&env, lead, an).await.unwrap();
    assert!(kwnt::server::delegation::cancel(&env.state, &stopped.id).await.is_some());
    settle(&env, &channel).await;

    assert_eq!(press_continue(&env, &notice).await, StatusCode::OK);
    handed_or_refused(&env, &channel, lead, wr).await;
    assert_eq!(not_sent(&env, &channel).await, [""; 0]);
    let heard = || resumed_with("Ld41").into_iter().find(|p| p.contains("### Wr41:"));
    wait_for("the lead to hear of Wr41", || async { heard().is_some() }).await;
    settle(&env, &channel).await;
    let d = delegation_to(&env, lead, wr).await.unwrap();
    assert_eq!(d.status, "cancelled");
    assert!(d.error.as_deref().is_some_and(|e| e.contains("An41's task was stopped")), "{:?}", d.error);
    assert!(prompts_of("Wr41").is_empty(), "Wr41 never ran");
    assert_eq!(delegation_to(&env, lead, sc).await.unwrap().status, "completed", "Sc41 waits for nobody");
    let told = heard().unwrap();
    let about = told.split("### Wr41:").nth(1).unwrap().split("### ").next().unwrap();
    assert!(about.contains("Don't restart it"), "{told}");
}

/// Wr42 has the result of An42's first task and still finishes an older one of its own. An42's
/// report on something else doesn't say so; it used to, as Wr42's task has a result of An42's.
#[tokio::test]
async fn a_report_names_only_those_who_waited_for_that_task() {
    let env = setup().await;
    let (channel, ids) = team(&env, "f4-other-report", &["Ld42", "Wr42", "An42"]).await;
    let (lead, wr, an) = (&ids[0], &ids[1], &ids[2]);
    let release = release_file("wr42-release");
    behave("Wr42", &format!("WAIT:{}\nPart done.", release.display()));
    behave("An42", "Revenue is 42k ANRESULT42.");
    older_task(&env, &channel, lead, wr).await;
    wait_for("the older task to run", || async { !prompts_of("Wr42").is_empty() }).await;
    behave("Ld42", "On it. @Wr42, once An42 has the numbers, write the summary. @An42 please crunch the numbers.");
    behave("Ld42.resume", "The report is ready.");
    say_in(&env, &channel, "@Ld42 get me the report").await;
    wait_for("the lead to hear from An42", || async { resumes("Ld42") == 1 }).await;
    let waits = "Not started yet: Wr42 has An42's result";
    assert!(resumed_with("Ld42")[0].contains(waits), "{}", resumed_with("Ld42")[0]);

    behave("An42", "Twelve chairs CHAIRS42.");
    let task = json!({"lead_kwant_id": lead, "specialist_kwant_id": an, "task": "Count the chairs.", "channel_id": channel, "continue_lead": true});
    let (s, v) = call(&env.app, "POST", "/api/delegations", Some(task)).await;
    assert!(s.is_success(), "{s} {v}");
    wait_for("the lead to hear of the chairs", || async { resumes("Ld42") == 2 }).await;
    let told = &resumed_with("Ld42")[1];
    assert!(told.contains("CHAIRS42") && !told.contains(waits), "{told}");

    std::fs::write(&release, "").unwrap();
    wait_for("the lead to hear from Wr42", || async { resumes("Ld42") == 3 }).await;
    settle(&env, &channel).await;
    let prompts = prompts_of("Wr42");
    assert_eq!(prompts.len(), 2, "Wr42 ran each task once");
    assert!(prompts[1].contains("ANRESULT42") && !prompts[1].contains("CHAIRS42"), "{}", prompts[1]);
}

// --- lead-hears-who-wasnt-sent: nothing in a lead's reply to the person could be handed on ---

/// A team Ld`n` (the lead) and An`n`, whose lead gets `turns` keep-going turns per message, and Zed`n`,
/// a bot of the same space that isn't in it: what the lead asks of Zed isn't sent. Returns the chat
/// and the ids of the lead and An.
async fn without_zed(n: u32, turns: &str) -> (Env, String, [String; 2]) {
    let env = setup().await;
    env.state.db.set_setting("keep_going_turns", turns).await.unwrap();
    let (channel, ids) = team(&env, &format!("unsent-{n}"), &[&format!("Ld{n}"), &format!("An{n}")]).await;
    add_bot(&env, &format!("Zed{n}")).await;
    (env, channel, [ids[0].clone(), ids[1].clone()])
}

fn zed_is_on_it(n: u32) -> String {
    format!("Zed{n} is on it. @Zed{n} please check the numbers.")
}

/// The prompts of lead `name`'s turns that tell it who wasn't sent.
fn told(name: &str) -> Vec<String> {
    prompts_of(name).into_iter().filter(|p| p.contains("[kwnt: Not sent to ")).collect()
}

/// Waits until the chat has `n` lines that say who wasn't sent something.
async fn refusals_reach(env: &Env, channel: &str, n: i64) {
    wait_for("the line about who wasn't sent", || async { lines_starting(env, channel, "Not sent to").await >= n }).await;
}

/// Lead Ld`n` works on the person's message until the returned file exists, then says `reply`.
async fn lead_at_work(env: &Env, channel: &str, n: u32, reply: &str) -> PathBuf {
    let (lead, release) = (format!("Ld{n}"), release_file(&format!("ld{n}-release")));
    behave(&lead, &format!("WAIT:{}\n{reply}", release.display()));
    say_in(env, channel, &format!("@{lead} are the numbers right?")).await;
    wait_for("the lead's turn", || async { !prompts_of(&lead).is_empty() }).await;
    release
}

/// "Zed is on it", and Zed isn't in this chat: the lead gets one more turn at once, told who wasn't
/// sent and why, with the person's words.
#[tokio::test]
async fn a_lead_hears_at_once_who_wasnt_sent_and_why() {
    let (env, channel, _) = without_zed(70, "2").await;
    behave("Ld70", &zed_is_on_it(70));
    behave("Ld70.unsent", "I checked the numbers myself: they add up.");
    say_in(&env, &channel, "@Ld70 are the numbers right?").await;
    wait_for("the lead to be told", || async { !told("Ld70").is_empty() }).await;
    settle(&env, &channel).await;
    let told = told("Ld70");
    assert_eq!((told.len(), prompts_of("Ld70").len()), (1, 2), "exactly one more turn");
    let at = told[0].find("[kwnt: Not sent to Zed70: not in this chat. ").expect("the line's own words");
    assert!(told[0][at..].contains("> @Ld70 are the numbers right?"), "with what the person asked: {}", &told[0][at..]);
    let msgs = messages(&env, &channel).await;
    assert_eq!(not_sent(&env, &channel).await, ["Not sent to Zed70: not in this chat"], "the line is as before, once");
    let last = msgs.last().unwrap();
    assert_eq!(last.text, "I checked the numbers myself: they add up.");
    assert_eq!(meta(last)["keep_going"], 1, "it is one of the message's keep-going turns");
}

/// The lead says it again: the line under it is enough, there is no third turn.
#[tokio::test]
async fn a_lead_refused_twice_gets_no_third_turn() {
    let (env, channel, _) = without_zed(71, "2").await;
    behave("Ld71", &zed_is_on_it(71));
    say_in(&env, &channel, "@Ld71 are the numbers right?").await;
    refusals_reach(&env, &channel, 2).await;
    settle(&env, &channel).await;
    assert_eq!((told("Ld71").len(), prompts_of("Ld71").len()), (1, 2));
    assert_eq!(not_sent(&env, &channel).await.len(), 2);

    // The person's next message has a turn like that of its own
    say_in(&env, &channel, "@Ld71 and now?").await;
    refusals_reach(&env, &channel, 4).await;
    settle(&env, &channel).await;
    assert_eq!((told("Ld71").len(), prompts_of("Ld71").len()), (2, 4));
}

/// "database error": the lead is told although its hand-offs can't be read. It asks again once they
/// can, An gets the task, and the turn has used up the message's one keep-going turn: when the lead
/// stops short of the job after An's result, the person is asked right away.
#[tokio::test]
async fn a_lead_told_of_a_database_error_can_ask_again_and_that_was_its_keep_going_turn() {
    let (env, channel, [lead, an]) = without_zed(72, "1").await;
    done_in_the_first(&env, &channel, &lead, &an).await;
    garble(&env, &lead, &an).await;
    let release = release_file("ld72-unsent");
    behave("Ld72", "An72 is on it. @An72 please check the numbers.");
    behave("Ld72.unsent", &format!("WAIT:{}\nAsking again. @An72 please check the numbers now.", release.display()));
    behave("Ld72.resume", "An72 has looked at them.");
    say_in(&env, &channel, "@Ld72 are the numbers right?").await;
    wait_for("the lead to be told", || async { !told("Ld72").is_empty() }).await;
    assert!(told("Ld72")[0].contains("[kwnt: Not sent to An72: database error. "), "{}", told("Ld72")[0]);

    on_db(&env, MEND).await;
    std::fs::write(&release, "").unwrap();
    wait_for("the lead's resume", || async { lead_resumed("Ld72") }).await;
    wait_for("the card", || async { messages(&env, &channel).await.iter().any(|m| meta(m).get("keep_going_card").is_some()) }).await;
    settle(&env, &channel).await;
    let ds = delegations_to(&env, &lead, &an).await;
    assert_eq!(ds.iter().map(|d| d.status.as_str()).collect::<Vec<_>>(), ["completed", "completed"], "the second one is the new task");
    assert_eq!(told("Ld72").len(), 1);
    assert_eq!(prompts_of("Ld72").iter().filter(|p| p.contains("isn't marked done")).count(), 0, "no other keep-going turn");
}

/// Three failures in a row are told too: the reason itself says what to do.
#[tokio::test]
async fn a_lead_hears_that_a_teammate_failed_three_times() {
    let (env, channel, [lead, an]) = without_zed(73, "2").await;
    let release = lead_at_work(&env, &channel, 73, "An73 is on it. @An73 please check the numbers.").await;
    behave("Ld73.unsent", "I checked the numbers myself: they add up.");
    for i in 0..3 {
        let earlier = kwnt::db::threads::NewDelegation {
            lead_kwant_id: lead.clone(),
            specialist_kwant_id: an.clone(),
            origin_channel_id: Some(channel.clone()),
            origin_kwant_id: None,
            origin_thread_id: None,
            team_id: None,
            task: format!("earlier round {i}"),
            title: "Earlier round".into(),
            continue_lead: true,
            depth: 1,
            follow_up_at: None,
        };
        let (_, d) = env.state.db.create_delegation(&earlier).await.unwrap();
        assert!(env.state.db.finish_delegation(&d.id, "failed", None, None).await.unwrap());
    }
    std::fs::write(&release, "").unwrap();
    wait_for("the lead to be told", || async { !told("Ld73").is_empty() }).await;
    settle(&env, &channel).await;
    let told = told("Ld73");
    assert_eq!(told.len(), 1);
    assert!(told[0].contains("[kwnt: Not sent to An73: An73 failed its last 3 tasks here"), "{}", told[0]);
}

/// The lead's extra turn waits for a free place, and before it begins the person presses Stop, or
/// writes something else (`says`): it never runs, and nothing about it is in the chat.
async fn called_off(n: u32, says: Option<&str>) {
    let (env, channel, [lead, _]) = without_zed(n, "2").await;
    let name = format!("Ld{n}");
    let release = lead_at_work(&env, &channel, n, &zed_is_on_it(n)).await;
    // From here on the lead has one place, and it is taken when its first turn ends
    let limiter = &env.state.turns.limiter;
    let Ok(place) = limiter.try_acquire(&lead) else { panic!("the lead has room for a second turn") };
    limiter.set_limits(1, limiter.limits().1);
    std::fs::write(&release, "").unwrap();
    refusals_reach(&env, &channel, 1).await;
    wait_for("the lead's extra turn to be in line", || async { limiter.load(&lead).2 == 1 }).await;

    behave(&name, "Fine, I leave it there.");
    match says {
        Some(text) => {
            say_in(&env, &channel, &format!("@{name} {text}")).await;
            wait_for("the next message's turn to be in line", || async { limiter.load(&lead).2 == 2 }).await;
        }
        None => {
            let (s, v) = call(&env.app, "POST", "/api/chat/cancel", Some(json!({"channel_id": channel}))).await;
            assert!(s.is_success() && v["cancelled"].as_u64() >= Some(1), "{s} {v}");
        }
    }
    drop(place);
    settle(&env, &channel).await;
    assert!(told(&name).is_empty(), "the lead isn't told any more");
    let msgs = messages(&env, &channel).await;
    let answers = usize::from(says.is_some());
    assert_eq!(msgs.iter().filter(|m| m.text == "Fine, I leave it there.").count(), answers, "{:?}", texts(&msgs));
    assert!(msgs.iter().all(|m| meta(m).get("keep_going").is_none()), "{:?}", texts(&msgs));
    assert_eq!(not_sent(&env, &channel).await.len(), 1);
}

#[tokio::test]
async fn a_stop_before_the_lead_hears_who_wasnt_sent_calls_that_turn_off() {
    called_off(74, None).await;
}

#[tokio::test]
async fn a_new_message_before_the_lead_hears_who_wasnt_sent_calls_that_turn_off() {
    called_off(75, Some("never mind")).await;
}

/// One mention went out and one didn't: the lead reads the line when the other one reports.
#[tokio::test]
async fn a_lead_that_handed_something_on_gets_no_extra_turn() {
    let (env, channel, [lead, an]) = without_zed(76, "2").await;
    behave("Ld76", &format!("On it. @An76 please add them up. {}", zed_is_on_it(76)));
    behave("Ld76.resume", "They add up.\nDone: checked the numbers.");
    behave("An76", "The sum is 42k.");
    say_in(&env, &channel, "@Ld76 are the numbers right?").await;
    wait_for("the lead's resume", || async { lead_resumed("Ld76") }).await;
    settle(&env, &channel).await;
    assert_eq!(not_sent(&env, &channel).await, ["Not sent to Zed76: not in this chat"]);
    assert_eq!(delegations_to(&env, &lead, &an).await.len(), 1);
    assert!(told("Ld76").is_empty());
}

/// The same when the lead's turn handed something on with the delegate tool.
#[tokio::test]
async fn a_lead_that_handed_something_on_with_the_tool_gets_no_extra_turn() {
    let (env, channel, [lead, an]) = without_zed(77, "2").await;
    let release = lead_at_work(&env, &channel, 77, &zed_is_on_it(77)).await;
    hand_over(&env, &channel, &lead, &an).await;
    std::fs::write(&release, "").unwrap();
    refusals_reach(&env, &channel, 1).await;
    settle(&env, &channel).await;
    assert!(told("Ld77").is_empty());
}

/// Nobody was asked for anything, or they have the task already: a name no bot has, a mention in code,
/// one that only credits a bot, and the same line to a teammate still on it.
#[tokio::test]
async fn a_line_about_no_real_task_starts_no_turn() {
    let (env, channel, _) = without_zed(78, "2").await;
    let cases = [
        ("On it. @Nobody78 please check the numbers.", "Not sent to Nobody78: no teammate has that name here"),
        ("You can run `ask @An78 now` for that.", "Not sent to An78: the mention was inside code. Write the name as plain text to ask them"),
        ("As @Zed78 found, the numbers are right.", "Not sent to Zed78: not in this chat"),
    ];
    for (n, (reply, line)) in (1..).zip(cases) {
        behave("Ld78", reply);
        say_in(&env, &channel, "@Ld78 are the numbers right?").await;
        refusals_reach(&env, &channel, n).await;
        settle(&env, &channel).await;
        assert_eq!(not_sent(&env, &channel).await.last().map(String::as_str), Some(line));
        assert!(told("Ld78").is_empty(), "{line}");
    }

    let release = release_file("an78-release");
    behave("Ld78", "On it. @An78 please add them up.");
    behave("Ld78.resume", "They add up.\nDone: checked the numbers.");
    behave("An78", &format!("WAIT:{}\nThe sum is 42k.", release.display()));
    say_in(&env, &channel, "@Ld78 what do they add up to?").await;
    wait_for("An78's task to run", || async { !prompts_of("An78").is_empty() }).await;
    say_in(&env, &channel, "@Ld78 is it done?").await;
    refusals_reach(&env, &channel, 4).await;
    std::fs::write(&release, "").unwrap();
    wait_for("the lead's resume", || async { lead_resumed("Ld78") }).await;
    settle(&env, &channel).await;
    assert_eq!(not_sent(&env, &channel).await.last().map(String::as_str), Some("Not sent to An78: still working on an earlier task from this chat"));
    assert!(told("Ld78").is_empty());
}

/// At the ceiling the Continue notice goes on, not the lead.
#[tokio::test]
async fn a_pause_at_the_ceiling_starts_no_turn() {
    let env = setup().await;
    env.state.db.set_setting("keep_going_turns", "2").await.unwrap();
    let (channel, ids) = team(&env, "unsent-79", &["Ld79", "Wr79", "An79"]).await;
    add_bot(&env, "Zed79").await;
    let reply = format!("On it. @Wr79 please write the summary. {}", zed_is_on_it(79));
    paused(&env, &channel, (&["Ld79", "Wr79", "An79"], &ids), &reply, 0, &["Wr79"]).await;
    settle(&env, &channel).await;
    assert_eq!(not_sent(&env, &channel).await, ["Not sent to Zed79: not in this chat"]);
    assert!(told("Ld79").is_empty());
}

/// A budget pause in the chat waits for the person, so nothing goes on by itself.
#[tokio::test]
async fn a_budget_pause_starts_no_turn_about_who_wasnt_sent() {
    let (env, channel, _) = without_zed(80, "2").await;
    let release = lead_at_work(&env, &channel, 80, &zed_is_on_it(80)).await;
    let notice = json!({"kind": kwnt::server::budget::KIND});
    on_db(&env, &format!("INSERT INTO messages (id, channel_id, sender_role, sender_id, text, tokens_used, meta) VALUES ('notice80', '{channel}', 'system', 'kwnt', 'Paused', 0, '{notice}')")).await;
    std::fs::write(&release, "").unwrap();
    refusals_reach(&env, &channel, 1).await;
    settle(&env, &channel).await;
    assert!(told("Ld80").is_empty());
}

/// The reply ends with a question to the person: their answer brings the lead back, and it reads the
/// line then.
#[tokio::test]
async fn a_lead_that_asks_the_person_gets_no_extra_turn() {
    let (env, channel, _) = without_zed(81, "2").await;
    behave("Ld81", &format!("{}\nWhich month do you mean?", zed_is_on_it(81)));
    say_in(&env, &channel, "@Ld81 are the numbers right?").await;
    refusals_reach(&env, &channel, 1).await;
    settle(&env, &channel).await;
    assert!(told("Ld81").is_empty());
}

/// With keep-going turns off, nothing new happens.
#[tokio::test]
async fn without_keep_going_turns_the_line_stands_alone() {
    let (env, channel, _) = without_zed(82, "0").await;
    behave("Ld82", &zed_is_on_it(82));
    say_in(&env, &channel, "@Ld82 are the numbers right?").await;
    refusals_reach(&env, &channel, 1).await;
    settle(&env, &channel).await;
    assert_eq!(prompts_of("Ld82").len(), 1);
}

// --- refused-continue-can-be-pressed-again: a database error doesn't use Continue up ---

/// New hand-offs to `who` can't be saved, until [`saves_again`].
async fn cant_save(env: &Env, who: &[&String]) {
    let who = who.iter().map(|id| format!("'{id}'")).collect::<Vec<_>>().join(", ");
    on_db(env, &format!("CREATE TRIGGER refuse BEFORE INSERT ON delegations WHEN NEW.specialist_kwant_id IN ({who}) BEGIN SELECT RAISE(ABORT, 'not now'); END")).await;
}

async fn saves_again(env: &Env) {
    on_db(env, "DROP TRIGGER refuse").await;
}

/// No task could be saved, so the notice still needs the person. Then they press twice at the same
/// moment: one press carries the work on, and each task goes out once.
#[tokio::test]
async fn of_two_continues_after_a_failed_one_one_wins() {
    let env = setup().await;
    let names = ["Ld60", "Wr60", "An60", "Fi60"];
    let (channel, ids) = team(&env, "f4-two-after-failed", &names).await;
    let (lead, wr, an) = (&ids[0], &ids[1], &ids[2]);
    behave("An60", "Revenue is 42k ANRESULT60.");
    let reply = "On it. @An60 please crunch the numbers. @Wr60, once An60 has the numbers, write the summary.";
    let notice = paused(&env, &channel, (&names, &ids), reply, 0, &["An60", "Wr60"]).await;
    settle(&env, &channel).await;
    assert!(needs_you(&env, &notice).await);

    cant_save(&env, &[wr, an]).await;
    assert_eq!(press_continue(&env, &notice).await, StatusCode::INTERNAL_SERVER_ERROR);
    settle(&env, &channel).await;
    assert!(needs_you(&env, &notice).await, "it still needs the person");
    let refused = not_sent(&env, &channel).await;
    assert!(refused.len() == 1 && refused[0].contains("An60: database error"), "{refused:?}");
    saves_again(&env).await;
    settle(&env, &channel).await;
    for id in [wr, an] {
        assert!(delegation_to(&env, lead, id).await.is_none(), "nothing is sent by itself");
    }

    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", env._tmp.path().join("data/kwnt.db").display())).await.unwrap();
    let mut busy = pool.acquire().await.unwrap();
    sqlx::query("BEGIN IMMEDIATE").execute(&mut *busy).await.unwrap();
    let free = async {
        tokio::time::sleep(Duration::from_millis(700)).await;
        sqlx::query("COMMIT").execute(&mut *busy).await.unwrap();
    };
    let (one, two, ()) = tokio::join!(press_continue(&env, &notice), press_continue(&env, &notice), free);
    let mut answers = [one, two];
    answers.sort();
    assert_eq!(answers, [StatusCode::OK, StatusCode::CONFLICT]);
    assert!(!needs_you(&env, &notice).await, "and now it is answered");
    wait_for("the lead's resume", || async { resumes("Ld60") == 1 }).await;
    settle(&env, &channel).await;
    assert_eq!((delegations_to(&env, lead, an).await.len(), delegations_to(&env, lead, wr).await.len()), (1, 1), "one task each");
    assert_eq!((prompts_of("An60").len(), prompts_of("Wr60").len()), (1, 1), "each ran once");
    assert!(prompts_of("Wr60")[0].contains("ANRESULT60"), "Wr60 has An60's result");
    assert_eq!(not_sent(&env, &channel).await, refused, "nobody else is refused");
}

/// One of three tasks couldn't be saved: Continue pressed again, with no restart in between, sends
/// only that one.
#[tokio::test]
async fn a_continue_pressed_again_sends_only_what_couldnt_be_saved() {
    let env = setup().await;
    let names = ["Ld61", "Wr61", "An61", "Sc61", "Fi61"];
    let (channel, ids) = team(&env, "f4-one-unsaved", &names).await;
    let (lead, wr) = (&ids[0], &ids[1]);
    behave("An61", "Revenue is 42k ANRESULT61.");
    let reply = "On it. @An61 please crunch the numbers. @Wr61, once An61 has the numbers, write the summary. @Sc61 please scan the market.";
    let notice = paused(&env, &channel, (&names, &ids), reply, 0, &["An61", "Sc61", "Wr61"]).await;
    settle(&env, &channel).await;

    cant_save(&env, &[wr]).await;
    assert_eq!(press_continue(&env, &notice).await, StatusCode::INTERNAL_SERVER_ERROR);
    wait_for("the lead to hear from the two that were sent", || async { lead_resumed("Ld61") }).await;
    settle(&env, &channel).await;
    let refused = not_sent(&env, &channel).await;
    assert_eq!(refused, ["Not sent to Wr61: database error"]);
    let msgs = messages(&env, &channel).await;
    let at = |what: &str| msgs.iter().position(|m| m.text.starts_with(what)).unwrap_or_else(|| panic!("no {what}: {:?}", texts(&msgs)));
    assert!(at("continue") < at("Ld61 asked An61"), "the person's continue stands above what it sent: {:?}", texts(&msgs));
    saves_again(&env).await;
    let heard = resumes("Ld61");

    assert_eq!(press_continue(&env, &notice).await, StatusCode::OK);
    wait_for("the lead to hear from Wr61", || async { resumes("Ld61") > heard }).await;
    settle(&env, &channel).await;
    for (name, id) in names[1..4].iter().zip(&ids[1..4]) {
        assert_eq!((delegations_to(&env, lead, id).await.len(), prompts_of(name).len()), (1, 1), "{name} has one task and ran once");
    }
    assert!(prompts_of("Wr61")[0].contains("ANRESULT61"), "Wr61 has An61's result");
    assert_eq!(not_sent(&env, &channel).await, refused, "nobody else is refused");
    assert_eq!(press_continue(&env, &notice).await, StatusCode::CONFLICT, "once it is done, it is done");
}

/// A typed "continue" while the earlier hand-offs can't be read isn't a new request for the lead:
/// the chat names who wasn't sent their work, only the one that waited, and the button still works.
#[tokio::test]
async fn a_typed_continue_that_failed_leaves_the_button() {
    let env = setup().await;
    let (channel, ids) = team(&env, "f4-typed-failed", &["Ld62", "Wr62", "Sc62"]).await;
    let (lead, wr, sc) = (&ids[0], &ids[1], &ids[2]);
    behave("Ld62.resume", "The report is ready.");
    older_task(&env, &channel, lead, sc).await;
    wait_for("Sc62's task to end", || async { delegation_to(&env, lead, sc).await.is_some_and(|d| d.status == "completed") }).await;
    settle(&env, &channel).await;
    let notice = json!({
        "kind": kwnt::server::budget::CAPPED_KIND, "lead": lead, "waiting": ["Wr62"], "waiting_ids": [wr], "sent": 64,
        "text": "On it. @Sc62 please scan the market. @Wr62 please write the summary.",
        "user_prompt": "get me the report", "resumed": false,
    });
    on_db(&env, &format!("INSERT INTO messages (id, channel_id, sender_role, sender_id, text, tokens_used, meta) VALUES ('notice62', '{channel}', 'system', 'kwnt', 'Paused', 0, '{notice}')")).await;

    on_db(&env, &format!("UPDATE delegations SET error = x'ff' WHERE specialist_kwant_id = '{sc}'")).await;
    let (s, v) = call(&env.app, "POST", "/api/chat/send", Some(json!({"channel_id": channel, "prompt": "continue", "sender_id": "user"}))).await;
    assert_eq!((s, &v["status"]), (StatusCode::OK, &json!("continued")), "{v}");
    wait_for("the chat to say so", || async { lines_starting(&env, &channel, "Not sent to").await > 0 }).await;
    on_db(&env, "UPDATE delegations SET error = NULL").await;
    settle(&env, &channel).await;
    assert_eq!(not_sent(&env, &channel).await, ["Not sent to Wr62: database error"]);
    assert!(delegation_to(&env, lead, wr).await.is_none(), "nothing is sent by itself");
    assert!(prompts_of("Ld62").is_empty(), "the lead isn't asked");

    assert_eq!(press_continue(&env, "notice62").await, StatusCode::OK);
    wait_for("the lead to hear from Wr62", || async { resumes("Ld62") == 1 }).await;
    settle(&env, &channel).await;
    assert_eq!((prompts_of("Wr62").len(), prompts_of("Sc62").len()), (1, 1), "each ran once");
    assert_eq!(press_continue(&env, "notice62").await, StatusCode::CONFLICT, "once it is done, it is done");
}

/// The lead can't be read: that isn't a lead who was removed, whose notice nobody can carry on.
#[tokio::test]
async fn a_continue_that_cant_read_the_lead_can_be_pressed_again() {
    let env = setup().await;
    let names = ["Ld63", "Wr63", "Fi63"];
    let (channel, ids) = team(&env, "f4-unread-lead", &names).await;
    let notice = paused(&env, &channel, (&names, &ids), "On it. @Wr63 please write the summary.", 0, &["Wr63"]).await;
    settle(&env, &channel).await;

    on_db(&env, &format!("UPDATE kwants SET title = x'ff' WHERE id = '{}'", ids[0])).await;
    assert_eq!(press_continue(&env, &notice).await, StatusCode::INTERNAL_SERVER_ERROR);
    on_db(&env, &format!("UPDATE kwants SET title = 'Specialist' WHERE id = '{}'", ids[0])).await;
    assert!(needs_you(&env, &notice).await, "it still needs the person");

    assert_eq!(press_continue(&env, &notice).await, StatusCode::OK);
    wait_for("the lead's resume", || async { resumes("Ld63") == 1 }).await;
    settle(&env, &channel).await;
    assert_eq!(prompts_of("Wr63").len(), 1, "Wr63 ran once");
    assert!(!needs_you(&env, &notice).await, "and now it is answered");
}

/// Pressed again, a teammate that was removed would be missing again: Continue is used up, as before.
#[tokio::test]
async fn a_continue_for_a_teammate_that_is_gone_is_used_up() {
    let env = setup().await;
    let names = ["Ld64", "Wr64", "Fi64"];
    let (channel, ids) = team(&env, "f4-gone", &names).await;
    let notice = paused(&env, &channel, (&names, &ids), "On it. @Wr64 please write the summary.", 0, &["Wr64"]).await;
    settle(&env, &channel).await;
    let (s, v) = call(&env.app, "DELETE", &format!("/api/kwants/{}", ids[1]), None).await;
    assert!(s.is_success(), "{s} {v}");

    assert_eq!(press_continue(&env, &notice).await, StatusCode::OK);
    wait_for("the notice to be answered", || async { !needs_you(&env, &notice).await }).await;
    settle(&env, &channel).await;
    assert_eq!(press_continue(&env, &notice).await, StatusCode::CONFLICT);
    assert!(prompts_of("Wr64").is_empty());
}

/// A hand-off in the lead's first chat can't be read: Continue in its second chat works, and Bo65
/// gets its work once.
#[tokio::test]
async fn a_continue_works_while_another_chats_hand_off_cant_be_read() {
    let env = setup().await;
    let ([first, second], [lead, an, bo, _]) = two_chats(&env, 65).await;
    done_in_the_first(&env, &first, &lead, &an).await;
    let release = release_file("bo65-release");
    behave("Bo65", &format!("WAIT:{}\nRevenue is 42k.", release.display()));
    behave("Ld65.resume", "The report is ready.");
    let notice = json!({
        "kind": kwnt::server::budget::CAPPED_KIND, "lead": lead, "waiting": ["Bo65"], "waiting_ids": [bo], "sent": 64,
        "text": "On it. @Bo65 please crunch the numbers.", "user_prompt": "get me the report", "resumed": false,
    });
    on_db(&env, &format!("INSERT INTO messages (id, channel_id, sender_role, sender_id, text, tokens_used, meta) VALUES ('notice65', '{second}', 'system', 'kwnt', 'Paused', 0, '{notice}')")).await;
    garble(&env, &lead, &an).await;

    let (s, v) = call(&env.app, "POST", "/api/chains/notice65/continue", None).await;
    assert_eq!((s, &v["status"]), (StatusCode::OK, &json!("continued")), "{v}");
    wait_for("Bo65 to run, or a refusal", || async { !prompts_of("Bo65").is_empty() || lines_starting(&env, &second, "Not sent to").await > 0 }).await;
    assert_eq!(not_sent(&env, &second).await, [""; 0]);
    assert!(env.state.db.list_delegations(Some(&lead), None, 20).await.is_err(), "the first chat's row is still unreadable");

    // The lead's report goes by its whole list
    on_db(&env, MEND).await;
    std::fs::write(&release, "").unwrap();
    wait_for("the lead's resume", || async { lead_resumed("Ld65") }).await;
    settle(&env, &second).await;
    assert_eq!((delegations_to(&env, &lead, &bo).await.len(), prompts_of("Bo65").len()), (1, 1), "one task, and it ran once");
    assert_eq!(press_continue(&env, "notice65").await, StatusCode::CONFLICT, "once it is done, it is done");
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

/// Two teammates in a chain asked, but from the last one's reply on, `table` can't be read: that isn't
/// "nothing else is open", so nobody posts one list, and the question card stays as it is.
async fn no_list_when_unread(tag: &str, table: &str) {
    let env = setup().await;
    let names = ["Ld", "Hub", "As", "Bs", "Ex"].map(|n| format!("{n}{tag}"));
    let [ld, hub, asks, bsks, extra] = names.each_ref().map(String::as_str);
    let (channel, ids) = team(&env, &format!("f5-{tag}"), &[ld, hub, asks, bsks, extra]).await;
    let (release, extra_release) = (release_file(&format!("f5-{tag}")), release_file(&format!("f5-{tag}-extra")));
    behave(hub, &format!("Splitting it. @{asks} please check the dates. @{bsks} please check the venues."));
    behave(asks, "Dates look tight.\nWhich month do you prefer?");
    behave(bsks, &format!("WAIT:{}\nVenues found.\nWhat budget should I use?", release.display()));
    behave(extra, &format!("WAIT:{}\nThe caterer is free.", extra_release.display()));
    say_in(&env, &channel, &format!("@{hub} plan the offsite")).await;
    wait_for("the last teammate's turn", || async { !prompts_of(bsks).is_empty() }).await;
    let place = kwnt::db::questions::QuestionPlace { kwant_id: ids[1].clone(), channel_id: Some(channel.clone()), ..Default::default() };
    let card = env.state.db.create_question(&place, "Which city?", &[]).await.unwrap();
    let (column, id) = if table == "questions" {
        ("answer", card.id.clone())
    } else {
        // The lead's hand-off for the same request still runs: a list now would be too early
        let task = json!({"lead_kwant_id": ids[0], "specialist_kwant_id": ids[4], "task": "Call the caterer.", "channel_id": channel, "continue_lead": false});
        let (s, v) = call(&env.app, "POST", "/api/delegations", Some(task)).await;
        assert!(s.is_success(), "{s} {v}");
        wait_for("the hand-off to run", || async { !prompts_of(extra).is_empty() }).await;
        ("error", delegation_to(&env, &ids[0], &ids[4]).await.unwrap().id)
    };
    on_db(
        &env,
        &format!(
            "CREATE TRIGGER garble AFTER INSERT ON messages WHEN NEW.channel_id = '{channel}' AND NEW.sender_id = '{bsks}' AND NEW.text LIKE 'Venues found.%' \
             BEGIN UPDATE {table} SET {column} = x'ff' WHERE id = '{id}'; END"
        ),
    )
    .await;
    std::fs::write(&release, "").unwrap();
    wait_for("the last teammate's reply", || async { messages(&env, &channel).await.iter().any(|m| m.sender_id == bsks) }).await;
    // The hand-offs can't be read for `settle` before they are mended
    wait_for("the chat's job to end", || async { !env.state.turns.has_job(&channel) }).await;
    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", env._tmp.path().join("data/kwnt.db").display())).await.unwrap();
    sqlx::query("DROP TRIGGER garble").execute(&pool).await.unwrap();
    let mended = sqlx::query(&format!("UPDATE {table} SET {column} = NULL WHERE {column} = x'ff'")).execute(&pool).await.unwrap();
    assert_eq!(mended.rows_affected(), 1, "the {table} couldn't be read until now");
    pool.close().await;
    if table != "questions" {
        assert!(delegation_to(&env, &ids[0], &ids[4]).await.unwrap().is_open(), "the hand-off ran all along");
    }
    std::fs::write(&extra_release, "").unwrap();
    settle(&env, &channel).await;

    assert!(prompts_of(ld).iter().all(|p| !p.contains("as one numbered list")), "no list without the {table}");
    assert!(messages(&env, &channel).await.iter().all(|m| meta(m).get("consolidated_into").is_none()), "no question links to a list");
    assert_eq!(env.state.db.get_question(&card.id).await.unwrap().unwrap().status, "open", "the card stays open");
}

#[tokio::test]
async fn no_combined_list_when_the_questions_cant_be_read() {
    no_list_when_unread("31", "questions").await;
}

#[tokio::test]
async fn no_combined_list_when_the_hand_offs_cant_be_read() {
    no_list_when_unread("32", "delegations").await;
}
