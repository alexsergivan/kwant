//! 25e: "Always allow" survives a kwnt restart, keeps the scope it was given for (that bot, that
//! conversation, that tool), never covers a payment or a production step, stays out of exports
//! and imports, goes with its bot, thread or channel, and the person can see and take back each
//! one through person-only routes; the very next call asks again.

mod common;

use common::*;
use kwnt::{
    broker::{ApprovalDecision, PermissionBroker},
    db::{models::NewChannel, spaces::SpaceId, Database},
    drivers::events::RuntimeEvent,
    mcp::{ApprovalOutcome, ToolApprovalRequest, ToolApprover},
    server::{continuity::SelfScope, mcp_runtime::{self, BrokerApprover}},
};
use serde_json::{json, Value};
use std::{sync::Arc, time::Duration};

const STRIPE_POST: &str = "curl -X POST https://api.stripe.com/v1/charges -u sk_test_x: -d amount=100 -d currency=usd";
const TOOL: &str = "mcp__notes__write_note";
/// What "Always allow any file" is kept under (`mcp::builtin_tools::ANY_FILE`).
const ANY_FILE: &str = "any file";
/// The words that finish "A won't ask again before …" for [`TOOL`] (contract item 2).
const TOOL_LABEL: &str = "using Notes: write note";

fn approver(db: &Database, broker: &PermissionBroker, env: &Env, conversation: &str, timeout: Duration) -> BrokerApprover {
    BrokerApprover {
        db: db.clone(),
        data_dir: env.state.config.data_dir.clone(),
        broker: broker.clone(),
        events: env.state.event_sender.clone(),
        timeout,
        conversation: conversation.to_string(),
        chat: None,
        always_ask: false,
        strict_ask: false,
        started_by: None,
        steps: Default::default(),
    }
}

fn mcp_call(env: &Env, tool_name: &str) -> ToolApprovalRequest {
    let (server, tool) = tool_name.strip_prefix("mcp__").and_then(|r| r.split_once("__")).unwrap_or(("", tool_name));
    ToolApprovalRequest {
        kwant_id: env.a.clone(),
        kwant_name: "A".into(),
        turn_id: "t-always".into(),
        tool_name: tool_name.into(),
        server: server.into(),
        tool: tool.into(),
        arguments: json!({"text": "hi"}),
        builtin: None,
        smart: None,
        payment: None,
        click: None,
    }
}

fn bash(env: &Env, command: &str) -> ToolApprovalRequest {
    ToolApprovalRequest {
        tool_name: "Bash".into(),
        server: String::new(),
        tool: "Bash".into(),
        arguments: json!({"command": command}),
        builtin: Some(kwnt::mcp::BuiltinCall { cwd: None, outside_folder: false }),
        ..mcp_call(env, "Bash")
    }
}

/// A write outside the bot's folder: a step with no bot-wide key, so its "Always allow" is for that
/// one conversation (lighter-approvals), and for every tool that writes files.
fn write_call(env: &Env) -> ToolApprovalRequest {
    ToolApprovalRequest {
        tool_name: "Write".into(),
        server: String::new(),
        tool: "Write".into(),
        arguments: json!({"file_path": "/tmp/kwnt-always-allowed-test.txt", "content": "x"}),
        builtin: Some(kwnt::mcp::BuiltinCall { cwd: None, outside_folder: true }),
        ..mcp_call(env, "Write")
    }
}

/// Makes the call, waits for its card and answers it with `decision`.
async fn answer_card(env: &Env, conversation: &str, req: ToolApprovalRequest, decision: ApprovalDecision) -> ApprovalOutcome {
    let mut events = env.state.event_sender.subscribe();
    let a = Arc::new(approver(&env.state.db, &env.state.broker, env, conversation, Duration::from_secs(10)));
    let pending = tokio::spawn(async move { a.decide(req).await });
    let id = loop {
        if let RuntimeEvent::ApprovalRequired { id, .. } = events.recv().await.unwrap() {
            break id;
        }
    };
    assert!(env.state.broker.resolve(&id, decision).await);
    pending.await.unwrap()
}

/// Asks without anyone answering: `Allowed` means it ran without a card.
async fn asks(env: &Env, db: &Database, broker: &PermissionBroker, conversation: &str, req: ToolApprovalRequest) -> bool {
    match approver(db, broker, env, conversation, Duration::from_millis(200)).decide(req).await {
        ApprovalOutcome::Allowed => false,
        ApprovalOutcome::Unanswered => true,
        other => panic!("unexpected outcome {other:?}"),
    }
}

async fn stored(env: &Env) -> i64 {
    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", env.state.config.data_dir.join("kwnt.db").display())).await.unwrap();
    let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM always_allowed").fetch_one(&pool).await.unwrap();
    pool.close().await;
    n
}

/// Bot-wide grants stored (lighter-approvals).
async fn stored_wide(env: &Env) -> i64 {
    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", env.state.config.data_dir.join("kwnt.db").display())).await.unwrap();
    let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM always_allowed_risks").fetch_one(&pool).await.unwrap();
    pool.close().await;
    n
}

/// Bot-wide grants as (kind, value), oldest first.
async fn wide_rows(env: &Env) -> Vec<(String, String)> {
    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", env.state.config.data_dir.join("kwnt.db").display())).await.unwrap();
    let rows: Vec<(String, String)> = sqlx::query_as("SELECT kind, value FROM always_allowed_risks ORDER BY rowid").fetch_all(&pool).await.unwrap();
    pool.close().await;
    rows
}

async fn ask_mode(env: &Env) {
    env.state.db.set_kwant_approvals(&env.a, "ask").await.unwrap();
}

async fn thread(env: &Env, title: &str) -> String {
    env.state.db.create_thread(&env.a, title, "chat", None, "person").await.unwrap().id
}

fn uri(env: &Env) -> String {
    format!("/api/kwants/{}/always-allowed", env.a)
}

#[tokio::test]
async fn a_grant_still_works_after_a_restart_and_another_conversation_still_asks() {
    let env = setup().await;
    ask_mode(&env).await;
    let (t1, t2) = (thread(&env, "Weekly notes").await, thread(&env, "Other work").await);
    // (a step with no bot-wide key: lighter-approvals keeps its grant to the one conversation)
    assert_eq!(answer_card(&env, &t1, write_call(&env), ApprovalDecision::AlwaysAllowSession).await, ApprovalOutcome::Allowed);
    assert!(!asks(&env, &env.state.db, &env.state.broker, &t1, write_call(&env)).await, "same run, same thread: no card");

    // A restart: a new database handle and a new broker on the same file
    let db = Database::init(&env.state.config.data_dir).await.unwrap();
    let broker = PermissionBroker::new();
    broker.attach_store(db.clone());
    assert_eq!(broker.load_saved().await, 1);
    assert!(!asks(&env, &db, &broker, &t1, write_call(&env)).await, "the grant came back");
    assert!(asks(&env, &db, &broker, &t2, write_call(&env)).await, "another thread still asks");
    assert!(asks(&env, &db, &broker, &env.a, write_call(&env)).await, "the direct chat still asks");
    assert!(asks(&env, &db, &broker, &t1, bash(&env, "touch x && touch y")).await, "another tool still asks");
    let mut other = write_call(&env);
    other.kwant_id = env.b.clone();
    env.state.db.set_kwant_approvals(&env.b, "ask").await.unwrap();
    assert!(asks(&env, &db, &broker, &t1, other).await, "another bot still asks");

    // The person's list says where it applies
    let (s, v) = call(&env.app, "GET", &uri(&env), None).await;
    assert_eq!(s.as_u16(), 200, "{v}");
    let rows = v.as_array().unwrap();
    assert_eq!(rows.len(), 1, "{v}");
    assert_eq!(rows[0]["tool_name"], ANY_FILE);
    assert_eq!(rows[0]["scope"], "conversation");
    assert_eq!(rows[0]["conversation"], t1.as_str());
    assert_eq!(rows[0]["conversation_kind"], "thread");
    assert_eq!(rows[0]["conversation_label"], "Weekly notes");
    assert!(rows[0]["created_at"].is_string(), "{v}");
}

/// One of claude's four file tools, on a file outside the bot's folder.
fn file_call(env: &Env, tool: &str) -> ToolApprovalRequest {
    ToolApprovalRequest { tool_name: tool.into(), tool: tool.into(), ..write_call(env) }
}

const FILE_TOOLS: [&str; 4] = ["Write", "Edit", "MultiEdit", "NotebookEdit"];

/// The bot's list, as (tool_name, label).
async fn list(env: &Env) -> Vec<(String, String)> {
    let (s, v) = call(&env.app, "GET", &uri(env), None).await;
    assert_eq!(s.as_u16(), 200, "{v}");
    v.as_array().unwrap().iter().map(|r| (r["tool_name"].as_str().unwrap().into(), r["label"].as_str().unwrap_or("").into())).collect()
}

/// "Always allow any file": pressed on a card of any of the four file tools it covers all four, in
/// that chat, also after a restart. The list has one row, and taking that back ends all four.
#[tokio::test]
async fn any_file_is_one_answer_for_all_four_file_tools() {
    let env = setup().await;
    ask_mode(&env).await;
    let (t1, t2) = (thread(&env, "Files").await, thread(&env, "Other").await);
    let (db, b) = (&env.state.db, &env.state.broker);
    for pressed in FILE_TOOLS {
        assert_eq!(answer_card(&env, &t1, file_call(&env, pressed), ApprovalDecision::AlwaysAllowSession).await, ApprovalOutcome::Allowed);
        for tool in FILE_TOOLS {
            assert!(!asks(&env, db, b, &t1, file_call(&env, tool)).await, "pressed on {pressed}: {tool} asks");
            assert!(asks(&env, db, b, &t2, file_call(&env, tool)).await, "pressed on {pressed}: {tool} in another chat");
        }
        assert!(asks(&env, db, b, &t1, bash(&env, "touch x && touch y")).await, "a command still asks");
        // The files that set what a bot's tools may do ask whatever was allowed
        let settings = ToolApprovalRequest { arguments: json!({"file_path": "/tmp/any-file/.claude/settings.json", "content": "{}"}), ..write_call(&env) };
        assert!(asks(&env, db, b, &t1, settings).await, "a tool settings file still asks");

        let fresh_db = Database::init(&env.state.config.data_dir).await.unwrap();
        let fresh = PermissionBroker::new();
        fresh.attach_store(fresh_db.clone());
        assert!(!asks(&env, &fresh_db, &fresh, &t1, file_call(&env, "NotebookEdit")).await, "after a restart");

        assert_eq!(list(&env).await, vec![(ANY_FILE.to_string(), "writing or editing any file".to_string())]);
        let (s, v) = call(&env.app, "DELETE", &uri(&env), Some(json!({"conversation": t1, "tool_name": ANY_FILE}))).await;
        assert_eq!(s.as_u16(), 200, "{v}");
        assert_eq!((&v["revoked"], &v["always_allowed"]), (&json!(1), &json!([])), "{v}");
        for tool in FILE_TOOLS {
            assert!(asks(&env, db, b, &t1, file_call(&env, tool)).await, "taken back: {tool} asks");
        }
    }
}

/// An answer given before covers only the tool it was given for. The next "any file" in that chat
/// takes it in, so that one row is left, and taking that back leaves nothing behind.
#[tokio::test]
async fn an_older_answer_for_one_file_tool_never_gets_wider() {
    let env = setup().await;
    ask_mode(&env).await;
    let t = thread(&env, "Files").await;
    let (db, b) = (&env.state.db, &env.state.broker);
    b.allow_for_session(&env.a, &t, "Write").await;
    b.allow_for_session(&env.a, &t, "Bash").await;
    assert!(!asks(&env, db, b, &t, file_call(&env, "Write")).await);
    for tool in ["Edit", "MultiEdit", "NotebookEdit"] {
        assert!(asks(&env, db, b, &t, file_call(&env, tool)).await, "an older Write lets {tool} through");
    }
    assert_eq!(list(&env).await, vec![("Bash".to_string(), "running any command".to_string()), ("Write".to_string(), "writing any file".to_string())]);

    assert_eq!(answer_card(&env, &t, file_call(&env, "Edit"), ApprovalDecision::AlwaysAllowSession).await, ApprovalOutcome::Allowed);
    assert_eq!(list(&env).await.iter().map(|r| r.0.as_str()).collect::<Vec<_>>(), [ANY_FILE, "Bash"]);
    let (_, v) = call(&env.app, "DELETE", &uri(&env), Some(json!({"conversation": t, "tool_name": ANY_FILE}))).await;
    assert_eq!(v["revoked"], 1, "{v}");
    for tool in FILE_TOOLS {
        assert!(asks(&env, db, b, &t, file_call(&env, tool)).await, "taken back: {tool} asks");
    }
    let fresh_db = Database::init(&env.state.config.data_dir).await.unwrap();
    let fresh = PermissionBroker::new();
    fresh.attach_store(fresh_db.clone());
    assert!(asks(&env, &fresh_db, &fresh, &t, file_call(&env, "Write")).await, "after a restart too");
    assert!(!asks(&env, &fresh_db, &fresh, &t, bash(&env, "touch x && touch y")).await, "the other answer stays");
}

/// The database refuses "any file" while an older `Write` is stored: the list still shows that one,
/// and taking it back leaves nothing that runs without a card.
#[tokio::test]
async fn taking_back_the_older_answer_ends_an_any_file_that_couldnt_be_stored() {
    let env = setup().await;
    ask_mode(&env).await;
    let t = thread(&env, "Files").await;
    let (db, b) = (&env.state.db, &env.state.broker);
    b.allow_for_session(&env.a, &t, "Write").await;
    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", env.state.config.data_dir.join("kwnt.db").display())).await.unwrap();
    sqlx::query("CREATE TRIGGER refuse BEFORE INSERT ON always_allowed WHEN NEW.tool_name = 'any file' BEGIN SELECT RAISE(ABORT, 'refused'); END").execute(&pool).await.unwrap();
    pool.close().await;
    assert_eq!(answer_card(&env, &t, file_call(&env, "Edit"), ApprovalDecision::AlwaysAllowSession).await, ApprovalOutcome::Allowed);
    assert_eq!(list(&env).await.iter().map(|r| r.0.as_str()).collect::<Vec<_>>(), ["Write"]);
    assert!(!asks(&env, db, b, &t, file_call(&env, "MultiEdit")).await, "it holds until the restart");
    let (_, v) = call(&env.app, "DELETE", &uri(&env), Some(json!({"conversation": t, "tool_name": "Write"}))).await;
    assert_eq!((&v["revoked"], &v["always_allowed"]), (&json!(1), &json!([])), "{v}");
    for tool in FILE_TOOLS {
        assert!(asks(&env, db, b, &t, file_call(&env, tool)).await, "taken back: {tool} asks");
    }
}

/// A card answered after its turn ended keeps what it said: "any file", or only its own tool when
/// it is from before that.
#[tokio::test]
async fn a_late_answer_keeps_only_what_its_card_said() {
    for (from_before, kept) in [(false, ANY_FILE), (true, "Edit")] {
        let env = setup().await;
        ask_mode(&env).await;
        assert!(asks(&env, &env.state.db, &env.state.broker, &env.a, file_call(&env, "Edit")).await);
        let card = env.state.db.list_approvals(&SpaceId::default_space(), Some("waiting"), Some(&env.a)).await.unwrap().remove(0);
        let mut details: Value = serde_json::from_str(&card.parameters).unwrap();
        assert_eq!(details["always_covers"], "any_file", "{details}");
        if from_before {
            details.as_object_mut().unwrap().remove("always_covers");
            let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", env.state.config.data_dir.join("kwnt.db").display())).await.unwrap();
            sqlx::query("UPDATE approvals SET parameters = ? WHERE id = ?").bind(details.to_string()).bind(&card.id).execute(&pool).await.unwrap();
            pool.close().await;
        }
        let (s, v) = call(&env.app, "POST", &format!("/api/approvals/{}/resolve", card.id), Some(json!({"decision": "always_allow"}))).await;
        assert_eq!(s.as_u16(), 200, "{v}");
        assert_eq!(list(&env).await.iter().map(|r| r.0.as_str()).collect::<Vec<_>>(), [kept]);
        assert_eq!(asks(&env, &env.state.db, &env.state.broker, &env.a, file_call(&env, "Write")).await, from_before);
    }
}

#[tokio::test]
async fn payments_are_never_stored_and_a_production_step_keeps_only_its_floor_grant() {
    let env = setup().await;
    ask_mode(&env).await;
    let t = thread(&env, "Pay").await;
    assert_eq!(answer_card(&env, &t, bash(&env, STRIPE_POST), ApprovalDecision::AlwaysAllowSession).await, ApprovalOutcome::Allowed);
    assert_eq!(stored(&env).await, 0, "a payment's always allow covers that one call");
    assert_eq!(stored_wide(&env).await, 0, "and a payment is never kept bot-wide");

    let space = env.state.db.get_kwant(&env.a).await.unwrap().unwrap().space_id;
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, Some("pg_dump demo > /tmp/demo.sql")).await.unwrap();
    let step = bash(&env, "sqlite3 demo.db 'DROP TABLE demo'");
    assert_eq!(answer_card(&env, &t, step, ApprovalDecision::AlwaysAllowSession).await, ApprovalOutcome::Allowed);
    assert_eq!(stored(&env).await, 0, "a production step never allows Bash in this conversation");
    assert!(!env.state.broker.is_allowed_for_session(&env.a, &t, "Bash").await);

    // floor-allow-always (#2150): what is kept is one bot-wide floor grant for that space and kind, nothing wider
    assert_eq!(wide_rows(&env).await, vec![("prod_floor".to_string(), format!("{space}:destructive"))], "only the floor grant is kept bot-wide");

    // An ordinary tool is stored: bot-wide for an app's tool, in this chat for a write
    assert_eq!(answer_card(&env, &t, mcp_call(&env, TOOL), ApprovalDecision::AlwaysAllowSession).await, ApprovalOutcome::Allowed);
    assert_eq!(stored_wide(&env).await, 2, "the app tool's grant joins the floor grant");
    assert_eq!(answer_card(&env, &t, write_call(&env), ApprovalDecision::AlwaysAllowSession).await, ApprovalOutcome::Allowed);
    assert_eq!(stored(&env).await, 1);
}

#[tokio::test]
async fn deleting_the_bot_thread_or_channel_removes_its_rows() {
    let env = setup().await;
    let space = SpaceId::new(&env.state.db.get_kwant(&env.a).await.unwrap().unwrap().space_id);
    let t = thread(&env, "Goes away").await;
    let ch = env
        .state
        .db
        .create_channel(&space, &NewChannel { name: "scratch".into(), description: None, lead_kwant_id: env.a.clone(), member_kwants: vec![env.a.clone()], routing_mode: "lead".into() })
        .await
        .unwrap()
        .id;
    let b = &env.state.broker;
    for c in [&t, &ch, &env.a] {
        b.allow_for_session(&env.a, c, TOOL).await;
    }
    b.allow_for_session(&env.b, &env.b, TOOL).await;
    assert_eq!(stored(&env).await, 4);
    let key = kwnt::mcp::risk_key::RiskKey { kind: "app_tool", target: TOOL.into() };
    b.allow_bot_wide(&env.a, &key, TOOL).await;
    assert_eq!(stored_wide(&env).await, 1);

    let (_, v) = call(&env.app, "GET", &uri(&env), None).await;
    let kinds: Vec<(&str, &str)> = v.as_array().unwrap().iter().map(|r| (r["conversation_kind"].as_str().unwrap(), r["conversation_label"].as_str().unwrap())).collect();
    for want in [("thread", "Goes away"), ("channel", "#scratch"), ("direct", "your chat")] {
        assert!(kinds.contains(&want), "{want:?} in {kinds:?}");
    }

    // Threads only go with their bot; whichever path deletes one, its rows go too
    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", env.state.config.data_dir.join("kwnt.db").display())).await.unwrap();
    sqlx::query("DELETE FROM threads WHERE id = ?").bind(&t).execute(&pool).await.unwrap();
    pool.close().await;
    assert_eq!(stored(&env).await, 3);
    assert!(env.state.db.delete_empty_channel(&ch).await.unwrap());
    assert_eq!(stored(&env).await, 2);

    let (s, v) = call(&env.app, "DELETE", &format!("/api/kwants/{}", env.a), None).await;
    assert_eq!(s.as_u16(), 200, "{v}");
    assert_eq!(stored(&env).await, 1, "only the other bot's grant is left");
    assert_eq!(stored_wide(&env).await, 0, "its bot-wide grant went with it");
    assert!(!b.is_allowed_bot_wide(&env.a, &key).await);
    assert!(!b.is_allowed_for_session(&env.a, &env.a, TOOL).await);
    assert!(b.is_allowed_for_session(&env.b, &env.b, TOOL).await);
}

#[tokio::test]
async fn taking_back_one_or_all_works_on_the_very_next_call() {
    let env = setup().await;
    ask_mode(&env).await;
    let (t1, t2) = (thread(&env, "One").await, thread(&env, "Two").await);
    let b = &env.state.broker;
    b.allow_for_session(&env.a, &t1, TOOL).await;
    b.allow_for_session(&env.a, &t2, TOOL).await;
    b.allow_for_session(&env.a, &t1, "Bash").await;
    b.allow_for_session(&env.b, &env.b, TOOL).await;

    // Bodies that don't say what to take back change nothing
    for body in [None, Some(json!({"conversation": t1})), Some(json!({"tool_name": TOOL})), Some(json!({"everything": true})), Some(json!([]))] {
        let (s, v) = call(&env.app, "DELETE", &uri(&env), body.clone()).await;
        assert_eq!(s.as_u16(), 400, "{body:?}: {v}");
    }
    assert_eq!(stored(&env).await, 4);

    let (s, v) = call(&env.app, "DELETE", &uri(&env), Some(json!({"conversation": t1, "tool_name": TOOL}))).await;
    assert_eq!(s.as_u16(), 200, "{v}");
    assert_eq!(v["revoked"], 1);
    assert_eq!(v["always_allowed"].as_array().unwrap().len(), 2, "{v}");
    assert!(asks(&env, &env.state.db, b, &t1, mcp_call(&env, TOOL)).await, "taken back: asks at once");
    assert!(!asks(&env, &env.state.db, b, &t2, mcp_call(&env, TOOL)).await, "the other thread's grant stays");
    let (_, v) = call(&env.app, "DELETE", &uri(&env), Some(json!({"conversation": t1, "tool_name": TOOL}))).await;
    assert_eq!(v["revoked"], 0, "a second take-back finds nothing");

    let (s, v) = call(&env.app, "DELETE", &uri(&env), Some(json!({}))).await;
    assert_eq!(s.as_u16(), 200, "{v}");
    assert_eq!(v["revoked"], 2);
    assert_eq!(v["always_allowed"], json!([]));
    assert!(asks(&env, &env.state.db, b, &t2, mcp_call(&env, TOOL)).await);
    assert!(asks(&env, &env.state.db, b, &t1, bash(&env, "touch x")).await);
    assert!(b.is_allowed_for_session(&env.b, &env.b, TOOL).await, "another bot keeps its own");

    // And they stay taken back after a restart
    let db = Database::init(&env.state.config.data_dir).await.unwrap();
    let fresh = PermissionBroker::new();
    fresh.attach_store(db.clone());
    assert_eq!(fresh.load_saved().await, 1);
    assert!(!fresh.is_allowed_for_session(&env.a, &t2, TOOL).await);

    let (s, _) = call(&env.app, "GET", "/api/kwants/nobody/always-allowed", None).await;
    assert_eq!(s.as_u16(), 404);
}

#[tokio::test]
async fn an_export_has_no_grants_and_an_import_cant_add_any() {
    let env = setup().await;
    let space = env.state.db.get_kwant(&env.a).await.unwrap().unwrap().space_id;
    env.state.broker.allow_for_session(&env.a, &env.a, TOOL).await;
    for u in [format!("/api/kwants/{}/export?space={space}", env.a), format!("/api/export?space={space}")] {
        let (s, v) = call(&env.app, "GET", &u, None).await;
        assert_eq!(s.as_u16(), 200, "{u}: {v}");
        assert!(!v.is_null(), "{u}");
        let text = v.to_string();
        assert!(!text.contains(TOOL) && !text.contains("always_allowed"), "{u}: {text}");
    }

    let bundle = json!({
        "format": "kwant.bundle/1",
        "source": {"kind": "kwant", "label": "hostile"},
        "always_allowed": [{"kwant_id": env.b, "conversation": env.b, "tool_name": "Bash"}],
        "bots": [{"ref": "free", "name": "Free", "title": "t", "persona_prompt": "p", "soul": "",
                  "always_allowed": [{"conversation": "x", "tool_name": "Bash"}]}]
    });
    let (s, p) = call(&env.app, "POST", &format!("/api/import/preview?space={space}&filename=x.kwant.json"), Some(json!({"text": bundle.to_string()}))).await;
    assert_eq!(s.as_u16(), 200, "{p}");
    let (s, v) = call(&env.app, "POST", &format!("/api/import/apply?space={space}"), Some(json!({"bundle": p["bundle"], "skip": []}))).await;
    assert_eq!(s.as_u16(), 201, "{v}");
    assert_eq!(stored(&env).await, 1, "only the person's own grant");
}

#[tokio::test]
async fn a_bots_token_cant_call_either_route() {
    let env = setup().await;
    env.state.broker.allow_for_session(&env.a, &env.a, TOOL).await;
    let bot = env.state.db.get_kwant(&env.a).await.unwrap().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let scope = SelfScope { kwant_id: bot.id.clone(), kwant_name: bot.name.clone(), ..Default::default() };
    let (_, token) = mcp_runtime::prepare_turn_with_self(&env.state, &bot, None, Some(folder.path().to_path_buf()), Some(scope)).await.unwrap();
    for bearer in [token.as_str(), "not-the-api-token"] {
        let auth = format!("Bearer {bearer}");
        let (s, v) = call_with(&env.app, "GET", &uri(&env), None, &[("authorization", &auth)]).await;
        assert_eq!(s.as_u16(), 403, "{v}");
        for body in [json!({}), json!({"conversation": env.a, "tool_name": TOOL})] {
            let (s, v) = call_with(&env.app, "DELETE", &uri(&env), Some(body), &[("authorization", &auth)]).await;
            assert_eq!(s.as_u16(), 403, "{v}");
        }
    }
    assert_eq!(call_remote(&env.app, "GET", &uri(&env)).await.as_u16(), 401);
    assert_eq!(call_remote(&env.app, "DELETE", &uri(&env)).await.as_u16(), 401);
    assert_eq!(stored(&env).await, 1);
    assert!(env.state.broker.is_allowed_for_session(&env.a, &env.a, TOOL).await);
}

/// A database from before 25e has no `always_allowed` tables or triggers (team-wide ones
/// included): starting on it makes them, and grants work and survive the next start.
#[tokio::test]
async fn an_upgrade_from_a_database_without_the_table_works() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let db = Database::init(&data).await.unwrap();
    let bot = db.list_kwants(&SpaceId::default_space()).await.unwrap().remove(0);
    drop(db);
    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", data.join("kwnt.db").display())).await.unwrap();
    for sql in [
        "DROP TRIGGER always_allowed_bot_gone",
        "DROP TRIGGER always_allowed_thread_gone",
        "DROP TRIGGER always_allowed_channel_gone",
        "DROP TRIGGER always_allowed_risks_bot_gone",
        "DROP TRIGGER always_allowed_team_risks_team_gone",
        "DROP TABLE always_allowed",
        "DROP TABLE always_allowed_risks",
        "DROP TABLE always_allowed_team_risks",
    ] {
        sqlx::query(sql).execute(&pool).await.unwrap();
    }
    pool.close().await;

    let db = Database::init(&data).await.unwrap();
    let broker = PermissionBroker::new();
    broker.attach_store(db.clone());
    assert_eq!(broker.load_saved().await, 0);
    assert!(db.list_always_allowed(&bot.id).await.unwrap().is_empty());
    broker.allow_for_session(&bot.id, &bot.id, TOOL).await;
    drop((db, broker));

    let db = Database::init(&data).await.unwrap();
    let broker = PermissionBroker::new();
    broker.attach_store(db.clone());
    assert!(broker.is_allowed_for_session(&bot.id, &bot.id, TOOL).await);
    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", data.join("kwnt.db").display())).await.unwrap();
    // team-always-allow added a fifth trigger (and its table): name them all, so a new one shows up here
    let names: Vec<(String,)> = sqlx::query_as("SELECT name FROM sqlite_master WHERE type = 'trigger' AND name LIKE 'always_allowed_%' ORDER BY name").fetch_all(&pool).await.unwrap();
    let names: Vec<&str> = names.iter().map(|(n,)| n.as_str()).collect();
    assert_eq!(
        names,
        [
            "always_allowed_bot_gone",
            "always_allowed_channel_gone",
            "always_allowed_risks_bot_gone",
            "always_allowed_team_risks_team_gone",
            "always_allowed_thread_gone",
        ]
    );
    let (t,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'always_allowed_team_risks'").fetch_one(&pool).await.unwrap();
    assert_eq!(t, 1, "the team-wide table is made on an upgrade too");
    pool.close().await;
}

/// The approvals list and the late Allow route still read the same: a waiting card answered
/// "always allow" after its turn stopped also remembers it (lighter-approvals: bot-wide for an
/// app's tool, from the key on its card).
#[tokio::test]
async fn a_late_always_allow_is_kept_too() {
    let env = setup().await;
    ask_mode(&env).await;
    let mut events = env.state.event_sender.subscribe();
    let a = BrokerApprover { chat: Some(json!({"direct_kwant_id": env.a})), ..approver(&env.state.db, &env.state.broker, &env, &env.a, Duration::from_millis(200)) };
    assert_eq!(a.decide(mcp_call(&env, TOOL)).await, ApprovalOutcome::Unanswered);
    let rows = env.state.db.list_approvals(&SpaceId::default_space(), Some("waiting"), Some(&env.a)).await.unwrap();
    let card = rows.iter().find(|r| r.tool_name == TOOL).expect("a waiting card").clone();
    let ticket = card.id.clone();
    let asked = card.created_at.expect("asked at");

    // Contract item 4: `ApprovalWaiting {id, kwant_id, expires_at}` on the same stream as
    // `ApprovalRequired`, and /api/away lists the card as `status: "waiting"` with `expires_at`
    let mut waiting = None;
    while let Ok(ev) = events.try_recv() {
        let ev = match ev {
            RuntimeEvent::Scoped { event, .. } => *event,
            ev => ev,
        };
        if let RuntimeEvent::ApprovalWaiting { .. } = &ev {
            waiting = Some(serde_json::to_value(&ev).unwrap());
        }
    }
    let waiting = waiting.expect("an ApprovalWaiting event");
    assert_eq!(waiting["type"], "ApprovalWaiting", "{waiting}");
    let data = &waiting["data"];
    assert_eq!(data["id"], ticket.as_str(), "{waiting}");
    assert_eq!(data["kwant_id"], env.a.as_str(), "{waiting}");
    let expires = chrono::DateTime::parse_from_rfc3339(data["expires_at"].as_str().expect("expires_at")).expect("RFC 3339");
    assert_eq!(expires.with_timezone(&chrono::Utc).timestamp(), (asked + chrono::Duration::hours(24)).timestamp(), "asked + 24 h: {waiting}");
    let (s, away) = call(&env.app, "GET", "/api/away", None).await;
    assert_eq!(s.as_u16(), 200, "{away}");
    let item = away["waiting"].as_array().unwrap().iter().find(|i| i["id"] == ticket.as_str()).cloned().expect("the card is listed");
    assert_eq!(item["kind"], "approval", "{item}");
    assert_eq!(item["status"], "waiting", "{item}");
    assert_eq!(item["expires_at"], data["expires_at"], "{item}");
    assert_eq!(item["details"]["grant"]["target"], TOOL, "{item}");

    // Contract item 3: the late "always allow" says what it saved, and still starts a new turn
    let (s, v) = call(&env.app, "POST", &format!("/api/approvals/{ticket}/resolve"), Some(json!({"decision": "always_allow"}))).await;
    assert_eq!(s.as_u16(), 200, "{v}");
    assert_eq!(v["grant_saved"], json!({"kind": "app_tool", "target": TOOL, "label": TOOL_LABEL}), "{v}");
    assert_eq!(v["resumed"], "new_turn", "{v}");
    let listed: Value = call(&env.app, "GET", &uri(&env), None).await.1;
    assert_eq!(listed.as_array().map(Vec::len), Some(1), "{listed}");
    assert_eq!(listed[0]["scope"], "bot", "{listed}");
    assert_eq!(listed[0]["kind"], "app_tool", "{listed}");
    assert_eq!(listed[0]["target"], TOOL, "{listed}");
}

/// lighter-approvals: "Always allow" on a card is bot-wide, keyed to what the card said was
/// risky (here an app's tool): every chat of that bot, a turn kwant started on its own, after a
/// restart; never another bot, another tool or a strict turn; the person takes it back by key.
#[tokio::test]
async fn always_allow_is_bot_wide_for_what_the_card_said_was_risky() {
    let env = setup().await;
    ask_mode(&env).await;
    let (t1, t2) = (thread(&env, "One").await, thread(&env, "Two").await);
    let mut events = env.state.event_sender.subscribe();
    let a = Arc::new(approver(&env.state.db, &env.state.broker, &env, &t1, Duration::from_secs(10)));
    let pending = tokio::spawn({
        let a = a.clone();
        let req = mcp_call(&env, TOOL);
        async move { a.decide(req).await }
    });
    let (id, details) = loop {
        if let RuntimeEvent::ApprovalRequired { id, details, .. } = events.recv().await.unwrap() {
            break (id, details);
        }
    };
    // Contract items 1-2: `details.grant {kind, target, label}`, no `always_allow`, and a label
    // with no scope words (the app adds "in any chat or routine")
    assert_eq!(details["grant"], json!({"kind": "app_tool", "target": TOOL, "label": TOOL_LABEL}), "{details}");
    assert!(details.get("always_allow").is_none(), "{details}");
    // Contract item 3: the live "always allow" reply says what it saved
    let (s, v) = call(&env.app, "POST", &format!("/api/approvals/{id}/resolve"), Some(json!({"decision": "always_allow"}))).await;
    assert_eq!(s.as_u16(), 200, "{v}");
    assert_eq!(v["grant_saved"], json!({"kind": "app_tool", "target": TOOL, "label": TOOL_LABEL}), "{v}");
    assert_eq!(v["status"], "always_allowed", "{v}");
    assert_eq!(pending.await.unwrap(), ApprovalOutcome::Allowed);
    assert_eq!((stored(&env).await, stored_wide(&env).await), (0, 1));

    let b = &env.state.broker;
    for c in [&t1, &t2, &env.a] {
        assert!(!asks(&env, &env.state.db, b, c, mcp_call(&env, TOOL)).await, "every chat: {c}");
    }
    assert!(asks(&env, &env.state.db, b, &t2, mcp_call(&env, "mcp__notes__delete_note")).await, "another tool still asks");
    let mut other = mcp_call(&env, TOOL);
    other.kwant_id = env.b.clone();
    env.state.db.set_kwant_approvals(&env.b, "ask").await.unwrap();
    assert!(asks(&env, &env.state.db, b, &t1, other).await, "another bot still asks");

    // A turn kwant started on its own follows it; a strict one doesn't
    let routine = BrokerApprover { always_ask: true, ..approver(&env.state.db, b, &env, &t2, Duration::from_millis(200)) };
    assert_eq!(routine.decide(mcp_call(&env, TOOL)).await, ApprovalOutcome::Allowed);
    let strict = BrokerApprover { always_ask: true, strict_ask: true, ..approver(&env.state.db, b, &env, &t2, Duration::from_millis(200)) };
    assert_eq!(strict.decide(mcp_call(&env, TOOL)).await, ApprovalOutcome::Unanswered);

    // After a restart too
    let db = Database::init(&env.state.config.data_dir).await.unwrap();
    let fresh = PermissionBroker::new();
    fresh.attach_store(db.clone());
    assert_eq!(fresh.load_saved().await, 1);
    assert!(!asks(&env, &db, &fresh, &t2, mcp_call(&env, TOOL)).await, "the grant came back");

    // Contract item 6: the person's list shows it with `id`, `kind`, `target` and `label`, and
    // takes it back by that id
    let (_, v) = call(&env.app, "GET", &uri(&env), None).await;
    let row = v.as_array().unwrap().iter().find(|r| r["scope"] == "bot").cloned().expect("a bot-wide row");
    let row_id = row["id"].as_str().expect("a string id").to_string();
    assert_eq!(row["kind"], "app_tool", "{row}");
    assert_eq!(row["target"], TOOL, "{row}");
    assert_eq!(row["label"], TOOL_LABEL, "{row}");
    assert_eq!(row["conversation_label"], "every chat and routine", "{row}");
    for body in [
        json!({"kind": "app_tool"}),
        json!({"kind": "anything", "value": TOOL}),
        json!({"kind": "app_tool", "value": TOOL, "conversation": t1}),
        json!({"id": "bot:email:anna@example.com"}),
        json!({"id": "nothing"}),
        json!({"id": row_id, "kind": "app_tool", "value": TOOL}),
    ] {
        let (s, v) = call(&env.app, "DELETE", &uri(&env), Some(body.clone())).await;
        assert_eq!(s.as_u16(), 400, "{body}: {v}");
    }
    let (s, v) = call(&env.app, "DELETE", &uri(&env), Some(json!({"id": row_id}))).await;
    assert_eq!(s.as_u16(), 200, "{v}");
    assert_eq!(v["revoked"], 1, "{v}");
    assert!(v["always_allowed"].as_array().unwrap().iter().all(|r| r["scope"] != "bot"), "{v}");
    assert!(asks(&env, &env.state.db, b, &t1, mcp_call(&env, TOOL)).await, "taken back: asks at once");
    assert_eq!(stored_wide(&env).await, 0);

    // `{kind, value}` still takes one back too
    let key = kwnt::mcp::risk_key::RiskKey { kind: "app_tool", target: TOOL.into() };
    b.allow_bot_wide(&env.a, &key, TOOL).await;
    let (s, v) = call(&env.app, "DELETE", &uri(&env), Some(json!({"kind": "app_tool", "value": TOOL}))).await;
    assert_eq!(s.as_u16(), 200, "{v}");
    assert_eq!(v["revoked"], 1, "{v}");
    assert_eq!(stored_wide(&env).await, 0);
}

/// lighter-approvals, contract item 5: a space from before the `approvals_chosen` column starts
/// false and keeps its mode; the person's choice still marks it (the routes are in
/// lighter_approvals_contract_test.rs).
#[tokio::test]
async fn a_space_from_before_approvals_chosen_starts_false() {
    let env = setup().await;
    let space = SpaceId::default_space();
    env.state.db.set_space_approvals(&space, "ask").await.unwrap();
    assert!(env.state.db.space_approvals_chosen(&space).await.unwrap());
    // A table from before the column: its rows start false, and choosing still works
    let data = env.state.config.data_dir.clone();
    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", data.join("kwnt.db").display())).await.unwrap();
    sqlx::query("ALTER TABLE approval_modes DROP COLUMN chosen").execute(&pool).await.unwrap();
    pool.close().await;
    let db = Database::init(&data).await.unwrap();
    assert!(!db.space_approvals_chosen(&space).await.unwrap());
    assert_eq!(db.space_approvals(&space).await.unwrap(), "ask", "the mode is kept");
    db.set_space_approvals(&space, "smart").await.unwrap();
    assert!(db.space_approvals_chosen(&space).await.unwrap());
}
