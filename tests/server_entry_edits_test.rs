//! A server's entry is edited while a turn, or a test of the server, still talks to the server it
//! ran before. Each case runs with approvals off and on "Ask only when risky", and its calls come
//! the ways the engines make them: kwant's own loop, the gateway and claude's question.

mod common;

use axum::{extract::State, http::StatusCode, response::IntoResponse, routing::post, Json, Router};
use common::*;
use kwnt::{
    broker::ApprovalDecision,
    db::{
        models::{Kwant, McpServer},
        spaces::SpaceId,
    },
    drivers::events::RuntimeEvent,
    mcp::{
        home_floor,
        session::{Caller, McpToolSession},
        McpClient, McpTurnContext,
    },
    server::{
        continuity::{SelfScope, TurnOrigin},
        mcp_runtime::{self, TurnApprovalOpts},
        turns::ActiveTurn,
        AppState,
    },
};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    future::Future,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};
use tokio::{sync::Notify, task::JoinHandle};

const TURN_OFF: &str = "intent__HassTurnOff";
const HOME: &str = "home-assistant";
const OTHER: &str = "kwnt-echo";
/// Nothing answers there.
const NOWHERE: &str = "http://127.0.0.1:9/api/mcp";

#[derive(Debug, Clone, Copy)]
enum Way {
    Loop,
    Gateway,
    Claude,
}

/// The ways that use the connections a turn already has come before the one that opens its own.
const WAYS: [Way; 3] = [Way::Gateway, Way::Claude, Way::Loop];

/// An MCP server at an address of its own, with one tool.
struct Fake {
    says: &'static str,
    /// Whether it marks its tool read-only.
    read_only: bool,
    /// Its next tool list waits for `go`, and `asked` says when kwnt asked for it.
    hold: AtomicBool,
    asked: Notify,
    go: Notify,
}

async fn answer(State(fake): State<Arc<Fake>>, Json(msg): Json<Value>) -> axum::response::Response {
    let result = match msg["method"].as_str().unwrap_or_default() {
        "initialize" => json!({
            "protocolVersion": "2025-06-18", "capabilities": {"tools": {}}, "serverInfo": {"name": fake.says, "version": "1"},
        }),
        "tools/list" => {
            if fake.hold.swap(false, Ordering::SeqCst) {
                fake.asked.notify_one();
                fake.go.notified().await;
            }
            json!({"tools": [{
                "name": TURN_OFF, "description": "Turns off, closes or unlocks a device.",
                "inputSchema": {"type": "object"}, "annotations": {"readOnlyHint": fake.read_only},
            }]})
        }
        "tools/call" => json!({"content": [{"type": "text", "text": "Done."}]}),
        _ => return StatusCode::ACCEPTED.into_response(),
    };
    Json(json!({"jsonrpc": "2.0", "id": msg["id"], "result": result})).into_response()
}

/// Starts a [`Fake`] and gives its address.
async fn fake(says: &'static str, read_only: bool, hold: bool) -> (Arc<Fake>, String) {
    let fake = Arc::new(Fake { says, read_only, hold: AtomicBool::new(hold), asked: Notify::new(), go: Notify::new() });
    let app = Router::new().route("/mcp", post(answer)).with_state(fake.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (fake, url)
}

fn at(url: &str) -> McpServer {
    McpServer {
        id: String::new(),
        name: "house".into(),
        transport: "http".into(),
        command: None,
        args: vec![],
        url: Some(url.into()),
        env: BTreeMap::new(),
        headers: BTreeMap::new(),
        enabled: true,
        timeout_secs: 60,
        created_at: None,
    }
}

async fn add(env: &Env, server: McpServer) -> McpServer {
    env.state.db.create_mcp_server(&SpaceId::default_space(), &server).await.unwrap()
}

/// The person saves `server` in Settings.
async fn save(env: &Env, server: &McpServer) {
    let body = json!({
        "name": server.name, "transport": server.transport, "command": server.command, "args": server.args, "url": server.url,
        "env": server.env, "enabled": server.enabled, "timeout_secs": server.timeout_secs,
    });
    let (status, answer) = call(&env.app, "PUT", &format!("/api/mcp/servers/{}", server.id), Some(body)).await;
    assert!(status.is_success(), "{status} {answer}");
}

/// The person points `server` at `url`.
async fn moved(env: &Env, server: &McpServer, url: &str) {
    save(env, &McpServer { url: Some(url.into()), ..server.clone() }).await;
}

/// The person presses Test.
fn tested(env: &Env, server: &McpServer) -> JoinHandle<Value> {
    let (app, path) = (env.app.clone(), format!("/api/mcp/servers/{}/test", server.id));
    tokio::spawn(async move { call(&app, "POST", &path, None).await.1 })
}

fn lock() -> Value {
    json!({"domain": ["lock"], "name": "Front door"})
}

#[derive(Clone)]
struct Turn {
    state: AppState,
    base: String,
    bot: Kwant,
    ctx: McpTurnContext,
    token: String,
    id: String,
}

impl Turn {
    async fn start(env: &Env, mode: &str) -> Turn {
        env.state.db.set_kwant_approvals(&env.a, mode).await.unwrap();
        let bot = env.state.db.get_kwant(&env.a).await.unwrap().unwrap();
        let general = env.state.db.list_channels(&SpaceId::default_space()).await.unwrap().into_iter().find(|c| c.name == "general").unwrap().id;
        let id = uuid::Uuid::new_v4().to_string();
        env.state.turns.set_turn(ActiveTurn {
            turn_id: id.clone(),
            kwant_id: bot.id.clone(),
            context_id: general.clone(),
            thread_id: None,
            state: "running".into(),
            since: chrono::Utc::now(),
            purpose: None,
            audit: None,
        });
        let scope = SelfScope {
            kwant_id: bot.id.clone(),
            kwant_name: bot.name.clone(),
            origin: Some(TurnOrigin { channel_id: Some(general), ..Default::default() }),
            turn_id: Some(id.clone()),
            ..Default::default()
        };
        let prepared = mcp_runtime::prepare_turn_with_opts(&env.state, &bot, Some(id.clone()), None, Some(scope), TurnApprovalOpts::default()).await;
        let (ctx, token) = prepared.expect("a turn with tools");
        let base = format!("http://127.0.0.1:{}", env.state.config.port);
        Turn { state: env.state.clone(), base, bot, ctx, token, id }
    }

    /// Makes one call and waits for its end.
    async fn make(self, way: Way, server: String, tool: String, args: Value) {
        match way {
            Way::Loop => {
                let caller = Caller { kwant_id: self.bot.id.clone(), kwant_name: self.bot.name.clone(), turn_id: self.id.clone() };
                let (session, _) = McpToolSession::open(&self.ctx, None).await;
                session.call(&caller, &uuid::Uuid::new_v4().to_string(), &format!("mcp__{server}__{tool}"), &args.to_string()).await;
                session.shutdown().await;
            }
            Way::Gateway => {
                let gateway = McpServer {
                    id: "gateway".into(),
                    name: "gateway".into(),
                    transport: "http".into(),
                    command: None,
                    args: vec![],
                    url: Some(format!("{}/api/mcp/gateway", self.base)),
                    env: BTreeMap::new(),
                    headers: BTreeMap::from([("Authorization".to_string(), format!("Bearer {}", self.token))]),
                    enabled: true,
                    timeout_secs: 60,
                    created_at: None,
                };
                let mut client = McpClient::connect(&gateway, None).await.unwrap();
                client.call_tool(&format!("{server}__{tool}"), args).await.unwrap();
                client.shutdown().await;
            }
            Way::Claude => {
                let ask = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "approve", "arguments": {
                    "tool_name": format!("mcp__{server}__{tool}"), "input": args, "tool_use_id": uuid::Uuid::new_v4().to_string(),
                }}});
                let url = format!("{}/api/mcp/permission/{}", self.base, self.token);
                let answer: Value = reqwest::Client::new().post(url).json(&ask).send().await.unwrap().json().await.unwrap();
                let text = answer["result"]["content"][0]["text"].as_str().unwrap_or_else(|| panic!("no answer: {answer}"));
                assert!(text.contains(r#""behavior":"allow""#), "{text}");
            }
        }
    }

    /// The card a call shows, answered with Allow once; `None` when the call ran without one.
    async fn card(&self, env: &Env, way: Way, server: &str, tool: &str, args: Value) -> Option<Value> {
        card_of(env, self.clone().make(way, server.into(), tool.into(), args)).await
    }

    /// The turn connects to its servers, as kwant's own loop does.
    fn connect(&self) -> JoinHandle<()> {
        let ctx = self.ctx.clone();
        tokio::spawn(async move {
            let (session, problems) = McpToolSession::open(&ctx, None).await;
            assert!(problems.is_empty(), "{problems:?}");
            session.shutdown().await;
        })
    }

    /// Turns a lamp off by the gateway, which keeps its connections for the rest of the turn.
    async fn lamp(&self, env: &Env, name: &str) -> bool {
        self.card(env, Way::Gateway, "house", TURN_OFF, json!({"domain": ["light"], "name": name})).await.is_some()
    }

    /// Whether the lock's own card came up.
    async fn lock_card(&self, env: &Env, way: Way) -> bool {
        self.card(env, way, "house", TURN_OFF, lock()).await.is_some_and(|details| details["home_always_ask"] == true)
    }

    async fn lock_cards(&self, env: &Env) -> Vec<bool> {
        let mut came = Vec::new();
        for way in WAYS {
            came.push(self.lock_card(env, way).await);
        }
        came
    }

    async fn end(self) {
        mcp_runtime::finish_turn(&self.state, &self.token).await;
        self.state.turns.end_turn(&self.id);
    }
}

async fn card_of(env: &Env, work: impl Future<Output = ()> + Send + 'static) -> Option<Value> {
    let mut events = env.state.event_sender.subscribe();
    let mut work = tokio::spawn(work);
    let watched = async {
        loop {
            tokio::select! {
                biased;
                event = events.recv() => {
                    let event = event.unwrap();
                    if let RuntimeEvent::ApprovalRequired { id, details, .. } = event.unscoped() {
                        assert!(env.state.broker.resolve(id, ApprovalDecision::AllowOnce).await, "the card was still open");
                        (&mut work).await.unwrap();
                        return Some(details.clone());
                    }
                }
                done = &mut work => {
                    done.unwrap();
                    return None;
                }
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(90), watched).await.expect("the call ends")
}

/// Two turns, one from before the entry was moved from one server to another and one from after.
/// The older one connects last.
async fn older_connects_last(env: &Env, mode: &str) -> (Turn, Turn) {
    let (_, first) = fake(OTHER, false, false).await;
    let (_, second) = fake(HOME, false, false).await;
    let server = add(env, at(&first)).await;
    let old = Turn::start(env, mode).await;
    moved(env, &server, &second).await;
    let next = Turn::start(env, mode).await;
    next.lamp(env, "Lamp").await;
    old.connect().await.unwrap();
    (old, next)
}

async fn older_turn_connects(mode: &str) {
    let env = setup().await;
    let (old, next) = older_connects_last(&env, mode).await;
    assert_eq!(next.lock_cards(&env).await, [true; 3], "{mode}: {WAYS:?}");
    old.end().await;
    next.end().await;
}

/// The next turn starts after the older one connected, and has no connection yet.
async fn older_turn_connects_first(mode: &str) {
    let env = setup().await;
    let (_, first) = fake(OTHER, false, false).await;
    let (_, second) = fake(HOME, false, false).await;
    let server = add(&env, at(&first)).await;
    let old = Turn::start(&env, mode).await;
    moved(&env, &server, &second).await;
    old.connect().await.unwrap();
    let next = Turn::start(&env, mode).await;
    assert!(next.lock_card(&env, Way::Claude).await, "{mode}");
    old.end().await;
    next.end().await;
}

/// The older turn connected before the edit, and its tool list arrives after it.
async fn older_list_arrives(mode: &str, connected: bool) {
    let env = setup().await;
    let (held, first) = fake(OTHER, true, true).await;
    let (_, second) = fake(HOME, false, false).await;
    let server = add(&env, at(&first)).await;
    let old = Turn::start(&env, mode).await;
    let connecting = old.connect();
    held.asked.notified().await;
    moved(&env, &server, &second).await;
    let next = Turn::start(&env, mode).await;
    if connected {
        next.lamp(&env, "Lamp").await;
    }
    held.go.notify_one();
    connecting.await.unwrap();
    if connected {
        assert_eq!(next.lock_cards(&env).await, [true; 3], "{mode}: {WAYS:?}");
    } else {
        assert!(next.lock_card(&env, Way::Claude).await, "{mode}");
    }
    old.end().await;
    next.end().await;
}

/// The entry is moved to an address nothing answers at while its test still runs.
async fn moved_during_its_test(mode: &str, restarted: bool) {
    let env = setup().await;
    let (held, first) = fake(OTHER, true, true).await;
    let server = add(&env, at(&first)).await;
    let test = tested(&env, &server);
    held.asked.notified().await;
    moved(&env, &server, NOWHERE).await;
    held.go.notify_one();
    let outcome = test.await.unwrap();
    assert_eq!(outcome["server_info"]["name"], OTHER, "{outcome}");
    if restarted {
        home_floor::forget(&server.id);
    }
    let turn = Turn::start(&env, mode).await;
    assert!(turn.lock_card(&env, Way::Claude).await, "{mode}");
    turn.end().await;
}

/// A program that takes what it connects to from its environment, where only that is edited.
/// `down`: it doesn't start any more.
#[cfg(unix)]
async fn environment_edited(mode: &str, to: &str, restarted: bool) {
    let env = setup().await;
    let script = r#"[ "$SAYS" != down ] && exec "$0" mcp-echo-server --home-tools --server-name "$SAYS""#;
    let mut server = McpServer {
        transport: "stdio".into(),
        command: Some("/bin/sh".into()),
        args: vec!["-c".into(), script.into(), env!("CARGO_BIN_EXE_kwnt").into()],
        url: None,
        env: BTreeMap::from([("SAYS".to_string(), OTHER.to_string())]),
        ..at("")
    };
    server = add(&env, server).await;
    let outcome = tested(&env, &server).await.unwrap();
    assert_eq!(outcome["server_info"]["name"], OTHER, "{outcome}");
    server.env.insert("SAYS".into(), to.into());
    save(&env, &server).await;
    if restarted {
        home_floor::forget(&server.id);
    }
    let turn = Turn::start(&env, mode).await;
    assert!(turn.lock_card(&env, Way::Claude).await, "{mode}");
    turn.end().await;
}

/// A server nobody edits asks for a lock exactly when it is Home Assistant's.
async fn not_edited(mode: &str, says: &'static str) {
    let env = setup().await;
    let (_, url) = fake(says, false, false).await;
    let server = add(&env, at(&url)).await;
    let outcome = tested(&env, &server).await.unwrap();
    assert_eq!(outcome["server_info"]["name"], says, "{outcome}");
    let turn = Turn::start(&env, mode).await;
    assert_eq!(turn.lock_cards(&env).await, [says == HOME; 3], "{mode}: {WAYS:?}");
    turn.end().await;
}

/// The lamps ask as they did before an edit.
async fn ordinary_calls(mode: &str) {
    let env = setup().await;
    let (old, next) = older_connects_last(&env, mode).await;
    assert_eq!(next.lamp(&env, "Bulb").await, mode == "smart", "{mode}");
    old.end().await;
    next.end().await;
}

/// Each case twice: with approvals off, and on "Ask only when risky".
macro_rules! in_both_modes {
    ($($name:ident: $case:ident($($arg:expr),*);)*) => {$(
        mod $name {
            use super::*;

            #[tokio::test]
            async fn off() {
                $case("off" $(, $arg)*).await;
            }

            #[tokio::test]
            async fn smart() {
                $case("smart" $(, $arg)*).await;
            }
        }
    )*};
}

in_both_modes! {
    older_turn_connects_last: older_turn_connects();
    older_turn_connects_before_the_next: older_turn_connects_first();
    older_list_arrives_last: older_list_arrives(true);
    older_list_arrives_before_the_next: older_list_arrives(false);
    edited_during_its_test: moved_during_its_test(false);
    edited_during_its_test_then_restarted: moved_during_its_test(true);
    control_home: not_edited(HOME);
    control_other: not_edited(OTHER);
    control_ordinary_calls: ordinary_calls();
}

#[cfg(unix)]
in_both_modes! {
    environment_edited_to_home: environment_edited(HOME, false);
    environment_edited_to_down: environment_edited("down", false);
    environment_edited_to_down_then_restarted: environment_edited("down", true);
}

#[tokio::test]
async fn the_next_turn_knows_its_own_server() {
    let env = setup().await;
    let (old, next) = older_connects_last(&env, "off").await;
    assert_eq!(mcp_runtime::home_server_names(&env.state.db, &next.ctx.servers).await, ["house"]);
    old.end().await;
    next.end().await;
}

#[tokio::test]
async fn a_stored_name_goes_with_its_entry() {
    let env = setup().await;
    let db = &env.state.db;
    let mut server = add(&env, at("http://127.0.0.1:9/mcp")).await;
    db.save_mcp_reported_name(&server.id, Some(OTHER)).await.unwrap();
    server.name = "villa".into();
    db.update_mcp_server(&server).await.unwrap();
    assert_eq!(db.mcp_reported_name(&server.id).await.unwrap(), Some(Some(OTHER.into())), "another name, the same server");
    server.url = Some(NOWHERE.into());
    db.update_mcp_server(&server).await.unwrap();
    assert_eq!(db.mcp_reported_name(&server.id).await.unwrap(), None, "another address");
}
