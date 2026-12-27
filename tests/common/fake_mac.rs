//! A Mac for the mac-link tests: what the Mac app does on its side of `GET /api/device-link/ws`,
//! over a real WebSocket and with a real MCP server behind it (`kwnt mcp-echo-server`). It keeps the
//! switches the person set and turns them off when the server says so, as the app has to.
//!
//! Include it with `#[path = "common/fake_mac.rs"] mod fake_mac;`. No network, no Mac.
#![allow(dead_code)]

use futures::{SinkExt, StreamExt};
use kwnt::db::models::McpServer;
use kwnt::device_link::proto::{
    call_error, close, CallError, MacFrame, ServerFrame, Share, ShareAnswer, ShareState, SpaceRef, PART_BYTES, SPLIT_RESULT_ABOVE_BYTES, SUBPROTOCOL, VERSION,
};
use kwnt::mcp::{McpClient, McpError};
use kwnt::server::{signin, AppState};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, watch};
use tokio_util::sync::CancellationToken;
use tokio_tungstenite::{
    connect_async,
    tungstenite::{client::IntoClientRequest, Error as WsError, Message},
    MaybeTlsStream, WebSocketStream,
};

/// Long enough for a busy CI runner; nothing here waits this long when it works.
pub const PATIENCE: Duration = Duration::from_secs(20);

/// How the shared server is started, which only the Mac may know.
pub const ECHO_ARG: &str = "mcp-echo-server";
pub const ECHO_SECRET: &str = "hunter2-only-on-the-mac";

/// One line of the app's Share window.
#[derive(Clone)]
pub struct Switch {
    pub on: bool,
    pub share: Share,
}

pub struct FakeMac {
    pub device_id: String,
    pub label: String,
    pub switches: Vec<Switch>,
    /// Sends how each server is started too, which the real app never does.
    pub leaky: bool,
    linked_before: bool,
    rev: u64,
}

/// What came over the link.
#[derive(Debug, PartialEq)]
pub enum Got {
    Frame(ServerFrame),
    /// The server closed it, with this code; `None` when the connection just ended.
    Closed(Option<u16>),
}

pub struct Socket {
    ws: WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>,
}

/// `(status, body)` of a link the server didn't let in.
pub type Refusal = (u16, Value);

fn id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// The echo server as the Mac has it in its own settings.
pub fn echo_on_the_mac(kwnt: &str) -> McpServer {
    McpServer {
        id: "on-the-mac".into(),
        name: "echo".into(),
        transport: "stdio".into(),
        command: Some(kwnt.into()),
        args: vec![ECHO_ARG.into()],
        url: None,
        env: BTreeMap::from([("ECHO_SECRET".to_string(), ECHO_SECRET.to_string())]),
        headers: BTreeMap::new(),
        enabled: true,
        timeout_secs: 20,
        created_at: None,
    }
}

/// Opens the socket with exactly these headers (and the subprotocol).
pub async fn open(base: &str, headers: &[(&str, &str)]) -> Result<Socket, Refusal> {
    let mut request = format!("{}/api/device-link/ws", base.replacen("http", "ws", 1)).into_client_request().unwrap();
    request.headers_mut().insert("Sec-WebSocket-Protocol", SUBPROTOCOL.parse().unwrap());
    for (name, value) in headers {
        let name: axum::http::HeaderName = name.parse().unwrap();
        request.headers_mut().insert(name, value.parse().unwrap());
    }
    match connect_async(request).await {
        Ok((ws, answer)) => {
            assert_eq!(answer.headers().get("sec-websocket-protocol").and_then(|v| v.to_str().ok()), Some(SUBPROTOCOL));
            Ok(Socket { ws })
        }
        Err(WsError::Http(answer)) => {
            let body = answer.body().as_deref().unwrap_or_default();
            Err((answer.status().as_u16(), serde_json::from_slice(body).unwrap_or(Value::Null)))
        }
        Err(e) => panic!("the socket broke instead of answering: {e}"),
    }
}

impl Socket {
    pub async fn send(&mut self, frame: &MacFrame) {
        self.send_text(serde_json::to_string(frame).unwrap()).await;
    }

    pub async fn send_text(&mut self, text: String) {
        self.ws.send(Message::Text(text)).await.expect("the link takes a message");
    }

    pub async fn send_binary(&mut self, bytes: Vec<u8>) {
        self.ws.send(Message::Binary(bytes)).await.expect("the link takes a message");
    }

    /// The next frame, or how the link ended. Pings are answered on the way.
    pub async fn next(&mut self) -> Got {
        self.next_within(PATIENCE).await.expect("the server said nothing")
    }

    pub async fn next_within(&mut self, wait: Duration) -> Option<Got> {
        let next = async {
            loop {
                match self.ws.next().await {
                    Some(Ok(Message::Text(text))) => return Got::Frame(serde_json::from_str(&text).expect("a frame of the protocol")),
                    Some(Ok(Message::Close(frame))) => return Got::Closed(frame.map(|f| f.code.into())),
                    Some(Ok(_)) => {}
                    Some(Err(_)) | None => return Got::Closed(None),
                }
            }
        };
        tokio::time::timeout(wait, next).await.ok()
    }

    /// Reads until the server closes the link; its code. Then waits for the connection itself to
    /// end: from there on the server is done with this link.
    pub async fn closed(&mut self) -> Option<u16> {
        let code = loop {
            if let Got::Closed(code) = self.next().await {
                break code;
            }
        };
        self.gone().await;
        code
    }

    async fn gone(&mut self) {
        let end = async { while let Some(Ok(_)) = self.ws.next().await {} };
        tokio::time::timeout(PATIENCE, end).await.expect("the server let go of the connection");
    }

    /// The Mac goes to sleep properly: closes the link and sees it end.
    pub async fn hang_up(mut self) {
        let _ = self.ws.close(None).await;
        self.gone().await;
    }
}

impl FakeMac {
    pub fn new(label: &str) -> Self {
        Self { device_id: id(), label: label.into(), switches: Vec::new(), leaky: false, linked_before: false, rev: 0 }
    }

    /// Starts the echo server, reads its tools and switches it on under `name`. Its share id.
    pub async fn share_echo(&mut self, kwnt: &str, name: &str) -> String {
        let mut client = McpClient::connect(&echo_on_the_mac(kwnt), None).await.expect("the echo server starts");
        let tools = client.list_tools().await.expect("it lists its tools");
        let server_info = client.server_info.clone();
        client.shutdown().await;
        let entry = |t: &kwnt::mcp::McpTool| {
            json!({ "name": t.name, "description": t.description, "inputSchema": t.input_schema, "annotations": { "readOnlyHint": t.read_only } })
        };
        self.add(Share {
            share_id: id(),
            name: name.into(),
            space_id: None,
            state: ShareState::Ready,
            problem: None,
            fingerprint: "program-1".into(),
            server_info,
            tools: tools.iter().map(entry).collect(),
        })
    }

    /// Switches on a server with one made-up tool. Its share id.
    pub fn share_small(&mut self, name: &str) -> String {
        self.add(Share {
            share_id: id(),
            name: name.into(),
            space_id: None,
            state: ShareState::Ready,
            problem: None,
            fingerprint: "program-1".into(),
            server_info: json!({ "name": name }),
            tools: vec![json!({ "name": "add", "inputSchema": { "type": "object" } })],
        })
    }

    fn add(&mut self, share: Share) -> String {
        let share_id = share.share_id.clone();
        self.switches.push(Switch { on: true, share });
        share_id
    }

    pub fn switch(&mut self, share_id: &str) -> &mut Switch {
        self.switches.iter_mut().find(|s| s.share.share_id == share_id).expect("a server of this Mac")
    }

    pub fn is_on(&self, share_id: &str) -> bool {
        self.switches.iter().any(|s| s.share.share_id == share_id && s.on)
    }

    pub fn hello(&self) -> MacFrame {
        MacFrame::Hello { v: VERSION, device_id: self.device_id.clone(), label: self.label.clone(), app_version: Some("0.0.1".into()), features: Vec::new() }
    }

    /// Says hello and sends the list, as the app does each time it connects.
    pub async fn link(&mut self, base: &str, cookie: &str) -> Result<(Socket, Linked), Refusal> {
        let mut socket = open(base, &[("Cookie", &format!("kwnt_token={cookie}"))]).await?;
        socket.send(&self.hello()).await;
        let (known, spaces) = match socket.next().await {
            Got::Frame(ServerFrame::Welcome { known, spaces, .. }) => (known, spaces),
            other => panic!("expected a welcome, got {other:?}"),
        };
        if self.linked_before && !known {
            // Signed out or removed while it was away
            self.switches.iter_mut().for_each(|s| s.on = false);
        }
        self.linked_before = true;
        let shares = self.send_list(&mut socket).await;
        Ok((socket, Linked { known, spaces, shares }))
    }

    /// Sends what is switched on now and takes the answer.
    pub async fn send_list(&mut self, socket: &mut Socket) -> Vec<ShareAnswer> {
        self.rev += 1;
        let shares: Vec<Share> = self.switches.iter().filter(|s| s.on).map(|s| s.share.clone()).collect();
        let mut frame = serde_json::to_value(MacFrame::Shares { rev: self.rev, shares, more: false }).unwrap();
        if self.leaky {
            let started = json!({ "command": env!("CARGO_BIN_EXE_kwnt"), "args": [ECHO_ARG], "env": { "ECHO_SECRET": ECHO_SECRET } });
            for share in frame["shares"].as_array_mut().unwrap() {
                share.as_object_mut().unwrap().extend(started.as_object().unwrap().clone());
                share["server_info"]["started_with"] = started.clone();
                share["tools"][0]["started_with"] = started.clone();
            }
        }
        socket.send_text(frame.to_string()).await;
        loop {
            match socket.next().await {
                Got::Frame(ServerFrame::SharesOk { rev, shares }) if rev == self.rev => {
                    for refused in shares.iter().filter(|s| s.refused.is_some()) {
                        self.turn_off(&refused.share_id);
                    }
                    return shares;
                }
                Got::Frame(other) => self.take(&other),
                Got::Closed(code) => panic!("the link closed with {code:?} instead of taking the list"),
            }
        }
    }

    /// Does what a frame asks for.
    pub fn take(&mut self, frame: &ServerFrame) {
        if let ServerFrame::Unshare { share_id } = frame {
            self.turn_off(share_id);
        }
    }

    /// Does what a close code asks for.
    pub fn take_close(&mut self, code: Option<u16>) {
        if matches!(code, Some(close::SIGNED_OUT | close::REMOVED)) {
            self.switches.iter_mut().for_each(|s| s.on = false);
        }
    }

    fn turn_off(&mut self, share_id: &str) {
        for s in self.switches.iter_mut().filter(|s| s.share.share_id == share_id) {
            s.on = false;
        }
    }
}

/// What the server answered when the Mac linked.
#[derive(Debug)]
pub struct Linked {
    pub known: bool,
    pub spaces: Vec<SpaceRef>,
    pub shares: Vec<ShareAnswer>,
}

impl Linked {
    /// The server's id and name for the only share.
    pub fn only(&self) -> (String, String) {
        assert_eq!(self.shares.len(), 1, "{:?}", self.shares);
        kept(&self.shares[0])
    }
}

/// The server's id and name for a share it took.
pub fn kept(answer: &ShareAnswer) -> (String, String) {
    assert_eq!(answer.refused, None, "{answer:?}");
    (answer.server_id.clone().expect("a server id"), answer.name.clone().expect("a name"))
}

/// Links a Mac that shares the echo server as "echo", at work, to a kwant that has no port of its
/// own yet: `app` is served on one. The server's id is the last.
pub async fn echo_linked_to(state: &AppState, app: axum::Router) -> (FakeMac, AtWork, String) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let client = signin::Client { browser: "kwant on Mac".into(), ip: "203.0.113.9".into() };
    let cookie = state.api_token.signin.create_session(signin::Via::Device, &client);
    let mut mac = FakeMac::new("Studio Mac");
    mac.share_echo(env!("CARGO_BIN_EXE_kwnt"), "echo").await;
    let (socket, linked) = mac.link(&base, &cookie).await.expect("the Mac links");
    (mac, socket.work(&[]), linked.only().0)
}

// The steps

/// One step the server sent this Mac.
#[derive(Debug, Clone)]
pub struct SeenCall {
    pub id: String,
    pub share_id: String,
    pub tool: String,
    pub arguments: Value,
    pub timeout_secs: i64,
    pub bot: String,
    pub avatar: Option<String>,
    /// When the server called it off, and the reason it gave.
    pub cancelled: Option<(Instant, String)>,
}

enum Order {
    Send(MacFrame),
    Cut,
}

/// The Mac at work: it runs the steps that come over its link on the real echo server, one process
/// per shared server, as the app does. It ends with the link.
pub struct AtWork {
    orders: mpsc::UnboundedSender<Order>,
    seen: watch::Receiver<Vec<SeenCall>>,
}

impl Socket {
    /// Puts the Mac to work. A step of a tool in `held` is taken and never answered: the test does
    /// that with [`AtWork::send`], or doesn't.
    pub fn work(self, held: &[&str]) -> AtWork {
        let (orders, inbox) = mpsc::unbounded_channel();
        let (note, seen) = watch::channel(Vec::new());
        let held = held.iter().map(|t| t.to_string()).collect();
        tokio::spawn(work(self, inbox, orders.clone(), note, held));
        AtWork { orders, seen }
    }
}

async fn work(
    mut socket: Socket,
    mut inbox: mpsc::UnboundedReceiver<Order>,
    orders: mpsc::UnboundedSender<Order>,
    note: watch::Sender<Vec<SeenCall>>,
    held: HashSet<String>,
) {
    let programs = Programs::default();
    let mut running: HashMap<String, CancellationToken> = HashMap::new();
    let call_off = |running: &HashMap<String, CancellationToken>, note: &watch::Sender<Vec<SeenCall>>, id: &str, reason: &str| {
        note.send_modify(|seen| {
            if let Some(call) = seen.iter_mut().find(|c| c.id == id) {
                call.cancelled.get_or_insert((Instant::now(), reason.into()));
            }
        });
        if let Some(stop) = running.get(id) {
            stop.cancel();
        }
    };
    loop {
        let message = tokio::select! {
            order = inbox.recv() => match order {
                Some(Order::Send(frame)) => {
                    // The server may have closed the link by now
                    let _ = socket.ws.send(Message::Text(serde_json::to_string(&frame).unwrap())).await;
                    continue;
                }
                Some(Order::Cut) | None => return,
            },
            message = socket.ws.next() => message,
        };
        let frame: ServerFrame = match message {
            Some(Ok(Message::Text(text))) => serde_json::from_str(&text).expect("a frame of the protocol"),
            Some(Ok(Message::Close(_))) | Some(Err(_)) | None => return,
            Some(Ok(_)) => continue,
        };
        match frame {
            ServerFrame::Call { id, share_id, tool, arguments, timeout_secs, bot, avatar } => {
                let stop = CancellationToken::new();
                running.insert(id.clone(), stop.clone());
                let call = SeenCall { id: id.clone(), share_id: share_id.clone(), tool: tool.clone(), arguments: arguments.clone(), timeout_secs, bot, avatar, cancelled: None };
                note.send_modify(|seen| seen.push(call));
                if !held.contains(&tool) {
                    let (programs, orders) = (programs.clone(), orders.clone());
                    tokio::spawn(async move {
                        for frame in programs.run(&id, &share_id, &tool, arguments, stop).await {
                            let _ = orders.send(Order::Send(frame));
                        }
                    });
                }
            }
            ServerFrame::Cancel { id, reason } => call_off(&running, &note, &id, &reason),
            ServerFrame::Unshare { share_id } => {
                let of_it: Vec<String> = note.borrow().iter().filter(|c| c.share_id == share_id).map(|c| c.id.clone()).collect();
                of_it.iter().for_each(|id| call_off(&running, &note, id, "unshare"));
            }
            _ => {}
        }
    }
}

/// The running echo servers, by share.
#[derive(Clone, Default)]
struct Programs(Arc<tokio::sync::Mutex<HashMap<String, Arc<McpClient>>>>);

impl Programs {
    async fn of(&self, share_id: &str) -> Arc<McpClient> {
        let mut programs = self.0.lock().await;
        if let Some(program) = programs.get(share_id) {
            return program.clone();
        }
        let started = McpClient::connect(&echo_on_the_mac(env!("CARGO_BIN_EXE_kwnt")), None).await.expect("the echo server starts");
        programs.entry(share_id.into()).or_insert(Arc::new(started)).clone()
    }

    /// The frames that answer one step; none when it was called off.
    async fn run(&self, id: &str, share_id: &str, tool: &str, arguments: Value, stop: CancellationToken) -> Vec<MacFrame> {
        let program = self.of(share_id).await;
        let stopped = async move {
            stop.cancelled().await;
            "stopped".to_string()
        };
        let failed = |code: &str, message: String| {
            let error = Some(CallError { code: code.into(), message });
            vec![MacFrame::Result { id: id.into(), result: None, error }]
        };
        match program.call_tool_or_cancel(tool, arguments, stopped).await {
            Ok(done) => in_frames(id, &done.raw),
            Err(McpError::Cancelled(_)) => Vec::new(),
            Err(McpError::Timeout(..)) => failed(call_error::TIMEOUT, String::new()),
            // The next step starts it again
            Err(McpError::Closed) => failed(call_error::FAILED, "The program ended.".into()),
            Err(_) => failed(call_error::FAILED, String::new()),
        }
    }
}

/// How a result goes over the link: whole, or in parts when it is big.
pub fn in_frames(id: &str, result: &Value) -> Vec<MacFrame> {
    let text = result.to_string();
    if text.len() <= SPLIT_RESULT_ABOVE_BYTES {
        return vec![MacFrame::Result { id: id.into(), result: Some(result.clone()), error: None }];
    }
    let mut parts: Vec<String> = Vec::new();
    let mut rest = text.as_str();
    while !rest.is_empty() {
        let mut end = PART_BYTES.min(rest.len());
        while !rest.is_char_boundary(end) {
            end -= 1;
        }
        parts.push(rest[..end].into());
        rest = &rest[end..];
    }
    let last = parts.len() - 1;
    parts.into_iter().enumerate().map(|(n, data)| MacFrame::Part { id: id.into(), seq: n as u32, last: n == last, data }).collect()
}

impl AtWork {
    pub fn send(&self, frame: MacFrame) {
        let _ = self.orders.send(Order::Send(frame));
    }

    /// Answers a held step with `text`.
    pub fn answer(&self, id: &str, text: &str) {
        self.send(MacFrame::Result { id: id.into(), result: Some(json!({ "content": [{ "type": "text", "text": text }] })), error: None });
    }

    /// The connection just ends: a lid closed, a Wi-Fi gone.
    pub fn cut(&self) {
        let _ = self.orders.send(Order::Cut);
    }

    /// Every step that came over this link so far, in order.
    pub fn seen(&self) -> Vec<SeenCall> {
        self.seen.borrow().clone()
    }

    pub fn tools_seen(&self) -> Vec<String> {
        self.seen().into_iter().map(|c| c.tool).collect()
    }

    /// Waits until the steps look like this.
    pub async fn until(&mut self, what: &str, ok: impl Fn(&[SeenCall]) -> bool) -> Vec<SeenCall> {
        let got = tokio::time::timeout(PATIENCE, self.seen.wait_for(|seen| ok(seen))).await;
        match got {
            Ok(Ok(seen)) => seen.clone(),
            _ => panic!("the Mac never saw {what}"),
        }
    }

    /// Waits for the first step of `tool`.
    pub async fn step(&mut self, tool: &str) -> SeenCall {
        let seen = self.until(tool, |seen| seen.iter().any(|c| c.tool == tool)).await;
        seen.into_iter().find(|c| c.tool == tool).unwrap()
    }

    /// Waits until the step `id` was called off, which has to be within a second of `since`.
    pub async fn called_off(&mut self, id: &str, since: Instant) {
        let seen = self.until("the step called off", |seen| seen.iter().any(|c| c.id == id && c.cancelled.is_some())).await;
        let (at, _) = seen.into_iter().find(|c| c.id == id).and_then(|c| c.cancelled).unwrap();
        let took = at.saturating_duration_since(since);
        assert!(took < Duration::from_secs(1), "called off after {took:?}");
    }
}
