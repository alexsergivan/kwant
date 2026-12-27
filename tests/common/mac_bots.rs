//! mac-link: bots and what a Mac shares. A real kwant server on a loopback port, the fake Mac from
//! `fake_mac.rs` linked to it, and turns that reach its tools the ways the engines do: kwant's own
//! loop, the gateway and claude's endpoint.
//!
//! Include it with `#[path = "common/mac_bots.rs"] mod mac_bots;`.
#![allow(dead_code)]

#[path = "fake_mac.rs"]
pub mod fake_mac;

use fake_mac::{AtWork, FakeMac, Linked, PATIENCE};
use kwnt::{
    broker::{ApprovalDecision, PermissionBroker},
    config::Config,
    db::{
        models::{Channel, Kwant, McpServer, NewKwant, NewTeam},
        spaces::SpaceId,
        Database,
    },
    drivers::events::RuntimeEvent,
    mcp::{
        session::{CallOutcome, Caller, McpToolSession},
        McpClient, McpTurnContext,
    },
    router::LayaRouter,
    server::{
        continuity::{SelfScope, TurnOrigin},
        create_router,
        mcp_runtime::{self, TurnApprovalOpts},
        signin,
        turns::ActiveTurn,
        AppState,
    },
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::future::Future;
use std::panic::Location;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tempfile::{tempdir, TempDir};
use tokio::sync::broadcast;

pub const KWNT: &str = env!("CARGO_BIN_EXE_kwnt");

pub struct Env {
    pub state: AppState,
    pub base: String,
    pub tmp: Arc<TempDir>,
    pub general: Channel,
    /// The signed-in person's cookie, which the Mac links with too.
    pub cookie: String,
    http: reqwest::Client,
}

/// What kwant's own code wrote to its log in this process, at the most detailed level. Every
/// [`Env`] turns it on before anything else runs, so no message is skipped for want of a listener.
pub fn logs() -> Arc<Mutex<Vec<u8>>> {
    static LOGS: OnceLock<Arc<Mutex<Vec<u8>>>> = OnceLock::new();
    LOGS.get_or_init(install_log_capture).clone()
}

fn install_log_capture() -> Arc<Mutex<Vec<u8>>> {
    #[derive(Clone)]
    struct W(Arc<Mutex<Vec<u8>>>);
    impl std::io::Write for W {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let kept = Arc::new(Mutex::new(Vec::new()));
    let w = W(kept.clone());
    let kwants_own = tracing_subscriber::EnvFilter::new("info,kwnt=trace");
    let sub = tracing_subscriber::fmt().with_env_filter(kwants_own).with_ansi(false).with_writer(move || w.clone()).finish();
    tracing::subscriber::set_global_default(sub).unwrap();
    kept
}

pub async fn env() -> Env {
    start(Arc::new(tempdir().unwrap())).await
}

async fn start(tmp: Arc<TempDir>) -> Env {
    logs();
    let db = Database::init(tmp.path()).await.unwrap();
    let config = Config { data_dir: tmp.path().to_path_buf(), browser_cdp_url: Some("http://127.0.0.1:9".into()), ..Config::default() };
    let state = AppState::new(
        config.clone(),
        db,
        ToolRunner::new(tmp.path().join("workspace")),
        PermissionBroker::new(),
        LayaRouter::new(config.laya_url.clone()),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let app = create_router(state.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let general = state.db.list_channels(&SpaceId::default_space()).await.unwrap().into_iter().find(|c| c.name == "general").unwrap();
    let client = signin::Client { browser: "kwant on Mac".into(), ip: "203.0.113.9".into() };
    let cookie = state.api_token.signin.create_session(signin::Via::Device, &client);
    Env { state, base, tmp, general, cookie, http: reqwest::Client::new() }
}

impl Env {
    /// kwant was restarted: the same data, and no Mac has come back yet.
    pub async fn restarted(&self) -> Env {
        start(self.tmp.clone()).await
    }

    /// The reply of a route. `bearer` is a bot's token or none; the signed-in person uses [`Self::person`].
    pub async fn ask(&self, method: &str, path: &str, header: Option<(&str, String)>, body: Option<Value>) -> (u16, Value) {
        let mut request = self.http.request(method.parse().unwrap(), format!("{}{path}", self.base));
        if let Some((name, value)) = header {
            request = request.header(name, value);
        }
        if let Some(body) = body {
            request = request.json(&body);
        }
        let answer = request.send().await.unwrap();
        let status = answer.status().as_u16();
        (status, serde_json::from_str(&answer.text().await.unwrap()).unwrap_or(Value::Null))
    }

    pub async fn person(&self, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        self.ask(method, path, Some(("Cookie", format!("kwnt_token={}", self.cookie))), body).await
    }

    /// A new bot whose approvals are `mode`: ask, smart or off.
    pub async fn bot(&self, name: &str, mode: &str) -> Kwant {
        let bot = NewKwant {
            name: name.into(),
            title: "Helper".into(),
            persona_prompt: String::new(),
            soul: String::new(),
            avatar_sprite: "avatar-01".into(),
            driver_type: "claude".into(),
            preferred_model: "claude-sonnet-5-6".into(),
        };
        let bot = self.state.db.create_kwant(&SpaceId::default_space(), &bot).await.unwrap();
        self.state.db.set_kwant_approvals(&bot.id, mode).await.unwrap();
        bot
    }

    /// Links the Mac and puts it to work, holding the steps of the tools in `held`.
    pub async fn link(&self, mac: &mut FakeMac, held: &[&str]) -> (AtWork, Linked) {
        let (socket, linked) = mac.link(&self.base, &self.cookie).await.expect("the Mac links");
        (socket.work(held), linked)
    }

    /// A Mac that shares the echo server as "echo", at work; and the server's id.
    pub async fn mac_with_echo(&self, held: &[&str]) -> (FakeMac, AtWork, String) {
        let mut mac = FakeMac::new("Studio Mac");
        mac.share_echo(KWNT, "echo").await;
        let (work, linked) = self.link(&mut mac, held).await;
        (mac, work, linked.only().0)
    }

    /// The person lets this server follow each bot's own approvals.
    pub async fn follows_the_bot(&self, server_id: &str) {
        let (status, body) = self.person("PUT", &format!("/api/device-link/shares/{server_id}"), Some(json!({ "approval": "bot" }))).await;
        assert_eq!(status, 200, "{body}");
    }

    /// Waits until this many Macs are linked.
    pub async fn until_linked(&self, macs: usize) {
        let start = Instant::now();
        while self.state.device_links.connected() != macs {
            assert!(start.elapsed() < PATIENCE, "still {} linked", self.state.device_links.connected());
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// A turn of `bot` in #general.
    pub async fn turn(&self, bot: &Kwant) -> Turn {
        self.turn_with(bot, TurnApprovalOpts::default()).await
    }

    pub async fn turn_with(&self, bot: &Kwant, opts: TurnApprovalOpts) -> Turn {
        self.turn_at(bot, &self.general.id, opts).await
    }

    /// A team of these bots, led by the first; the id of its chat.
    pub async fn team(&self, name: &str, bots: &[&Kwant]) -> String {
        let space = SpaceId::default_space();
        let team = NewTeam {
            name: name.into(),
            description: None,
            icon: None,
            lead_kwant_id: bots[0].id.clone(),
            member_kwants: bots.iter().map(|b| b.id.clone()).collect(),
            workspace_path: None,
            repo_url: None,
        };
        self.state.db.create_team(&space, &team).await.unwrap();
        let chat = format!("team-{name}");
        self.state.db.list_channels(&space).await.unwrap().into_iter().find(|c| c.name == chat).expect("the team's chat").id
    }

    /// A turn of `bot` in the channel `channel_id`.
    pub async fn turn_at(&self, bot: &Kwant, channel_id: &str, opts: TurnApprovalOpts) -> Turn {
        let turn_id = uuid::Uuid::new_v4().to_string();
        self.state.turns.set_turn(ActiveTurn {
            turn_id: turn_id.clone(),
            kwant_id: bot.id.clone(),
            context_id: channel_id.into(),
            thread_id: None,
            state: "running".into(),
            since: chrono::Utc::now(),
            purpose: None,
            audit: None,
        });
        let scope = SelfScope {
            kwant_id: bot.id.clone(),
            kwant_name: bot.name.clone(),
            origin: Some(TurnOrigin { channel_id: Some(channel_id.into()), ..Default::default() }),
            turn_id: Some(turn_id.clone()),
            ..Default::default()
        };
        let prepared = mcp_runtime::prepare_turn_with_opts(&self.state, bot, Some(turn_id.clone()), None, Some(scope), opts).await;
        let (ctx, token) = prepared.expect("a turn with tools");
        Turn { state: self.state.clone(), base: self.base.clone(), bot: bot.clone(), ctx, token, turn_id }
    }

    pub fn cards(&self) -> Cards {
        self.cards_in("this test")
    }

    /// [`Self::cards`], for a test that goes round several times: `round` is named when none comes.
    pub fn cards_in(&self, round: &str) -> Cards {
        Cards { state: self.state.clone(), events: self.state.event_sender.subscribe(), round: round.into() }
    }

    /// The calls the server noted, oldest first, once there are `n` of them.
    pub async fn noted_calls(&self, n: usize) -> Vec<Value> {
        let start = Instant::now();
        loop {
            let (status, body) = self.person("GET", "/api/device-link/calls", None).await;
            assert_eq!(status, 200, "{body}");
            let mut calls = body.as_array().expect("a list of calls").clone();
            if calls.len() >= n {
                calls.reverse();
                return calls;
            }
            assert!(start.elapsed() < PATIENCE, "only {} of {n} noted: {body}", calls.len());
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

/// One running turn of a bot.
#[derive(Clone)]
pub struct Turn {
    state: AppState,
    base: String,
    pub bot: Kwant,
    pub ctx: McpTurnContext,
    pub token: String,
    pub turn_id: String,
}

impl Turn {
    /// The tools kwant's own loop offers the model.
    pub async fn offered(&self) -> Vec<String> {
        let (session, _) = McpToolSession::open(&self.ctx, None).await;
        let names = session.openai_tools().iter().map(|t| t["function"]["name"].as_str().unwrap().to_string()).collect();
        session.shutdown().await;
        names
    }

    /// Whether any tool of `server` is offered.
    pub async fn offers(&self, server: &str) -> bool {
        self.offered().await.iter().any(|t| t.starts_with(&format!("mcp__{server}__")))
    }

    /// One call as kwant's own loop makes it: `tool` is `server__tool`.
    pub async fn call(&self, tool: &str, args: Value) -> CallOutcome {
        let caller = Caller { kwant_id: self.bot.id.clone(), kwant_name: self.bot.name.clone(), turn_id: self.turn_id.clone() };
        let (session, _) = McpToolSession::open(&self.ctx, None).await;
        let outcome = session.call(&caller, &uuid::Uuid::new_v4().to_string(), &format!("mcp__{tool}"), &args.to_string()).await;
        session.shutdown().await;
        outcome
    }

    fn row(&self, server: &str) -> &McpServer {
        self.ctx.servers.iter().find(|s| s.name == server).expect("a server of this turn")
    }

    /// The shared server itself, past every question.
    pub async fn direct(&self, server: &str) -> McpClient {
        McpClient::connect_device(self.row(server), self.ctx.devices.as_ref().expect("a way to the Macs")).await.unwrap()
    }

    /// The gateway, as codex uses it: tools are `server__tool`.
    pub async fn gateway(&self) -> McpClient {
        self.http("gateway", format!("{}/api/mcp/gateway", self.base)).await
    }

    /// The shared server as claude reaches it: tools have their own names.
    pub async fn claude(&self, server: &str) -> McpClient {
        self.http(server, self.claude_url(server)).await
    }

    pub fn claude_url(&self, server: &str) -> String {
        format!("{}/api/mcp/device/{}", self.base, self.row(server).id)
    }

    async fn http(&self, name: &str, url: String) -> McpClient {
        let server = McpServer {
            id: name.into(),
            name: name.into(),
            transport: "http".into(),
            command: None,
            args: vec![],
            url: Some(url),
            env: BTreeMap::new(),
            headers: BTreeMap::from([("Authorization".to_string(), format!("Bearer {}", self.token))]),
            enabled: true,
            timeout_secs: 60,
            created_at: None,
        };
        McpClient::connect(&server, None).await.unwrap()
    }

    /// claude asks whether it may use a tool (`--permission-prompt-tool`). `tool` is `server__tool`.
    pub async fn may(&self, tool: &str, input: Value) -> bool {
        let rpc = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "approve",
            "arguments": {"tool_name": format!("mcp__{tool}"), "input": input, "tool_use_id": uuid::Uuid::new_v4().to_string()}}});
        let url = format!("{}/api/mcp/permission/{}", self.base, self.token);
        let answer: Value = reqwest::Client::new().post(url).json(&rpc).send().await.unwrap().json().await.unwrap();
        let text = answer["result"]["content"][0]["text"].as_str().unwrap_or_else(|| panic!("no answer: {answer}"));
        text.contains(r#""behavior":"allow""#)
    }

    pub async fn end(&self) {
        mcp_runtime::finish_turn(&self.state, &self.token).await;
        self.state.turns.end_turn(&self.turn_id);
    }
}

/// An approval card.
#[derive(Debug, Clone)]
pub struct Card {
    pub id: String,
    pub tool: String,
    pub details: Value,
}

/// The cards that come up from now on.
pub struct Cards {
    state: AppState,
    events: broadcast::Receiver<RuntimeEvent>,
    round: String,
}

impl Cards {
    /// Waits for the next card. When none comes, the failure names the line of the test that waited.
    #[track_caller]
    pub fn next(&mut self) -> impl Future<Output = Card> + '_ {
        self.next_at(Location::caller())
    }

    async fn next_at(&mut self, asked: &'static Location<'static>) -> Card {
        let next = async {
            loop {
                if let RuntimeEvent::ApprovalRequired { id, tool_name, details, .. } = self.events.recv().await.unwrap().unscoped() {
                    return Card { id: id.clone(), tool: tool_name.clone(), details: details.clone() };
                }
            }
        };
        match tokio::time::timeout(PATIENCE, next).await {
            Ok(card) => card,
            Err(_) => panic!("no card came up in {} ({}): the one waited for at {asked}", self.round, self.none_because().await),
        }
    }

    /// What kwant last decided about a call instead of asking.
    async fn none_because(&self) -> String {
        let all = self.state.db.list_approvals(&SpaceId::default_space(), None, None).await.unwrap_or_default();
        all.iter().map(|a| format!("{} {}", a.tool_name, a.status)).collect::<Vec<_>>().join(", ")
    }

    /// Waits for the next card and answers it.
    #[track_caller]
    pub fn answer(&mut self, decision: ApprovalDecision) -> impl Future<Output = Card> + '_ {
        let asked = Location::caller();
        async move {
            let card = self.next_at(asked).await;
            assert!(self.state.broker.resolve(&card.id, decision).await, "the card of {asked} was still open");
            card
        }
    }

    /// No card came up since the last look.
    pub fn none(&mut self, what: &str) {
        loop {
            match self.events.try_recv() {
                Ok(event) => {
                    if let RuntimeEvent::ApprovalRequired { tool_name, .. } = event.unscoped() {
                        panic!("{what}: a card for {tool_name}");
                    }
                }
                Err(broadcast::error::TryRecvError::Lagged(_)) => panic!("{what}: missed some events"),
                Err(_) => return,
            }
        }
    }
}
