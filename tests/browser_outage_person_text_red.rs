//! Red proof for browser-outage-self-heals (design-check-1853.md D1): the person-facing
//! status/screenshot/restart endpoints must show the calm `BROWSER_UNREACHABLE_VIEW` text when
//! the browser is unreachable, never the bot-facing wording ("retry this step... or end your
//! turn") - that text flipped into the pane's red banner between stream retries. `main` already
//! has `BROWSER_UNREACHABLE_VIEW` (wired only into the live-view stream, with older wording), so
//! this compiles against `main` but fails at runtime: `main`'s status/screenshot routes send
//! `unavailable_reason()`'s VM-mode text instead, not this constant. The fix (branch
//! kit-browser-outage-self-heals) sends `BROWSER_UNREACHABLE_VIEW` from both routes, making these
//! assertions pass. This test is never meant to merge.
use kwnt::{broker::PermissionBroker, config::Config, db::Database, router::LayaRouter, sandbox::service::BROWSER_UNREACHABLE_VIEW, server::{create_router, AppState}, tools::ToolRunner};
use serde_json::Value;
use tokio::net::TcpListener;

/// A kwnt server whose VM browser is at `endpoint`, and the id of its first team.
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

/// A loopback port that refuses every connection for as long as the socket lives: bound, never
/// listening, so the browser is reported unreachable at once, not merely busy.
fn refusing_port() -> tokio::net::TcpSocket {
    let socket = tokio::net::TcpSocket::new_v4().unwrap();
    socket.set_reuseaddr(false).unwrap();
    socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    socket
}

#[tokio::test]
async fn the_screenshot_and_status_endpoints_show_the_calm_text_not_the_bots() {
    let refusing = refusing_port();
    let closed = refusing.local_addr().unwrap().port();
    let tmp = tempfile::tempdir().unwrap();
    let (_state, id, port, app_task) = server(format!("http://127.0.0.1:{closed}"), &tmp).await;

    let (status, body) = api_get(port, &format!("/api/sandbox/{id}/screenshot")).await;
    assert_eq!(status, 503);
    assert_eq!(body["error"].as_str().unwrap(), BROWSER_UNREACHABLE_VIEW, "{body}");

    let (status, body) = api_get(port, &format!("/api/sandbox/{id}/status")).await;
    assert_eq!(status, 200);
    assert_eq!(body["is_running"], false);
    assert_eq!(body["error"].as_str().unwrap(), BROWSER_UNREACHABLE_VIEW, "{body}");

    app_task.abort();
    drop(refusing);
}
