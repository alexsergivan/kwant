//! browser-outage-cause: a routine run that ended not-ok after its browser call found the browser
//! unreachable stores `cause = 'browser_down'` (from the error, never from text); its `/api/away`
//! item carries that `cause` and `browser_down_since` (null once the browser answers again), with
//! its `action` and `dismissable` as any failed run's; a run that failed for another reason has no
//! cause. `sandbox_status` and `GET /api/sandbox/:team/status` carry `down_since`, and its flip
//! to null is the "browser is back" event. An older database gains the column.
//!
//! The browser is at a port nothing listens on (connection refused: unreachable), as in the shared
//! harness; the "back" test listens there afterwards with a stand-in DevTools endpoint.
//!
//! outage-test-cross-talk: `browser_down` keeps the teams that heard "down" in one process-wide
//! set, drained by whichever server sees the browser back or switched. The tests here that take
//! the browser down share that set, so they run one at a time ([`OUTAGE`]), and each counts only
//! the events for its own teams: an earlier test's team left in the set is said on this test's
//! channel too.

mod common;

use axum::{
    extract::{ws::Message, Path as AxPath, WebSocketUpgrade},
    routing::get,
    Json, Router,
};
use common::*;
use futures::StreamExt;
use kwnt::drivers::events::RuntimeEvent;
use kwnt::sandbox::service::{BrowserService, BROWSER_DOWN_CAUSE};
use serde_json::{json, Value};
use sqlx::sqlite::SqlitePoolOptions;
use std::sync::Arc;

/// Held by every test here that takes the browser down or counts its `sandbox_status` events,
/// so their servers don't drain each other's teams from `browser_down`'s process-wide set
/// mid-test. A tokio mutex: a failed test doesn't poison it for the others.
static OUTAGE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// A daily routine of bot A in its direct chat (so "Run now" is its only run in a test).
async fn routine(env: &Env, name: &str, instructions: &str) -> String {
    routine_for(env, &env.a, name, instructions).await
}

/// A daily routine of `kwant` in its direct chat.
async fn routine_for(env: &Env, kwant: &str, name: &str, instructions: &str) -> String {
    let body = json!({"kwant_id": kwant, "name": name, "instructions": instructions,
                      "schedule": {"type": "daily", "time": "03:00", "tz": "UTC"}});
    let (s, r) = call(&env.app, "POST", "/api/routines", Some(body)).await;
    assert_eq!(s.as_u16(), 201, "{r}");
    r["id"].as_str().unwrap().to_string()
}

/// Starts a manual run and waits for it to end; returns the run as its history lists it.
async fn run_now(env: &Env, id: &str) -> Value {
    let (s, run) = call(&env.app, "POST", &format!("/api/routines/{id}/run"), None).await;
    assert_eq!(s.as_u16(), 202, "{run}");
    let run_id = run["id"].as_str().unwrap().to_string();
    let find = |runs: Value| {
        runs.as_array().unwrap().iter().find(|r| r["id"] == run_id.as_str()).cloned().unwrap_or(Value::Null)
    };
    wait_for("the run to end", || async {
        let (_, runs) = call(&env.app, "GET", &format!("/api/routines/{id}/runs"), None).await;
        let run = find(runs);
        !run.is_null() && run["status"] != "running"
    })
    .await;
    let (_, runs) = call(&env.app, "GET", &format!("/api/routines/{id}/runs"), None).await;
    find(runs)
}

/// A claude `stream-json` step of `tool` that failed with `text`, so the run ends `incomplete`.
fn failed_step(id: &str, tool: &str, text: &str) -> String {
    stream_lines_marker(&[
        json!({"type": "assistant", "message": {"id": format!("msg_{id}"), "content": [
            {"type": "tool_use", "id": id, "name": tool, "input": {"url": "https://example.com/"}}]}}),
        json!({"type": "user", "message": {"content": [
            {"type": "tool_result", "tool_use_id": id, "is_error": true, "content": text}]}}),
    ])
}

/// The `/api/away` item with this id, wherever it is listed.
fn find_item(v: &Value, id: &str) -> Option<Value> {
    match v {
        Value::Object(o) if o.get("id").and_then(Value::as_str) == Some(id) && o.contains_key("kind") => Some(v.clone()),
        Value::Object(o) => o.values().find_map(|x| find_item(x, id)),
        Value::Array(a) => a.iter().find_map(|x| find_item(x, id)),
        _ => None,
    }
}

async fn away_item(env: &Env, id: &str) -> Value {
    let since = "2000-01-01T00:00:00Z";
    let (s, away) = call(&env.app, "GET", &format!("/api/away?since={since}"), None).await;
    assert!(s.is_success(), "{away}");
    find_item(&away, id).unwrap_or_else(|| panic!("run {id} is listed in /api/away: {away}"))
}

async fn stored_cause(env: &Env, run_id: &str) -> Option<String> {
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect(&format!("sqlite://{}", env.tmp.path().join("data").join("kwnt.db").display()))
        .await
        .unwrap();
    let (cause,): (Option<String>,) =
        sqlx::query_as("SELECT cause FROM routine_runs WHERE id = ?").bind(run_id).fetch_one(&pool).await.unwrap();
    pool.close().await;
    cause
}

#[tokio::test]
async fn a_run_whose_browser_call_found_the_browser_down_stores_the_cause_and_another_failure_does_not() {
    let _one_at_a_time = OUTAGE.lock().await;
    let env = setup().await;
    // Records only: no AutoFix run of the same routine closes the failed items under test
    let (s, v) = call(&env.app, "POST", "/api/settings", Some(json!({"autofix": "off"}))).await;
    assert!(s.is_success(), "{v}");

    // The bot opens a page (kwnt's own browser tool, through its MCP server) while nothing
    // answers at the browser's address, and its step fails
    let open = call_tool_marker("browser_open", json!({"url": "https://example.com/"}));
    let step = failed_step("toolu_bd1", "mcp__kwnt_tools__browser_open", "the browser is unavailable");
    let id = routine(&env, "Munich episode", &format!("Post the episode {open} {step} REPLYTAG:bd1")).await;
    let run = run_now(&env, &id).await;
    let run_id = run["id"].as_str().unwrap().to_string();
    assert!(matches!(run["status"].as_str(), Some("error" | "incomplete")), "{run}");
    assert_eq!(stored_cause(&env, &run_id).await.as_deref(), Some(BROWSER_DOWN_CAUSE), "{run}");
    assert_eq!(run["cause"], BROWSER_DOWN_CAUSE, "the run's history row says so too: {run}");
    let down = env.state.browser_service.down_since().expect("the browser is down");

    // While it is down, the Inbox item says why and since when
    let item = away_item(&env, &run_id).await;
    assert_eq!(item["kind"], "routine_run", "{item}");
    assert_eq!(item["cause"], BROWSER_DOWN_CAUSE, "{item}");
    let since = item["browser_down_since"].as_str().unwrap_or_else(|| panic!("browser_down_since set: {item}"));
    // The API sends milliseconds (`rfc3339`, SecondsFormat::Millis); `down` keeps nanoseconds
    assert_eq!(chrono::DateTime::parse_from_rfc3339(since).unwrap().timestamp_millis(), down.timestamp_millis(), "{item}");

    // A run that failed for any other reason (no browser call, the browser still down) has none.
    // It is bot B's: a reply of bot A in its direct chat would close A's failed run above
    // (22i `later_reply`), and the last check reads that run again
    let other = failed_step("toolu_bd2", "Bash", "exit 7: the report server said 502");
    let id2 = routine_for(&env, &env.b, "Report", &format!("Fetch the report {other} REPLYTAG:bd2")).await;
    let run2 = run_now(&env, &id2).await;
    let run2_id = run2["id"].as_str().unwrap().to_string();
    assert!(matches!(run2["status"].as_str(), Some("error" | "incomplete")), "{run2}");
    assert_eq!(stored_cause(&env, &run2_id).await, None, "{run2}");
    assert!(run2["cause"].is_null(), "{run2}");
    let plain = away_item(&env, &run2_id).await;
    assert!(plain.get("cause").is_none() && plain.get("browser_down_since").is_none(), "{plain}");

    // The cause changes neither what the item offers nor whether it can be cleared
    assert_eq!(run["status"], run2["status"], "same kind of failure: {run} {run2}");
    assert_eq!((item["action"].clone(), item["dismissable"].clone()), (plain["action"].clone(), plain["dismissable"].clone()));

    // Once the browser answers again, the item stays, its cause too, with browser_down_since null
    env.state.browser_service.note_answer(Ok(()));
    let item = away_item(&env, &run_id).await;
    assert_eq!(item["cause"], BROWSER_DOWN_CAUSE, "{item}");
    assert!(item["browser_down_since"].is_null(), "{item}");
    assert_eq!((item["action"].clone(), item["dismissable"].clone()), (plain["action"].clone(), plain["dismissable"].clone()));
}

/// A stand-in DevTools endpoint that answers every command.
async fn devtools(listener: tokio::net::TcpListener) -> tokio::task::JoinHandle<()> {
    async fn socket(AxPath(_id): AxPath<String>, ws: WebSocketUpgrade) -> axum::response::Response {
        ws.on_upgrade(|mut socket| async move {
            while let Some(Ok(Message::Text(text))) = socket.next().await {
                let cmd: Value = serde_json::from_str(&text).unwrap();
                let result = match cmd["method"].as_str().unwrap_or_default() {
                    "Browser.getVersion" => json!({"product": "HeadlessChrome/156"}),
                    "Target.getTargets" => json!({"targetInfos": []}),
                    _ => json!({}),
                };
                if socket.send(Message::Text(json!({"id": cmd["id"], "result": result}).to_string())).await.is_err() {
                    break;
                }
            }
        })
    }
    let app = Router::new()
        .route("/json/version", get(|| async { Json(json!({"webSocketDebuggerUrl": "ws://browser:9223/devtools/browser/root"})) }))
        .route("/json/list", get(|| async { Json(json!([])) }))
        .route("/devtools/browser/:id", get(socket))
        .route("/devtools/page/:id", get(socket));
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    })
}

/// The `sandbox_status` events for `teams` sent so far, as JSON (what a client reads). Events for
/// other teams are left out: a team an earlier test left in `browser_down`'s set is told "back"
/// on this server's channel too.
fn status_events(rx: &mut tokio::sync::broadcast::Receiver<RuntimeEvent>, teams: &[&str]) -> Vec<Value> {
    let mut out = Vec::new();
    while let Ok(event) = rx.try_recv() {
        if matches!(event, RuntimeEvent::SandboxStatusChanged { .. }) {
            let v = serde_json::to_value(&event).unwrap();
            assert_eq!(v["type"], "sandbox_status", "{v}");
            if teams.iter().any(|t| v["data"]["team_id"] == *t) {
                out.push(v["data"].clone());
            }
        }
    }
    out
}

#[tokio::test]
async fn the_status_and_its_event_say_since_when_the_browser_is_down_and_when_it_is_back() {
    let _one_at_a_time = OUTAGE.lock().await;
    // A port held without listening: connecting is refused (unreachable) until it listens
    let held = tokio::net::TcpSocket::new_v4().unwrap();
    held.set_reuseaddr(false).unwrap();
    held.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let addr = held.local_addr().unwrap();
    let env = setup_with(|state| {
        state.browser_service = Arc::new(BrowserService::new(state.config.data_dir.clone(), Some(format!("http://{addr}"))));
    })
    .await;
    let mut rx = env.state.event_sender.subscribe();
    let status = format!("/api/sandbox/{}/status", env.a);

    let (_, down) = call(&env.app, "GET", &status, None).await;
    let since = down["down_since"].as_str().unwrap_or_else(|| panic!("down_since while refused: {down}")).to_string();
    chrono::DateTime::parse_from_rfc3339(&since).unwrap();
    assert_eq!(down["is_running"], false, "{down}");
    let events = status_events(&mut rx, &[&env.a]);
    assert_eq!(events.len(), 1, "one event when it goes down: {events:?}");
    assert_eq!(events[0]["team_id"], env.a.as_str(), "{}", events[0]);
    assert_eq!(events[0]["down_since"], since.as_str(), "{}", events[0]);
    assert_eq!(events[0]["is_running"], false, "{}", events[0]);

    // Still down: the first time is kept and nothing new is said
    let (_, again) = call(&env.app, "GET", &status, None).await;
    assert_eq!(again["down_since"], since.as_str(), "{again}");
    assert!(status_events(&mut rx, &[&env.a]).is_empty());

    // The browser is back at the same address: the held socket itself listens, so the port is
    // never let go (a drop and a new bind could find it taken by then: AddrInUse)
    let listener = held.listen(1024).unwrap();
    assert_eq!(listener.local_addr().unwrap(), addr);
    let _cdp = devtools(listener).await;
    let (_, up) = call(&env.app, "GET", &status, None).await;
    assert_eq!(up["responding"], true, "{up}");
    assert!(up.get("down_since").is_some_and(Value::is_null), "down_since is there, null: {up}");
    let events = status_events(&mut rx, &[&env.a]);
    assert_eq!(events.len(), 1, "one event when it is back: {events:?}");
    assert!(events[0].get("down_since").is_some_and(Value::is_null), "{}", events[0]);
    assert_eq!(events[0]["is_running"], true, "{}", events[0]);
    assert_eq!(env.state.browser_service.down_since(), None);
}

#[tokio::test]
async fn an_older_database_without_the_column_gains_it_and_keeps_its_runs() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    drop(kwnt::db::Database::init(&data).await.unwrap());
    let url = format!("sqlite://{}", data.join("kwnt.db").display());
    // As a database from before routine-retry-once left it: no `retry` trigger, no `cause`
    {
        let pool = SqlitePoolOptions::new().max_connections(1).connect(&url).await.unwrap();
        for stmt in [
            "DROP TABLE routine_runs",
            "CREATE TABLE routine_runs (
                id TEXT PRIMARY KEY,
                routine_id TEXT NOT NULL,
                trigger TEXT NOT NULL CHECK (trigger IN ('schedule', 'manual')),
                started_at TIMESTAMP NOT NULL,
                ended_at TIMESTAMP,
                status TEXT NOT NULL CHECK (status IN ('running', 'ok', 'error', 'skipped', 'needs_you', 'incomplete')),
                error TEXT,
                message_id TEXT,
                note TEXT
            )",
            "INSERT INTO routine_runs (id, routine_id, trigger, started_at, ended_at, status, error) \
             VALUES ('old-run', 'r1', 'schedule', '2026-12-01T10:00:00Z', '2026-12-01T10:01:00Z', 'error', 'boom')",
        ] {
            sqlx::query(stmt).execute(&pool).await.unwrap();
        }
        pool.close().await;
    }
    // Twice: the second start finds the column there
    for _ in 0..2 {
        drop(kwnt::db::Database::init(&data).await.unwrap());
    }
    let db = kwnt::db::Database::init(&data).await.unwrap();
    db.set_routine_run_cause("old-run", Some(BROWSER_DOWN_CAUSE)).await.unwrap();
    let runs = db.list_routine_runs("r1", 10).await.unwrap();
    assert_eq!(runs.len(), 1, "the old run is kept");
    assert_eq!((runs[0].error.as_deref(), runs[0].cause.as_deref()), (Some("boom"), Some(BROWSER_DOWN_CAUSE)));
    drop(db);
    let pool = SqlitePoolOptions::new().max_connections(1).connect(&url).await.unwrap();
    let (sql,): (String,) = sqlx::query_as("SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'routine_runs'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(sql.contains("'retry'") && sql.contains("cause"), "rebuilt for retry, then the column added: {sql}");
}

/// F3: switching the computer from the VM to local Chrome during an outage ends it: the outage was
/// the VM browser's, and nothing watches local Chrome (it is started on demand). Each team that
/// heard "down" hears once that it is over (`down_since: null`), and the run's Inbox item keeps its
/// cause with `browser_down_since` null, so it shows as stopped with Run again instead of hidden.
#[tokio::test]
async fn a_switch_to_local_chrome_during_an_outage_ends_it_and_says_so_once() {
    use kwnt::sandbox::computer::{ComputerMode, SETTING_KEY};
    let _one_at_a_time = OUTAGE.lock().await;
    // A port held without listening: the VM browser refuses connections (unreachable)
    let held = tokio::net::TcpSocket::new_v4().unwrap();
    held.set_reuseaddr(false).unwrap();
    held.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let addr = held.local_addr().unwrap();
    let env = setup_with(|state| {
        state.browser_service = Arc::new(BrowserService::new(state.config.data_dir.clone(), Some(format!("http://{addr}"))));
    })
    .await;
    let (s, v) = call(&env.app, "POST", "/api/settings", Some(json!({"autofix": "off"}))).await;
    assert!(s.is_success(), "{v}");
    // The VM, whatever this platform starts in
    env.state.db.set_setting(SETTING_KEY, "vm").await.unwrap();
    kwnt::server::computer::apply_mode(&env.state).await;
    assert_eq!(env.state.browser_service.mode(), ComputerMode::Vm);
    let mut rx = env.state.event_sender.subscribe();
    let ours = [env.a.as_str(), env.b.as_str()];

    // A routine's browser call finds the VM browser down
    let open = call_tool_marker("browser_open", json!({"url": "https://example.com/"}));
    let step = failed_step("toolu_bd3", "mcp__kwnt_tools__browser_open", "the browser is unavailable");
    let id = routine(&env, "Munich episode", &format!("Post the episode {open} {step} REPLYTAG:bd3")).await;
    let run = run_now(&env, &id).await;
    let run_id = run["id"].as_str().unwrap().to_string();
    assert_eq!(run["cause"], BROWSER_DOWN_CAUSE, "{run}");
    let item = away_item(&env, &run_id).await;
    assert!(item["browser_down_since"].is_string(), "hidden while the VM browser is down: {item}");
    let heard: Vec<String> = status_events(&mut rx, &ours)
        .into_iter()
        .filter(|e| e["down_since"].is_string())
        .map(|e| e["team_id"].as_str().unwrap().to_string())
        .collect();
    assert!(!heard.is_empty(), "some team heard the browser went down");

    // The person switches to local Chrome; nothing pings anything
    env.state.db.set_setting(SETTING_KEY, "local").await.unwrap();
    kwnt::server::computer::apply_mode(&env.state).await;
    assert_eq!(env.state.browser_service.mode(), ComputerMode::Local);
    assert_eq!(env.state.browser_service.down_since(), None, "the VM's outage isn't local Chrome's");

    let item = away_item(&env, &run_id).await;
    assert_eq!(item["cause"], BROWSER_DOWN_CAUSE, "the cause stays: {item}");
    assert!(item.get("browser_down_since").is_some_and(Value::is_null), "browser_down_since is there, null: {item}");

    // Every team that heard "down" hears once that it is over; no team hears "down" again
    let events = status_events(&mut rx, &ours);
    assert!(events.iter().all(|e| e.get("down_since").is_some_and(Value::is_null)), "{events:?}");
    for team in &heard {
        let back: Vec<&Value> = events.iter().filter(|e| e["team_id"] == team.as_str()).collect();
        assert_eq!(back.len(), 1, "one back event for {team}: {events:?}");
    }

    // Switching again says nothing more to those teams: they were told
    env.state.db.set_setting(SETTING_KEY, "vm").await.unwrap();
    kwnt::server::computer::apply_mode(&env.state).await;
    let again = status_events(&mut rx, &ours);
    assert!(again.iter().all(|e| !heard.iter().any(|t| e["team_id"] == t.as_str())), "{again:?}");
}
