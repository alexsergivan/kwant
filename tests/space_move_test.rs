//! Away P1a: moving a space to your own kwant server. The Mac archives a space
//! (`kwant.move/1`), the server brings it in under fresh ids, and once both count the same the
//! Mac pauses its copy until it is moved back. Two kwants here are two fresh data dirs in one
//! process; every call goes through the HTTP routes.

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use chrono::{DateTime, TimeZone, Utc};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{
        continuity::NewRoutine,
        models::{McpServer, MessageExtra, NewKwant, NewMessage, NewTeam},
        profiles::system_profile_id,
        skills::SkillText,
        spaces::{space_data_dir, NewSpace, SpaceId},
        Database,
    },
    router::LayaRouter,
    server::{create_router, scheduler, AppState},
    tools::{bot_workspace_path, ToolRunner},
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Read;
use tempfile::{tempdir, TempDir};
use tower::ServiceExt;

const SERVER_URL: &str = "https://kwant.example.net";
const SPACE: &str = "Studio";
/// Seeded secrets: none may reach the archive, in any entry.
const KEY_IN_MEMORY: &str = "sk-proj-MEMORYKEY0123456789abcdefghij";
const KEY_IN_MESSAGE: &str = "ghp_MESSAGETOKEN0123456789abcdefghij";
const KEY_IN_FILE: &str = "ghp_FILETOKEN0123456789abcdefghijklmn";
const KEY_IN_DOTENV: &str = "DOTENVSECRET-0123456789-abcdefghij";
const KEY_IN_MCP: &str = "sk-ant-api03-MCPENVKEY0123456789abcdefghij";

struct Env {
    app: Router,
    state: AppState,
    _tmp: TempDir,
}

async fn setup() -> Env {
    let tmp = tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    let config = Config { data_dir: tmp.path().to_path_buf(), ..Config::default() };
    let state = AppState::new(
        config.clone(),
        db,
        ToolRunner::new(tmp.path().join("workspace")),
        PermissionBroker::new(),
        LayaRouter::new(config.laya_url.clone()),
    );
    Env { app: create_router(state.clone()), state, _tmp: tmp }
}

/// A call as the signed-in person (oneshot carries no peer address, so it counts as local).
async fn raw(e: &Env, method: &str, uri: &str, content_type: &str, body: Vec<u8>) -> (StatusCode, Vec<u8>) {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", content_type)
        .header("authorization", format!("Bearer {}", e.state.api_token.reveal()))
        .body(Body::from(body))
        .unwrap();
    let resp = e.app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    (status, to_bytes(resp.into_body(), usize::MAX).await.unwrap().to_vec())
}

async fn call(e: &Env, method: &str, uri: &str, body: Value) -> (StatusCode, Value) {
    let body = if body.is_null() { vec![] } else { body.to_string().into_bytes() };
    let (s, b) = raw(e, method, uri, "application/json", body).await;
    (s, serde_json::from_slice(&b).unwrap_or(Value::Null))
}

async fn import(e: &Env, archive: &[u8], query: &str) -> (StatusCode, Value) {
    let (s, b) = raw(e, "POST", &format!("/api/spaces/move/import{query}"), "application/zip", archive.to_vec()).await;
    (s, serde_json::from_slice(&b).unwrap_or(Value::Null))
}

fn bot(name: &str) -> NewKwant {
    NewKwant {
        name: name.into(),
        title: "Helper".into(),
        persona_prompt: format!("You are {name}."),
        soul: String::new(),
        avatar_sprite: "fox".into(),
        driver_type: "claude".into(),
        preferred_model: "auto".into(),
    }
}

/// When each seeded routine runs next: fixed instants, so they can be compared exactly.
fn next_runs() -> [(&'static str, DateTime<Utc>); 3] {
    [
        ("Morning brief", Utc.with_ymd_and_hms(2031, 3, 31, 5, 30, 0).unwrap()),
        ("Weekly review", Utc.with_ymd_and_hms(2031, 4, 4, 15, 0, 0).unwrap()),
        ("Inbox sweep", Utc.with_ymd_and_hms(2031, 3, 31, 9, 0, 0).unwrap()),
    ]
}

struct Seeded {
    space: SpaceId,
    bots: Vec<String>,
}

/// A space with 2 bots, a team, 3 routines in Berlin time, memories, 2 threads with messages,
/// a skill and 2 files, plus secrets in places a move must never carry or must clean.
async fn seed(e: &Env) -> Seeded {
    let db = &e.state.db;
    let space = db
        .create_space(&NewSpace { name: SPACE.into(), icon: "box".into(), color: Some("#336699".into()), this_machine_enabled: true })
        .await
        .unwrap();
    let space = SpaceId::new(&space.id);
    let ana = db.create_kwant(&space, &bot("Ana")).await.unwrap();
    let ben = db.create_kwant(&space, &bot("Ben")).await.unwrap();
    db.create_team(
        &space,
        &NewTeam {
            name: "Writers".into(),
            description: Some("Drafts and edits".into()),
            icon: None,
            lead_kwant_id: ana.id.clone(),
            member_kwants: vec![ana.id.clone(), ben.id.clone()],
            workspace_path: None,
            repo_url: None,
        },
    )
    .await
    .unwrap();
    let schedules = [
        json!({"type": "daily", "time": "07:30", "tz": "Europe/Berlin"}),
        json!({"type": "weekly", "weekdays": ["fri"], "time": "17:00", "tz": "Europe/Berlin"}),
        json!({"type": "daily", "time": "11:00", "tz": "Europe/Berlin"}),
    ];
    for ((name, next), schedule) in next_runs().into_iter().zip(schedules) {
        db.create_routine(&NewRoutine {
            kwant_id: if name == "Inbox sweep" { ben.id.clone() } else { ana.id.clone() },
            name: name.into(),
            instructions: "Do the usual.".into(),
            schedule: schedule.to_string(),
            enabled: true,
            next_run_at: Some(next),
            ..Default::default()
        })
        .await
        .unwrap();
    }
    db.add_memory(&ana.id, "Oleks likes short replies.", "user").await.unwrap();
    db.add_memory(&ben.id, &format!("The test key is {KEY_IN_MEMORY}"), "user").await.unwrap();
    for (k, title) in [(&ana.id, "Launch plan"), (&ben.id, "Copy ideas")] {
        let t = db.create_thread(k, title, "chat", None, "user").await.unwrap();
        for text in ["Hello there", "And another thing"] {
            let text = if title == "Copy ideas" && text == "And another thing" { format!("use {KEY_IN_MESSAGE}") } else { text.to_string() };
            db.insert_message_with(
                &NewMessage {
                    channel_id: None,
                    direct_kwant_id: Some(k.clone()),
                    sender_role: "user".into(),
                    sender_id: "user".into(),
                    text,
                    reasoning_content: None,
                    tool_calls: None,
                    tokens_used: 0,
                },
                &MessageExtra { thread_id: Some(t.id.clone()), meta: None },
            )
            .await
            .unwrap();
        }
    }
    db.create_user_skill(
        &space,
        Some(&ana.id),
        SkillText { name: "tidy-notes".into(), description: "Tidy meeting notes".into(), body: "Group by owner.".into() },
    )
    .await
    .unwrap();
    db.create_mcp_server(
        &space,
        &McpServer {
            id: String::new(),
            name: "search".into(),
            transport: "stdio".into(),
            command: Some("/usr/bin/true".into()),
            args: vec![],
            url: None,
            env: BTreeMap::from([("SEARCH_API_KEY".to_string(), KEY_IN_MCP.to_string())]),
            headers: BTreeMap::new(),
            enabled: true,
            timeout_secs: 30,
            created_at: None,
        },
    )
    .await
    .unwrap();
    let dir = space_data_dir(&e.state.config.data_dir, &space);
    let ws = bot_workspace_path(&dir, &ana.id);
    std::fs::create_dir_all(&ws).unwrap();
    std::fs::write(ws.join("notes.md"), format!("# Notes\nDeploy with {KEY_IN_FILE}\n")).unwrap();
    std::fs::write(ws.join(".env"), format!("TOKEN={KEY_IN_DOTENV}\n")).unwrap();
    std::fs::create_dir_all(dir.join("docs")).unwrap();
    std::fs::write(dir.join("docs/faq.md"), "Q: Where?\nA: Here.\n").unwrap();
    Seeded { space, bots: vec![ana.id, ben.id] }
}

async fn archive(e: &Env, space: &SpaceId) -> Vec<u8> {
    let (s, b) = raw(e, "GET", &format!("/api/spaces/{}/move/archive", space.as_str()), "application/json", vec![]).await;
    assert_eq!(s, StatusCode::OK, "archive: {}", String::from_utf8_lossy(&b));
    b
}

/// Every entry of a zip, unpacked.
fn entries(zip_bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(zip_bytes)).expect("the archive is a zip");
    let mut out = BTreeMap::new();
    for i in 0..z.len() {
        let mut f = z.by_index(i).unwrap();
        let name = f.name().unwrap().to_string();
        let mut buf = Vec::new();
        f.read_to_end(&mut buf).unwrap();
        out.insert(name, buf);
    }
    out
}

fn header(zip_bytes: &[u8]) -> Value {
    serde_json::from_slice(&entries(zip_bytes)["move.json"]).unwrap()
}

/// One number from the kwant's database file, read on a connection of its own.
async fn count(e: &Env, sql: &str) -> i64 {
    let url = format!("sqlite://{}?mode=ro", e.state.config.data_dir.join("kwnt.db").display());
    let pool = sqlx::SqlitePool::connect(&url).await.unwrap();
    let (n,): (i64,) = sqlx::query_as(sql).fetch_one(&pool).await.unwrap();
    pool.close().await;
    n
}

async fn routine_runs(e: &Env) -> i64 {
    count(e, "SELECT COUNT(*) FROM routine_runs").await
}

/// Moves the seeded space from `mac` to `server`, up to the finish call's answer.
async fn move_over(mac: &Env, server: &Env, s: &Seeded) -> (Value, (StatusCode, Value)) {
    let bytes = archive(mac, &s.space).await;
    let (st, got) = import(server, &bytes, "").await;
    assert_eq!(st, StatusCode::CREATED, "import: {got}");
    let finish = call(
        mac,
        "POST",
        &format!("/api/spaces/{}/move/finish", s.space.as_str()),
        json!({ "server_url": SERVER_URL, "server_space_id": got["space_id"], "counts": got["counts"] }),
    )
    .await;
    (got, finish)
}

#[tokio::test]
async fn a_round_trip_carries_the_space_with_fresh_ids_and_the_same_next_runs() {
    let (mac, server) = (setup().await, setup().await);
    let s = seed(&mac).await;

    let bytes = archive(&mac, &s.space).await;
    let all = entries(&bytes);
    let h = header(&bytes);
    assert_eq!(h["format"], "kwant.move/1");
    assert_eq!(h["kwant_version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(h["source"]["space_id"], s.space.as_str());
    assert_eq!(h["source"]["name"], SPACE);
    assert!(h["exported_at"].as_str().is_some_and(|t| DateTime::parse_from_rfc3339(t).is_ok()));
    let c = &h["counts"];
    for (k, n) in [("bots", 2), ("teams", 1), ("routines", 3), ("memories", 2), ("threads", 2), ("messages", 4), ("skills", 1), ("files", 2)] {
        assert_eq!(c[k], n, "archive count {k}: {c}");
    }
    assert!(all.contains_key("files/docs/faq.md"));
    assert!(all.contains_key(&format!("files/bot-workspaces/{}/notes.md", s.bots[0])));
    let keys = h["left_behind"]["keys"].as_array().unwrap();
    assert!(keys.contains(&json!({ "kind": "connection setting", "name": "search: SEARCH_API_KEY" })), "keys by name only: {keys:?}");
    assert_eq!(h["left_behind"]["tables"]["mcp_servers"], 1, "{}", h["left_behind"]);
    assert_eq!(h["left_behind"]["files"], json!([format!("bot-workspaces/{}/.env", s.bots[0])]));

    let (st, got) = import(&server, &bytes, "").await;
    assert_eq!(st, StatusCode::CREATED, "{got}");
    assert_eq!(got["counts"], h["counts"], "the server reads back the same counts from its own database and disk");
    assert_eq!(got["name"], SPACE);
    let new_space = SpaceId::new(got["space_id"].as_str().unwrap());
    assert_ne!(new_space, s.space, "a fresh id");

    // Fresh ids for every bot, routines on the new bots with their time zone and next run kept
    let bots = server.state.db.list_kwants(&new_space).await.unwrap();
    let mut names: Vec<_> = bots.iter().map(|k| k.name.as_str()).collect();
    names.sort();
    assert_eq!(names, ["Ana", "Ben"]);
    assert!(bots.iter().all(|k| !s.bots.contains(&k.id)), "bots get fresh ids");
    let routines = server.state.db.list_routines(&new_space).await.unwrap();
    assert_eq!(routines.len(), 3);
    for (name, next) in next_runs() {
        let r = routines.iter().find(|r| r.name == name).unwrap_or_else(|| panic!("routine {name}"));
        assert_eq!(r.next_run_at, Some(next), "{name} runs next at the same instant");
        assert!(r.schedule.contains("Europe/Berlin"), "{name} keeps its time zone: {}", r.schedule);
        assert!(bots.iter().any(|k| k.id == r.kwant_id), "{name} runs as a moved bot");
    }
    let mac_routines = mac.state.db.list_routines(&s.space).await.unwrap();
    assert!(routines.iter().all(|r| !mac_routines.iter().any(|m| m.id == r.id)), "routines get fresh ids");

    // The files sit under the new bot ids, keys cleaned; the .env file stayed on the Mac
    let ana = bots.iter().find(|k| k.name == "Ana").unwrap();
    let dir = space_data_dir(&server.state.config.data_dir, &new_space);
    let notes = std::fs::read_to_string(bot_workspace_path(&dir, &ana.id).join("notes.md")).unwrap();
    assert!(notes.starts_with("# Notes") && !notes.contains(KEY_IN_FILE), "{notes}");
    assert_eq!(std::fs::read_to_string(dir.join("docs/faq.md")).unwrap(), "Q: Where?\nA: Here.\n");
    assert!(!bot_workspace_path(&dir, &ana.id).join(".env").exists());

    // Equal counts: the Mac pauses its copy and says where the space runs now
    let (st, view) = call(
        &mac,
        "POST",
        &format!("/api/spaces/{}/move/finish", s.space.as_str()),
        json!({ "server_url": SERVER_URL, "server_space_id": new_space.as_str(), "counts": got["counts"] }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{view}");
    assert_eq!(view["moved"]["server_url"], SERVER_URL);
    assert_eq!(view["moved"]["server_space_id"], new_space.as_str());
}

#[tokio::test]
async fn b_no_seeded_secret_is_in_the_archive() {
    let mac = setup().await;
    let s = seed(&mac).await;
    let bytes = archive(&mac, &s.space).await;
    let mut haystack = bytes.clone();
    for (name, body) in entries(&bytes) {
        haystack.extend_from_slice(name.as_bytes());
        haystack.extend_from_slice(&body);
    }
    let text = String::from_utf8_lossy(&haystack);
    for key in [KEY_IN_MEMORY, KEY_IN_MESSAGE, KEY_IN_FILE, KEY_IN_DOTENV, KEY_IN_MCP] {
        assert!(!text.contains(key), "{key} reached the archive");
    }
    // The space's own sign-in token of this kwant never travels either
    assert!(!text.contains(mac.state.api_token.reveal()));
    // The rows around the keys still came: the memory and message are there, cleaned
    let all = entries(&bytes);
    let memories = String::from_utf8_lossy(&all["rows/kwant_memories.jsonl"]);
    assert!(memories.contains("Oleks likes short replies.") && memories.contains("The test key is"), "{memories}");
}

#[tokio::test]
async fn c_a_name_already_on_the_server_is_a_name_clash_and_leaves_nothing() {
    let (mac, server) = (setup().await, setup().await);
    let s = seed(&mac).await;
    let bytes = archive(&mac, &s.space).await;
    server
        .state
        .db
        .create_space(&NewSpace { name: "studio".into(), icon: "box".into(), color: None, this_machine_enabled: true })
        .await
        .unwrap();
    let spaces_before = server.state.db.list_spaces().await.unwrap().len();
    let bots_before: i64 = count(&server, "SELECT COUNT(*) FROM kwants").await;

    let (st, body) = import(&server, &bytes, "").await;
    assert_eq!((st, body["code"].as_str()), (StatusCode::CONFLICT, Some("name_clash")), "{body}");
    assert_eq!(server.state.db.list_spaces().await.unwrap().len(), spaces_before);
    let bots_after: i64 = count(&server, "SELECT COUNT(*) FROM kwants").await;
    assert_eq!(bots_after, bots_before, "a refused import adds no rows");
    let spaces_dir = server.state.config.data_dir.join("spaces");
    let leftovers: Vec<_> = std::fs::read_dir(&spaces_dir)
        .map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| n.ends_with(".moving")).collect())
        .unwrap_or_default();
    assert!(leftovers.is_empty(), "no half-unpacked folder: {leftovers:?}");

    // Another name brings it in; a broken or foreign archive is refused cleanly
    let (st, body) = import(&server, &bytes, "?name=Studio%20(server)").await;
    assert_eq!(st, StatusCode::CREATED, "{body}");
    assert_eq!(body["name"], "Studio (server)");
    let (st, body) = import(&server, b"not a zip", "").await;
    assert_eq!((st, body["code"].as_str()), (StatusCode::UNPROCESSABLE_ENTITY, Some("bad_archive")), "{body}");
}

#[tokio::test]
async fn d_a_moved_space_runs_no_due_routine_and_refuses_a_new_turn() {
    let (mac, server) = (setup().await, setup().await);
    let s = seed(&mac).await;
    let (_, (st, view)) = move_over(&mac, &server, &s).await;
    assert_eq!(st, StatusCode::OK, "{view}");

    // Every routine is due by then; a moved space runs none of them here
    let later = Utc.with_ymd_and_hms(2031, 4, 5, 0, 0, 0).unwrap();
    assert_eq!(scheduler::tick(&mac.state, later).await, 0, "no routine of a moved space fires");
    assert_eq!(routine_runs(&mac).await, 0);
    let after = mac.state.db.list_routines(&s.space).await.unwrap();
    for (name, next) in next_runs() {
        let r = after.iter().find(|r| r.name == name).unwrap();
        assert_eq!(r.next_run_at, Some(next), "{name} is left as it was, ready for a move back");
    }

    // A chat message gets a plain refusal naming the server, and nothing is saved
    let msgs_before: i64 = count(&mac, "SELECT COUNT(*) FROM messages").await;
    let (st, body) =
        call(&mac, "POST", "/api/chat/send", json!({ "kwant_id": s.bots[0], "prompt": "Are you there?", "sender_id": "user" })).await;
    assert_eq!((st, body["code"].as_str()), (StatusCode::CONFLICT, Some("space_moved")), "{body}");
    assert!(body["error"].as_str().unwrap().contains(SERVER_URL), "{body}");
    let msgs_after: i64 = count(&mac, "SELECT COUNT(*) FROM messages").await;
    assert_eq!(msgs_after, msgs_before);

    // A second archive of a moved space is refused: it lives on the server now
    let (st, _) = raw(&mac, "GET", &format!("/api/spaces/{}/move/archive", s.space.as_str()), "application/json", vec![]).await;
    assert_eq!(st, StatusCode::CONFLICT);
}

#[tokio::test]
async fn e_moving_back_lifts_the_pause() {
    let (mac, server) = (setup().await, setup().await);
    let s = seed(&mac).await;
    let (_, (st, _)) = move_over(&mac, &server, &s).await;
    assert_eq!(st, StatusCode::OK);

    let (st, view) = call(&mac, "POST", &format!("/api/spaces/{}/move/back", s.space.as_str()), Value::Null).await;
    assert_eq!(st, StatusCode::OK, "{view}");
    assert!(view["moved"].is_null(), "{view}");
    let (st, again) = call(&mac, "POST", &format!("/api/spaces/{}/move/back", s.space.as_str()), Value::Null).await;
    assert_eq!((st, again["code"].as_str()), (StatusCode::CONFLICT, Some("not_moved")));

    // Routines come due here again (held as already running, so no engine is needed)
    let routines = mac.state.db.list_routines(&s.space).await.unwrap();
    for r in &routines {
        mac.state.running_routines.lock().await.insert(r.id.clone());
    }
    let later = Utc.with_ymd_and_hms(2031, 4, 5, 0, 0, 0).unwrap();
    assert_eq!(scheduler::tick(&mac.state, later).await, 3, "all three routines come due again");
}

/// Sets the named routines' next runs, as if those slots had passed while the Mac was off.
async fn set_next_runs(e: &Env, space: &SpaceId, next: &[(&str, DateTime<Utc>)]) {
    for r in e.state.db.list_routines(space).await.unwrap() {
        if let Some((_, at)) = next.iter().find(|(n, _)| *n == r.name) {
            e.state.db.set_routine_schedule_state(&r.id, Some(*at), true, None).await.unwrap();
        }
    }
}

#[tokio::test]
async fn f_a_restart_neither_runs_late_nor_skips_a_moved_spaces_missed_routines() {
    let (mac, server) = (setup().await, setup().await);
    let s = seed(&mac).await;
    let (_, (st, view)) = move_over(&mac, &server, &s).await;
    assert_eq!(st, StatusCode::OK, "{view}");

    // One slot an hour ago (a restart runs it late), one 3 days ago (a restart writes "Skipped")
    let now = Utc::now();
    let (hour_ago, days_ago) = (now - chrono::Duration::hours(1), now - chrono::Duration::days(3));
    set_next_runs(&mac, &s.space, &[("Morning brief", hour_ago), ("Weekly review", days_ago)]).await;
    scheduler::reschedule_all(&mac.state, now).await;

    assert_eq!(routine_runs(&mac).await, 0, "no late run and no Skipped row for a space that runs on the server");
    let after = mac.state.db.list_routines(&s.space).await.unwrap();
    let next = |name: &str| after.iter().find(|r| r.name == name).unwrap().next_run_at;
    assert_eq!(next("Morning brief").map(|t| t.timestamp()), Some(hour_ago.timestamp()), "left as it was");
    assert_eq!(next("Weekly review").map(|t| t.timestamp()), Some(days_ago.timestamp()), "left as it was");
    assert_eq!(next("Inbox sweep"), Some(next_runs()[2].1));
    assert_eq!(scheduler::tick(&mac.state, now).await, 0);
    assert_eq!(count(&mac, "SELECT COUNT(*) FROM tasks").await, 0, "no AutoFix task");
}

#[tokio::test]
async fn g_moving_back_starts_from_the_next_slot_without_a_late_run() {
    let (mac, server) = (setup().await, setup().await);
    let s = seed(&mac).await;
    let (_, (st, _)) = move_over(&mac, &server, &s).await;
    assert_eq!(st, StatusCode::OK);

    // These slots passed while the space ran on the server, so they ran there
    let now = Utc::now();
    set_next_runs(&mac, &s.space, &[("Morning brief", now - chrono::Duration::hours(1)), ("Weekly review", now - chrono::Duration::days(3))])
        .await;
    let (st, view) = call(&mac, "POST", &format!("/api/spaces/{}/move/back", s.space.as_str()), Value::Null).await;
    assert_eq!(st, StatusCode::OK, "{view}");

    assert_eq!(routine_runs(&mac).await, 0, "nothing that ran on the server runs again here, and no Skipped row");
    let after = mac.state.db.list_routines(&s.space).await.unwrap();
    for name in ["Morning brief", "Weekly review"] {
        let r = after.iter().find(|r| r.name == name).unwrap();
        assert!(r.enabled && r.next_run_at.is_some_and(|t| t > now), "{name} starts from its next slot: {:?}", r.next_run_at);
    }
    let sweep = after.iter().find(|r| r.name == "Inbox sweep").unwrap();
    assert_eq!(sweep.next_run_at, Some(next_runs()[2].1), "a slot still ahead is kept");
    assert_eq!(scheduler::tick(&mac.state, Utc::now()).await, 0);
}

#[tokio::test]
async fn different_counts_pause_nothing_and_the_half_copy_can_be_deleted() {
    let (mac, server) = (setup().await, setup().await);
    let s = seed(&mac).await;
    let bytes = archive(&mac, &s.space).await;
    // A fresh server already has its own starter bots; they must stay
    let server_bots: i64 = count(&server, "SELECT COUNT(*) FROM kwants").await;
    let (st, got) = import(&server, &bytes, "").await;
    assert_eq!(st, StatusCode::CREATED, "{got}");
    let mut short = got["counts"].clone();
    short["messages"] = json!(3);
    let (st, body) = call(
        &mac,
        "POST",
        &format!("/api/spaces/{}/move/finish", s.space.as_str()),
        json!({ "server_url": SERVER_URL, "server_space_id": got["space_id"], "counts": short }),
    )
    .await;
    assert_eq!((st, body["code"].as_str()), (StatusCode::CONFLICT, Some("count_mismatch")), "{body}");
    assert_eq!(body["archive"]["messages"], 4);
    assert_eq!(body["server"]["messages"], 3);
    let (_, view) = call(&mac, "GET", &format!("/api/spaces/{}", s.space.as_str()), Value::Null).await;
    assert!(view["moved"].is_null(), "nothing paused: {view}");

    // The half copy goes, rows and folder; a space that wasn't moved in can't be deleted this way
    let new_id = got["space_id"].as_str().unwrap();
    let dir = space_data_dir(&server.state.config.data_dir, &SpaceId::new(new_id));
    assert!(dir.exists());
    let (st, body) = call(&server, "DELETE", &format!("/api/spaces/{new_id}/move"), Value::Null).await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert!(server.state.db.get_space(&SpaceId::new(new_id)).await.unwrap().is_none());
    assert!(!dir.exists());
    let n = count(&server, &format!("SELECT COUNT(*) FROM kwants WHERE space_id = '{new_id}'")).await;
    assert_eq!(n, 0, "the moved bots went with it");
    let n = count(&server, "SELECT COUNT(*) FROM kwants").await;
    assert_eq!(n, server_bots, "only the moved bots went: the server's own bots stay");
    let (st, body) = call(&mac, "DELETE", &format!("/api/spaces/{}/move", s.space.as_str()), Value::Null).await;
    assert_eq!((st, body["code"].as_str()), (StatusCode::CONFLICT, Some("not_moved_in")));

    // Once anything happened in a moved-in space, it is not a half copy any more
    let (st, got) = import(&server, &bytes, "").await;
    assert_eq!(st, StatusCode::CREATED);
    let new_space = SpaceId::new(got["space_id"].as_str().unwrap());
    let k = server.state.db.list_kwants(&new_space).await.unwrap().remove(0);
    server.state.db.add_memory(&k.id, "Something new", "user").await.unwrap();
    let (st, body) = call(&server, "DELETE", &format!("/api/spaces/{}/move", new_space.as_str()), Value::Null).await;
    assert_eq!((st, body["code"].as_str()), (StatusCode::CONFLICT, Some("in_use")), "{body}");
}

// --- moved-space-keeps-approvals-choice ------------------------------------------------------

/// `bytes` with its `move.json` replaced by `header`, as a streamed deflated zip like the one
/// the archive route writes, `move.json` first.
fn with_header(bytes: &[u8], header: &Value) -> Vec<u8> {
    use std::io::Write;
    let mut z = zip::ZipWriter::new_stream(Vec::new());
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    z.start_file("move.json", opts).unwrap();
    z.write_all(header.to_string().as_bytes()).unwrap();
    for (name, b) in entries(bytes).into_iter().filter(|(n, _)| n != "move.json") {
        z.start_file(name.as_str(), opts).unwrap();
        z.write_all(&b).unwrap();
    }
    z.finish().unwrap().into_inner()
}

async fn chosen_after_import(server: &Env, bytes: &[u8]) -> (String, bool) {
    let (st, got) = import(server, bytes, "").await;
    assert_eq!(st, StatusCode::CREATED, "import: {got}");
    let new_space = SpaceId::new(got["space_id"].as_str().unwrap());
    let db = &server.state.db;
    (db.space_approvals(&new_space).await.unwrap(), db.space_approvals_chosen(&new_space).await.unwrap())
}

#[tokio::test]
async fn h_a_moved_space_keeps_the_persons_approvals_choice() {
    let (mac, server) = (setup().await, setup().await);
    let s = seed(&mac).await;
    mac.state.db.set_space_approvals(&s.space, "ask").await.unwrap();
    assert!(mac.state.db.space_approvals_chosen(&s.space).await.unwrap());

    let bytes = archive(&mac, &s.space).await;
    assert_eq!(header(&bytes)["source"]["approvals_chosen"], true, "the archive carries the choice");
    let (mode, chosen) = chosen_after_import(&server, &bytes).await;
    assert_eq!(mode, "ask");
    assert!(chosen, "the person already chose this space's approvals, so the one-time tip stays gone");
}

#[tokio::test]
async fn i_a_space_nobody_chose_for_arrives_unchosen() {
    let (mac, server) = (setup().await, setup().await);
    let s = seed(&mac).await;
    assert!(!mac.state.db.space_approvals_chosen(&s.space).await.unwrap());

    let bytes = archive(&mac, &s.space).await;
    assert_eq!(header(&bytes)["source"]["approvals_chosen"], false);
    let (_, chosen) = chosen_after_import(&server, &bytes).await;
    assert!(!chosen, "never chosen on the old kwant, so not chosen here: the tip is for this space");
}

#[tokio::test]
async fn j_an_archive_from_before_the_field_imports_unchosen() {
    let (mac, server) = (setup().await, setup().await);
    let s = seed(&mac).await;
    mac.state.db.set_space_approvals(&s.space, "ask").await.unwrap();

    let bytes = archive(&mac, &s.space).await;
    let mut h = header(&bytes);
    h["source"].as_object_mut().unwrap().remove("approvals_chosen");
    let (mode, chosen) = chosen_after_import(&server, &with_header(&bytes, &h)).await;
    assert_eq!(mode, "ask");
    assert!(!chosen, "an older archive says nothing about a choice, so none is guessed");
}

#[tokio::test]
async fn k_a_mode_the_new_server_picks_is_not_the_persons_choice() {
    let (mac, server) = (setup().await, setup().await);
    let s = seed(&mac).await;
    mac.state.db.set_space_approvals(&s.space, "off").await.unwrap();
    let bytes = archive(&mac, &s.space).await;

    // Saved passwords on the new server force Ask: the person never chose that here
    server.state.credentials.local().save("some-team", "https://old.test", "u", "DUMMY-LOCAL-PW").await.unwrap();
    let (mode, chosen) = chosen_after_import(&server, &bytes).await;
    assert_eq!(mode, "ask");
    assert!(!chosen, "a forced Ask isn't the person's choice");

    // A mode the new server can't read falls back to the new-space default, also not chosen
    let other = setup().await;
    let mut h = header(&bytes);
    h["source"]["approvals"] = json!("sometimes");
    let (_, chosen) = chosen_after_import(&other, &with_header(&bytes, &h)).await;
    assert!(!chosen, "a fallback mode isn't the person's choice");
}

/// The note on what stays behind names the repo in its plain form; the team's row travels as before.
#[tokio::test]
async fn a_move_note_shows_the_plain_repo_link() {
    let mac = setup().await;
    let s = seed(&mac).await;
    let typed = "https://not-a-real-one@host.example/acme/web.git";
    for (name, link) in [("Web", typed), ("Ops", "https://name:not-a-real-one@host.example/acme/ops.git")] {
        let team = NewTeam {
            name: name.into(),
            description: None,
            icon: None,
            lead_kwant_id: s.bots[0].clone(),
            member_kwants: vec![s.bots[0].clone()],
            workspace_path: None,
            repo_url: Some(link.into()),
        };
        mac.state.db.create_team(&s.space, &team).await.unwrap();
    }

    let bytes = archive(&mac, &s.space).await;
    let h = header(&bytes);
    let left = h["left_behind"]["folders"].as_array().unwrap();
    for (name, plain) in [("Web", "https://host.example/acme/web.git"), ("Ops", "https://host.example/acme/ops.git")] {
        let note = left.iter().find(|f| f["team"] == name).unwrap_or_else(|| panic!("{left:?}"));
        assert_eq!(note["why"], format!("a clone of {plain}; it is cloned again there"));
    }
    assert!(!h.to_string().contains("not-a-real-one"), "{h}");
    let rows = String::from_utf8(entries(&bytes)["rows/teams.jsonl"].clone()).unwrap();
    assert!(rows.contains(typed), "the row still has the link the clone there uses");
}

// --- moved-in-space-forgets-old-accounts ------------------------------------------------------

/// A reply `bot` saved, with `meta` stored exactly as written.
async fn save_reply(e: &Env, bot: &str, text: &str, meta: &str) {
    let m = NewMessage {
        channel_id: None,
        direct_kwant_id: Some(bot.into()),
        sender_role: "kwant".into(),
        sender_id: "Ana".into(),
        text: text.into(),
        reasoning_content: None,
        tool_calls: None,
        tokens_used: 0,
    };
    let id = e.state.db.insert_message_with(&m, &MessageExtra::default()).await.unwrap().id;
    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", e.state.config.data_dir.join("kwnt.db").display())).await.unwrap();
    let done = sqlx::query("UPDATE messages SET meta = ? WHERE id = ?").bind(meta).bind(&id).execute(&pool).await.unwrap();
    assert_eq!(done.rows_affected(), 1);
    pool.close().await;
}

/// The stored meta of the one message that says `text`.
async fn saved_meta(e: &Env, text: &str) -> String {
    let url = format!("sqlite://{}?mode=ro", e.state.config.data_dir.join("kwnt.db").display());
    let pool = sqlx::SqlitePool::connect(&url).await.unwrap();
    let found: Vec<(String,)> = sqlx::query_as("SELECT meta FROM messages WHERE text = ?").bind(text).fetch_all(&pool).await.unwrap();
    pool.close().await;
    assert_eq!(found.len(), 1, "one message says {text:?}");
    found.into_iter().next().unwrap().0
}

/// What a reply on this computer's own Claude sign-in saves, in the first space.
fn on_this_machine() -> Value {
    json!({
        "ran_on": {
            "engine": "claude", "engine_name": "Claude Code CLI", "family": "claude", "model": "opus", "model_label": "Opus",
            "tier": "deep", "picked_by": "laya", "effort": "high", "profile_id": system_profile_id("claude"), "account": "This machine",
            "reported_model": "claude-opus-5-5",
        },
        "usage": { "fresh_input": 1200, "cache_read": 34000, "cache_write": 560, "output": 789, "cost_usd": 0.12 },
    })
}

async fn move_in(mac: &Env, server: &Env, s: &Seeded) {
    let bytes = archive(mac, &s.space).await;
    let (st, got) = import(server, &bytes, "").await;
    assert_eq!(st, StatusCode::CREATED, "import: {got}");
}

#[tokio::test]
async fn a_moved_reply_keeps_what_it_ran_on_but_not_the_account_id() {
    let (mac, server) = (setup().await, setup().await);
    let s = seed(&mac).await;
    save_reply(&mac, &s.bots[0], "Here is the plan.", &on_this_machine().to_string()).await;
    move_in(&mac, &server, &s).await;

    let mut want = on_this_machine();
    want["ran_on"].as_object_mut().unwrap().remove("profile_id");
    let got: Value = serde_json::from_str(&saved_meta(&server, "Here is the plan.").await).unwrap();
    assert_eq!(got, want, "only the old computer's account id is gone");
    let kept: Value = serde_json::from_str(&saved_meta(&mac, "Here is the plan.").await).unwrap();
    assert_eq!(kept, on_this_machine(), "the copy on the old computer stays as it was");
}

#[tokio::test]
async fn a_moved_reply_is_no_proof_that_this_computers_sign_in_worked() {
    let (mac, server) = (setup().await, setup().await);
    let s = seed(&mac).await;
    save_reply(&mac, &s.bots[0], "Here is the plan.", &on_this_machine().to_string()).await;
    let own = [system_profile_id("claude")];
    assert!(mac.state.db.sign_in_worked(&own, "claude").await.unwrap(), "it did work on the old computer");
    move_in(&mac, &server, &s).await;

    // Every space's This machine account here, as the chat asks it
    let here = server.state.db.system_profile_ids("claude").await.unwrap();
    assert!(here.contains(&own[0]), "{here:?}");
    assert!(!server.state.db.sign_in_worked(&here, "claude").await.unwrap(), "nobody ever signed in on this one");
}

/// The monthly budget and daily spending notices carry counts named `…_tokens`, and a suggested
/// connection says `"secret": true`: hiding keys must not break them.
#[tokio::test]
async fn a_moved_notice_keeps_its_numbers() {
    let budget = json!({ "kind": "bot_budget_stopped", "kwant_name": "Ana", "month": "2026-12", "over": "tokens", "percent": 102, "used_tokens": 5120, "budget_tokens": 5000, "used_usd": 0.42, "budget_usd": 0.0 });
    let spend = json!({ "kind": "spend_stopped", "day": "2026-12-26", "over": "tokens", "used_tokens": 17400, "stop_tokens": 10000, "used_usd": 0.84, "stop_usd": 0.0 });
    let card = json!({ "kind": "mcp_suggestion", "title": "Acme", "inputs": [{ "name": "Key", "required": true, "secret": true, "template": null }], "status": "pending" });
    let (mac, server) = (setup().await, setup().await);
    let s = seed(&mac).await;
    for (text, meta) in [("budget", &budget), ("spend", &spend), ("card", &card)] {
        save_reply(&mac, &s.bots[0], text, &meta.to_string()).await;
    }
    move_in(&mac, &server, &s).await;
    for (text, meta) in [("budget", budget), ("spend", spend), ("card", card)] {
        assert_eq!(saved_meta(&server, text).await, meta.to_string(), "{text}");
    }
}

/// Guard: a meta kwnt can't read, or with nothing to take out, moves byte for byte and stops nothing.
#[tokio::test]
async fn a_reply_with_an_odd_meta_moves_in_unchanged() {
    let odd = [
        "",
        "not json",
        r#"{"ran_on": {"engine": "claude", "profile_id": "prf_system_claude""#,
        r#"{"ran_on": "vm"}"#,
        r#"{"ran_on": null}"#,
        r#"{"ran_on": ["profile_id"]}"#,
        r#"{"ran_on": {"model": "opus", "engine": "claude"}}"#,
        r#"["ran_on", "profile_id"]"#,
        r#""ran_on""#,
        "7",
    ];
    let (mac, server) = (setup().await, setup().await);
    let s = seed(&mac).await;
    for (i, meta) in odd.iter().enumerate() {
        save_reply(&mac, &s.bots[0], &format!("odd {i}"), meta).await;
    }
    move_in(&mac, &server, &s).await;
    for (i, meta) in odd.iter().enumerate() {
        assert_eq!(saved_meta(&server, &format!("odd {i}")).await, *meta, "odd {i}");
    }
}

/// Guard: the account a sign-in card's button opens and the names of a switch stay. They only say
/// where to look and what happened, and without the id the card would lose its button.
#[tokio::test]
async fn a_moved_sign_in_card_keeps_its_button() {
    let account = json!({ "profile_id": system_profile_id("claude"), "name": "This machine", "engine": "Claude", "fix": "sign_in" });
    let card = json!({ "kind": "setup_needed", "reason": "signed_out", "line": "The Claude sign-in on this computer no longer works.", "account": account });
    let switched = json!({ "failover": [{ "from_profile_id": system_profile_id("claude"), "from_name": "This machine", "to_profile_id": "prf_work", "to_name": "Work", "class": "quota" }] });
    let (mac, server) = (setup().await, setup().await);
    let s = seed(&mac).await;
    save_reply(&mac, &s.bots[0], "card", &card.to_string()).await;
    save_reply(&mac, &s.bots[0], "switched", &switched.to_string()).await;
    move_in(&mac, &server, &s).await;
    for (text, meta) in [("card", card), ("switched", switched)] {
        assert_eq!(serde_json::from_str::<Value>(&saved_meta(&server, text).await).unwrap(), meta);
    }
    let here = server.state.db.system_profile_ids("claude").await.unwrap();
    assert!(!server.state.db.sign_in_worked(&here, "claude").await.unwrap(), "neither is proof of a sign-in");
}

/// A name such as `secrets` counts for the objects and lists under it, wherever a message keeps them.
#[tokio::test]
async fn a_secret_in_a_list_under_a_secret_name_stays_behind() {
    let key = "abcd1234efgh";
    let meta = json!({ "kind": "note", "secrets": [{ "name": "production", "value": key }], "tokens": { "input": 5000 }, "step": "Saved for later" });
    let (mac, server) = (setup().await, setup().await);
    let s = seed(&mac).await;
    save_reply(&mac, &s.bots[0], "Here is the setup.", &meta.to_string()).await;

    let bytes = archive(&mac, &s.space).await;
    for (name, body) in entries(&bytes) {
        assert!(!String::from_utf8_lossy(&body).contains(key), "{name} holds it");
    }
    let (st, got) = import(&server, &bytes, "").await;
    assert_eq!(st, StatusCode::CREATED, "import: {got}");
    let mut want = meta.clone();
    want["secrets"][0]["value"] = json!("[removed key]");
    let got: Value = serde_json::from_str(&saved_meta(&server, "Here is the setup.").await).unwrap();
    assert_eq!(got, want, "only the value is gone");
    let kept: Value = serde_json::from_str(&saved_meta(&mac, "Here is the setup.").await).unwrap();
    assert_eq!(kept, meta, "the copy on the old computer stays as it was");
}
