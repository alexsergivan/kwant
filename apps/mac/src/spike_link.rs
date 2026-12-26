//! S0 spike (mac-link). Throwaway: never merge.
//!
//! `kwant --spike-device-link '<json>'`: keep a WebSocket open to a kwant server and answer its
//! `tools/list` / `tools/call` requests with a stdio MCP server run on this computer.
//!
//! JSON: `{url, cookie, command, args?, env?, cwd?, skip_path_fix?}`.

use futures_util::{SinkExt, StreamExt};
use kwnt::db::models::McpServer;
use kwnt::mcp::client::McpClient;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};
use tokio::sync::{mpsc, Mutex};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::{header::COOKIE, HeaderValue};
use tokio_tungstenite::tungstenite::Message;

const DEAD_AFTER: Duration = Duration::from_secs(12);
/// A one-second tick that took this long means the process was stopped (sleep, suspend).
const WOKE_GAP: Duration = Duration::from_secs(5);

type Slot = Arc<Mutex<Option<Arc<McpClient>>>>;

fn log(line: &str) {
    let ms = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    println!("spike-link {ms}: {line}");
}

pub fn run(config: &str) -> i32 {
    let cfg: Value = match serde_json::from_str(config) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("spike-link: bad config: {e}");
            return 2;
        }
    };
    let rt = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("spike-link: no runtime: {e}");
            return 1;
        }
    };
    rt.block_on(link(cfg))
}

fn server_from(cfg: &Value) -> McpServer {
    McpServer {
        id: "spike".into(),
        name: "fake".into(),
        transport: "stdio".into(),
        command: cfg["command"].as_str().map(str::to_string),
        args: serde_json::from_value(cfg["args"].clone()).unwrap_or_default(),
        url: None,
        env: serde_json::from_value(cfg["env"].clone()).unwrap_or_default(),
        headers: Default::default(),
        enabled: true,
        timeout_secs: 30,
        created_at: None,
    }
}

async fn link(cfg: Value) -> i32 {
    let url = cfg["url"].as_str().unwrap_or("").to_string();
    let cookie = cfg["cookie"].as_str().unwrap_or("").to_string();
    log(&format!("start, pid {}, PATH={}", std::process::id(), std::env::var("PATH").unwrap_or_default()));
    let slot: Slot = Arc::default();
    let mut backoff = 1u64;
    loop {
        let request = url.as_str().into_client_request().and_then(|mut r| {
            let mut value = HeaderValue::from_str(&cookie)?;
            value.set_sensitive(true);
            r.headers_mut().insert(COOKIE, value);
            Ok(r)
        });
        let request = match request {
            Ok(r) => r,
            Err(e) => {
                log(&format!("bad url or cookie: {e}"));
                return 2;
            }
        };
        match tokio::time::timeout(Duration::from_secs(10), tokio_tungstenite::connect_async(request)).await {
            Ok(Ok((ws, _))) => {
                log("connected");
                backoff = 1;
                let why = session(ws, &cfg, &slot).await;
                log(&format!("dropped: {why}"));
            }
            Ok(Err(e)) => log(&format!("connect failed: {e}")),
            Err(_) => log("connect timed out"),
        }
        tokio::time::sleep(Duration::from_secs(backoff)).await;
        backoff = (backoff * 2).min(8);
    }
}

async fn session<S>(ws: tokio_tungstenite::WebSocketStream<S>, cfg: &Value, slot: &Slot) -> String
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let (mut sink, mut stream) = ws.split();
    let (tx, mut rx) = mpsc::unbounded_channel::<Value>();
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    let mut seen = Instant::now();
    let mut wall = SystemTime::now();
    loop {
        tokio::select! {
            Some(frame) = rx.recv() => {
                if let Err(e) = sink.send(Message::Text(frame.to_string())).await { return format!("send failed: {e}"); }
            }
            msg = stream.next() => match msg {
                Some(Ok(Message::Text(text))) => {
                    seen = Instant::now();
                    let Ok(request) = serde_json::from_str::<Value>(&text) else { continue };
                    let (tx, cfg, slot) = (tx.clone(), cfg.clone(), slot.clone());
                    // its own task: a slow tool call must not stop the heartbeat
                    tokio::spawn(async move {
                        let id = request["id"].clone();
                        let quit = request["op"] == "quit";
                        let reply = match handle(&request, &cfg, &slot).await {
                            Ok(ok) => json!({"id": id, "ok": ok}),
                            Err(e) => json!({"id": id, "error": e}),
                        };
                        let _ = tx.send(reply);
                        if quit {
                            tokio::time::sleep(Duration::from_millis(500)).await;
                            log("quit");
                            std::process::exit(0);
                        }
                    });
                }
                Some(Ok(Message::Close(_))) | None => return "closed by the server".into(),
                Some(Ok(_)) => seen = Instant::now(),
                Some(Err(e)) => return format!("read error: {e}"),
            },
            _ = tick.tick() => {
                let gap = wall.elapsed().unwrap_or_default();
                wall = SystemTime::now();
                if gap > WOKE_GAP { return format!("woke after a gap of {} ms", gap.as_millis()); }
                if seen.elapsed() > DEAD_AFTER { return "heartbeat timeout".into(); }
            }
        }
    }
}

async fn client(cfg: &Value, slot: &Slot) -> Result<Arc<McpClient>, String> {
    let mut held = slot.lock().await;
    if let Some(c) = held.as_ref() {
        return Ok(c.clone());
    }
    let cwd = cfg["cwd"].as_str().map(std::path::PathBuf::from);
    let started = Instant::now();
    let c = McpClient::connect(&server_from(cfg), cwd.as_deref()).await.map_err(|e| e.to_string())?;
    log(&format!("MCP server started in {} ms", started.elapsed().as_millis()));
    let c = Arc::new(c);
    *held = Some(c.clone());
    Ok(c)
}

/// Stops the MCP server the way kwnt does at a turn's end.
async fn stop(slot: &Slot) {
    let held = slot.lock().await.take();
    if let Some(mut c) = held.and_then(Arc::into_inner) {
        c.shutdown().await;
    }
}

async fn handle(request: &Value, cfg: &Value, slot: &Slot) -> Result<Value, String> {
    match request["op"].as_str().unwrap_or("") {
        "tools/list" => {
            let tools = client(cfg, slot).await?.list_tools().await.map_err(|e| e.to_string())?;
            serde_json::to_value(tools).map_err(|e| e.to_string())
        }
        "tools/call" => {
            let c = client(cfg, slot).await?;
            let name = request["name"].as_str().unwrap_or("");
            match c.call_tool(name, request["arguments"].clone()).await {
                Ok(r) => Ok(r.raw),
                Err(e) => Err(format!("{e} | stderr: {}", c.stderr_tail().trim())),
            }
        }
        "reset" | "quit" => {
            stop(slot).await;
            Ok(json!(true))
        }
        other => Err(format!("unknown op '{other}'")),
    }
}
