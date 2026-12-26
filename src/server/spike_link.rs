//! S0 spike (mac-link). Throwaway: never merge.
//!
//! One "device" (the Mac app) holds a WebSocket open to this server. `POST /api/spike/call`
//! sends it a request and waits for the answer, as a bot's tool call would.

use axum::{
    extract::ws::{Message, WebSocket, WebSocketUpgrade},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use futures::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot};

const PING_EVERY: Duration = Duration::from_secs(5);
const DEAD_AFTER: Duration = Duration::from_secs(12);

#[derive(Default)]
struct Hub {
    /// The connected device: its generation and the queue of frames for it.
    link: Mutex<Option<(u64, mpsc::UnboundedSender<Value>)>>,
    /// Request id -> (generation it was sent to, who waits).
    pending: Mutex<HashMap<u64, (u64, oneshot::Sender<Value>)>>,
    next: AtomicU64,
    connects: AtomicU64,
    last_drop: Mutex<String>,
}

fn hub() -> &'static Hub {
    static HUB: OnceLock<Hub> = OnceLock::new();
    HUB.get_or_init(Hub::default)
}

pub async fn upgrade(ws: WebSocketUpgrade) -> Response {
    ws.on_upgrade(serve)
}

async fn serve(socket: WebSocket) {
    let hub = hub();
    let generation = hub.connects.fetch_add(1, Ordering::SeqCst) + 1;
    let (tx, mut rx) = mpsc::unbounded_channel::<Value>();
    // the newest connection wins; the old one's loop ends when its queue's sender drops
    *hub.link.lock().unwrap() = Some((generation, tx));
    let (mut sink, mut stream) = socket.split();
    let mut tick = tokio::time::interval(PING_EVERY);
    let mut seen = Instant::now();
    let why: String = loop {
        tokio::select! {
            out = rx.recv() => match out {
                Some(frame) => {
                    if sink.send(Message::Text(frame.to_string())).await.is_err() { break "send failed".into(); }
                }
                None => break "replaced by a newer connection".into(),
            },
            msg = stream.next() => match msg {
                Some(Ok(Message::Text(text))) => {
                    seen = Instant::now();
                    let Ok(v) = serde_json::from_str::<Value>(&text) else { continue };
                    let Some(id) = v["id"].as_u64() else { continue };
                    let waiter = hub.pending.lock().unwrap().remove(&id);
                    if let Some((_, waiter)) = waiter { let _ = waiter.send(v); }
                }
                Some(Ok(Message::Close(_))) | None => break "closed by the device".into(),
                Some(Ok(_)) => seen = Instant::now(),
                Some(Err(e)) => break format!("read error: {e}"),
            },
            _ = tick.tick() => {
                if seen.elapsed() > DEAD_AFTER { break "heartbeat timeout".into(); }
                if sink.send(Message::Ping(Vec::new())).await.is_err() { break "ping failed".into(); }
            }
        }
    };
    {
        let mut link = hub.link.lock().unwrap();
        if link.as_ref().is_some_and(|(g, _)| *g == generation) {
            *link = None;
        }
    }
    // dropping the senders wakes every call that was waiting on this connection
    hub.pending.lock().unwrap().retain(|_, (g, _)| *g != generation);
    *hub.last_drop.lock().unwrap() = format!("#{generation}: {why}");
    println!("spike-link: connection #{generation} dropped: {why}");
}

pub async fn state() -> Response {
    let hub = hub();
    Json(json!({
        "online": hub.link.lock().unwrap().is_some(),
        "connects": hub.connects.load(Ordering::SeqCst),
        "last_drop": hub.last_drop.lock().unwrap().clone(),
    }))
    .into_response()
}

/// Body: `{op, name?, arguments?, timeout_ms?}`.
pub async fn call(Json(mut body): Json<Value>) -> Response {
    let hub = hub();
    let link = hub.link.lock().unwrap().clone();
    let Some((generation, tx)) = link else {
        return (StatusCode::SERVICE_UNAVAILABLE, Json(json!({"error": "offline"}))).into_response();
    };
    let id = hub.next.fetch_add(1, Ordering::SeqCst) + 1;
    let wait = Duration::from_millis(body["timeout_ms"].as_u64().unwrap_or(60_000));
    body["id"] = json!(id);
    let (done, answer) = oneshot::channel();
    hub.pending.lock().unwrap().insert(id, (generation, done));
    if tx.send(body).is_err() {
        hub.pending.lock().unwrap().remove(&id);
        return (StatusCode::BAD_GATEWAY, Json(json!({"error": "link dropped"}))).into_response();
    }
    match tokio::time::timeout(wait, answer).await {
        Ok(Ok(v)) => Json(v).into_response(),
        Ok(Err(_)) => (StatusCode::BAD_GATEWAY, Json(json!({"error": "link dropped"}))).into_response(),
        Err(_) => {
            hub.pending.lock().unwrap().remove(&id);
            (StatusCode::GATEWAY_TIMEOUT, Json(json!({"error": "timeout"}))).into_response()
        }
    }
}
