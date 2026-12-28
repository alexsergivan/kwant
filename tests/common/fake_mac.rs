//! A Mac for the mac-link tests: what the Mac app does on its side of `GET /api/device-link/ws`,
//! over a real WebSocket and with a real MCP server behind it (`kwnt mcp-echo-server`). It keeps the
//! switches the person set and turns them off when the server says so, as the app has to.
//!
//! Include it with `#[path = "common/fake_mac.rs"] mod fake_mac;`. No network, no Mac.
#![allow(dead_code)]

use futures::{SinkExt, StreamExt};
use kwnt::db::models::McpServer;
use kwnt::device_link::proto::{close, MacFrame, ServerFrame, Share, ShareAnswer, ShareState, SpaceRef, SUBPROTOCOL, VERSION};
use kwnt::mcp::McpClient;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::Duration;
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
