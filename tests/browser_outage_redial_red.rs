//! Red proof for browser-outage-self-heals (item 3): today, `restart_sandbox` gives up as soon as
//! cleaning up the old session fails, instead of re-dialing a fresh connection - the one thing
//! pressing Restart is for. The fix (branch kit-browser-outage-self-heals) tolerates that cleanup
//! failure and re-dials regardless. This test is never meant to merge.
use axum::{extract::{Path, State, WebSocketUpgrade, ws::Message}, routing::get, Json, Router};
use futures::StreamExt;
use kwnt::{broker::PermissionBroker, config::Config, db::Database, router::LayaRouter, server::{create_router, AppState}, tools::ToolRunner};
use serde_json::{json, Value};
use std::sync::{atomic::{AtomicUsize, Ordering}, Arc};
use tokio::{net::TcpListener, sync::Mutex};

/// A DevTools endpoint that fails one forced command (the connection stays up; only that one
/// command gets an error reply, the way a real "no such context" refusal does).
#[derive(Clone, Default)]
struct Mock {
    port: u16,
    targets: Arc<Mutex<Vec<Value>>>,
    contexts: Arc<AtomicUsize>,
    fail_once: Arc<std::sync::Mutex<Option<String>>>,
}

impl Mock {
    fn fail_once(&self, method: &str) { *self.fail_once.lock().unwrap() = Some(method.to_string()); }
}

async fn cdp(State(mock): State<Mock>, Path(_id): Path<String>, ws: WebSocketUpgrade) -> axum::response::Response {
    ws.on_upgrade(move |mut socket| async move {
        while let Some(Ok(Message::Text(text))) = socket.next().await {
            let cmd: Value = serde_json::from_str(&text).unwrap();
            let forced = {
                let mut guard = mock.fail_once.lock().unwrap();
                if guard.as_deref() == cmd["method"].as_str() { *guard = None; true } else { false }
            };
            if forced {
                let reply = json!({"id": cmd["id"], "error": {"code": -1, "message": "forced test failure"}});
                if socket.send(Message::Text(reply.to_string())).await.is_err() { break; }
                continue;
            }
            let result = match cmd["method"].as_str().unwrap() {
                "Target.createBrowserContext" => json!({"browserContextId": format!("context-{}", mock.contexts.fetch_add(1, Ordering::SeqCst))}),
                "Target.createTarget" => {
                    let id = format!("page-{}", mock.contexts.load(Ordering::SeqCst));
                    mock.targets.lock().await.push(json!({"targetId": id, "type": "page", "browserContextId": cmd["params"]["browserContextId"]}));
                    json!({"targetId": id})
                }
                "Target.getTargets" => json!({"targetInfos": mock.targets.lock().await.clone()}),
                "Target.closeTarget" => {
                    let id = cmd["params"]["targetId"].as_str().unwrap_or_default().to_string();
                    mock.targets.lock().await.retain(|t| t["targetId"] != id);
                    json!({"success": true})
                }
                "Target.disposeBrowserContext" => {
                    let context = cmd["params"]["browserContextId"].as_str().unwrap_or_default().to_string();
                    mock.targets.lock().await.retain(|t| t["browserContextId"] != context);
                    json!({})
                }
                "Browser.getVersion" => json!({"product": "HeadlessChrome/156"}),
                "Runtime.evaluate" => json!({"result": {"value": {"url": "https://example.com/", "title": "Example"}}}),
                "Page.captureScreenshot" => json!({"data": "aGVsbG8="}),
                _ => json!({}),
            };
            if socket.send(Message::Text(json!({"id": cmd["id"], "result": result}).to_string())).await.is_err() { break; }
        }
    })
}

async fn mock() -> (Mock, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mock = Mock { port: listener.local_addr().unwrap().port(), ..Mock::default() };
    let app = Router::new()
        .route("/json/version", get(|State(_m): State<Mock>| async move {
            Json(json!({"webSocketDebuggerUrl": "ws://browser:9223/devtools/browser/root"}))
        }))
        .route("/json/list", get(|State(m): State<Mock>| async move {
            Json(m.targets.lock().await.iter().map(|t| json!({"type": "page", "id": t["targetId"],
                "webSocketDebuggerUrl": format!("ws://browser:9223/devtools/page/{}", t["targetId"].as_str().unwrap())})).collect::<Vec<_>>())
        }))
        .route("/devtools/browser/:id", get(cdp))
        .route("/devtools/page/:id", get(cdp))
        .with_state(mock.clone());
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap(); });
    (mock, task)
}

async fn server(endpoint: String, tmp: &tempfile::TempDir) -> (AppState, String, u16, tokio::task::JoinHandle<()>) {
    let config = Config { data_dir: tmp.path().into(), browser_cdp_url: Some(endpoint), ..Config::default() };
    let db = Database::init(tmp.path()).await.unwrap();
    let id = db.list_kwants(&kwnt::db::spaces::SpaceId::default_space()).await.unwrap()[0].id.clone();
    let state = AppState::new(config.clone(), db, ToolRunner::new(tmp.path().join("workspace")), PermissionBroker::new(), LayaRouter::new(config.laya_url));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let app = create_router(state.clone());
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap(); });
    (state, id, port, task)
}

async fn api_get(port: u16, path: &str) -> (reqwest::StatusCode, Value) {
    let response = reqwest::get(format!("http://127.0.0.1:{port}{path}")).await.unwrap();
    let status = response.status();
    (status, response.json().await.unwrap_or(Value::Null))
}

#[tokio::test]
async fn restart_redials_even_when_the_old_session_cannot_be_cleaned_up() {
    let (mock, cdp_task) = mock().await;
    let tmp = tempfile::tempdir().unwrap();
    let (_state, id, port, app_task) = server(format!("http://127.0.0.1:{}", mock.port), &tmp).await;

    // the team's page is open, so restarting has an old session to clean up
    let (status, _) = api_get(port, &format!("/api/sandbox/{id}/screenshot")).await;
    assert_eq!(status, 200);

    // the sidecar refuses to dispose the old context (a stale target, a protocol hiccup)
    mock.fail_once("Target.disposeBrowserContext");
    let response = reqwest::Client::new()
        .post(format!("http://127.0.0.1:{port}/api/sandbox/{id}/restart"))
        .send().await.unwrap();
    assert_eq!(response.status(), 200, "a cleanup failure must not stop the restart from re-dialing");

    app_task.abort();
    cdp_task.abort();
}
