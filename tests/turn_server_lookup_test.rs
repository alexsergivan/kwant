//! A turn and the servers it started with, while the list of servers changes under it. Each case
//! runs with approvals off and on "Ask only when risky", and its calls come the ways the engines
//! make them: kwant's own loop, the gateway and claude's question.

mod common;

use common::*;
use kwnt::{
    broker::ApprovalDecision,
    db::{
        models::{Kwant, McpServer},
        spaces::SpaceId,
    },
    drivers::events::RuntimeEvent,
    mcp::{
        session::{Caller, McpToolSession},
        McpClient, McpTurnContext, ToolApprovalRequest,
    },
    server::{
        continuity::{SelfScope, TurnOrigin},
        mcp_runtime::{self, TurnApprovalOpts},
        turns::ActiveTurn,
        AppState,
    },
};
use serde_json::{json, Value};
use std::{collections::BTreeMap, future::Future, time::Duration};

const TURN_OFF: &str = "intent__HassTurnOff";
const HOME: &str = "home-assistant";
const OTHER: &str = "kwnt-echo";

#[derive(Debug, Clone, Copy)]
enum Way {
    Loop,
    Gateway,
    Claude,
}

const WAYS: [Way; 3] = [Way::Loop, Way::Gateway, Way::Claude];

/// What happens to a server while the turn runs.
#[derive(Debug, Clone, Copy)]
enum Change {
    Nothing,
    Name,
    Off,
    Gone,
    /// The same entry runs another server, tested right after Save as Settings does.
    Moved,
}

async fn add(env: &Env, server: McpServer) -> McpServer {
    env.state.db.create_mcp_server(&SpaceId::default_space(), &server).await.unwrap()
}

/// A server with the home tools that says it is `says`; kwnt has connected to it once.
async fn house(env: &Env, name: &str, says: &str) -> McpServer {
    let server = McpServer {
        id: String::new(),
        name: name.into(),
        transport: "stdio".into(),
        command: Some(env!("CARGO_BIN_EXE_kwnt").into()),
        args: vec!["mcp-echo-server".into(), "--home-tools".into(), "--server-name".into(), says.into()],
        url: None,
        env: BTreeMap::new(),
        headers: BTreeMap::new(),
        enabled: true,
        timeout_secs: 20,
        created_at: None,
    };
    let server = add(env, server).await;
    McpClient::connect(&server, None).await.unwrap().shutdown().await;
    server
}

/// A server at a picture app's address. No test here connects to it.
async fn pictures(env: &Env, name: &str) -> McpServer {
    let server = McpServer {
        id: String::new(),
        name: name.into(),
        transport: "http".into(),
        command: None,
        args: vec![],
        url: Some("https://mcp.bfl.ai/".into()),
        env: BTreeMap::new(),
        headers: BTreeMap::new(),
        enabled: true,
        timeout_secs: 5,
        created_at: None,
    };
    add(env, server).await
}

/// The person changes the server in Settings.
async fn change(env: &Env, server: &McpServer, change: Change) {
    let path = format!("/api/mcp/servers/{}", server.id);
    let (status, answer) = match change {
        Change::Nothing => return,
        Change::Gone => call(&env.app, "DELETE", &path, None).await,
        Change::Name | Change::Off | Change::Moved => {
            let mut args = server.args.clone();
            if matches!(change, Change::Moved) {
                *args.last_mut().unwrap() = OTHER.into();
            }
            let name = if matches!(change, Change::Name) { "villa" } else { server.name.as_str() };
            let body = json!({
                "name": name, "transport": server.transport, "command": server.command, "args": args,
                "url": server.url, "enabled": !matches!(change, Change::Off), "timeout_secs": server.timeout_secs,
            });
            call(&env.app, "PUT", &path, Some(body)).await
        }
    };
    assert!(status.is_success(), "{change:?}: {status} {answer}");
    if matches!(change, Change::Moved) {
        let (_, tested) = call(&env.app, "POST", &format!("{path}/test"), None).await;
        assert_eq!(tested["server_info"]["name"], OTHER, "{tested}");
    }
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

    /// For each way in: whether the lock's card came up.
    async fn lock_cards(&self, env: &Env, server: &str) -> Vec<bool> {
        let mut came = Vec::new();
        for way in WAYS {
            let card = self.card(env, way, server, TURN_OFF, json!({"domain": ["lock"], "name": "Front door"})).await;
            came.push(card.is_some_and(|details| details["home_always_ask"] == true));
        }
        came
    }

    /// For each way in: whether the card named a production connection.
    async fn marked_cards(&self, env: &Env, server: &str) -> Vec<bool> {
        let mut came = Vec::new();
        for way in WAYS {
            let card = self.card(env, way, server, TURN_OFF, json!({"domain": ["light"]})).await;
            came.push(card.is_some_and(|details| details["prod_floor"]["kind"] == "prod_key"));
        }
        came
    }

    /// Whether making a picture showed the credits card, by claude's question. On "Ask only when
    /// risky" that question connects to the app first, so there the turn's approver is asked itself.
    async fn credits_card(&self, env: &Env, mode: &str, server: &str) -> bool {
        let (tool, args) = ("generate_image", json!({"prompt": "a red kite"}));
        let card = if mode == "off" {
            self.card(env, Way::Claude, server, tool, args).await
        } else {
            let req = ToolApprovalRequest {
                kwant_id: self.bot.id.clone(),
                kwant_name: self.bot.name.clone(),
                turn_id: self.id.clone(),
                tool_name: format!("mcp__{server}__{tool}"),
                server: server.into(),
                tool: tool.into(),
                arguments: args,
                builtin: None,
                smart: None,
                payment: None,
                click: None,
            };
            let approver = self.ctx.approver.clone();
            card_of(env, async move {
                approver.decide(req).await;
            })
            .await
        };
        card.is_some_and(|details| details["payment_reason"].is_string())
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

async fn lock_after(mode: &str, what: Change) {
    let env = setup().await;
    let server = house(&env, "house", HOME).await;
    let turn = Turn::start(&env, mode).await;
    change(&env, &server, what).await;
    assert_eq!(turn.lock_cards(&env, "house").await, [true; 3], "{what:?}, {mode}: {WAYS:?}");
    turn.end().await;
}

/// The turn's server is edited to run another one and tested, while the turn keeps the connections
/// it already has: kwant's loop its own, and the gateway (claude's question uses it too) its own.
async fn lock_after_move(mode: &str) {
    let env = setup().await;
    let server = house(&env, "house", HOME).await;
    let turn = Turn::start(&env, mode).await;
    let (session, problems) = McpToolSession::open(&turn.ctx, None).await;
    assert!(problems.is_empty(), "{problems:?}");
    turn.card(&env, Way::Gateway, "house", TURN_OFF, json!({"domain": ["light"]})).await;
    change(&env, &server, Change::Moved).await;
    let lock = json!({"domain": ["lock"], "name": "Front door"});
    let mut cards = Vec::new();
    for way in [Way::Gateway, Way::Claude] {
        cards.push(turn.card(&env, way, "house", TURN_OFF, lock.clone()).await);
    }
    let caller = Caller { kwant_id: turn.bot.id.clone(), kwant_name: turn.bot.name.clone(), turn_id: turn.id.clone() };
    let own_loop = async move {
        session.call(&caller, "call_moved", &format!("mcp__house__{TURN_OFF}"), &lock.to_string()).await;
        session.shutdown().await;
    };
    cards.push(card_of(&env, own_loop).await);
    let came: Vec<bool> = cards.iter().map(|card| card.as_ref().is_some_and(|details| details["home_always_ask"] == true)).collect();
    assert_eq!(came, [true; 3], "{mode}: the gateway, claude's question, kwant's own loop");
    turn.end().await;
}

/// The turn's server says it is `old`; it gets another name, and one that says `new` takes its own.
async fn lock_after_swap(mode: &str, old: &str, new: &str) {
    let env = setup().await;
    let server = house(&env, "house", old).await;
    let turn = Turn::start(&env, mode).await;
    change(&env, &server, Change::Name).await;
    house(&env, "house", new).await;
    assert_eq!(turn.lock_cards(&env, "house").await, [old == HOME; 3], "this turn, {mode}: {WAYS:?}");
    turn.end().await;
    let next = Turn::start(&env, mode).await;
    assert_eq!(next.lock_cards(&env, "villa").await, [old == HOME; 3], "the next turn, {mode}: {WAYS:?}");
    assert_eq!(next.lock_cards(&env, "house").await, [new == HOME; 3], "the next turn, {mode}: {WAYS:?}");
    next.end().await;
}

async fn credits_after(mode: &str, what: Change) {
    let env = setup().await;
    let server = pictures(&env, "art").await;
    let turn = Turn::start(&env, mode).await;
    change(&env, &server, what).await;
    assert!(turn.credits_card(&env, mode, "art").await, "{what:?}, {mode}");
    turn.end().await;
}

async fn marked_after(mode: &str, what: Change) {
    let env = setup().await;
    let space = SpaceId::default_space();
    env.state.db.put_dev_mode(space.as_str(), true, "demo-org/demo-app", "main", None, None).await.unwrap();
    let server = house(&env, "house", OTHER).await;
    env.state.db.set_prod_connection(space.as_str(), &format!("mcp:{}", server.id), true).await.unwrap();
    let turn = Turn::start(&env, mode).await;
    change(&env, &server, what).await;
    assert_eq!(turn.marked_cards(&env, "house").await, [true; 3], "{what:?}, {mode}: {WAYS:?}");
    turn.end().await;
}

/// The lights and a plain read ask exactly as often after a change as before it.
async fn ordinary_calls(mode: &str) {
    for what in [Change::Name, Change::Off, Change::Gone, Change::Moved] {
        let env = setup().await;
        let server = house(&env, "house", HOME).await;
        let turn = Turn::start(&env, mode).await;
        let mut seen = Vec::new();
        for lamps in ["Lamp", "Bulb"] {
            let mut asked = Vec::new();
            for (n, way) in WAYS.into_iter().enumerate() {
                let light = json!({"domain": ["light"], "name": format!("{lamps} {n}")});
                asked.push(turn.card(&env, way, "house", TURN_OFF, light).await.is_some());
                let read = turn.card(&env, way, "house", "homeassistant__GetLiveContext", json!({"domain": ["light"]})).await;
                assert!(read.is_none(), "a read, {what:?}, {mode}, {way:?}: {read:?}");
            }
            seen.push(asked);
            if lamps == "Lamp" {
                change(&env, &server, what).await;
            }
        }
        assert_eq!(seen[0], seen[1], "{what:?}, {mode}: {WAYS:?}");
        assert_eq!(seen[1], [mode == "smart"; 3], "{what:?}, {mode}: {WAYS:?}");
        turn.end().await;
    }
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
    home_edited: lock_after(Change::Name);
    home_paused: lock_after(Change::Off);
    home_gone: lock_after(Change::Gone);
    home_moved: lock_after_move();
    home_then_other: lock_after_swap(HOME, OTHER);
    other_then_home: lock_after_swap(OTHER, HOME);
    credits_edited: credits_after(Change::Name);
    credits_gone: credits_after(Change::Gone);
    marked_edited: marked_after(Change::Name);
    marked_gone: marked_after(Change::Gone);
    control_home: lock_after(Change::Nothing);
    control_credits: credits_after(Change::Nothing);
    control_marked: marked_after(Change::Nothing);
    control_ordinary_calls: ordinary_calls();
}
