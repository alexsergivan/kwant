//! #browser-outage-self-heals item 5: a VM sidecar's Chromium restart must not sign a bot back
//! out of a site like RSS.com whose sign-in lives in a session cookie (no `expires`). The jar
//! exists exactly so a container restart doesn't end the browser's sessions; a session cookie
//! being dropped on save, or restored with a fabricated `expires` from CDP's `-1` sentinel, both
//! defeat that.
use axum::{extract::{Path, State, WebSocketUpgrade, ws::Message}, routing::get, Json, Router};
use futures::StreamExt;
use kwnt::sandbox::BrowserController;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use tokio::net::TcpListener;

#[derive(Clone, Default)]
struct Mock {
    port: u16,
    cookies: Arc<Mutex<Vec<Value>>>,
    set_calls: Arc<Mutex<Vec<Value>>>,
}

async fn cdp(State(mock): State<Mock>, Path(_id): Path<String>, ws: WebSocketUpgrade) -> axum::response::Response {
    ws.on_upgrade(move |mut socket| async move {
        while let Some(Ok(Message::Text(text))) = socket.next().await {
            let cmd: Value = serde_json::from_str(&text).unwrap();
            let result = match cmd["method"].as_str().unwrap_or_default() {
                "Network.getAllCookies" => json!({"cookies": mock.cookies.lock().unwrap().clone()}),
                "Network.setCookies" => {
                    mock.set_calls.lock().unwrap().push(cmd["params"]["cookies"].clone());
                    json!({})
                }
                _ => json!({}),
            };
            if socket.send(Message::Text(json!({"id": cmd["id"], "result": result}).to_string())).await.is_err() { break; }
        }
    })
}

/// A browser-level DevTools endpoint with a canned `Network.getAllCookies` answer, the way the
/// VM sidecar's Chromium (pre-restart) would answer for the team's browser context.
async fn mock(cookies: Vec<Value>) -> (Mock, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mock = Mock { port: listener.local_addr().unwrap().port(), cookies: Arc::new(Mutex::new(cookies)), ..Mock::default() };
    let app = Router::new()
        .route("/json/version", get(|| async { Json(json!({"webSocketDebuggerUrl": "ws://browser:9223/devtools/browser/root"})) }))
        .route("/devtools/browser/:id", get(cdp))
        .with_state(mock.clone());
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap(); });
    (mock, task)
}

#[tokio::test]
async fn a_session_cookie_survives_a_simulated_sidecar_restart() {
    // a session cookie: CDP reports no real expiry as `expires: -1`, `session: true`
    let session_cookie = json!({
        "name": "rss_session", "value": "token", "domain": "rss.com", "path": "/",
        "secure": true, "httpOnly": true, "sameSite": "Lax", "session": true, "expires": -1.0,
    });
    let (before_restart, _task) = mock(vec![session_cookie]).await;
    let tmp = tempfile::tempdir().unwrap();
    let jar = tmp.path().join("munich-unlocked.json");

    // before the restart: kwant saves the team's cookies to the jar, as it does on idle/close
    let ctrl = BrowserController::at_endpoint(&format!("http://127.0.0.1:{}", before_restart.port), None, true);
    ctrl.set_cookie_jar(Some(jar.clone()));
    ctrl.persist_cookies().await;

    let saved: Value = serde_json::from_slice(&std::fs::read(&jar).unwrap()).unwrap();
    let saved = saved.as_array().unwrap();
    assert!(saved.iter().any(|c| c["name"] == "rss_session"),
        "a session cookie (RSS.com's sign-in) must still be in the saved jar: {saved:?}");

    // the sidecar restarts: a fresh Chromium, a fresh connection, the old one is gone
    drop(before_restart);
    let (after_restart, _task2) = mock(vec![]).await;
    let ctrl = BrowserController::at_endpoint(&format!("http://127.0.0.1:{}", after_restart.port), None, true);
    ctrl.set_cookie_jar(Some(jar));
    let restored = ctrl.restore_cookies().await;

    assert_eq!(restored, 1, "the saved session cookie must be sent back over Network.setCookies");
    let calls = after_restart.set_calls.lock().unwrap();
    let sent = calls.last().expect("Network.setCookies must have been called").as_array().unwrap();
    let cookie = sent.iter().find(|c| c["name"] == "rss_session").expect("rss_session must be among the restored cookies");
    assert!(cookie.get("expires").is_none(),
        "a session cookie must come back as a session cookie, not with CDP's -1 sentinel turned into a fabricated expiry: {cookie}");
}
