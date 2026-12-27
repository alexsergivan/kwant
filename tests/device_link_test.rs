//! mac-link: a Mac links and shares its servers with this kwant. A fake Mac with a real
//! WebSocket and a real echo server behind it (`common/fake_mac.rs`) against a real kwant server on
//! a loopback port. The clock tests are in `device_link_silence_test.rs`.

#[path = "common/fake_mac.rs"]
mod fake_mac;

use fake_mac::{echo_on_the_mac, kept, open, FakeMac, Got, Socket, ECHO_ARG, ECHO_SECRET, PATIENCE};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{
        models::NewKwant,
        spaces::{NewSpace, SpaceId},
        Database,
    },
    device_link::proto::{self, close, refused, MacFrame, ServerFrame},
    mcp::{risk_key::RiskKey, Approvals, FixedApprover, McpTurnContext},
    router::LayaRouter,
    server::{create_router, mcp_runtime::PermissionSession, signin, AppState},
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::io::Read;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tempfile::{tempdir, TempDir};

const KWNT: &str = env!("CARGO_BIN_EXE_kwnt");
const FROM_A_MAC: &str = "Shared from a Mac. Change it there.";

struct Env {
    state: AppState,
    base: String,
    tmp: TempDir,
    http: reqwest::Client,
}

async fn env() -> Env {
    let tmp = tempdir().unwrap();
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
    Env { state, base, tmp, http: reqwest::Client::new() }
}

impl Env {
    /// Signs a device in; its cookie's secret.
    fn sign_in(&self, browser: &str) -> String {
        let client = signin::Client { browser: browser.into(), ip: "203.0.113.9".into() };
        self.state.api_token.signin.create_session(signin::Via::Device, &client)
    }

    fn session_id(&self, cookie: &str) -> String {
        self.state.api_token.signin.session_id(cookie).expect("a live session")
    }

    /// The reply of a route, asked by the signed-in person.
    async fn text(&self, cookie: &str, method: &str, path: &str, body: Option<Value>) -> (u16, String) {
        let request = self.http.request(method.parse().unwrap(), format!("{}{path}", self.base)).header("Cookie", format!("kwnt_token={cookie}"));
        let request = match body {
            Some(body) => request.json(&body),
            None => request,
        };
        let answer = request.send().await.unwrap();
        (answer.status().as_u16(), answer.text().await.unwrap())
    }

    async fn call(&self, cookie: &str, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        let (status, text) = self.text(cookie, method, path, body).await;
        (status, serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    async fn servers(&self, cookie: &str) -> Vec<Value> {
        let (status, list) = self.call(cookie, "GET", "/api/mcp/servers", None).await;
        assert_eq!(status, 200, "{list}");
        list.as_array().unwrap().clone()
    }

    async fn server(&self, cookie: &str, id: &str) -> Value {
        let (status, server) = self.call(cookie, "GET", &format!("/api/mcp/servers/{id}"), None).await;
        assert_eq!(status, 200, "{server}");
        server
    }

    async fn devices(&self, cookie: &str) -> Vec<Value> {
        let (status, list) = self.call(cookie, "GET", "/api/device-link/devices", None).await;
        assert_eq!(status, 200, "{list}");
        list.as_array().unwrap().clone()
    }

    async fn pool(&self) -> sqlx::SqlitePool {
        sqlx::SqlitePool::connect(&format!("sqlite://{}", self.tmp.path().join("kwnt.db").display())).await.unwrap()
    }

    async fn count(&self, sql: &str) -> i64 {
        sqlx::query_scalar(sql).fetch_one(&self.pool().await).await.unwrap()
    }

    async fn bot(&self, name: &str) -> String {
        let bot = NewKwant {
            name: name.into(),
            title: "Helper".into(),
            persona_prompt: String::new(),
            soul: String::new(),
            avatar_sprite: "avatar-01".into(),
            driver_type: "claude".into(),
            preferred_model: "claude-sonnet-5-6".into(),
        };
        self.state.db.create_kwant(&SpaceId::default_space(), &bot).await.unwrap().id
    }

    /// The person answers "Always allow" for `tool`, in one chat and for the bot everywhere.
    async fn always_allow(&self, bot: &str, tool: &str) {
        self.state.broker.allow_for_session(bot, "chat-1", tool).await;
        self.state.broker.allow_bot_wide(bot, &app_tool(tool), tool).await;
        assert_eq!(self.allowed(bot, tool).await, (true, true), "{tool} is allowed to begin with");
    }

    /// Whether `tool` is still allowed: in the chat, and everywhere.
    async fn allowed(&self, bot: &str, tool: &str) -> (bool, bool) {
        let broker = &self.state.broker;
        (broker.is_allowed_for_session(bot, "chat-1", tool).await, broker.is_allowed_bot_wide(bot, &app_tool(tool)).await)
    }

    /// The token a bot has for its running turn.
    async fn running_bot(&self, bot: &str) -> &'static str {
        let ctx = McpTurnContext {
            servers: vec![],
            approver: Arc::new(FixedApprover(true)),
            config_dir: std::env::temp_dir(),
            permission_url: None,
            gateway: None,
            max_tool_iterations: 8,
            approvals: Approvals::Ask,
            records: Default::default(),
            kwnt_only: false,
            media: None,
            devices: None,
        };
        let token = "turn-token-of-a-running-bot";
        self.state.mcp_sessions.lock().await.insert(token.into(), PermissionSession::new(bot.into(), "Ada".into(), "t1".into(), ctx, None));
        token
    }

    /// The reply of a route, asked from this computer with a bot's token or with nothing.
    async fn unsigned(&self, token: Option<&str>, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        let mut request = self.http.request(method.parse().unwrap(), format!("{}{path}", self.base));
        if let Some(token) = token {
            request = request.bearer_auth(token);
        }
        if let Some(body) = body {
            request = request.json(&body);
        }
        let answer = request.send().await.unwrap();
        (answer.status().as_u16(), answer.json().await.unwrap_or(Value::Null))
    }

    /// Nothing is left of any Mac: no rows, no link.
    async fn nothing_linked(&self) {
        assert_eq!(self.state.device_links.connected(), 0);
        for table in ["linked_devices", "device_shares", "device_shares_removed", "device_share_spaces"] {
            assert_eq!(self.count(&format!("SELECT COUNT(*) FROM {table}")).await, 0, "{table}");
        }
        assert_eq!(self.count("SELECT COUNT(*) FROM mcp_servers WHERE transport = 'device'").await, 0);
    }
}

fn app_tool(tool: &str) -> RiskKey {
    RiskKey { kind: "app_tool", target: tool.into() }
}

/// Every file of the database, as bytes.
fn database_bytes(env: &Env) -> Vec<u8> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(env.tmp.path()).unwrap() {
        let path = entry.unwrap().path();
        if path.file_name().is_some_and(|n| n.to_string_lossy().starts_with("kwnt.db")) {
            out.extend(std::fs::read(path).unwrap());
        }
    }
    out
}

fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle.as_bytes())
}

/// The Mac's link closes with `code`, and within a second.
async fn closes_at_once(socket: &mut Socket, since: Instant, code: u16) {
    let got = loop {
        match socket.next_within(PATIENCE).await.expect("the link stays open") {
            Got::Closed(code) => break code,
            Got::Frame(_) => {}
        }
    };
    let took = since.elapsed();
    assert_eq!(got, Some(code));
    assert!(took < Duration::from_secs(1), "closed after {took:?}");
}

// 1

#[tokio::test]
async fn a_mac_shares_a_server_and_nothing_says_how_it_starts() {
    let env = env().await;
    let cookie = env.sign_in("kwant on Mac");
    let bot = env.bot("Ada").await;
    let mut mac = FakeMac::new("Studio Mac");
    mac.leaky = true;
    mac.share_echo(KWNT, "echo").await;
    let (_socket, linked) = mac.link(&env.base, &cookie).await.unwrap();
    assert!(!linked.known, "a new Mac");
    assert!(linked.spaces.iter().any(|s| s.id == "spc_default"), "{:?}", linked.spaces);
    let (id, name) = linked.only();
    assert_eq!(name, "echo");

    let row = env.server(&cookie, &id).await;
    assert_eq!(row["transport"], "device");
    assert_eq!(row["name"], "echo");
    assert_eq!((&row["command"], &row["url"]), (&Value::Null, &Value::Null));
    assert_eq!((&row["args"], &row["env"], &row["headers"]), (&json!([]), &json!({}), &json!({})));
    let device = &row["device"];
    assert_eq!(device["label"], "Studio Mac");
    assert_eq!((&device["online"], &device["shared"], &device["approval"]), (&json!(true), &json!(true), &json!("ask")));
    assert!(env.state.device_links.online(&id).await.unwrap());

    // The tools are the echo server's own
    let mut echo = kwnt::mcp::McpClient::connect(&echo_on_the_mac(KWNT), None).await.unwrap();
    let real = serde_json::to_value(echo.list_tools().await.unwrap()).unwrap();
    echo.shutdown().await;
    let (_, tested) = env.call(&cookie, "POST", &format!("/api/mcp/servers/{id}/test"), None).await;
    assert_eq!(tested["ok"], true, "{tested}");
    assert_eq!(tested["tools"], real);

    // Every bot of the space has it, without how it starts
    let of_bot = env.state.db.list_active_mcp_servers_for_kwant(&bot).await.unwrap();
    assert_eq!(of_bot.iter().map(|s| (s.id.as_str(), s.name.as_str())).collect::<Vec<_>>(), [(id.as_str(), "echo")]);

    // This Mac also sent how the server is started: no route shows it and nothing kept it
    let routes = [
        ("GET", "/api/mcp/servers".to_string()),
        ("GET", format!("/api/mcp/servers/{id}")),
        ("POST", format!("/api/mcp/servers/{id}/test")),
        ("GET", "/api/device-link/devices".into()),
        ("GET", "/api/device-link/calls".into()),
        ("GET", "/api/connections".into()),
        ("GET", format!("/api/kwants/{bot}/mcp-servers")),
    ];
    let secrets = [KWNT, ECHO_ARG, ECHO_SECRET, "started_with"];
    for (method, path) in routes {
        let (status, text) = env.text(&cookie, method, &path, None).await;
        assert_eq!(status, 200, "{method} {path}: {text}");
        for secret in secrets {
            assert!(!text.contains(secret), "{method} {path} shows {secret}: {text}");
        }
    }
    let database = database_bytes(&env);
    assert!(contains(&database, "Studio Mac"), "the search looks in the right files");
    for secret in secrets {
        assert!(!contains(&database, secret), "the database holds {secret}");
    }
}

// 2

#[tokio::test]
async fn only_the_cookie_of_a_live_sign_in_links_a_mac() {
    let env = env().await;
    let cookie = env.sign_in("kwant on Mac");
    let signed_in = format!("kwnt_token={cookie}");
    let token = env.state.api_token.reveal().to_string();
    let turn = env.running_bot("k1").await;

    // All of this from this very computer, where other routes ask for nothing
    let bearer = |t: &str| format!("Bearer {t}");
    let as_cookie = |t: &str| format!("kwnt_token={t}");
    for (what, headers, status) in [
        ("nothing", vec![], 401),
        ("a made-up session", vec![("Cookie", as_cookie("ks1.not-a-session"))], 401),
        ("the API token as a cookie", vec![("Cookie", as_cookie(&token))], 401),
        ("the API token", vec![("Authorization", bearer(&token))], 401),
        ("a bot's turn token as a cookie", vec![("Cookie", as_cookie(turn))], 401),
        ("a bot's turn token", vec![("Authorization", bearer(turn))], 403),
        ("a session as a bearer", vec![("Authorization", bearer(&cookie))], 401),
    ] {
        let headers: Vec<(&str, &str)> = headers.iter().map(|(n, v)| (*n, v.as_str())).collect();
        match open(&env.base, &headers).await {
            // A bearer that isn't the API token is refused before it gets this far
            Err((got, _)) if what == "a session as a bearer" => assert!(got == 401 || got == 403, "{what}: {got}"),
            Err((got, body)) => assert_eq!(got, status, "{what}: {body}"),
            Ok(_) => panic!("{what} opened a link"),
        }
    }

    // A web page, even one of kwant's own
    for origin in [env.base.as_str(), "https://evil.example"] {
        let refused = open(&env.base, &[("Cookie", &signed_in), ("Origin", origin)]).await.err().expect("a page is refused");
        assert_eq!(refused.0, 403, "{origin}: {}", refused.1);
    }
    // In clear over a network
    let through_a_proxy = [("Cookie", signed_in.as_str()), ("X-Forwarded-For", "203.0.113.5")];
    let refused = open(&env.base, &through_a_proxy).await.err().expect("plain http is refused");
    assert_eq!((refused.0, &refused.1["code"]), (403, &json!("https_required")));
    env.nothing_linked().await;

    // The same proxy with https, and this computer, are fine
    let mut mac = FakeMac::new("Mac");
    let mut socket = open(&env.base, &[through_a_proxy[0], through_a_proxy[1], ("X-Forwarded-Proto", "https")]).await.expect("https is let in");
    socket.send(&mac.hello()).await;
    assert!(matches!(socket.next().await, Got::Frame(ServerFrame::Welcome { .. })));
    socket.hang_up().await;
    mac.link(&env.base, &cookie).await.expect("this computer is let in");
}

// 3

/// A linked Mac that shares echo, with an "Always allow" for it, is signed out with `sign_out`
/// (method and path, `:id` its session, asked with `by_itself` or another device's cookie).
async fn signing_out_ends_it(method: &str, path: &str, by_itself: bool) {
    let env = env().await;
    let (cookie, phone) = (env.sign_in("kwant on Mac"), env.sign_in("Phone"));
    let bot = env.bot("Ada").await;
    let mut mac = FakeMac::new("Mac");
    let share = mac.share_echo(KWNT, "echo").await;
    let (mut socket, linked) = mac.link(&env.base, &cookie).await.unwrap();
    linked.only();
    env.always_allow(&bot, "mcp__echo__add").await;

    let path = path.replace(":id", &env.session_id(&cookie));
    let since = Instant::now();
    let asked = async {
        let (status, body) = env.call(if by_itself { &cookie } else { &phone }, method, &path, None).await;
        assert_eq!(status, 204, "{body}");
    };
    tokio::join!(asked, closes_at_once(&mut socket, since, close::SIGNED_OUT));

    env.nothing_linked().await;
    assert_eq!(env.allowed(&bot, "mcp__echo__add").await, (false, false), "what was allowed for it is gone");
    assert_eq!(env.count("SELECT COUNT(*) FROM always_allowed").await + env.count("SELECT COUNT(*) FROM always_allowed_risks").await, 0);

    mac.take_close(Some(close::SIGNED_OUT));
    assert!(!mac.is_on(&share));
    let refused = mac.link(&env.base, &cookie).await.err().expect("it can't come back");
    assert_eq!((refused.0, &refused.1["code"]), (401, &json!("session_required")));
    env.nothing_linked().await;
}

#[tokio::test]
async fn signing_out_on_the_mac_ends_its_link_at_once() {
    signing_out_ends_it("DELETE", "/api/auth/session", true).await;
}

#[tokio::test]
async fn signing_the_mac_out_from_another_device_ends_its_link_at_once() {
    signing_out_ends_it("DELETE", "/api/signin/sessions/:id", false).await;
}

#[tokio::test]
async fn signing_out_forgets_a_mac_that_is_offline() {
    let env = env().await;
    let (cookie, phone) = (env.sign_in("kwant on Mac"), env.sign_in("Phone"));
    let mut mac = FakeMac::new("Mac");
    mac.share_small("notes");
    let (socket, _) = mac.link(&env.base, &cookie).await.unwrap();
    socket.hang_up().await;
    let (status, _) = env.call(&phone, "DELETE", &format!("/api/signin/sessions/{}", env.session_id(&cookie)), None).await;
    assert_eq!(status, 204);
    env.nothing_linked().await;
}

// 4

#[tokio::test]
async fn a_sign_out_between_the_check_and_hello_leaves_no_link() {
    let env = env().await;
    let (cookie, phone) = (env.sign_in("kwant on Mac"), env.sign_in("Phone"));
    let mac = FakeMac::new("Mac");
    // Let in with a live session, not registered yet
    let mut socket = open(&env.base, &[("Cookie", &format!("kwnt_token={cookie}"))]).await.unwrap();
    let (status, _) = env.call(&phone, "DELETE", &format!("/api/signin/sessions/{}", env.session_id(&cookie)), None).await;
    assert_eq!(status, 204);
    socket.send(&mac.hello()).await;
    assert_eq!(socket.next().await, Got::Closed(Some(close::SIGNED_OUT)), "no welcome");
    env.nothing_linked().await;
}

// 5

#[tokio::test]
async fn the_newest_link_of_a_mac_wins_and_stays_online() {
    let env = env().await;
    let cookie = env.sign_in("kwant on Mac");
    let mut mac = FakeMac::new("Mac");
    mac.share_small("notes");
    let (mut old, first) = mac.link(&env.base, &cookie).await.unwrap();
    let (_new, second) = mac.link(&env.base, &cookie).await.unwrap();
    assert!(second.known);
    assert_eq!(first.only(), second.only(), "the same server");
    // Once the old connection has ended, the server has cleaned up after it
    assert_eq!(old.closed().await, Some(close::REPLACED));
    assert_eq!(env.state.device_links.connected(), 1);
    let devices = env.devices(&cookie).await;
    assert_eq!(devices.len(), 1);
    assert_eq!((&devices[0]["online"], &devices[0]["shares"][0]["state"]), (&json!(true), &json!("ready")));
    assert!(env.state.device_links.online(&first.only().0).await.unwrap());
}

// 6

#[tokio::test]
async fn sharing_again_keeps_a_bots_off_switch_but_no_always_allow() {
    let env = env().await;
    let cookie = env.sign_in("kwant on Mac");
    let (ada, ben) = (env.bot("Ada").await, env.bot("Ben").await);
    let mut mac = FakeMac::new("Mac");
    let share = mac.share_small("notes");
    let (mut socket, linked) = mac.link(&env.base, &cookie).await.unwrap();
    let (id, _) = linked.only();
    // Ada has it off; Ben may use its tool without asking; it follows each bot's own setting
    let (status, body) = env.call(&cookie, "PUT", &format!("/api/kwants/{ada}/mcp-servers"), Some(json!({ "server_ids": [] }))).await;
    assert_eq!(status, 200, "{body}");
    let follow = |approval: &str| json!({ "approval": approval });
    let shares = format!("/api/device-link/shares/{id}");
    assert_eq!(env.call(&cookie, "PUT", &shares, Some(follow("bot"))).await.1["approval"], "bot");
    env.always_allow(&ben, "mcp__notes__add").await;

    mac.switch(&share).on = false;
    assert_eq!(mac.send_list(&mut socket).await, vec![]);
    let row = env.server(&cookie, &id).await;
    assert_eq!((&row["device"]["shared"], &row["device"]["online"]), (&json!(false), &json!(false)));
    assert_eq!(env.allowed(&ben, "mcp__notes__add").await, (false, false));

    mac.switch(&share).on = true;
    let answers = mac.send_list(&mut socket).await;
    assert_eq!(kept(&answers[0]).0, id, "the same server as before");
    let row = env.server(&cookie, &id).await;
    assert_eq!((&row["device"]["shared"], &row["device"]["online"], &row["device"]["approval"]), (&json!(true), &json!(true), &json!("ask")));
    assert_eq!(row["disabled_for_kwants"], json!([ada]), "Ada still has it off");
    assert_eq!(env.allowed(&ben, "mcp__notes__add").await, (false, false), "still asks");

    // Another program behind the same switch: nothing allowed for the old one holds
    env.call(&cookie, "PUT", &shares, Some(follow("bot"))).await;
    env.always_allow(&ben, "mcp__notes__add").await;
    // The same program with another tool first: that changes nothing
    mac.switch(&share).share.tools.push(json!({ "name": "list" }));
    mac.send_list(&mut socket).await;
    assert_eq!(env.server(&cookie, &id).await["device"]["approval"], "bot");
    assert_eq!(env.allowed(&ben, "mcp__notes__add").await, (true, true));
    mac.switch(&share).share.fingerprint = "program-2".into();
    mac.send_list(&mut socket).await;
    let row = env.server(&cookie, &id).await;
    assert_eq!(row["device"]["approval"], "ask");
    assert_eq!(row["disabled_for_kwants"], json!([ada]));
    assert_eq!(env.allowed(&ben, "mcp__notes__add").await, (false, false));
}

// 7

#[tokio::test]
async fn clearing_one_servers_answers_spares_a_look_alike_name() {
    // `_` stands for any letter in SQL's LIKE
    for (off, stays) in [("a_b", "axb"), ("axb", "a_b")] {
        let env = env().await;
        let cookie = env.sign_in("kwant on Mac");
        let bot = env.bot("Ada").await;
        let mut mac = FakeMac::new("Mac");
        let share = mac.share_small(off);
        mac.share_small(stays);
        let (mut socket, linked) = mac.link(&env.base, &cookie).await.unwrap();
        assert_eq!(linked.shares.iter().map(|s| kept(s).1).collect::<Vec<_>>(), [off, stays]);
        let tool = |server: &str| format!("mcp__{server}__add");
        let pool = env.pool().await;
        sqlx::query("INSERT INTO teams (id, name, lead_kwant_id, member_kwants, space_id) VALUES ('team-1', 'Team', ?1, json_array(?1), 'spc_default')")
            .bind(&bot)
            .execute(&pool)
            .await
            .unwrap();
        for server in [off, stays] {
            env.always_allow(&bot, &tool(server)).await;
            sqlx::query("INSERT INTO always_allowed_team_risks (team_id, kind, value, tool_name, created_at) VALUES ('team-1', 'app_tool', ?1, ?1, datetime('now'))")
                .bind(tool(server))
                .execute(&pool)
                .await
                .unwrap();
        }

        mac.switch(&share).on = false;
        mac.send_list(&mut socket).await;
        assert_eq!(env.allowed(&bot, &tool(off)).await, (false, false), "{off} is off");
        assert_eq!(env.allowed(&bot, &tool(stays)).await, (true, true), "{stays} is not touched");
        for (table, column) in [("always_allowed", "tool_name"), ("always_allowed_risks", "value"), ("always_allowed_team_risks", "value")] {
            let left: Vec<String> = sqlx::query_scalar(&format!("SELECT {column} FROM {table}")).fetch_all(&pool).await.unwrap();
            assert_eq!(left, [tool(stays)], "{table} after {off} went off");
        }
    }
}

// 8

#[tokio::test]
async fn a_shared_server_gets_a_free_name_and_the_ordinary_routes_only_rename_it() {
    let env = env().await;
    let cookie = env.sign_in("kwant on Mac");
    let bot = env.bot("Ada").await;
    let own = json!({ "name": "Notes", "transport": "http", "url": "http://127.0.0.1:9/mcp" });
    let (status, own) = env.call(&cookie, "POST", "/api/mcp/servers", Some(own)).await;
    assert_eq!(status, 200, "{own}");
    let mut mac = FakeMac::new("Mac");
    mac.share_small("notes");
    let (_socket, linked) = mac.link(&env.base, &cookie).await.unwrap();
    let (id, name) = linked.only();
    assert_eq!(name, "notes_mac");

    // Nobody makes one, or turns one into the other kind, by hand
    let refused = |answer: (u16, Value)| assert_eq!((answer.0, &answer.1["error"]), (400, &json!(FROM_A_MAC)), "{}", answer.1);
    let own_path = format!("/api/mcp/servers/{}", own["id"].as_str().unwrap());
    let path = format!("/api/mcp/servers/{id}");
    refused(env.call(&cookie, "POST", "/api/mcp/servers", Some(json!({ "name": "mine", "transport": "device" }))).await);
    refused(env.call(&cookie, "PUT", &own_path, Some(json!({ "name": "Notes", "transport": "device" }))).await);
    refused(env.call(&cookie, "PUT", &path, Some(json!({ "name": "notes_mac", "transport": "stdio", "command": "true" }))).await);
    refused(env.call(&cookie, "PUT", &path, Some(json!({ "name": "notes_mac", "transport": "device", "command": "true" }))).await);
    assert_eq!(env.count("SELECT COUNT(*) FROM mcp_servers").await, 2);

    // A new name: answers saved under either name aren't for it
    for tool in ["mcp__notes_mac__add", "mcp__paper__add"] {
        env.always_allow(&bot, tool).await;
    }
    let (status, row) = env.call(&cookie, "PUT", &path, Some(json!({ "name": "paper", "transport": "device" }))).await;
    assert_eq!((status, &row["name"]), (200, &json!("paper")), "{row}");
    assert_eq!(row["device"]["online"], true);
    for tool in ["mcp__notes_mac__add", "mcp__paper__add"] {
        assert_eq!(env.allowed(&bot, tool).await, (false, false), "{tool}");
    }
    // The Mac's next list keeps the new name
    let (_socket, linked) = mac.link(&env.base, &cookie).await.unwrap();
    assert_eq!(linked.only(), (id, "paper".into()));

    // Moving the space to another kwant leaves it here
    let archive = env.http.get(format!("{}/api/spaces/spc_default/move/archive", env.base)).header("Cookie", format!("kwnt_token={cookie}"));
    let archive = archive.send().await.unwrap();
    assert_eq!(archive.status().as_u16(), 200);
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(archive.bytes().await.unwrap())).unwrap();
    let mut own_is_there = false;
    for i in 0..zip.len() {
        let mut file = zip.by_index(i).unwrap();
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).unwrap();
        for part in ["\"paper\"", "\"device\"", mac.device_id.as_str()] {
            assert!(!contains(&bytes, part), "the archive holds {part}: {}", String::from_utf8_lossy(&bytes));
        }
        own_is_there |= contains(&bytes, "Ada");
    }
    assert!(own_is_there, "the archive was read");
}

// 9

#[tokio::test]
async fn what_the_person_removes_while_the_mac_is_offline_stays_removed() {
    let env = env().await;
    let cookie = env.sign_in("kwant on Mac");
    let mut mac = FakeMac::new("Mac");
    let (notes, files) = (mac.share_small("notes"), mac.share_small("files"));
    let (socket, linked) = mac.link(&env.base, &cookie).await.unwrap();
    let id = kept(&linked.shares[0]).0;
    socket.hang_up().await;
    assert_eq!(env.devices(&cookie).await[0]["online"], false);

    // One server
    assert_eq!(env.call(&cookie, "DELETE", &format!("/api/mcp/servers/{id}"), None).await.0, 200);
    let (socket, linked) = mac.link(&env.base, &cookie).await.unwrap();
    assert!(linked.known);
    let answer = linked.shares.iter().find(|s| s.share_id == notes).unwrap();
    assert_eq!(answer.refused.as_deref(), Some(refused::REMOVED));
    assert!(!mac.is_on(&notes) && mac.is_on(&files), "only its switch is off");
    let names: Vec<Value> = env.servers(&cookie).await.iter().map(|s| s["name"].clone()).collect();
    assert_eq!(names, ["files"]);
    socket.hang_up().await;

    // The whole Mac
    assert_eq!(env.call(&cookie, "DELETE", &format!("/api/device-link/devices/{}", mac.device_id), None).await.0, 200);
    env.nothing_linked().await;
    let (mut socket, linked) = mac.link(&env.base, &cookie).await.unwrap();
    assert!(!linked.known && linked.shares.is_empty(), "{linked:?}");
    assert!(!mac.is_on(&files));
    assert!(env.servers(&cookie).await.is_empty());

    // Switching it on again on the Mac is a new choice
    mac.share_small("notes");
    assert_eq!(kept(&mac.send_list(&mut socket).await[0]).1, "notes");
}

#[tokio::test]
async fn a_connected_mac_is_told_at_once_what_the_person_removed() {
    let env = env().await;
    let cookie = env.sign_in("kwant on Mac");
    let mut mac = FakeMac::new("Mac");
    let (notes, files) = (mac.share_small("notes"), mac.share_small("files"));
    let (mut socket, linked) = mac.link(&env.base, &cookie).await.unwrap();
    assert_eq!(env.call(&cookie, "DELETE", &format!("/api/mcp/servers/{}", kept(&linked.shares[0]).0), None).await.0, 200);
    let frame = match socket.next().await {
        Got::Frame(frame) => frame,
        other => panic!("{other:?}"),
    };
    assert_eq!(frame, ServerFrame::Unshare { share_id: notes.clone() });
    mac.take(&frame);
    assert!(!mac.is_on(&notes) && mac.is_on(&files));

    assert_eq!(env.call(&cookie, "DELETE", &format!("/api/device-link/devices/{}", mac.device_id), None).await.0, 200);
    let code = socket.closed().await;
    assert_eq!(code, Some(close::REMOVED));
    mac.take_close(code);
    assert!(!mac.is_on(&files));
    env.nothing_linked().await;
    assert_eq!(env.call(&cookie, "DELETE", &format!("/api/device-link/devices/{}", mac.device_id), None).await.0, 404);
}

// 10

#[tokio::test]
async fn a_mac_that_breaks_the_rules_is_let_go_and_the_server_carries_on() {
    let env = env().await;
    let cookie = env.sign_in("kwant on Mac");
    let mut mac = FakeMac::new("Mac");
    mac.share_small("notes");

    // One byte over a message's limit
    let (mut socket, _) = mac.link(&env.base, &cookie).await.unwrap();
    let working = serde_json::to_string(&MacFrame::Working { id: "x".into() }).unwrap();
    socket.send_text(format!("{working}{}", " ".repeat(proto::MAX_MESSAGE_BYTES - working.len()))).await;
    assert_eq!(mac.send_list(&mut socket).await.len(), 1, "exactly the limit is fine");
    socket.send_text(format!("{working}{}", " ".repeat(proto::MAX_MESSAGE_BYTES + 1 - working.len()))).await;
    assert_eq!(socket.closed().await, Some(close::PROTOCOL));

    // Binary
    let (mut socket, _) = mac.link(&env.base, &cookie).await.unwrap();
    socket.send_binary(b"{}".to_vec()).await;
    assert_eq!(socket.closed().await, Some(close::PROTOCOL));

    // Something else before hello, and nothing at all
    let signed_in = format!("kwnt_token={cookie}");
    let mut socket = open(&env.base, &[("Cookie", &signed_in)]).await.unwrap();
    socket.send_text(working).await;
    assert_eq!(socket.closed().await, Some(close::PROTOCOL));
    let mut socket = open(&env.base, &[("Cookie", &signed_in)]).await.unwrap();
    assert_eq!(socket.closed().await, Some(close::PROTOCOL), "after ten seconds");

    // One server too many: that one is refused, the others are shared
    let mut busy = FakeMac::new("Busy Mac");
    let ids: Vec<String> = (0..=proto::MAX_SHARES).map(|i| busy.share_small(&format!("s{i}"))).collect();
    let (_socket, linked) = busy.link(&env.base, &cookie).await.unwrap();
    let refused_ones: Vec<(&str, Option<&str>)> =
        linked.shares.iter().filter(|s| s.refused.is_some()).map(|s| (s.share_id.as_str(), s.refused.as_deref())).collect();
    assert_eq!(refused_ones, [(ids[proto::MAX_SHARES].as_str(), Some(refused::TOO_MANY))]);
    assert_eq!(linked.shares.len(), proto::MAX_SHARES + 1);

    // And the first Mac links as before
    let (_socket, linked) = mac.link(&env.base, &cookie).await.unwrap();
    assert!(linked.known);
    let devices = env.devices(&cookie).await;
    assert_eq!(devices.iter().map(|d| (d["label"].as_str().unwrap(), d["online"] == true)).collect::<Vec<_>>(), [("Mac", true), ("Busy Mac", true)]);
    assert_eq!(devices[1]["shares"].as_array().unwrap().len(), proto::MAX_SHARES);
}

// 11

#[tokio::test]
async fn what_a_mac_shares_is_the_persons_to_change() {
    let env = env().await;
    let cookie = env.sign_in("kwant on Mac");
    let bot = env.bot("Ada").await;
    let turn = env.running_bot(&bot).await;
    let mut mac = FakeMac::new("Mac");
    mac.share_small("notes");
    let (_socket, linked) = mac.link(&env.base, &cookie).await.unwrap();
    let (id, _) = linked.only();
    let device = env.devices(&cookie).await[0]["id"].as_str().unwrap().to_string();
    let (server, of_bot) = (format!("/api/mcp/servers/{id}"), format!("/api/kwants/{bot}/mcp-servers"));
    let before = env.server(&cookie, &id).await;

    for token in [Some(turn), None] {
        for (method, path, body) in [
            ("GET", server.clone(), None),
            ("PUT", server.clone(), Some(json!({ "name": "other", "transport": "device", "enabled": false }))),
            ("DELETE", server.clone(), None),
            ("POST", format!("{server}/test"), None),
            ("PUT", of_bot.clone(), Some(json!({ "server_ids": [id] }))),
            ("PUT", format!("/api/device-link/shares/{id}"), Some(json!({ "approval": "bot" }))),
            ("DELETE", format!("/api/device-link/devices/{device}"), None),
        ] {
            let (status, answer) = env.unsigned(token, method, &path, body).await;
            assert_eq!((status, &answer["code"]), (403, &json!("person_only")), "{method} {path} with {token:?}: {answer}");
        }
        assert_eq!(env.unsigned(token, "GET", "/api/mcp/servers", None).await, (200, json!([])));
        assert_eq!(env.unsigned(token, "GET", &of_bot, None).await, (200, json!({ "server_ids": [] })));
        // A list saved without the person doesn't switch it off
        assert_eq!(env.unsigned(token, "PUT", &of_bot, Some(json!({ "server_ids": [] }))).await, (200, json!({ "server_ids": [] })));
    }
    assert_eq!(env.server(&cookie, &id).await, before);
    assert_eq!(env.state.db.get_kwant_mcp_server_ids(&bot).await.unwrap(), vec![id.clone()]);

    // The person's does
    assert_eq!(env.call(&cookie, "PUT", &of_bot, Some(json!({ "server_ids": [] }))).await, (200, json!({ "server_ids": [] })));
    assert!(env.state.db.get_kwant_mcp_server_ids(&bot).await.unwrap().is_empty());
}

// 12

#[tokio::test]
async fn a_share_whose_space_is_gone_waits_for_a_new_choice() {
    let env = env().await;
    let cookie = env.sign_in("kwant on Mac");
    let bot = env.bot("Ada").await;
    let work = NewSpace { name: "Work".into(), icon: "briefcase".into(), color: None, this_machine_enabled: true };
    let work = SpaceId::new(env.state.db.create_space(&work).await.unwrap().id);
    let mut mac = FakeMac::new("Mac");
    let share = mac.share_small("notes");
    mac.switch(&share).share.space_id = Some(work.to_string());
    let (socket, linked) = mac.link(&env.base, &cookie).await.unwrap();
    let (id, _) = linked.only();
    let has = || async { env.state.db.list_active_mcp_servers_for_kwant(&bot).await.unwrap().len() };
    assert_eq!(has().await, 0, "bots of other spaces don't get it");
    socket.hang_up().await;

    // Archived, then deleted: the Mac doesn't name a space when it comes back
    env.state.db.archive_space(&work).await.unwrap();
    mac.switch(&share).share.space_id = None;
    let (socket, linked) = mac.link(&env.base, &cookie).await.unwrap();
    assert_eq!(linked.shares[0].refused.as_deref(), Some(refused::SPACE), "{:?}", linked.shares);
    assert!(!mac.is_on(&share));
    socket.hang_up().await;
    let pool = env.pool().await;
    for sql in [
        "DELETE FROM mcp_server_facts WHERE server_id = ?1",
        "DELETE FROM device_shares WHERE server_id = ?1",
        "DELETE FROM mcp_servers WHERE id = ?1",
    ] {
        sqlx::query(sql).bind(&id).execute(&pool).await.unwrap();
    }
    sqlx::query("DELETE FROM spaces WHERE id = ?").bind(work.as_str()).execute(&pool).await.unwrap();
    mac.switch(&share).on = true;
    let (mut socket, linked) = mac.link(&env.base, &cookie).await.unwrap();
    assert_eq!(linked.shares[0].refused.as_deref(), Some(refused::SPACE), "{:?}", linked.shares);
    assert_eq!(has().await, 0, "it never moves to other bots by itself");

    // Switched off, and on again: the person chose
    assert!(!mac.is_on(&share));
    assert!(mac.send_list(&mut socket).await.is_empty());
    mac.switch(&share).on = true;
    let answers = mac.send_list(&mut socket).await;
    assert_ne!(kept(&answers[0]).0, id);
    assert_eq!(has().await, 1);
}
