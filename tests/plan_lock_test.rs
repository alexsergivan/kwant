//! fw-no-build-before-ok (#1782): with stop "before build", kwant itself refuses a Claude CLI
//! turn's code edits and commits until the person approves the plan, through the turn's own
//! permission checks (the permission prompt tool and the PreToolUse hook), not only the prompt.
//!
//! A fake claude CLI on PATH answers as the bot named in its system prompt ("You are <name>, …")
//! from files under `$KWNT_TEST_BEHAVE` (`<name>`, `<name>.answer` after the person's card,
//! `<name>.resume` after hand-offs, `<name>.decide` for a held reply's decided reply). A reply whose first line is `WAIT:<file>` holds the turn open
//! until that file exists: meanwhile the test asks kwant about tool calls the way claude does, with
//! the turn's own permission token. Every bot here has approvals off, so a call the plan lock
//! doesn't refuse is allowed without a card. Its own test binary: it changes PATH.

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

const FAKE_CLAUDE: &str = r#"#!/bin/sh
case "$1" in
  auth) echo '{"loggedIn":true}'; exit 0 ;;
esac
for a; do last="$a"; done
me=$(printf '%s\n' "$@" | sed -n 's/.*You are \([A-Za-z0-9]*\), .*/\1/p' | head -n 1)
printf '%s\n' "$@" > "$KWNT_TEST_PROMPTS/$me-$(date +%s%N)"
file="$KWNT_TEST_BEHAVE/$me"
case "$last" in
  *"finished the task you delegated"*|*"tasks you delegated have ended"*) [ -f "$file.resume" ] && file="$file.resume" ;;
  *"answered the question you asked earlier"*) [ -f "$file.answer" ] && file="$file.answer" ;;
  *"[Decide first]"*) [ -f "$file.decide" ] && file="$file.decide" ;;
esac
if [ ! -f "$file" ]; then
  echo '{"type":"result","is_error":false,"num_turns":1,"result":"Done."}'
  exit 0
fi
first=$(head -n 1 "$file")
case "$first" in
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
    root: PathBuf,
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
        exe::write_executable(bin.join("claude"), FAKE_CLAUDE);
        std::env::set_var("KWNT_TEST_PROMPTS", &prompts);
        std::env::set_var("KWNT_TEST_BEHAVE", &behave);
        std::env::set_var("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()));
        Dirs { root, prompts, behave }
    })
}

fn behave(name: &str, reply: &str) {
    std::fs::write(dirs().behave.join(name), reply).unwrap();
}

/// A file whose existence ends a `WAIT:` turn.
fn release_file(name: &str) -> PathBuf {
    dirs().root.join(format!("release-{name}"))
}

fn release(name: &str) {
    std::fs::write(release_file(name), "go").unwrap();
}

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

/// One request; a permission call that waits for a card instead of answering fails the test.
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
    _tmp: tempfile::TempDir,
}

async fn setup() -> Env {
    dirs();
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let db = Database::init(&data).await.unwrap();
    db.set_setting("mission_board", "false").await.unwrap();
    db.set_setting("keep_going_turns", "0").await.unwrap();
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
    let id = v["id"].as_str().or(v["kwant"]["id"].as_str()).unwrap().to_string();
    // No approval cards in these tests: what the plan lock doesn't refuse is allowed
    env.state.db.set_kwant_approvals(&id, "off").await.unwrap();
    id
}

/// A coding team `name` led by `lead` (Tech Lead) with `dev` (Backend Engineer), on Framework
/// `framework` (None: kwant default) with stop choice `stop_mode`. Returns the team, its chat and
/// the bot ids.
async fn coding_team(env: &Env, name: &str, lead: &str, dev: &str, framework: Option<&str>, stop_mode: &str) -> (String, String, Vec<String>) {
    let ids = vec![add_bot(env, lead, "Tech Lead").await, add_bot(env, dev, "Backend Engineer").await];
    let (s, v) = call(&env.app, "POST", "/api/teams", Some(json!({"name": name, "lead_kwant_id": ids[0], "member_kwants": ids}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let team_id = v["id"].as_str().or(v["team"]["id"].as_str()).expect("the team's id").to_string();
    let (_, channels) = call(&env.app, "GET", "/api/channels", None).await;
    let channel = channels.as_array().unwrap().iter().find(|c| c["name"] == format!("team-{name}").as_str()).unwrap()["id"].as_str().unwrap().to_string();
    env.state.db.set_team_instructions(&team_id, &templates::get("coding").expect("the coding template").instructions).await.unwrap();
    env.state.db.set_team_framework(&team_id, framework, Some(stop_mode)).await.unwrap();
    (team_id, channel, ids)
}

async fn say_in(env: &Env, channel: &str, prompt: &str) {
    let (s, v) = call(&env.app, "POST", "/api/chat/send", Some(json!({"channel_id": channel, "prompt": prompt, "sender_id": "user"}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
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
async fn running(env: &Env, channel: &str) -> Vec<String> {
    let turns = &env.state.turns;
    let mut what: Vec<String> = turns.active_turns().iter().map(|t| format!("{} turn of {} in {}", t.state, t.kwant_id, t.context_id)).collect();
    if turns.has_job(channel) {
        what.push(format!("a job holding the chat: {:?}", turns.job_keys_holding(channel)));
    }
    for d in env.state.db.list_delegations(None, None, 200).await.unwrap() {
        if d.origin_channel_id.as_deref() == Some(channel) && turns.has_job(&d.id) {
            what.push(format!("the hand-off to {} ({})", d.specialist_kwant_id, d.status));
        }
    }
    what
}

async fn settle(env: &Env, channel: &str) {
    wait_for("the chat's dispatches to end", || async { running(env, channel).await.is_empty() }).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
}

/// The running turn of bot `kwant_id`: its permission token and folder, as claude is given them.
async fn turn_of(env: &Env, kwant_id: &str) -> (String, PathBuf) {
    for _ in 0..300 {
        let found = env.state.mcp_sessions.lock().await.iter().find(|(_, s)| s.kwant_id == kwant_id).map(|(t, s)| (t.clone(), s.cwd.clone()));
        if let Some((token, cwd)) = found {
            let cwd = cwd.expect("the turn runs in a folder");
            std::fs::create_dir_all(&cwd).unwrap();
            return (token, cwd);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("timed out waiting for {kwant_id}'s turn to ask kwant about its tools");
}

/// [`turn_of`] for a turn of bot `kwant_id` other than `turn_id`.
async fn turn_of_other_than(env: &Env, kwant_id: &str, turn_id: &str) -> (String, PathBuf) {
    for _ in 0..300 {
        let found = env.state.mcp_sessions.lock().await.iter().find(|(_, s)| s.kwant_id == kwant_id && s.turn_id != turn_id).map(|(t, s)| (t.clone(), s.cwd.clone()));
        if let Some((token, cwd)) = found {
            let cwd = cwd.expect("the turn runs in a folder");
            std::fs::create_dir_all(&cwd).unwrap();
            return (token, cwd);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("timed out waiting for another turn of {kwant_id}");
}

/// What kwant answers claude's permission prompt for `tool` with `input` (`{"behavior": …}`).
async fn ask(env: &Env, token: &str, tool: &str, input: Value) -> Value {
    let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": "approve", "arguments": {"tool_name": tool, "input": input, "tool_use_id": "tu_plan_lock"}}});
    let (s, v) = call(&env.app, "POST", &format!("/api/mcp/permission/{token}"), Some(body)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    serde_json::from_str(v["result"]["content"][0]["text"].as_str().expect("a decision")).unwrap()
}

/// What kwant's PreToolUse hook answers for `tool` with `input` (`Null`: nothing, the call goes on).
async fn hook(env: &Env, token: &str, tool: &str, input: Value, cwd: &Path) -> Value {
    let body = json!({"hook_event_name": "PreToolUse", "tool_name": tool, "tool_input": input, "tool_use_id": "tu_plan_lock_hook", "cwd": cwd});
    let (s, v) = call(&env.app, "POST", &format!("/api/mcp/permission/{token}/hook"), Some(body)).await;
    assert!(s.is_success(), "{s} {v}");
    v
}

fn write(path: &Path) -> Value {
    json!({"file_path": path, "content": "print('hi')\n"})
}

fn denied_for_the_plan(d: &Value) {
    assert_eq!(d["behavior"], "deny", "{d}");
    assert!(d["message"].as_str().unwrap_or("").contains("hasn't approved the plan"), "{d}");
}

fn allowed(d: &Value) {
    assert_eq!(d["behavior"], "allow", "{d}");
}

async fn the_change(env: &Env, team_id: &str) -> Value {
    let (s, v) = call(&env.app, "GET", &format!("/api/teams/{team_id}/changes"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let list = v.as_array().cloned().expect("a list of changes");
    assert_eq!(list.len(), 1, "{list:?}");
    list[0].clone()
}

/// The brief's test: kwant default, before_build. While the Plan waits, the lead's turn may read
/// but not edit `src/` or commit, through the permission prompt and the PreToolUse hook (which
/// beats claude's own allow rules). After the person approves, the builder's turn may.
#[tokio::test]
async fn before_build_refuses_code_and_commits_until_the_plan_is_approved() {
    let env = setup().await;
    let (team_id, channel, ids) = coding_team(&env, "pl-bb", "Nbla", "Nbda", None, "before_build").await;
    behave("Nbla", &format!("WAIT:{}\nPlan: change the handler, then test it.\n@Nbda please build it.\nDone: the plan is above.", release_file("Nbla").display()));
    say_in(&env, &channel, "@Nbla fix the login button").await;
    let (token, folder) = turn_of(&env, &ids[0]).await;

    let app = folder.join("src/app.py");
    denied_for_the_plan(&ask(&env, &token, "Write", write(&app)).await);
    denied_for_the_plan(&ask(&env, &token, "Edit", json!({"file_path": app, "old_string": "a", "new_string": "b"})).await);
    denied_for_the_plan(&ask(&env, &token, "Bash", json!({"command": "git commit -am 'Fix the login button'"})).await);
    denied_for_the_plan(&ask(&env, &token, "Bash", json!({"command": "git add src/app.py && git commit -m fix"})).await);
    denied_for_the_plan(&ask(&env, &token, "Bash", json!({"command": "echo fix > src/app.py"})).await);
    // The hook says no too, so an allow rule in the person's own claude settings can't let it through
    let h = hook(&env, &token, "Write", write(&app), &folder).await;
    assert_eq!(h["hookSpecificOutput"]["permissionDecision"], "deny", "{h}");
    assert!(h["hookSpecificOutput"]["permissionDecisionReason"].as_str().unwrap_or("").contains("hasn't approved the plan"), "{h}");
    // Reading and looking around go on as usual
    allowed(&ask(&env, &token, "Read", json!({"file_path": folder.join("README.md")})).await);
    allowed(&ask(&env, &token, "Bash", json!({"command": "git status"})).await);
    assert!(hook(&env, &token, "Read", json!({"file_path": folder.join("README.md")}), &folder).await.is_null());

    release("Nbla");
    settle(&env, &channel).await;
    let c = the_change(&env, &team_id).await;
    assert_eq!(c["steps"][0]["status"], "waiting", "{c}");
    assert!(prompts_of("Nbda").is_empty(), "the builder doesn't start before the approval");

    // The person approves: the builder's turn may write src/ and commit
    behave("Nbla.answer", "Approved, so: @Nbda please build it.");
    behave("Nbla.resume", "Done: Nbda built it and the tests pass.");
    behave("Nbda", &format!("WAIT:{}\nBuilt it.\ntest result: ok. 4 passed; 0 failed\nDone: the login button works.", release_file("Nbda").display()));
    let change_id = c["change_id"].as_str().unwrap().to_string();
    let (s, v) = call(&env.app, "POST", &format!("/api/teams/{team_id}/changes/{change_id}/gate"), Some(json!({"action": "approve"}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (token, folder) = turn_of(&env, &ids[1]).await;
    allowed(&ask(&env, &token, "Write", write(&folder.join("src/app.py"))).await);
    allowed(&ask(&env, &token, "Bash", json!({"command": "git add src/app.py && git commit -m 'Fix the login button'"})).await);
    assert!(hook(&env, &token, "Write", write(&folder.join("src/app.py")), &folder).await.is_null());
    release("Nbda");
    wait_for("the lead's resume", || async {
        prompts_of("Nbla").iter().any(|p| p.contains("tasks you delegated have ended") || p.contains("finished the task you delegated"))
    })
    .await;
    settle(&env, &channel).await;
}

/// "never" keeps its meaning: no stop, so the lead's own turn may write code as before.
#[tokio::test]
async fn never_leaves_code_edits_alone() {
    let env = setup().await;
    let (_team_id, channel, ids) = coding_team(&env, "pl-never", "Nblb", "Nbdb", None, "never").await;
    behave("Nblb", &format!("WAIT:{}\nPlan: change the footer.\nDone: changed it.", release_file("Nblb").display()));
    say_in(&env, &channel, "@Nblb fix the footer").await;
    let (token, folder) = turn_of(&env, &ids[0]).await;
    allowed(&ask(&env, &token, "Write", write(&folder.join("src/footer.py"))).await);
    assert!(hook(&env, &token, "Write", write(&folder.join("src/footer.py")), &folder).await.is_null());
    release("Nblb");
    settle(&env, &channel).await;
}

/// The brief's Spec Kit test: before the stop, Specify's documents may be written under
/// `specs/<feature>/` and `.specify/`, and code may not.
#[tokio::test]
async fn spec_kit_writes_its_specs_before_the_stop_but_no_code() {
    let env = setup().await;
    let (_team_id, channel, ids) = coding_team(&env, "pl-speckit", "Nblc", "Nbdc", Some("spec-kit"), "before_build").await;
    behave("Nblc", &format!("WAIT:{}\nSpec written for your read.\nDone: spec at specs/001-todo/spec.md", release_file("Nblc").display()));
    say_in(&env, &channel, "@Nblc add a todo list").await;
    let (token, folder) = turn_of(&env, &ids[0]).await;

    allowed(&ask(&env, &token, "Write", write(&folder.join("specs/001-todo/spec.md"))).await);
    allowed(&ask(&env, &token, "Write", write(&folder.join("specs/001-todo/checklists/requirements.md"))).await);
    allowed(&ask(&env, &token, "Write", json!({"file_path": folder.join(".specify/feature.json"), "content": "{}"})).await);
    allowed(&ask(&env, &token, "Bash", json!({"command": "mkdir -p specs/001-todo/checklists"})).await);
    assert!(hook(&env, &token, "Write", write(&folder.join("specs/001-todo/spec.md")), &folder).await.is_null());
    denied_for_the_plan(&ask(&env, &token, "Write", write(&folder.join("src/main.py"))).await);
    denied_for_the_plan(&ask(&env, &token, "Write", write(&folder.join("specs/../src/main.py"))).await);
    let h = hook(&env, &token, "Write", write(&folder.join("src/main.py")), &folder).await;
    assert_eq!(h["hookSpecificOutput"]["permissionDecision"], "deny", "{h}");
    assert!(h["hookSpecificOutput"]["permissionDecisionReason"].as_str().unwrap_or("").contains("`specs/`"), "{h}");
    release("Nblc");
    settle(&env, &channel).await;
}

/// #1880: the held reply's decided reply is no stage turn (it has a purpose), and grok's edited
/// orders.py there with the plan still waiting. It holds the same lock: BMad's documents may be
/// written, code may not.
#[tokio::test]
async fn a_held_replys_decided_reply_writes_no_code_before_the_stop() {
    let env = setup().await;
    let (team_id, channel, ids) = coding_team(&env, "pl-decide", "Nbld", "Nbdd", Some("bmad"), "before_build").await;
    behave("Nbld", &format!("WAIT:{}\nThe brief is drafted.\n\nTwo decisions for you:\n1. A, B or C?\n2. Commas or tabs?", release_file("Nbldh").display()));
    behave("Nbld.decide", &format!("WAIT:{}\nI picked A and commas.\nDone: the brief is in _bmad-output/.", release_file("Nbld").display()));
    say_in(&env, &channel, "@Nbld add CSV export to the orders table").await;
    // The held turn is a stage turn, locked since #1782; the decided reply is another turn
    let (held_token, _) = turn_of(&env, &ids[0]).await;
    let held_turn = env.state.mcp_sessions.lock().await.get(&held_token).map(|s| s.turn_id.clone()).expect("the held turn's session");
    release("Nbldh");
    wait_for("the decided reply", || async { prompts_of("Nbld").iter().any(|p| p.contains("[Decide first]")) }).await;
    let (token, folder) = turn_of_other_than(&env, &ids[0], &held_turn).await;

    denied_for_the_plan(&ask(&env, &token, "Write", write(&folder.join("orders.py"))).await);
    denied_for_the_plan(&ask(&env, &token, "Bash", json!({"command": "git commit -am 'Add CSV export'"})).await);
    let h = hook(&env, &token, "Edit", json!({"file_path": folder.join("orders.py"), "old_string": "a", "new_string": "b"}), &folder).await;
    assert_eq!(h["hookSpecificOutput"]["permissionDecision"], "deny", "{h}");
    allowed(&ask(&env, &token, "Write", write(&folder.join("_bmad-output/brief-orders-csv/brief-orders-csv.md"))).await);
    allowed(&ask(&env, &token, "Read", json!({"file_path": folder.join("orders.py")})).await);
    release("Nbld");
    settle(&env, &channel).await;
    let c = the_change(&env, &team_id).await;
    assert!(c["steps"].as_array().is_some_and(|s| s.iter().any(|st| st["status"] == "now" || st["status"] == "waiting")), "{c}");
}
