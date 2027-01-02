//! df3b stage gates: a coding team's change stops for the person where its stop choice says, and
//! `POST /api/teams/:id/changes/:change_id/gate` answers it. A fake claude CLI on PATH answers as
//! the bot named in its system prompt ("You are <name>, …") from files under `$KWNT_TEST_BEHAVE`
//! (`<name>` for a turn, `<name>.resume` for a lead resumed with results, `<name>.answer` for a lead
//! resumed with the person's answer to its card, `<name>.next` for the turn kwnt starts for the
//! next step) and saves every argument of every call, the
//! system prompt included, as `$KWNT_TEST_PROMPTS/<name>-<ns>`. Its own test binary: it changes PATH.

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
        framework_changes::{DriveState, NewChange, StepState},
        models::{Message, MessageExtra, NewMessage},
        Database,
    },
    router::LayaRouter,
    server::{
        auth::{ApiToken, Require},
        continuity::{SelfScope, TurnOrigin},
        create_router, AppState,
    },
    teams::templates,
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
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
  *"as one numbered list"*) [ -f "$file.list" ] && file="$file.list" ;;
  *"finished the task you delegated"*|*"tasks you delegated have ended"*) [ -f "$file.resume" ] && file="$file.resume" ;;
  *"answered the question you asked earlier"*) [ -f "$file.answer" ] && file="$file.answer" ;;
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
    call_as(app, method, uri, body, None).await
}

async fn call_as(app: &Router, method: &str, uri: &str, body: Option<Value>, bearer: Option<&str>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri).header("content-type", "application/json");
    if let Some(t) = bearer {
        req = req.header("authorization", format!("Bearer {t}"));
    }
    let resp = app
        .clone()
        .oneshot(req.body(body.map(|v| Body::from(v.to_string())).unwrap_or_else(Body::empty)).unwrap())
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

async fn add_bot(env: &Env, name: &str, title: &str) -> String {
    let (s, v) = call(&env.app, "POST", "/api/kwants", Some(json!({"name": name, "title": title, "persona_prompt": "", "soul": "", "avatar_sprite": "default", "driver_type": "cli", "preferred_model": "claude"}))).await;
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
    let (s, v) = call(&env.app, "POST", "/api/teams", Some(json!({"name": team, "lead_kwant_id": ids[0], "member_kwants": ids}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let team_id = v["id"].as_str().or(v["team"]["id"].as_str()).expect("the team's id").to_string();
    let (_, channels) = call(&env.app, "GET", "/api/channels", None).await;
    let channel = channels.as_array().unwrap().iter().find(|c| c["name"] == format!("team-{team}").as_str()).unwrap()["id"].as_str().unwrap().to_string();
    (team_id, channel, ids)
}

async fn say_in(env: &Env, channel: &str, prompt: &str) {
    let (s, v) = call(&env.app, "POST", "/api/chat/send", Some(json!({"channel_id": channel, "prompt": prompt, "sender_id": "user"}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
}

async fn messages(env: &Env, channel: &str) -> Vec<Message> {
    env.state.db.list_messages(channel, 200).await.unwrap()
}

async fn wait_for<F, Fut>(what: &str, check: F)
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    assert!(came_true(check).await, "timed out waiting for {what}");
}

/// Whether `check` came true within [`wait_for`]'s 30 seconds.
async fn came_true<F, Fut>(mut check: F) -> bool
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    for _ in 0..300 {
        if check().await {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    false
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

// --- helpers of this file ---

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
    v.as_array().cloned().expect("a list of changes")
}

async fn the_change(env: &Env, team_id: &str) -> Value {
    let list = changes(env, team_id).await;
    assert_eq!(list.len(), 1, "{list:?}");
    list[0].clone()
}

fn statuses(change: &Value) -> Vec<(String, String)> {
    change["steps"].as_array().unwrap().iter().map(|s| (s["id"].as_str().unwrap().to_string(), s["status"].as_str().unwrap().to_string())).collect()
}

fn pair(id: &str, status: &str) -> (String, String) {
    (id.to_string(), status.to_string())
}

/// A coding team `name` led by `lead` (Tech Lead) with `dev` (Backend Engineer), on kwant default
/// with `stop_mode` ("" keeps the team's default, before_build).
async fn coding_team(env: &Env, name: &str, lead: &str, dev: &str, stop_mode: &str) -> (String, String, Vec<String>) {
    let (team_id, channel, ids) = team(env, name, &[(lead, "Tech Lead"), (dev, "Backend Engineer")]).await;
    env.state.db.set_team_instructions(&team_id, &coding_instructions()).await.unwrap();
    if !stop_mode.is_empty() {
        env.state.db.set_team_framework(&team_id, None, Some(stop_mode)).await.unwrap();
    }
    (team_id, channel, ids)
}

async fn gate(env: &Env, team_id: &str, change_id: &str, body: Value) -> (StatusCode, Value) {
    call(&env.app, "POST", &format!("/api/teams/{team_id}/changes/{change_id}/gate"), Some(body)).await
}

/// The chat's "Not sent to …" lines.
async fn refusals(env: &Env, channel: &str) -> Vec<String> {
    messages(env, channel).await.into_iter().map(|m| m.text).filter(|t| t.starts_with("Not sent to")).collect()
}

/// The person asks `lead` for a change; its reply posts the plan, says `Done:` and hands the build
/// on, which the Plan's gate stops. Returns the change once the chat is quiet.
/// `ask` must read as a change to the router's keywords (router/delivery.rs `keyword_plan`: a
/// leading change verb such as "fix", "add" or "clean"): "speed up …" or "trim …" opens no change.
async fn plan_and_hold(env: &Env, team_id: &str, channel: &str, lead: &str, dev: &str, ask: &str) -> Value {
    behave(lead, &format!("Plan: change the handler, then test it.\n@{dev} please build it.\nDone: the plan is above."));
    say_in(env, channel, &format!("@{lead} {ask}")).await;
    wait_for("the lead's turn", || async { !prompts_of(lead).is_empty() }).await;
    settle(env, channel).await;
    let list = changes(env, team_id).await;
    assert_eq!(list.len(), 1, "“{ask}” opened no change: does it lead with a change verb? {list:?}");
    list[0].clone()
}

// --- tests ---

/// The default stop (before_build): the lead's Plan waits for the person, the hand-off to the
/// builder is refused with the reason, the card shows design.md §4's text; approve moves on (the
/// lead carries on from the card's answer, the builder builds, the change ends) and a second
/// approve is a 409.
#[tokio::test]
async fn before_build_stops_at_the_plan_and_approve_moves_on() {
    let env = setup().await;
    let (team_id, channel, _) = coding_team(&env, "sg-bb", "TLa", "Bea", "").await;
    let c = plan_and_hold(&env, &team_id, &channel, "TLa", "Bea", "fix the login button").await;

    // The lead's Plan prompt says the person approves it, not "hand it on"
    let tl = step_prompts("TLa");
    assert!(tl[0].contains("step \"Plan\"") && tl[0].contains("The person approves it on a card"), "{}", tl[0]);
    assert!(prompts_of("Bea").is_empty(), "the builder doesn't start before the approval");
    assert_eq!(refusals(&env, &channel).await, ["Not sent to Bea: the Plan waits for approval first"]);

    assert_eq!(c["stop_mode"], "before_build");
    assert_eq!(statuses(&c), [pair("plan", "waiting"), pair("build", "upcoming")]);
    assert!(c["closed_at"].is_null(), "the lead's Done: doesn't end a change that waits");
    let g = &c["gate"];
    let gate_id = g["gate_id"].as_str().expect("the card was asked").to_string();
    assert_eq!(c["steps"][0]["gate_id"], gate_id.as_str());
    assert!(c["steps"][1]["gate_id"].is_null());
    assert_eq!(g["change_id"], c["change_id"]);
    assert_eq!(g["step_id"], "plan");
    assert_eq!(g["kind"], "approve");
    assert_eq!(g["next_step_label"], "Build");
    assert_eq!(g["actions"], json!(["approve", "ask_changes"]));
    assert_eq!(g["heading"], "✋ TLa needs you");
    // The card's time is asked_at's own HH:MM, in UTC (RFC 3339 "…T09:12:41.…Z")
    let asked_at = g["asked_at"].as_str().expect("asked_at");
    assert!(asked_at.ends_with('Z'), "{asked_at}");
    assert_eq!(g["kind_line"], format!("Approve · Plan · {}", &asked_at[11..16]), "{g}");
    assert_eq!(g["line"], "Approve the plan for “fix the login button”");
    assert_eq!(g["hint"], "Approve and Bea starts building. Ask for changes and TLa rewrites it.");
    for field in ["heading", "kind_line", "line", "hint"] {
        let t = g[field].as_str().unwrap().to_lowercase();
        assert!(!t.contains("kwant") && !t.contains("agent"), "{field}: {t}");
    }
    let q = env.state.db.get_question(&gate_id).await.unwrap().expect("the card's question");
    assert_eq!(q.status, "open");
    assert_eq!(q.channel_id.as_deref(), Some(channel.as_str()), "the card is in the team chat");

    // Approve: Plan done, Build now; the lead carries on and hands the build on
    behave("TLa.answer", "Approved, so: @Bea please build it.");
    behave("Bea", "Built it.\ntest result: ok. 4 passed; 0 failed\nDone: the login button works.");
    behave("TLa.resume", "Done: Bea built it and the tests pass.");
    let change_id = c["change_id"].as_str().unwrap().to_string();
    let (s, v) = gate(&env, &team_id, &change_id, json!({"action": "approve"})).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(statuses(&v), [pair("plan", "done"), pair("build", "now")]);
    assert!(v["gate"].is_null(), "{v}");
    assert_eq!(env.state.db.get_question(&gate_id).await.unwrap().unwrap().status, "answered");

    wait_for("Bea's Build block", || async { !step_prompts("Bea").is_empty() }).await;
    wait_for("the lead's resume", || async { lead_resumed("TLa") }).await;
    settle(&env, &channel).await;
    assert!(prompts_of("TLa").iter().any(|p| p.contains("Answer: Approve")), "the lead carried on from the card");
    assert!(step_prompts("Bea")[0].contains("step \"Build\""), "{}", step_prompts("Bea")[0]);
    let c = the_change(&env, &team_id).await;
    assert_eq!(statuses(&c), [pair("plan", "done"), pair("build", "done")]);
    assert!(!c["closed_at"].is_null(), "{c}");

    // Nothing waits any more
    let (s, v) = gate(&env, &team_id, &change_id, json!({"action": "approve"})).await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
}

/// "every": the Plan waits too, and its card says the lead moves on to the next step.
#[tokio::test]
async fn every_stops_at_each_person_step() {
    let env = setup().await;
    let (team_id, channel, _) = coding_team(&env, "sg-every", "TLb", "Beb", "every").await;
    let c = plan_and_hold(&env, &team_id, &channel, "TLb", "Beb", "add a logout link").await;
    assert_eq!(c["stop_mode"], "every");
    assert_eq!(statuses(&c), [pair("plan", "waiting"), pair("build", "upcoming")]);
    assert_eq!(c["gate"]["line"], "Approve the Plan for “add a logout link”");
    assert_eq!(c["gate"]["hint"], "Approve and TLb moves on to the Build. Ask for changes and TLb rewrites it.");
    assert!(prompts_of("Beb").is_empty());
}

/// "never": no card, the hand-off goes through and the change walks to the end.
#[tokio::test]
async fn never_does_not_stop() {
    let env = setup().await;
    let (team_id, channel, _) = coding_team(&env, "sg-never", "TLc", "Bec", "never").await;
    behave("TLc", "Plan: change the handler.\n@Bec please build it.");
    behave("TLc.resume", "Done: Bec built it.");
    behave("Bec", "Built.\ntest result: ok. 1 passed; 0 failed\nDone: built.");
    say_in(&env, &channel, "@TLc fix the footer").await;
    wait_for("Bec's turn", || async { !prompts_of("Bec").is_empty() }).await;
    wait_for("the lead's resume", || async { lead_resumed("TLc") }).await;
    settle(&env, &channel).await;
    let c = the_change(&env, &team_id).await;
    assert_eq!(c["stop_mode"], "never");
    assert!(c["gate"].is_null(), "{c}");
    assert_eq!(statuses(&c), [pair("plan", "done"), pair("build", "done")]);
    assert!(refusals(&env, &channel).await.is_empty());
    assert!(!step_prompts("TLc")[0].contains("The person approves it on a card"));
}

/// The stop choice is the change's own, taken when it starts: the team switching to "never" later
/// doesn't let the hand-off past the Plan.
#[tokio::test]
async fn the_stop_choice_is_read_from_the_change_not_the_team() {
    let env = setup().await;
    let (team_id, channel, _) = coding_team(&env, "sg-own", "TLd", "Bed", "").await;
    behave("TLd", "Thinking about the plan.");
    say_in(&env, &channel, "@TLd fix the search box").await;
    wait_for("TLd's turn", || async { !prompts_of("TLd").is_empty() }).await;
    settle(&env, &channel).await;
    assert_eq!(the_change(&env, &team_id).await["stop_mode"], "before_build");

    env.state.db.set_team_framework(&team_id, None, Some("never")).await.unwrap();
    behave("TLd", "Plan: debounce it.\n@Bed please build it.\nDone: plan above.");
    say_in(&env, &channel, "@TLd go on").await;
    wait_for("TLd's second turn", || async { prompts_of("TLd").len() >= 2 }).await;
    settle(&env, &channel).await;
    let c = the_change(&env, &team_id).await;
    assert_eq!(c["stop_mode"], "before_build");
    assert_eq!(statuses(&c), [pair("plan", "waiting"), pair("build", "upcoming")]);
    assert_eq!(refusals(&env, &channel).await, ["Not sent to Bed: the Plan waits for approval first"]);
    assert!(prompts_of("Bed").is_empty());
}

/// Ask for changes: the Plan is now again, the note goes to its bot in its next step prompt, and
/// the card is answered. A missing note or an unknown action is a 400 and changes nothing.
#[tokio::test]
async fn ask_changes_keeps_the_step_and_the_note_reaches_its_bot() {
    let env = setup().await;
    let (team_id, channel, _) = coding_team(&env, "sg-ask", "TLe", "Bee", "").await;
    let c = plan_and_hold(&env, &team_id, &channel, "TLe", "Bee", "fix the slow export").await;
    let change_id = c["change_id"].as_str().unwrap().to_string();
    let gate_id = c["gate"]["gate_id"].as_str().unwrap().to_string();

    for bad in [json!({"action": "ask_changes"}), json!({"action": "ask_changes", "note": "  "}), json!({"action": "merge"}), json!({"action": "ask_changes", "note": "x".repeat(2001)})] {
        let (s, v) = gate(&env, &team_id, &change_id, bad.clone()).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{bad}: {v}");
    }
    assert_eq!(statuses(&the_change(&env, &team_id).await), [pair("plan", "waiting"), pair("build", "upcoming")]);
    let (s, v) = gate(&env, "no-such-team", &change_id, json!({"action": "approve"})).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{v}");
    let (s, v) = gate(&env, &team_id, "no-such-change", json!({"action": "approve"})).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{v}");

    behave("TLe.answer", "Rewriting the plan.");
    let before = prompts_of("TLe").len();
    let (s, v) = gate(&env, &team_id, &change_id, json!({"action": "ask_changes", "note": "Stream the rows instead of loading them all"})).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(statuses(&v), [pair("plan", "now"), pair("build", "upcoming")]);
    assert!(v["gate"].is_null());
    assert_eq!(v["gate_note"], "Stream the rows instead of loading them all");
    assert_eq!(env.state.db.get_question(&gate_id).await.unwrap().unwrap().status, "answered");

    wait_for("the lead's next turn", || async { prompts_of("TLe").len() > before }).await;
    settle(&env, &channel).await;
    let last = prompts_of("TLe").pop().unwrap();
    assert!(last.contains("Answer: Stream the rows"), "the lead carried on from the card: {last}");
    assert!(last.contains("The person asked for changes to this step: “Stream the rows instead of loading them all”"), "{last}");
    assert!(last.contains("step \"Plan\""), "{last}");
    assert!(prompts_of("Bee").is_empty(), "the builder still waits");
    // Nothing waits now: approve is a 409
    let (s, _) = gate(&env, &team_id, &change_id, json!({"action": "approve"})).await;
    assert_eq!(s, StatusCode::CONFLICT);
}

/// stage-gate-approve-exact (Rigel's stage-gates QA finding 2): an answer that starts with
/// "approve" but adds a condition asks for changes, with the whole answer as the note, instead of
/// approving and dropping the condition. The builder still waits.
#[tokio::test]
async fn a_conditional_approve_asks_for_changes_with_the_note() {
    let env = setup().await;
    let (team_id, channel, _) = coding_team(&env, "sg-cond", "TLq", "Beq", "").await;
    let c = plan_and_hold(&env, &team_id, &channel, "TLq", "Beq", "fix the slow search").await;
    let gate_id = c["gate"]["gate_id"].as_str().unwrap().to_string();

    behave("TLq.answer", "Rewriting the plan.");
    let before = prompts_of("TLq").len();
    let (s, v) = call(&env.app, "POST", &format!("/api/questions/{gate_id}/answer"), Some(json!({"text": "approve only if you add tests"}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    wait_for("the lead's next turn", || async { prompts_of("TLq").len() > before }).await;
    settle(&env, &channel).await;

    let c = the_change(&env, &team_id).await;
    assert_eq!(statuses(&c), [pair("plan", "now"), pair("build", "upcoming")], "{c}");
    assert!(c["gate"].is_null(), "{c}");
    assert_eq!(c["gate_note"], "approve only if you add tests", "{c}");
    assert!(prompts_of("Beq").is_empty(), "the builder still waits");
}

/// Only the person answers a gate: a bot's turn token (or any bearer that isn't the API token)
/// gets 403 and nothing moves.
#[tokio::test]
async fn a_bot_cannot_answer_a_gate() {
    let env = setup().await;
    let (team_id, channel, ids) = coding_team(&env, "sg-bot", "TLf", "Bef", "").await;
    let c = plan_and_hold(&env, &team_id, &channel, "TLf", "Bef", "fix the avatar upload").await;
    let change_id = c["change_id"].as_str().unwrap().to_string();
    let token = "turn-token-sg-bot";
    env.state.self_tools.lock().await.insert(
        token.into(),
        SelfScope {
            kwant_id: ids[0].clone(),
            kwant_name: "TLf".into(),
            origin: Some(TurnOrigin { channel_id: Some(channel.clone()), ..Default::default() }),
            turn_id: Some("t-sg-bot".into()),
            ..Default::default()
        },
    );
    let uri = format!("/api/teams/{team_id}/changes/{change_id}/gate");
    for t in [token, "not-the-api-token"] {
        for body in [json!({"action": "approve"}), json!({"action": "ask_changes", "note": "do it my way"})] {
            let (s, v) = call_as(&env.app, "POST", &uri, Some(body), Some(t)).await;
            assert_eq!(s, StatusCode::FORBIDDEN, "{t}: {v}");
        }
    }
    let c = the_change(&env, &team_id).await;
    assert_eq!(statuses(&c), [pair("plan", "waiting"), pair("build", "upcoming")]);
    assert!(c["gate_note"].is_null());
}

/// `bot` (its id and name) posts `text` in the team's chat with its own turn token, and the chat is quiet
/// again. A message's time has whole seconds only, and the post has to be later than the card.
async fn bot_posts(env: &Env, channel: &str, bot: (&str, &str), text: &str) {
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let token = format!("turn-token-of-{}", bot.1);
    env.state.self_tools.lock().await.insert(token.clone(), SelfScope { kwant_id: bot.0.into(), kwant_name: bot.1.into(), ..Default::default() });
    let body = json!({"channel_id": channel, "prompt": text, "sender_id": "user"});
    let (s, v) = call_as(&env.app, "POST", "/api/chat/send", Some(body), Some(&token)).await;
    assert_eq!((s, &v["status"]), (StatusCode::OK, &json!("dispatched")), "{text}: {v}");
    settle(env, channel).await;
}

/// The Plan of `c` still waits on the same open card, and the Build hasn't begun.
async fn the_plan_isnt_decided(env: &Env, team_id: &str, c: &Value, after: &str) {
    let now = the_change(env, team_id).await;
    assert_eq!(statuses(&now), [pair("plan", "waiting"), pair("build", "upcoming")], "{after}");
    assert!(now["gate_note"].is_null(), "{after}: sent back: {now}");
    let gate_id = c["gate"]["gate_id"].as_str().unwrap();
    assert_eq!(now["gate"]["gate_id"], gate_id, "{after}");
    let q = env.state.db.get_question(gate_id).await.unwrap().unwrap();
    assert_eq!((q.status.as_str(), &q.answer), ("open", &None), "{after}");
}

/// [`the_plan_isnt_decided`], and its card keeps its entry among what waits for the person.
async fn the_plan_waits(env: &Env, team_id: &str, c: &Value, after: &str) {
    the_plan_isnt_decided(env, team_id, c, after).await;
    let gate_id = c["gate"]["gate_id"].as_str().unwrap();
    let waiting = env.state.db.list_waiting(None).await.unwrap();
    assert!(waiting.iter().any(|w| w.question_id.as_deref() == Some(gate_id)), "{after}: its entry is gone: {waiting:?}");
}

/// What a bot posts in the team's chat is no answer to the Plan's card: "Approve" approves nothing and
/// an ordinary post doesn't send the Plan back. The card's button still approves.
#[tokio::test]
async fn a_bots_post_does_not_approve_the_plan() {
    let env = setup().await;
    let (team_id, channel, ids) = coding_team(&env, "sg-post", "TLpo", "Bepo", "").await;
    let c = plan_and_hold(&env, &team_id, &channel, "TLpo", "Bepo", "fix the search box").await;
    behave("TLpo", "Noted.");
    for text in ["Approve", "Lunch is at noon today."] {
        bot_posts(&env, &channel, (&ids[1], "Bepo"), text).await;
        the_plan_waits(&env, &team_id, &c, text).await;
    }
    the_button_approves(&env, &team_id, &c).await;
}

/// The person presses Approve on the card of `c`'s Plan: the Build is next.
async fn the_button_approves(env: &Env, team_id: &str, c: &Value) {
    let gate_id = c["gate"]["gate_id"].as_str().unwrap();
    let (s, v) = call(&env.app, "POST", &format!("/api/questions/{gate_id}/answer"), Some(json!({"choice": 0}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    wait_for("the Plan's approval", || async { statuses(&the_change(env, team_id).await)[0] == pair("plan", "done") }).await;
}

/// After a bot's post the person's words may be for that bot: whoever posted it, they neither approve
/// the Plan nor send it back. The card's button does.
#[tokio::test]
async fn what_the_person_types_after_a_bots_question_decides_no_plan() {
    let env = setup().await;
    let (team_id, channel, ids) = coding_team(&env, "sg-yes", "TLye", "Beye", "").await;
    let c = plan_and_hold(&env, &team_id, &channel, "TLye", "Beye", "fix the search box").await;
    behave("TLye", "Noted.");
    behave("Beye", "Noted.");
    for (bot, name, typed) in [(&ids[1], "Beye", "Yes"), (&ids[0], "TLye", "Yes"), (&ids[1], "Beye", "No, keep it")] {
        bot_posts(&env, &channel, (bot, name), "The tests are green. Can I delete the old branch?").await;
        tokio::time::sleep(Duration::from_millis(1100)).await;
        say_in(&env, &channel, typed).await;
        settle(&env, &channel).await;
        the_plan_isnt_decided(&env, &team_id, &c, &format!("{name} asked, “{typed}”")).await;
    }
    the_button_approves(&env, &team_id, &c).await;
}

/// Messages are saved with whole seconds: a post in the very second of the card counts as after it.
#[tokio::test]
async fn a_yes_after_a_bots_post_in_the_second_of_the_card_decides_no_plan() {
    let env = setup().await;
    let (team_id, channel, ids) = coding_team(&env, "sg-yes-s", "TLys", "Beys", "").await;
    let c = plan_and_hold(&env, &team_id, &channel, "TLys", "Beys", "fix the search box").await;
    behave("TLys", "Noted.");
    let post = "The tests are green. Can I delete the old branch?";
    bot_posts(&env, &channel, (&ids[1], "Beys"), post).await;
    let gate_id = c["gate"]["gate_id"].as_str().unwrap();
    let sql = format!("UPDATE messages SET created_at = (SELECT datetime(created_at) FROM questions WHERE id = '{gate_id}') WHERE text = '{post}'");
    env.state.db.exec_raw_for_test(&sql).await.unwrap();
    say_in(&env, &channel, "Yes").await;
    settle(&env, &channel).await;
    the_plan_isnt_decided(&env, &team_id, &c, "a post in the same second").await;
    the_button_approves(&env, &team_id, &c).await;
}

/// Bot `name` says `lines` more things in the chat, put straight into the database.
async fn talks_on(env: &Env, channel: &str, name: &str, lines: usize) {
    for i in 0..lines {
        let line = NewMessage {
            channel_id: Some(channel.into()),
            direct_kwant_id: None,
            sender_role: "kwant".into(),
            sender_id: name.into(),
            text: format!("Checked file {i}."),
            reasoning_content: None,
            tool_calls: None,
            tokens_used: 0,
        };
        env.state.db.insert_message(&line).await.unwrap();
    }
}

/// The bots talk on after the post while the person is away: it still counts once it is further back than
/// the 30 messages routing reads, and than the 200 this rule reads. However the app names the chat.
#[tokio::test]
async fn a_bots_post_far_back_still_leaves_the_plan_to_its_card() {
    let env = setup().await;
    for (n, lines, names_team, to_builder) in [(1, 30, false, false), (2, 30, true, false), (3, 200, false, false), (4, 200, false, true)] {
        let (lead, dev) = (format!("TLfar{n}"), format!("Befar{n}"));
        let (team_id, channel, ids) = coding_team(&env, &format!("sg-far-{n}"), &lead, &dev, "").await;
        let c = plan_and_hold(&env, &team_id, &channel, &lead, &dev, "fix the search box").await;
        behave(&lead, "Noted.");
        behave(&dev, "Noted.");
        bot_posts(&env, &channel, (&ids[1], &dev), "The tests are green. Can I delete the old branch?").await;
        talks_on(&env, &channel, &dev, lines).await;
        let typed = if to_builder { format!("@{dev} Yes") } else { "Yes".into() };
        let mut body = json!({"channel_id": channel, "prompt": typed, "sender_id": "user"});
        if names_team {
            body["team_id"] = json!(team_id);
        }
        let (s, v) = call(&env.app, "POST", "/api/chat/send", Some(body)).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        settle(&env, &channel).await;
        let after = format!("“{typed}” {lines} lines after the post, naming the team: {names_team}");
        the_plan_isnt_decided(&env, &team_id, &c, &after).await;
        the_button_approves(&env, &team_id, &c).await;
    }
}

/// Without a bot's post, a typed "Approve" still approves after the bots talked on.
#[tokio::test]
async fn approve_typed_after_many_replies_still_approves() {
    let env = setup().await;
    let (team_id, channel, _) = coding_team(&env, "sg-many", "TLmany", "Bemany", "").await;
    plan_and_hold(&env, &team_id, &channel, "TLmany", "Bemany", "fix the search box").await;
    behave("TLmany", "Noted.");
    talks_on(&env, &channel, "Bemany", 30).await;
    say_in(&env, &channel, "Approve").await;
    settle(&env, &channel).await;
    assert_eq!(statuses(&the_change(&env, &team_id).await)[0], pair("plan", "done"));
}

/// The same when their words go to the builder, who posted the question and asked it again in its reply:
/// a message to the bot of a later step approves the Plan only while no bot has posted since the card.
#[tokio::test]
async fn words_to_the_builder_after_its_post_decide_no_plan() {
    let env = setup().await;
    let (team_id, channel, ids) = coding_team(&env, "sg-yes-b", "TLyb", "Beyb", "").await;
    let c = plan_and_hold(&env, &team_id, &channel, "TLyb", "Beyb", "fix the search box").await;
    behave("TLyb", "Noted.");
    behave("Beyb", "Noted.");
    let ask = "The tests are green. Can I delete the old branch?";
    for typed in ["Yes", "No, keep it", "@Beyb Yes"] {
        bot_posts(&env, &channel, (&ids[1], "Beyb"), ask).await;
        let reply = NewMessage {
            channel_id: Some(channel.clone()),
            direct_kwant_id: None,
            sender_role: "kwant".into(),
            sender_id: "Beyb".into(),
            text: ask.into(),
            reasoning_content: None,
            tool_calls: None,
            tokens_used: 0,
        };
        env.state.db.insert_message(&reply).await.unwrap();
        tokio::time::sleep(Duration::from_millis(1100)).await;
        let before = prompts_of("Beyb").len();
        say_in(&env, &channel, typed).await;
        settle(&env, &channel).await;
        the_plan_isnt_decided(&env, &team_id, &c, &format!("“{typed}” to the builder")).await;
        let told = prompts_of("Beyb");
        assert!(told.len() > before && told.last().unwrap().contains("waits for the person's approval on its card"), "{typed}: {told:?}");
    }
    the_button_approves(&env, &team_id, &c).await;
}

/// Bot `name`'s ordinary reply `text` in the chat, put straight into the database.
async fn replies(env: &Env, channel: &str, name: &str, text: &str, meta: Option<Value>) {
    let reply = NewMessage {
        channel_id: Some(channel.into()),
        direct_kwant_id: None,
        sender_role: "kwant".into(),
        sender_id: name.into(),
        text: text.into(),
        reasoning_content: None,
        tool_calls: None,
        tokens_used: 0,
    };
    env.state.db.insert_message_with(&reply, &MessageExtra { thread_id: None, meta }).await.unwrap();
}

const ASKS: &str = "The tests are green. Shall I delete the old branch?";

/// a-plans-ok-is-only-an-ok: another bot's ordinary reply asks the person something, so their bare answer
/// is for that bot, however the app names the chat and also when they name the bot. "Approve" says what it
/// approves, so it still does.
#[tokio::test]
async fn a_yes_to_another_bots_question_decides_no_plan() {
    let env = setup().await;
    for (n, names_team) in [(1, false), (2, true)] {
        let (lead, dev) = (format!("TLoq{n}"), format!("Beoq{n}"));
        let (team_id, channel, _) = coding_team(&env, &format!("sg-oq-{n}"), &lead, &dev, "").await;
        let c = plan_and_hold(&env, &team_id, &channel, &lead, &dev, "fix the search box").await;
        behave(&lead, "Noted.");
        behave(&dev, "Noted.");
        let say = |text: String| {
            let mut body = json!({"channel_id": channel, "prompt": text, "sender_id": "user"});
            if names_team {
                body["team_id"] = json!(team_id);
            }
            let (env, channel) = (&env, &channel);
            async move {
                let (s, v) = call(&env.app, "POST", "/api/chat/send", Some(body)).await;
                assert_eq!(s, StatusCode::OK, "{v}");
                settle(env, channel).await;
            }
        };
        for typed in ["Yes".to_string(), format!("@{dev} yes"), format!("@{dev} No, keep it")] {
            replies(&env, &channel, &dev, ASKS, None).await;
            say(typed.clone()).await;
            the_plan_isnt_decided(&env, &team_id, &c, &format!("“{typed}”, naming the team: {names_team}")).await;
        }
        say("Approve".into()).await;
        assert_eq!(statuses(&the_change(&env, &team_id).await)[0], pair("plan", "done"), "naming the team: {names_team}");
    }
}

/// What the person writes to the builder approves the Plan only when it tells it to start. A question, a
/// wait or a change leaves the card open: the builder answers, and an "ok" to its answer approves nothing.
#[tokio::test]
async fn words_that_start_nothing_leave_the_plan_waiting() {
    let env = setup().await;
    let (team_id, channel, _) = coding_team(&env, "sg-words", "TLwo", "Bewo", "").await;
    let c = plan_and_hold(&env, &team_id, &channel, "TLwo", "Bewo", "fix the search box").await;
    let gate_id = c["gate"]["gate_id"].as_str().unwrap();
    behave("TLwo", "Noted.");
    behave("Bewo", "Step 3 adds the export.");
    for typed in [
        "@Bewo what does step 3 mean?", "ok", "thanks", "ok", "@Bewo wait", "@Bewo looks good but add a test first", "@Bewo ok",
        "@Bewo go with that", "@Bewo continue working on the plan",
    ] {
        let before = prompts_of("Bewo").len();
        say_in(&env, &channel, typed).await;
        settle(&env, &channel).await;
        the_plan_isnt_decided(&env, &team_id, &c, typed).await;
        if typed.starts_with('@') {
            let told = prompts_of("Bewo");
            assert!(told.len() > before && told.last().unwrap().contains("say the card is still open"), "{typed}: {told:?}");
            let said = messages(&env, &channel).await;
            let said = said.iter().rev().find(|m| m.sender_role == "user" && m.text == typed).unwrap();
            assert!(said.meta.as_deref().is_some_and(|m| m.contains("kept_card") && m.contains(gate_id)), "{typed}: {:?}", said.meta);
        }
    }
    say_in(&env, &channel, "@Bewo go on, build it").await;
    settle(&env, &channel).await;
    assert_eq!(statuses(&the_change(&env, &team_id).await)[0], pair("plan", "done"));
    assert!(step_prompts("Bewo").iter().any(|p| p.contains("step \"Build\"")), "{:?}", step_prompts("Bewo"));
}

/// What approves a waiting Plan as before: a typed "Approve" right after the card, "build it" to the
/// builder, and "Yes" when the bot that asked for the OK asks again itself.
#[tokio::test]
async fn a_plain_ok_still_approves_the_plan() {
    let env = setup().await;
    for (n, typed, lead_asks) in [(1, "Approve", false), (2, "@Beok2 build it", false), (3, "Yes", true)] {
        let (lead, dev) = (format!("TLok{n}"), format!("Beok{n}"));
        let (team_id, channel, _) = coding_team(&env, &format!("sg-ok-{n}"), &lead, &dev, "").await;
        plan_and_hold(&env, &team_id, &channel, &lead, &dev, "fix the search box").await;
        behave(&lead, "Noted.");
        behave(&dev, "Noted.");
        if lead_asks {
            replies(&env, &channel, &lead, "The plan is above. Shall I go ahead?", None).await;
        }
        say_in(&env, &channel, typed).await;
        settle(&env, &channel).await;
        assert_eq!(statuses(&the_change(&env, &team_id).await)[0], pair("plan", "done"), "{typed}");
    }
}

/// A team of one bot: nobody else can have asked, so "Yes" is the Plan's, whatever the bot asked last.
#[tokio::test]
async fn a_yes_in_a_team_of_one_bot_still_approves() {
    let env = setup().await;
    let (team_id, channel, _) = team(&env, "sg-one", &[("TLone", "Tech Lead")]).await;
    env.state.db.set_team_instructions(&team_id, &coding_instructions()).await.unwrap();
    behave("TLone", "Plan: change the handler, then test it.\nDone: the plan is above.");
    say_in(&env, &channel, "@TLone fix the search box").await;
    wait_for("the Plan to wait", || async { changes(&env, &team_id).await.first().is_some_and(|c| !c["gate"]["gate_id"].is_null()) }).await;
    settle(&env, &channel).await;
    behave("TLone", "Noted.");
    replies(&env, &channel, "TLone", ASKS, None).await;
    say_in(&env, &channel, "Yes").await;
    settle(&env, &channel).await;
    assert_eq!(statuses(&the_change(&env, &team_id).await)[0], pair("plan", "done"));
}

/// The lead's one list of what the bots asked takes the person's answer, and the Plan's card waits on.
#[tokio::test]
async fn the_gathered_list_still_takes_the_answer() {
    let env = setup().await;
    let (team_id, channel, ids) = coding_team(&env, "sg-list", "TLli", "Beli", "").await;
    let c = plan_and_hold(&env, &team_id, &channel, "TLli", "Beli", "fix the search box").await;
    behave("TLli", "Noted.");
    replies(&env, &channel, "Beli", ASKS, None).await;
    let link = json!({"consolidated_asks": {"kwant_id": ids[0], "askers": [], "question_ids": [], "message_ids": []}});
    replies(&env, &channel, "TLli", "Two things I need from you: the branch and the week.", Some(link)).await;
    let (lead, dev) = (prompts_of("TLli").len(), prompts_of("Beli").len());
    say_in(&env, &channel, "Yes").await;
    settle(&env, &channel).await;
    the_plan_isnt_decided(&env, &team_id, &c, "“Yes” to the list").await;
    assert!(prompts_of("TLli").len() > lead && prompts_of("Beli").len() == dev, "the lead hears it");
}

/// Another bot answered the post before the person typed "Approve". kwant doesn't take that for the
/// answer to the card: the Plan isn't sent back, it waits on, and the bot that answers the person is
/// told so. The card's button approves it.
#[tokio::test]
async fn approve_typed_after_another_bot_answered_a_bots_post_sends_nothing_back() {
    let env = setup().await;
    let (team_id, channel, ids) = coding_team(&env, "sg-reply", "TLre", "Bere", "").await;
    let c = plan_and_hold(&env, &team_id, &channel, "TLre", "Bere", "fix the search box").await;
    behave("TLre", "The plan waits on its card.");
    behave("Bere", "Noted, three are open.");
    bot_posts(&env, &channel, (&ids[0], "TLre"), "@Bere three pull requests are open.").await;
    assert_eq!(prompts_of("Bere").len(), 1, "the other bot answered the post");
    the_plan_waits(&env, &team_id, &c, "the other bot's answer").await;

    tokio::time::sleep(Duration::from_millis(1100)).await;
    let before = prompts_of("TLre").len();
    say_in(&env, &channel, "Approve").await;
    settle(&env, &channel).await;
    let now = the_change(&env, &team_id).await;
    assert_eq!(statuses(&now), [pair("plan", "waiting"), pair("build", "upcoming")]);
    assert!(now["gate_note"].is_null(), "{now}");
    assert_eq!(env.state.db.get_question(c["gate"]["gate_id"].as_str().unwrap()).await.unwrap().unwrap().status, "open");
    let told = prompts_of("TLre");
    assert!(told.len() > before && told.last().unwrap().contains("waits for the person's approval on its card"), "{told:?}");

    let (s, v) = gate(&env, &team_id, c["change_id"].as_str().unwrap(), json!({"action": "approve"})).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(statuses(&v), [pair("plan", "done"), pair("build", "now")]);
    settle(&env, &channel).await;
}

/// Two approvals at once take the same lock as the turns: one moves the step, the other is a 409.
#[tokio::test]
async fn two_approvals_at_once_move_the_step_once() {
    let env = setup().await;
    let (team_id, channel, _) = coding_team(&env, "sg-race", "TLg", "Beg", "").await;
    let c = plan_and_hold(&env, &team_id, &channel, "TLg", "Beg", "fix the date picker").await;
    let change_id = c["change_id"].as_str().unwrap().to_string();
    behave("TLg.answer", "Thanks.");
    // The Build's turn kwnt starts after the approval (fw-next-step-starts), without handing it on
    behave("TLg.next", "Beg builds it next.");
    let body = json!({"action": "approve"});
    let (a, b) = tokio::join!(gate(&env, &team_id, &change_id, body.clone()), gate(&env, &team_id, &change_id, body.clone()));
    let mut codes = [a.0, b.0];
    codes.sort();
    assert_eq!(codes, [StatusCode::OK, StatusCode::CONFLICT], "{a:?} {b:?}");
    settle(&env, &channel).await;
    assert_eq!(statuses(&the_change(&env, &team_id).await), [pair("plan", "done"), pair("build", "now")]);
    let answers = prompts_of("TLg").iter().filter(|p| p.contains("[The user answered the question you asked earlier]")).count();
    assert_eq!(answers, 1, "the lead carries on once");
}

/// A change saved before df3b, with no stop choice, stops before the build like the default.
#[tokio::test]
async fn an_old_change_without_a_stop_choice_stops_before_the_build() {
    let env = setup().await;
    let (team_id, channel, ids) = coding_team(&env, "sg-old", "TLh", "Beh", "never").await;
    let step = |id: &str, status: &str| StepState { id: id.into(), status: status.into(), file_path: None, since: None };
    env.state
        .db
        .create_framework_change(&NewChange {
            team_id: team_id.clone(),
            lead_bot_id: ids[0].clone(),
            context_id: channel.clone(),
            message_id: None,
            title: "fix the share button".into(),
            framework_id: "kwant".into(),
            stop_mode: String::new(),
            path: "all".into(),
            path_by: "person".into(),
            fallback_reason: None,
            steps: vec![step("plan", "now"), step("build", "upcoming")],
        })
        .await
        .unwrap();
    let c = plan_and_hold(&env, &team_id, &channel, "TLh", "Beh", "go on").await;
    assert_eq!(c["title"], "fix the share button", "the person's message joined the open change");
    assert_eq!(statuses(&c), [pair("plan", "waiting"), pair("build", "upcoming")]);
    assert_eq!(c["gate"]["hint"], "Approve and Beh starts building. Ask for changes and TLh rewrites it.");
    assert_eq!(refusals(&env, &channel).await, ["Not sent to Beh: the Plan waits for approval first"]);
}

/// The builder still answers `asked` when the lead's Plan starts to wait for the person. They wrote
/// `before` to the builder before the Plan was there, or `after` once it waited; that message's turn
/// starts only when the builder's reply is out. The change then.
async fn plan_while_the_builder_answers(env: &Env, name: &str, lead: &str, dev: &str, before: Option<&str>, after: Option<&str>) -> Value {
    let (team_id, channel, _) = coding_team(env, name, lead, dev, "").await;
    let release = env._tmp.path().join("builder-may-end");
    behave(dev, &format!("WAIT:{}\nIt listens on 8080.", release.display()));
    say_in(env, &channel, &format!("@{dev} which port does the server use?")).await;
    wait_for("the builder's first turn", || async { prompts_of(dev).len() == 1 }).await;
    if let Some(text) = before {
        say_in(env, &channel, &format!("@{dev} {text}")).await;
    }
    behave(lead, &format!("Plan: change the handler, then test it.\n@{dev} please build it.\nDone: the plan is above."));
    say_in(env, &channel, &format!("@{lead} fix the date picker")).await;
    wait_for("the Plan to wait", || async { changes(env, &team_id).await.first().is_some_and(|c| !c["gate"]["gate_id"].is_null()) }).await;
    if let Some(text) = after {
        // A message's time is saved in whole seconds
        tokio::time::sleep(Duration::from_millis(1100)).await;
        say_in(env, &channel, &format!("@{dev} {text}")).await;
    }
    assert_eq!(prompts_of(dev).len(), 1, "the builder still answers the first message");
    std::fs::write(&release, "").unwrap();
    wait_for("the builder's second turn", || async { prompts_of(dev).len() >= 2 }).await;
    settle(env, &channel).await;
    the_change(env, &team_id).await
}

/// Asking the builder to go on approves the waiting Plan, also when that message had to wait for the
/// builder's reply to an earlier one.
#[tokio::test]
async fn going_on_to_a_busy_builder_approves_the_plan() {
    let env = setup().await;
    let c = plan_while_the_builder_answers(&env, "sg-late", "TLx", "Bex", None, Some("build it now")).await;
    assert_eq!(statuses(&c)[0], pair("plan", "done"), "{c}");
    assert!(c["gate"].is_null(), "{c}");
    assert!(step_prompts("Bex").iter().any(|p| p.contains("step \"Build\"")), "{:?}", step_prompts("Bex"));
}

/// A message from before the Plan was there approves nothing: the person hadn't seen it.
#[tokio::test]
async fn a_message_from_before_the_plan_does_not_approve_it() {
    let env = setup().await;
    let c = plan_while_the_builder_answers(&env, "sg-early", "TLy", "Bey", Some("build it now"), None).await;
    assert_eq!(statuses(&c), [pair("plan", "waiting"), pair("build", "upcoming")]);
    assert!(!c["gate"]["gate_id"].is_null(), "the card still asks: {c}");
    assert!(prompts_of("Bey")[1].contains("waits for the person's approval on its card"), "{:?}", prompts_of("Bey"));
}

/// Dismisses the card `gate_id` as the person does in the chat.
async fn dismiss(env: &Env, gate_id: &str) {
    let (s, v) = call(&env.app, "POST", &format!("/api/questions/{gate_id}/cancel"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
}

/// kwant asks the Plan's card in the lead's name; dismissing it is the person's, whether kwant's own
/// sign-in is on or off (`never`).
#[tokio::test]
async fn only_the_person_dismisses_the_plans_card() {
    let env = setup().await;
    let (team_id, channel, ids) = coding_team(&env, "sg-lead-dis", "TLld", "Beld", "").await;
    let c = plan_and_hold(&env, &team_id, &channel, "TLld", "Beld", "fix the search box").await;
    let gate_id = c["gate"]["gate_id"].as_str().unwrap();
    let scope = SelfScope { kwant_id: ids[0].clone(), kwant_name: "TLld".into(), turn_id: Some("t-sg-lead-dis".into()), ..Default::default() };
    env.state.self_tools.lock().await.insert("turn-token-sg-lead-dis".into(), scope);
    let mut open = env.state.clone();
    open.api_token = Arc::new(ApiToken::for_tests("stage-gates-test-token-0123456789", Require::Never, open.config.port));
    for (app, what) in [(env.app.clone(), "the default"), (create_router(open), "never")] {
        let (s, v) = call_as(&app, "POST", &format!("/api/questions/{gate_id}/cancel"), None, Some("turn-token-sg-lead-dis")).await;
        assert_eq!((s, v["code"].as_str()), (StatusCode::FORBIDDEN, Some("not_the_asker")), "{what}: {v}");
        settle(&env, &channel).await;
        the_plan_waits(&env, &team_id, &c, what).await;
        assert!(prompts_of("Beld").is_empty(), "{what}: the builder still waits");
    }

    dismiss(&env, gate_id).await;
    assert_eq!(env.state.db.get_question(gate_id).await.unwrap().unwrap().status, "cancelled");
}

/// Ada's decision 1: the person dismissed the chat card, then approves in the app. Dismissing isn't
/// an answer (the Plan still waits); the approve moves it on and the lead carries on from it all
/// the same, so the change doesn't stall. The card stays dismissed.
#[tokio::test]
async fn approve_after_the_card_was_dismissed_still_resumes_the_lead() {
    let env = setup().await;
    let (team_id, channel, _) = coding_team(&env, "sg-dis", "TLi", "Bei", "").await;
    let c = plan_and_hold(&env, &team_id, &channel, "TLi", "Bei", "fix the signup form").await;
    let change_id = c["change_id"].as_str().unwrap().to_string();
    let gate_id = c["gate"]["gate_id"].as_str().unwrap().to_string();

    dismiss(&env, &gate_id).await;
    settle(&env, &channel).await;
    let c = the_change(&env, &team_id).await;
    assert_eq!(statuses(&c), [pair("plan", "waiting"), pair("build", "upcoming")], "dismissing the card isn't an answer");
    assert_eq!(c["gate"]["gate_id"], gate_id.as_str(), "{c}");
    assert!(prompts_of("Bei").is_empty());

    behave("TLi.answer", "Approved, so: @Bei please build it.");
    behave("Bei", "Built it.\ntest result: ok. 2 passed; 0 failed\nDone: the form works.");
    behave("TLi.resume", "Done: Bei built it and the tests pass.");
    let (s, v) = gate(&env, &team_id, &change_id, json!({"action": "approve"})).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(statuses(&v), [pair("plan", "done"), pair("build", "now")]);
    assert!(v["gate"].is_null(), "{v}");
    assert_eq!(env.state.db.get_question(&gate_id).await.unwrap().unwrap().status, "cancelled", "the card stays dismissed");

    wait_for("Bei's Build block", || async { !step_prompts("Bei").is_empty() }).await;
    wait_for("the lead's resume", || async { lead_resumed("TLi") }).await;
    settle(&env, &channel).await;
    let answered = prompts_of("TLi").iter().filter(|p| p.contains("[The user answered the question you asked earlier]") && p.contains("Answer: Approve")).count();
    assert_eq!(answered, 1, "the lead carried on from the approve once");
    let c = the_change(&env, &team_id).await;
    assert_eq!(statuses(&c), [pair("plan", "done"), pair("build", "done")]);
    assert!(!c["closed_at"].is_null(), "{c}");
}

/// The person pressed Stop on a reply, then approves a card they had dismissed. That writes nothing in
/// the chat, but it is their word to go on: the next step starts once.
#[tokio::test]
async fn approve_after_a_stop_and_a_dismissed_card_starts_the_next_step() {
    let env = setup().await;
    let (team_id, channel, _) = coding_team(&env, "sg-stop", "TLs", "Bes", "").await;
    let c = plan_and_hold(&env, &team_id, &channel, "TLs", "Bes", "fix the print view").await;
    let change_id = c["change_id"].as_str().unwrap().to_string();
    dismiss(&env, c["gate"]["gate_id"].as_str().unwrap()).await;
    settle(&env, &channel).await;
    let line = NewMessage {
        channel_id: Some(channel.clone()),
        direct_kwant_id: None,
        sender_role: "kwant".into(),
        sender_id: "TLs".into(),
        text: "You stopped this reply.".into(),
        reasoning_content: None,
        tool_calls: None,
        tokens_used: 0,
    };
    let meta = json!({"kind": "stopped_by_person", "pressed": true});
    env.state.db.insert_message_with(&line, &MessageExtra { thread_id: None, meta: Some(meta) }).await.unwrap();

    behave("TLs.answer", "Thanks.");
    behave("TLs.next", "Bes builds it next.");
    let (s, v) = gate(&env, &team_id, &change_id, json!({"action": "approve"})).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let next = || prompts_of("TLs").iter().filter(|p| p.contains("step is next")).count();
    wait_for("the Build's turn", || async { next() > 0 }).await;
    settle(&env, &channel).await;
    assert_eq!(next(), 1, "the Build starts once");
    assert_eq!(statuses(&the_change(&env, &team_id).await), [pair("plan", "done"), pair("build", "now")]);
}

/// Ada's decision 1, ask for changes: after a dismissed card the note still reaches the lead,
/// which rewrites its Plan, and the builder still waits.
#[tokio::test]
async fn ask_changes_after_the_card_was_dismissed_still_reaches_the_lead() {
    let env = setup().await;
    let (team_id, channel, _) = coding_team(&env, "sg-dis2", "TLk", "Bek", "").await;
    let c = plan_and_hold(&env, &team_id, &channel, "TLk", "Bek", "clean up the old logs").await;
    let change_id = c["change_id"].as_str().unwrap().to_string();
    let gate_id = c["gate"]["gate_id"].as_str().unwrap().to_string();
    dismiss(&env, &gate_id).await;
    settle(&env, &channel).await;

    behave("TLk.answer", "Rewriting the plan.");
    let before = prompts_of("TLk").len();
    let (s, v) = gate(&env, &team_id, &change_id, json!({"action": "ask_changes", "note": "Keep a week of logs"})).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(statuses(&v), [pair("plan", "now"), pair("build", "upcoming")]);
    assert_eq!(v["gate_note"], "Keep a week of logs");

    wait_for("the lead's next turn", || async { prompts_of("TLk").len() > before }).await;
    settle(&env, &channel).await;
    let last = prompts_of("TLk").pop().unwrap();
    assert!(last.contains("Answer: Keep a week of logs"), "the lead carried on from the note: {last}");
    assert!(last.contains("The person asked for changes to this step: “Keep a week of logs”"), "{last}");
    assert!(prompts_of("Bek").is_empty(), "the builder still waits");
    assert_eq!(env.state.db.get_question(&gate_id).await.unwrap().unwrap().status, "cancelled");
}

/// Ada's decision 2: a change left waiting for a day is ended by the person's next request, and
/// its card goes with it: dismissed, nothing waits on it, and it can't be answered into nothing.
/// The new request starts its own change on the Plan.
#[tokio::test]
async fn a_new_request_ending_a_stale_change_dismisses_its_card() {
    let env = setup().await;
    let (team_id, channel, _) = coding_team(&env, "sg-stale", "TLl", "Bel", "").await;
    let c = plan_and_hold(&env, &team_id, &channel, "TLl", "Bel", "fix the invoice total").await;
    let change_id = c["change_id"].as_str().unwrap().to_string();
    let gate_id = c["gate"]["gate_id"].as_str().unwrap().to_string();
    let open_on_card = |w: &Vec<kwnt::db::waiting::WaitingItem>| w.iter().any(|w| w.question_id.as_deref() == Some(gate_id.as_str()));
    assert!(open_on_card(&env.state.db.list_waiting(None).await.unwrap()), "the card waits on the person");

    let mut old = env.state.db.framework_change(&change_id).await.unwrap().unwrap();
    old.updated_at = chrono::Utc::now() - chrono::Duration::hours(25);
    env.state.db.update_framework_change(&old).await.unwrap();
    behave("TLl", "Looking at the chart first.");
    let before = prompts_of("TLl").len();
    say_in(&env, &channel, "@TLl fix the dashboard chart").await;
    wait_for("TLl's next turn", || async { prompts_of("TLl").len() > before }).await;
    settle(&env, &channel).await;

    let list = changes(&env, &team_id).await;
    assert_eq!(list.len(), 2, "{list:?}");
    let old = list.iter().find(|c| c["change_id"] == change_id.as_str()).unwrap();
    assert!(!old["closed_at"].is_null(), "{old}");
    assert!(old["gate"].is_null(), "{old}");
    assert_eq!(statuses(old), [pair("plan", "waiting"), pair("build", "skipped")]);
    let q = env.state.db.get_question(&gate_id).await.unwrap().unwrap();
    assert_eq!(q.status, "cancelled", "the card closed with its change");
    assert!(q.answer.is_none());
    let waiting = env.state.db.list_waiting(None).await.unwrap();
    assert!(!open_on_card(&waiting), "nothing waits on the card: {waiting:?}");

    // The card can't be answered, and the old change can't be approved
    let (s, v) = call(&env.app, "POST", &format!("/api/questions/{gate_id}/answer"), Some(json!({"choice": 0}))).await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    let (s, v) = gate(&env, &team_id, &change_id, json!({"action": "approve"})).await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    assert_eq!(v["error"], "this change has ended");
    assert!(prompts_of("Bel").is_empty());

    let new = list.iter().find(|c| c["change_id"] != change_id.as_str()).unwrap();
    assert_eq!(new["title"], "fix the dashboard chart");
    assert!(new["closed_at"].is_null() && new["gate"].is_null(), "{new}");
    assert_eq!(statuses(new), [pair("plan", "now"), pair("build", "upcoming")]);
}

/// fw-next-step-starts (#1784): approve, and the lead's turn on the answer doesn't hand the Build
/// on. The lead gets one more turn that does, and the builder builds; nobody nudges anyone.
#[tokio::test]
async fn after_approve_the_build_is_handed_on_even_when_the_answer_turn_forgets() {
    let env = setup().await;
    let (team_id, channel, ids) = coding_team(&env, "sg-next", "NxM", "NxN", "").await;
    let c = plan_and_hold(&env, &team_id, &channel, "NxM", "NxN", "fix the export button").await;
    assert_eq!(statuses(&c), [pair("plan", "waiting"), pair("build", "upcoming")]);
    behave("NxM.answer", "Thanks, approved.");
    behave("NxM.next", "@NxN please build it.");
    behave("NxN", "Built it.\ntest result: ok. 3 passed; 0 failed\nDone: the export button works.");
    behave("NxM.resume", "NxN built it and the tests pass.");
    let change_id = c["change_id"].as_str().unwrap().to_string();
    let (s, v) = gate(&env, &team_id, &change_id, json!({"action": "approve"})).await;
    assert_eq!(s, StatusCode::OK, "{v}");

    wait_for("NxN's Build block", || async { !step_prompts("NxN").is_empty() }).await;
    wait_for("the lead's resume", || async { lead_resumed("NxM") }).await;
    settle(&env, &channel).await;
    let next: Vec<String> = prompts_of("NxM").into_iter().filter(|p| p.contains("step is next")).collect();
    assert_eq!(next.len(), 1, "one turn hands the Build on: {next:?}");
    assert!(next[0].contains("@NxN"), "{}", next[0]);
    assert_eq!(step_prompts("NxN").len(), 1, "the builder gets the Build block once");
    let d = env.state.db.list_delegations(Some(&ids[0]), None, 20).await.unwrap();
    assert!(d.iter().any(|d| d.specialist_kwant_id == ids[1]), "the lead handed the Build on");
    let c = the_change(&env, &team_id).await;
    assert_eq!(statuses(&c), [pair("plan", "done"), pair("build", "done")]);
    assert!(!c["closed_at"].is_null(), "{c}");
}

/// Where a change with several bots stands, for a wait that ran out: its steps, gate and drive, the
/// chat, the hand-offs and the refused ones, what still runs, and the prompts each of `bots` got.
async fn where_it_stands(env: &Env, channel: &str, change_id: &str, bots: &[(&str, &str)]) -> String {
    let c = env.state.db.framework_change(change_id).await.unwrap().expect("the change");
    let steps: Vec<String> = c.steps.iter().map(|s| format!("{} {}", s.id, s.status)).collect();
    let name = |id: &str| bots.iter().find(|(_, b)| *b == id).map_or(id.to_string(), |(n, _)| n.to_string());
    let mut out = format!("steps: {}\nclosed: {:?}\ngate: {:?}\ndrive: {:?}\n", steps.join(", "), c.closed_at, c.gate, c.drive);
    out += &format!("still runs: {:?}\nrefused: {:?}\nhand-offs:\n", running(env, channel).await, refusals(env, channel).await);
    for d in env.state.db.list_delegations(None, None, 50).await.unwrap() {
        out += &format!("  {} to {}: {} {:?} {:?}\n", name(&d.lead_kwant_id), name(&d.specialist_kwant_id), d.status, d.task, d.error);
    }
    out += "prompts:\n";
    for (n, _) in bots {
        let all = prompts_of(n);
        let next = all.iter().filter(|p| p.contains("step is next")).count();
        out += &format!("  {n}: {} in all, {} for a step, {next} to start the next step\n", all.len(), step_prompts(n).len());
    }
    out += "the chat:\n";
    for m in messages(env, channel).await {
        out += &format!("  {}: {:?}\n", name(&m.sender_id), m.text);
    }
    out
}

/// last-review-gets-its-fix, with three bots: the reviewer's third round still found something, in
/// `never`. The lead hands the last fix to the builder, no review follows, and Finish says so.
#[tokio::test]
async fn the_last_fix_is_handed_to_the_builder_and_finish_follows() {
    let env = setup().await;
    // Roles go by a preset's exact title. With any other one Rvz has no role, the lead covers the
    // review, and Rvz's reply ends no step
    let (team_id, channel, ids) = team(&env, "sg-lastfix", &[("TLz", "Tech Lead"), ("Bez", "Backend Engineer"), ("Rvz", "QA & Test Engineer")]).await;
    env.state.db.set_team_framework(&team_id, Some("superpowers"), Some("never")).await.unwrap();
    let (_, t) = call(&env.app, "GET", &format!("/api/teams/{team_id}"), None).await;
    assert_eq!(t["missing_roles"], json!([]), "a bot for every role: {}", t["hats"]);
    let steps = [("brainstorm", "done"), ("plan", "done"), ("build", "done"), ("review", "now"), ("finish", "upcoming")];
    let new = NewChange {
        team_id: team_id.clone(),
        lead_bot_id: ids[0].clone(),
        context_id: channel.clone(),
        message_id: None,
        title: "fix the login button".into(),
        framework_id: "superpowers".into(),
        stop_mode: "never".into(),
        path: "all".into(),
        path_by: "person".into(),
        fallback_reason: None,
        steps: steps.iter().map(|(id, status)| StepState { id: id.to_string(), status: status.to_string(), file_path: None, since: None }).collect(),
    };
    let c = env.state.db.create_framework_change(&new).await.unwrap();
    let drive = DriveState { review_rounds: 3, findings: Some("1 important".into()), ..Default::default() };
    env.state.db.set_framework_change_drive(&c.change_id, &drive).await.unwrap();
    let bots = [("TLz", ids[0].as_str()), ("Bez", ids[1].as_str()), ("Rvz", ids[2].as_str())];
    let stands = || where_it_stands(&env, &channel, &c.change_id, &bots);
    behave("Rvz", "The retry has no test.\nDone: reviewed lin-x, 0 critical, 1 important, 9 minor");
    behave("TLz.next", "@Bez over to you.");
    behave("TLz.resume", "Thanks, noted.");
    // The last fix ends only once the lead has other words for Finish: the same line again is a
    // repeat, which is refused
    let release = env._tmp.path().join("last-fix-may-end");
    behave("Bez", &format!("WAIT:{}\nIt works. test result: ok. 3 passed; 0 failed\nDone: on lin-x.", release.display()));
    say_in(&env, &channel, "@Rvz go on with the review").await;
    let reached = came_true(|| async { !step_prompts("Bez").is_empty() }).await;
    assert!(reached, "timed out waiting for the last fix to reach the builder\n{}", stands().await);
    behave("TLz.next", "@Bez please finish the branch.");
    std::fs::write(&release, "").unwrap();
    let ended = came_true(|| async { !the_change(&env, &team_id).await["closed_at"].is_null() }).await;
    assert!(ended, "timed out waiting for the change to end\n{}", stands().await);
    // The lead hears each hand-off's result: the last fix's, then Finish's
    let heard = || prompts_of("TLz").iter().filter(|p| p.contains("finished the task you delegated") || p.contains("tasks you delegated have ended")).count();
    let resumed = came_true(|| async { heard() >= 2 }).await;
    assert!(resumed, "timed out waiting for the lead's second resume\n{}", stands().await);
    let quiet = came_true(|| async { running(&env, &channel).await.is_empty() }).await;
    assert!(quiet, "timed out waiting for the chat's dispatches to end\n{}", stands().await);
    settle(&env, &channel).await;
    assert!(statuses(&the_change(&env, &team_id).await).iter().all(|(_, s)| s == "done"));
    assert_eq!(refusals(&env, &channel).await, Vec::<String>::new(), "both hand-offs went out");
    assert!(env.state.db.list_questions(None, Some(&channel), None).await.unwrap().is_empty(), "nothing was asked");
    let built = step_prompts("Bez");
    assert_eq!(built.len(), 2, "the last fix, then Finish: {built:?}");
    assert!(built[0].contains("step \"Build\"") && built[0].contains("This is the last fix") && built[0].contains("The retry has no test"), "{}", built[0]);
    assert!(built[1].contains("step \"Finish\"") && built[1].contains("wasn't reviewed again. Say so in your reply"), "{}", built[1]);
    assert_eq!(step_prompts("Rvz").len(), 1, "no further review");
}
