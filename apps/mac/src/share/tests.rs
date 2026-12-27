//! The Mac's side against a small fake server that speaks `kwnt::device_link::proto`, with a
//! shell script as the shared MCP server. A real `kwnt serve` run is not part of this.

use super::*;
use futures_util::{SinkExt, StreamExt};
use kwnt::device_link::proto::{
    call_error, close, CallError, Limits, MacFrame, ServerFrame, Share as Shared, ShareAnswer, ShareState,
};
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::{http::header, Message};
use tokio_tungstenite::WebSocketStream;

const DEADLINE: Duration = Duration::from_secs(30);
const COOKIE: &str = "kwnt_token=made-up";
/// What the next sign-in gives.
const COOKIE_AGAIN: &str = "kwnt_token=made-up-again";
const BIG: usize = 25 * 1024 * 1024;

/// `echo` answers with the process id; `wait` once the gate file of its argument exists; `big`
/// with 25 MB; `crash` exits.
const SCRIPT: &str = r#"while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  case "$line" in
    *'"method":"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2025-06-18","capabilities":{},"serverInfo":{"name":"fake","version":"1"}}}\n' "$id" ;;
    *'"method":"tools/list"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"name":"echo","inputSchema":{"type":"object"}},{"name":"wait","inputSchema":{"type":"object"}},{"name":"big","inputSchema":{"type":"object"}},{"name":"crash","inputSchema":{"type":"object"}}]}}\n' "$id" ;;
    *'"name":"echo"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[{"type":"text","text":"%s"}]}}\n' "$id" "$$" ;;
    *'"name":"wait"'*)
      gate=$(printf '%s' "$line" | sed -n 's/.*"gate":"\([a-z]*\)".*/\1/p')
      : > "$GATES/started-$gate"
      ( while [ ! -e "$GATES/$gate" ]; do sleep 0.05; done
        printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[{"type":"text","text":"%s"}]}}\n' "$id" "$gate" ) & ;;
    *'"name":"big"'*)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[{"type":"text","text":"' "$id"
      head -c 26214400 /dev/zero | tr '\0' a
      printf '"}]}}\n' ;;
    *'"name":"crash"'*) exit 1 ;;
  esac
done"#;

struct Mac {
    sign_in: Mutex<&'static str>,
}

impl Around for Mac {
    fn cookie(&self, _origin: &str) -> Option<HeaderValue> {
        Some(HeaderValue::from_static(*self.sign_in.lock().unwrap()))
    }
    fn changed(&self) {}
    fn label(&self) -> String {
        "Test Mac".into()
    }
    fn version(&self) -> String {
        "0.0.0".into()
    }
}

/// A home with one server in Claude Code's file, and the app's data folder.
struct Home {
    dir: tempfile::TempDir,
}

impl Home {
    fn new() -> Home {
        let dir = tempfile::tempdir().unwrap();
        for sub in ["home", "data", "gates"] {
            std::fs::create_dir(dir.path().join(sub)).unwrap();
        }
        let home = Home { dir };
        home.configure(SCRIPT);
        home
    }

    /// Claude Code's file, with `script` as what starts the server.
    fn configure(&self, script: &str) {
        let config = json!({ "mcpServers": { "fake": {
            "command": "sh",
            "args": ["-c", script],
            "env": { "GATES": self.dir.path().join("gates") },
        } } });
        std::fs::write(self.dir.path().join("home/.claude.json"), config.to_string()).unwrap();
    }

    fn gate(&self, name: &str) -> std::path::PathBuf {
        self.dir.path().join("gates").join(name)
    }

    fn hub(&self) -> Arc<Hub> {
        self.hub_and_mac().0
    }

    fn hub_and_mac(&self) -> (Arc<Hub>, Arc<Mac>) {
        let mac = Arc::new(Mac { sign_in: Mutex::new(COOKIE) });
        let path = |sub: &str| self.dir.path().join(sub);
        (Hub::new(path("data"), path("home"), Handle::current(), mac.clone()), mac)
    }

    fn saved(&self) -> Saved {
        Saved::load(&self.dir.path().join("data"))
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("data").join(log::FILE)).unwrap_or_default()
    }
}

/// Waits for `ready`, with a deadline.
async fn until(what: &str, mut ready: impl FnMut() -> bool) {
    let end = tokio::time::Instant::now() + DEADLINE;
    while !ready() {
        assert!(tokio::time::Instant::now() < end, "never happened: {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn alive(pid: u32) -> bool {
    let out = std::process::Command::new("ps").args(["-o", "stat=", "-p", &pid.to_string()]).output().unwrap();
    let stat = String::from_utf8_lossy(&out.stdout);
    !stat.trim().is_empty() && !stat.trim().starts_with('Z')
}

struct Server {
    listener: TcpListener,
    origin: String,
}

impl Server {
    async fn new() -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let origin = crate::target::parse_address(&origin).unwrap().origin.as_str().to_string();
        Server { listener, origin }
    }

    /// The next link, as a server takes it: signed in by cookie, no `Origin` header.
    async fn accept(&self) -> Conn {
        self.accept_from(COOKIE).await
    }

    #[allow(clippy::result_large_err)]
    async fn accept_from(&self, cookie: &str) -> Conn {
        let (stream, _) = tokio::time::timeout(DEADLINE, self.listener.accept()).await.expect("a link").unwrap();
        let check = |request: &Request, mut response: Response| {
            assert_eq!(request.uri().path(), "/api/device-link/ws");
            assert_eq!(request.headers()[header::COOKIE], cookie);
            assert_eq!(request.headers()[header::SEC_WEBSOCKET_PROTOCOL], proto::SUBPROTOCOL);
            assert!(!request.headers().contains_key(header::ORIGIN));
            response.headers_mut().insert(header::SEC_WEBSOCKET_PROTOCOL, HeaderValue::from_static(proto::SUBPROTOCOL));
            Ok(response)
        };
        let ws = tokio_tungstenite::accept_hdr_async(stream, check).await.unwrap();
        Conn { ws, shares: Vec::new() }
    }

    /// A link that has said hello, been welcomed and listed its shares as ready.
    async fn linked(&self) -> Conn {
        let mut conn = self.accept().await;
        conn.hello().await;
        conn.welcome(true).await;
        conn.ready().await;
        conn
    }
}

struct Conn {
    ws: WebSocketStream<TcpStream>,
    /// The list last taken.
    shares: Vec<Shared>,
}

impl Conn {
    /// The next message. Every `shares` list is answered, as a server does.
    async fn next(&mut self) -> MacFrame {
        loop {
            let message = tokio::time::timeout(DEADLINE, self.ws.next()).await.expect("a message in time");
            let Some(Ok(message)) = message else { panic!("the link ended: {message:?}") };
            let Message::Text(body) = message else {
                continue;
            };
            let frame: MacFrame = serde_json::from_str(&body).unwrap();
            if let MacFrame::Shares { rev, shares, more } = &frame {
                assert!(!more, "these lists are small");
                self.shares = shares.clone();
                let answers = shares
                    .iter()
                    .map(|s| ShareAnswer {
                        share_id: s.share_id.clone(),
                        server_id: Some(format!("srv-{}", s.share_id)),
                        name: Some(s.name.clone()),
                        space_id: Some("home".into()),
                        refused: None,
                    })
                    .collect();
                // the Mac may have closed right after a last list
                let answer = ServerFrame::SharesOk { rev: *rev, shares: answers };
                let _ = self.ws.send(Message::Text(serde_json::to_string(&answer).unwrap())).await;
            }
            return frame;
        }
    }

    async fn send(&mut self, frame: ServerFrame) {
        self.ws.send(Message::Text(serde_json::to_string(&frame).unwrap())).await.unwrap();
    }

    async fn hello(&mut self) -> String {
        match self.next().await {
            MacFrame::Hello { v: 1, device_id, label, .. } => {
                assert_eq!(label, "Test Mac");
                device_id
            }
            other => panic!("not a hello: {other:?}"),
        }
    }

    async fn welcome(&mut self, known: bool) {
        self.send(ServerFrame::Welcome {
            v: proto::VERSION,
            link_id: "link".into(),
            server_version: "0.0.0".into(),
            known,
            spaces: vec![SpaceRef { id: "home".into(), name: "Home".into() }],
            limits: Limits::default(),
            features: Vec::new(),
        })
        .await;
    }

    /// Reads until the one share is listed as ready.
    async fn ready(&mut self) -> Shared {
        loop {
            if let Some(share) = self.shares.iter().find(|s| s.state == ShareState::Ready) {
                return share.clone();
            }
            self.next().await;
        }
    }

    async fn call(&mut self, id: &str, share_id: &str, tool: &str, arguments: Value) {
        self.send(ServerFrame::Call {
            id: id.into(),
            share_id: share_id.into(),
            tool: tool.into(),
            arguments,
            timeout_secs: 30,
            bot: "Juniper".into(),
            avatar: None,
        })
        .await;
    }

    /// The next answer to any call.
    async fn answer(&mut self) -> (String, Result<Value, CallError>) {
        loop {
            if let MacFrame::Result { id, result, error } = self.next().await {
                return (
                    id,
                    match error {
                        Some(error) => Err(error),
                        None => Ok(result.expect("a result or an error")),
                    },
                );
            }
        }
    }

    /// The text of the answer to `id`, which must be the next one.
    async fn said(&mut self, id: &str) -> String {
        let (answered, result) = self.answer().await;
        assert_eq!(answered, id);
        result.unwrap()["content"][0]["text"].as_str().unwrap().to_string()
    }

    /// The process id of the shared server.
    async fn pid(&mut self, call: &str, share_id: &str) -> u32 {
        self.call(call, share_id, "echo", json!({})).await;
        self.said(call).await.parse().unwrap()
    }

    async fn close(&mut self, code: u16) {
        let _ = self.ws.close(Some(CloseFrame { code: code.into(), reason: "".into() })).await;
        while let Ok(Some(Ok(_))) = tokio::time::timeout(DEADLINE, self.ws.next()).await {}
    }
}

/// After the last share went off: the server takes the empty list, and the Mac hangs up.
async fn unlinked(hub: &Hub, mut conn: Conn) {
    while !matches!(conn.next().await, MacFrame::Shares { shares, .. } if shares.is_empty()) {}
    until("nothing is left to say", || hub.lock().tasks.is_empty()).await;
}

/// The window's one row, as it shows now.
fn row(hub: &Hub, origin: &str) -> Value {
    hub.window_state(origin, "test")["rows"][0].clone()
}

/// The switch of a row, turned on as the page does it: with the command that row was showing.
fn click(hub: &Arc<Hub>, origin: &str, row: &Value) -> Result<(), &'static str> {
    hub.switch_on(origin, row["id"].as_str().unwrap(), Some(row["stamp"].as_str().unwrap()))
}

/// Turns the one found server on for `origin`, and answers its share id.
fn switch_on(hub: &Arc<Hub>, origin: &str) -> String {
    click(hub, origin, &row(hub, origin)).unwrap();
    hub.lock().saved.servers[origin].shares[0].share_id.clone()
}

/// The same server after its settings changed: another command, and it says version 2.
fn second() -> String {
    SCRIPT.replace(r#""version":"1""#, r#""version":"2""#)
}

/// The command of the saved copy, and of the program that runs, when one does.
fn commands(hub: &Hub, origin: &str, share: &str) -> (String, Option<String>) {
    let inner = hub.lock();
    let saved = inner.saved.servers[origin].share(share).unwrap().program.args[1].clone();
    let running = inner.runners.get(&(origin.to_string(), share.to_string())).map(|r| r.program().args[1].clone());
    (saved, running)
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_runs_and_nothing_connects_until_a_switch_is_turned_on() {
    let home = Home::new();
    let server = Server::new().await;
    let hub = home.hub();
    hub.start();
    let state = hub.window_state(&server.origin, "test");
    assert_eq!(state["rows"][0]["name"], "fake");
    assert_eq!(state["rows"][0]["switch"], "off");
    hub.ensure_link(&server.origin);
    let inner = hub.lock();
    assert!(inner.runners.is_empty() && inner.tasks.is_empty());
    assert!(inner.saved.servers.values().all(|s| !s.any_on()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_runs_only_for_what_is_on_and_listed() {
    let home = Home::new();
    let server = Server::new().await;
    let hub = home.hub();
    let share = switch_on(&hub, &server.origin);
    let mut conn = server.linked().await;
    let listed = conn.ready().await;
    assert_eq!((listed.share_id.as_str(), listed.name.as_str()), (share.as_str(), "fake"));
    let wire = serde_json::to_string(&listed).unwrap();
    assert!(!wire.contains("GATES") && !wire.contains("while IFS"), "no command or environment: {wire}");

    for (id, share_id, tool) in [("1", "someone-else", "echo"), ("2", share.as_str(), "not_listed")] {
        conn.call(id, share_id, tool, json!({})).await;
        let (answered, result) = conn.answer().await;
        assert_eq!((answered.as_str(), result.unwrap_err().code.as_str()), (id, call_error::NOT_SHARED));
    }
    conn.call("3", &share, "echo", json!({ "word": "sesame" })).await;
    conn.said("3").await;
    until("the log has the call", || home.log().contains("echo")).await;
    assert!(!home.log().contains("sesame"), "{}", home.log());
}

#[tokio::test(flavor = "multi_thread")]
async fn one_cancelled_call_leaves_the_others_running() {
    let home = Home::new();
    let server = Server::new().await;
    let hub = home.hub();
    let share = switch_on(&hub, &server.origin);
    let mut conn = server.linked().await;
    let pid = conn.pid("0", &share).await;

    conn.call("a", &share, "wait", json!({ "gate": "a" })).await;
    conn.call("b", &share, "wait", json!({ "gate": "b" })).await;
    until("both calls reached the server", || home.gate("started-a").exists() && home.gate("started-b").exists()).await;
    conn.send(ServerFrame::Cancel { id: "a".into(), reason: "stopped".into() }).await;
    until("the cancelled call is gone", || hub.lock().calls.len() == 1).await;
    assert_eq!(hub.in_use(&server.origin), [(share.clone(), "fake".to_string())]);

    std::fs::write(home.gate("b"), "").unwrap();
    assert_eq!(conn.said("b").await, "b");
    assert_eq!(conn.pid("c", &share).await, pid, "the same program, not a new one");
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_ends_the_program_tells_the_server_and_can_be_undone() {
    let home = Home::new();
    let server = Server::new().await;
    let hub = home.hub();
    let share = switch_on(&hub, &server.origin);
    let mut conn = server.linked().await;
    let pid = conn.pid("0", &share).await;
    conn.call("a", &share, "wait", json!({ "gate": "a" })).await;
    until("the call reached the server", || home.gate("started-a").exists()).await;

    hub.stop(&server.origin, &share);
    assert!(!home.saved().servers[&server.origin].any_on(), "off at once, and saved");
    until("the program ended", || !alive(pid)).await;
    let mut answered = None;
    let mut emptied = false;
    while answered.is_none() || !emptied {
        match conn.next().await {
            MacFrame::Result { id, error, .. } => answered = Some((id, error.expect("an error").code)),
            MacFrame::Shares { shares, .. } => emptied = shares.is_empty(),
            _ => {}
        }
    }
    assert_eq!(answered, Some(("a".to_string(), call_error::CANCELLED.to_string())));
    let strip = hub.strip(&server.origin, "test", Instant::now()).expect("a strip that offers to undo");
    assert_eq!(strip.kind, "stopped");
    until("nothing is left to say", || hub.lock().tasks.is_empty()).await;

    hub.resume(&server.origin);
    let mut again = server.linked().await;
    assert_ne!(again.pid("1", &share).await, pid);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_that_crashes_is_started_again() {
    let home = Home::new();
    let server = Server::new().await;
    let hub = home.hub();
    let share = switch_on(&hub, &server.origin);
    let mut conn = server.linked().await;
    let first = conn.pid("0", &share).await;
    // past the three restarts one client makes by itself, so the Mac has to make a new one
    let mut seen = first;
    for round in 0..5 {
        conn.call(&format!("crash{round}"), &share, "crash", json!({})).await;
        let (_, result) = conn.answer().await;
        assert!(result.is_err(), "{result:?}");
        let end = tokio::time::Instant::now() + DEADLINE;
        let mut tries = 0;
        seen = loop {
            assert!(tokio::time::Instant::now() < end, "not started again after crash {round}");
            tries += 1;
            let id = format!("echo{round}-{tries}");
            conn.call(&id, &share, "echo", json!({})).await;
            match conn.answer().await.1 {
                Ok(result) => break result["content"][0]["text"].as_str().unwrap().parse().unwrap(),
                Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
            }
        };
    }
    assert_ne!(seen, first);
    assert!(!alive(first));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_25_mb_result_arrives_in_parts() {
    let home = Home::new();
    let server = Server::new().await;
    let hub = home.hub();
    let share = switch_on(&hub, &server.origin);
    let mut conn = server.linked().await;
    conn.call("big", &share, "big", json!({})).await;
    let mut json = String::new();
    let mut parts = 0;
    loop {
        match conn.next().await {
            MacFrame::Part { id, seq, last, data } => {
                assert_eq!((id.as_str(), seq), ("big", parts));
                assert!(data.len() <= proto::PART_BYTES);
                parts += 1;
                json.push_str(&data);
                if last {
                    break;
                }
            }
            MacFrame::Result { error, .. } => panic!("{error:?}"),
            _ => {}
        }
    }
    let result: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(result["content"][0]["text"].as_str().unwrap().len(), BIG);
    assert!(parts > 190, "{parts}");
}

#[tokio::test(flavor = "multi_thread")]
async fn signing_out_without_a_network_ends_sharing_at_once() {
    let home = Home::new();
    let server = Server::new().await;
    let origin = server.origin.clone();
    let hub = home.hub();
    let share = switch_on(&hub, &origin);
    let mut conn = server.linked().await;
    let pid = conn.pid("0", &share).await;
    drop(conn);
    drop(server);
    until("the Mac sees the server is gone", || hub.status(&origin) == Status::Unreachable).await;

    hub.end_server(&origin, false);
    assert!(!home.saved().servers[&origin].any_on());
    assert!(hub.lock().runners.is_empty() && hub.lock().tasks.is_empty());
    until("the program ended", || !alive(pid)).await;

    let next = home.hub();
    next.start();
    assert!(next.lock().runners.is_empty(), "nothing comes back on the next start");
    hub.end_server(&origin, true);
    assert!(!home.saved().servers.contains_key(&origin));
}

#[tokio::test(flavor = "multi_thread")]
async fn what_was_on_comes_back_after_the_app_restarts() {
    let home = Home::new();
    let server = Server::new().await;
    let hub = home.hub();
    let share = switch_on(&hub, &server.origin);
    let mut conn = server.accept().await;
    let device = conn.hello().await;
    conn.welcome(true).await;
    conn.ready().await;
    let pid = conn.pid("0", &share).await;
    hub.shutdown();
    until("the program ended with the app", || !alive(pid)).await;
    drop(conn);
    drop(hub);

    let hub = home.hub();
    hub.start();
    let mut conn = server.accept().await;
    assert_eq!(conn.hello().await, device, "the same Mac to this server");
    conn.welcome(true).await;
    assert_eq!(conn.ready().await.share_id, share);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_server_can_end_sharing_and_never_start_it() {
    for (how, cleared) in
        [("signed out", None), ("removed", Some(Cleared::Removed)), ("forgot", Some(Cleared::Removed))]
    {
        let home = Home::new();
        let server = Server::new().await;
        let hub = home.hub();
        let share = switch_on(&hub, &server.origin);
        let mut conn = server.linked().await;
        let pid = conn.pid("0", &share).await;
        match how {
            "signed out" => conn.close(close::SIGNED_OUT).await,
            "removed" => conn.close(close::REMOVED).await,
            _ => {
                // the link drops, and the next welcome says the server holds nothing for this Mac
                drop(conn);
                let mut again = server.accept().await;
                again.hello().await;
                again.welcome(false).await;
                assert!(matches!(again.next().await, MacFrame::Shares { shares, .. } if shares.is_empty()));
            }
        }
        until(how, || !home.saved().servers[&server.origin].any_on()).await;
        assert_eq!(home.saved().servers[&server.origin].cleared, cleared, "{how}");
        until("the program ended", || !alive(pid)).await;
        assert!(hub.lock().runners.is_empty(), "{how}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_removed_on_the_kwant_server_is_switched_off_here() {
    let home = Home::new();
    let server = Server::new().await;
    let hub = home.hub();
    let share = switch_on(&hub, &server.origin);
    let mut conn = server.linked().await;
    let pid = conn.pid("0", &share).await;
    conn.send(ServerFrame::Unshare { share_id: share.clone() }).await;
    until("switched off", || !home.saved().servers[&server.origin].any_on()).await;
    until("the program ended", || !alive(pid)).await;
    assert_ne!(home.saved().servers[&server.origin].shares[0].share_id, share, "on again it is a new server there");
}

/// A share that is on and then signed out by the server with 4401.
async fn signed_out_by_the_server(hub: &Arc<Hub>, server: &Server) -> String {
    let share = switch_on(hub, &server.origin);
    let mut conn = server.linked().await;
    conn.close(close::SIGNED_OUT).await;
    until("signed out", || hub.status(&server.origin) == Status::SignedOut).await;
    share
}

#[tokio::test(flavor = "multi_thread")]
async fn signing_in_again_brings_the_window_back_and_turns_nothing_on() {
    let home = Home::new();
    let server = Server::new().await;
    let (hub, mac) = home.hub_and_mac();
    let share = signed_out_by_the_server(&hub, &server).await;

    *mac.sign_in.lock().unwrap() = COOKIE_AGAIN;
    hub.ensure_link(&server.origin);
    let state = hub.window_state(&server.origin, "test");
    assert_eq!(state["signed_out"], false, "{state}");
    assert_eq!(state["status"]["text"], "Nothing is shared yet.");
    assert_eq!(state["rows"][0]["switch"], "off");
    assert!(hub.lock().runners.is_empty() && !home.saved().servers[&server.origin].any_on());

    click(&hub, &server.origin, &row(&hub, &server.origin)).unwrap();
    let mut conn = server.accept_from(COOKIE_AGAIN).await;
    conn.hello().await;
    conn.welcome(true).await;
    assert_eq!(conn.ready().await.share_id, share);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_sign_in_the_server_turned_away_stays_signed_out() {
    let home = Home::new();
    let server = Server::new().await;
    let hub = home.hub();
    signed_out_by_the_server(&hub, &server).await;

    hub.ensure_link(&server.origin);
    for _ in 0..2 {
        let state = hub.window_state(&server.origin, "test");
        assert_eq!(state["signed_out"], true, "{state}");
        assert_eq!(state["status"]["text"], "You’re signed out of test, so nothing is shared.");
        assert_eq!(state["status"]["button"], "sign_in");
    }
}

/// The window's row for a share that is on and runs `copy`, after Claude Code's file got another
/// command under its name, once the copy is `reached`.
async fn row_after_its_command_changed(copy: &str, reached: fn(&State) -> bool) -> Value {
    let home = Home::new();
    let origin = "https://kwant.example.com";
    let mut env = std::collections::BTreeMap::new();
    env.insert("GATES".to_string(), home.dir.path().join("gates").to_string_lossy().into_owned());
    let program = Program { command: "sh".into(), args: vec!["-c".into(), copy.into()], env };
    let mut saved = Saved::default();
    saved.server(origin).shares.push(Share {
        share_id: "s1".into(),
        name: "fake".into(),
        program,
        found_in: vec![found::CLAUDE_CODE.into()],
        on: true,
        space_id: Some("home".into()),
        accepted: true,
    });
    saved.save(&home.dir.path().join("data")).unwrap();
    let hub = home.hub();
    hub.run(origin, "s1");
    let key = (origin.to_string(), "s1".to_string());
    until("the copy's state", || hub.lock().runners.get(&key).is_some_and(|r| reached(&r.state()))).await;
    let row = hub.window_state(origin, "test")["rows"][0].clone();
    hub.shutdown();
    row
}

fn said(row: &Value) -> Value {
    json!([row["line"], row["tone"], row["switch"], row["actions"]])
}

#[tokio::test(flavor = "multi_thread")]
async fn a_changed_command_says_bots_use_the_copy_only_while_it_runs() {
    // the config file's script with a line more: another command that works the same
    let copy = format!("{SCRIPT}\n# the copy");
    let row = row_after_its_command_changed(&copy, |s| matches!(s, State::Ready { .. })).await;
    let line = "Its command changed in Claude Code. Bots still use the one you shared.";
    assert_eq!(said(&row), json!([line, "mut", "on", ["use_new", "show_new"]]));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_changed_command_says_when_the_copy_isnt_running() {
    let row = row_after_its_command_changed("exit 1", |s| matches!(s, State::Failed { .. })).await;
    let line = "It isn’t running, and its command changed in Claude Code.";
    assert_eq!(said(&row), json!([line, "warn", "on", ["use_new", "show_new", "show_details"]]));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_changed_command_says_only_starting_while_the_copy_starts() {
    // reads and never answers
    let row = row_after_its_command_changed("exec cat >/dev/null", |s| *s == State::Starting).await;
    assert_eq!(said(&row), json!(["Starting…", "mut", "busy", []]));
}

#[tokio::test(flavor = "multi_thread")]
async fn switched_on_again_it_runs_the_command_the_window_shows() {
    let home = Home::new();
    let server = Server::new().await;
    let origin = server.origin.clone();
    let hub = home.hub();
    let share = switch_on(&hub, &origin);
    let mut conn = server.linked().await;
    let pid = conn.pid("0", &share).await;
    hub.switch_off(&origin, &share);
    until("the program ended", || !alive(pid)).await;
    unlinked(&hub, conn).await;

    home.configure(&second());
    assert_eq!(switch_on(&hub, &origin), share, "the same share to the server");
    let mut conn = server.linked().await;
    assert_eq!(conn.ready().await.server_info["version"], "2");
    assert_eq!(commands(&hub, &origin, &share), (second(), Some(second())));
    assert_eq!(home.saved().servers[&origin].shares[0].program.args[1], second(), "and saved");
    let line = row(&hub, &origin)["line"].as_str().unwrap().to_string();
    assert!(!line.contains("changed"), "{line}");
}

#[tokio::test(flavor = "multi_thread")]
async fn try_again_runs_the_command_as_it_is_now() {
    let home = Home::new();
    let server = Server::new().await;
    let origin = server.origin.clone();
    let hub = home.hub();
    home.configure("exit 1");
    let share = switch_on(&hub, &origin);
    let key = (origin.clone(), share.clone());
    until("it didn't start", || hub.lock().did_not_start.contains_key(&key)).await;

    home.configure(SCRIPT);
    let shown = row(&hub, &origin);
    assert_eq!(shown["actions"], json!(["show_details", "try_again"]));
    click(&hub, &origin, &shown).unwrap();
    until("ready, or off again", || {
        let inner = hub.lock();
        inner.did_not_start.contains_key(&key)
            || inner.runners.get(&key).is_some_and(|r| matches!(r.state(), State::Ready { .. }))
    })
    .await;
    assert!(!hub.lock().did_not_start.contains_key(&key), "the old command ran again");
    assert!(home.saved().servers[&origin].any_on());
    hub.shutdown();
}

#[tokio::test(flavor = "multi_thread")]
async fn turn_back_on_from_the_strip_starts_the_copy_that_was_stopped() {
    let home = Home::new();
    let server = Server::new().await;
    let origin = server.origin.clone();
    let hub = home.hub();
    let share = switch_on(&hub, &origin);
    let mut conn = server.linked().await;
    conn.call("a", &share, "wait", json!({ "gate": "a" })).await;
    until("in use", || !hub.in_use(&origin).is_empty()).await;
    hub.stop(&origin, &share);
    unlinked(&hub, conn).await;

    home.configure(&second());
    hub.resume(&origin);
    let mut conn = server.linked().await;
    assert_eq!(conn.ready().await.server_info["version"], "1");
    assert_eq!(commands(&hub, &origin, &share), (SCRIPT.to_string(), Some(SCRIPT.to_string())));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_command_that_changed_under_the_window_is_not_started() {
    let home = Home::new();
    let server = Server::new().await;
    let origin = server.origin.clone();
    let hub = home.hub();
    let share = switch_on(&hub, &origin);
    hub.switch_off(&origin, &share);

    // the switch of a known share: its id stays the same when its command changes
    let shown = row(&hub, &origin);
    home.configure(&second());
    assert_eq!(click(&hub, &origin, &shown), Err("That command has changed. Look again."));
    assert!(!home.saved().servers[&origin].any_on() && hub.lock().runners.is_empty());
    assert_eq!(commands(&hub, &origin, &share), (SCRIPT.to_string(), None));

    // "Use the new one"
    home.configure(SCRIPT);
    switch_on(&hub, &origin);
    home.configure(&second());
    let shown = row(&hub, &origin)["new_stamp"].as_str().unwrap().to_string();
    home.configure(&format!("{}\n# third", second()));
    assert_eq!(hub.use_new(&origin, &share, &shown), Err("That command has changed. Look again."));
    assert_eq!(commands(&hub, &origin, &share), (SCRIPT.to_string(), Some(SCRIPT.to_string())));
    hub.shutdown();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_switch_that_cannot_be_saved_leaves_the_copy_as_it_was() {
    let home = Home::new();
    let origin = "https://kwant.example.com";
    let hub = home.hub();
    let share = switch_on(&hub, origin);
    hub.switch_off(origin, &share);
    home.configure(&second());
    // a folder where the file goes: nothing can be written there
    let file = store::path(&home.dir.path().join("data"));
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();

    assert!(click(&hub, origin, &row(&hub, origin)).is_err());
    assert_eq!(commands(&hub, origin, &share), (SCRIPT.to_string(), None));
    assert!(!hub.lock().saved.servers[origin].any_on());
    hub.shutdown();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_waiting_when_the_new_command_is_taken_never_runs_on_it() {
    let home = Home::new();
    let server = Server::new().await;
    let origin = server.origin.clone();
    let hub = home.hub();
    let share = switch_on(&hub, &origin);
    let mut conn = server.linked().await;
    // every place this share has is taken, and one more call waits
    let gates = ["a", "b", "c", "d"];
    assert_eq!(gates.len(), proto::MAX_CALLS_PER_SHARE);
    for gate in gates {
        conn.call(gate, &share, "wait", json!({ "gate": gate })).await;
    }
    until("all places are taken", || gates.iter().all(|g| home.gate(&format!("started-{g}")).exists())).await;
    conn.call("late", &share, "wait", json!({ "gate": "late" })).await;
    until("the last call waits", || hub.lock().calls.len() == 5).await;

    home.configure(&second());
    let shown = row(&hub, &origin)["new_stamp"].as_str().unwrap().to_string();
    hub.use_new(&origin, &share, &shown).unwrap();
    let mut answered = std::collections::BTreeMap::new();
    while answered.len() < 5 {
        let (id, result) = conn.answer().await;
        answered.insert(id, result.map_err(|e| e.code));
    }
    for (id, result) in &answered {
        assert_eq!(result.as_ref().err().map(String::as_str), Some(call_error::CANCELLED), "{id}: {answered:?}");
    }
    // the new one serves what comes after
    while conn.ready().await.server_info["version"] != "2" {
        conn.next().await;
    }
    assert!(!home.gate("started-late").exists());
    conn.call("after", &share, "echo", json!({})).await;
    conn.said("after").await;
    hub.shutdown();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_is_refused_once_its_program_is_not_the_one_running() {
    let home = Home::new();
    let server = Server::new().await;
    let origin = server.origin.clone();
    let hub = home.hub();
    let share = switch_on(&hub, &origin);
    let mut conn = server.linked().await;
    conn.pid("0", &share).await;
    // the copy is another one, and the program from before is still there
    hub.lock().saved.server(&origin).share_mut(&share).unwrap().program.args[1] = second();
    conn.call("1", &share, "echo", json!({})).await;
    let (_, result) = conn.answer().await;
    assert_eq!(result.expect_err("it ran on another command").code, call_error::CANCELLED);
    hub.shutdown();
}
