//! A popup a job page opened and never closed (an abandoned sign-in, a `target=_blank` link)
//! must not outlive the page itself: Chrome never closes it on its own, and once the page's
//! controller is gone nothing else can find it again (#753). Skipped when no Chrome is installed.

#[path = "support/skip.rs"]
mod skip;

#[path = "support/chrome_guard.rs"]
mod chrome_guard;
use chrome_guard::ChromeGuard;
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{spaces::SpaceId, Database},
    router::LayaRouter,
    sandbox::{computer, BrowserController},
    server::{
        browser_pages::{self, job_page_key},
        routes::get_or_create_browser_controller,
        AppState,
    },
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::time::Duration;
use tempfile::{tempdir, TempDir};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// A page with a button that opens a popup it never closes, as an abandoned sign-in or a
/// `target=_blank` link would.
const OPENER: &str = "<!doctype html><html><head><title>opener</title></head><body style=margin:0>\
<button onclick=\"window.open('/popup','signin','width=480,height=600')\" style='position:fixed;inset:0'>Continue with Google</button></body></html>";
const POPUP: &str = "<!doctype html><title>popup</title>";

async fn serve() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let page = match req.split_whitespace().nth(1).unwrap_or("/") {
                    "/opener" => OPENER,
                    "/popup" => POPUP,
                    _ => "<!doctype html><title>plain</title>",
                };
                let reply = format!("HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{page}", page.len());
                let _ = stream.write_all(reply.as_bytes()).await;
            });
        }
    });
    format!("http://127.0.0.1:{port}")
}

async fn start_chrome(profile: &std::path::Path) -> Option<(String, ChromeGuard)> {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return None;
    }
    let (endpoint, _) = computer::ensure_local_chrome(profile, true).await.expect("Chrome starts");
    Some((endpoint, ChromeGuard(profile.to_path_buf())))
}

async fn container_state(tmp: &TempDir, endpoint: String) -> AppState {
    std::env::set_var("KWNT_COMPUTER_MODE", "vm");
    let db = Database::init(tmp.path()).await.unwrap();
    let config = Config { data_dir: tmp.path().to_path_buf(), browser_cdp_url: Some(endpoint), ..Config::default() };
    AppState::new(config.clone(), db, ToolRunner::new(tmp.path().join("workspace")), PermissionBroker::new(), LayaRouter::new(config.laya_url))
}

async fn click(ctrl: &BrowserController) {
    for kind in ["mousePressed", "mouseReleased"] {
        ctrl.send_cdp_command(
            "Input.dispatchMouseEvent",
            json!({"type": kind, "x": 40, "y": 40, "button": "left", "buttons": if kind == "mousePressed" { 1 } else { 0 }, "clickCount": 1}),
        )
        .await
        .unwrap();
    }
}

/// The page's title, once it is `want` (or after 5 s).
async fn title_becomes(ctrl: &BrowserController, want: &str) -> String {
    let mut title = String::new();
    for _ in 0..50 {
        let v = ctrl.send_cdp_command("Runtime.evaluate", json!({"expression": "document.title", "returnByValue": true})).await.unwrap();
        title = v["result"]["value"].as_str().unwrap_or_default().to_string();
        if title == want {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    title
}

async fn page_target_count(endpoint: &str) -> usize {
    let targets: Value = reqwest::get(format!("{endpoint}/json/list")).await.unwrap().json().await.unwrap();
    targets.as_array().unwrap().iter().filter(|t| t["type"] == "page").count()
}

/// Reads [`page_target_count`] every 50 ms until it is at most `want`, up to 10 s; returns the
/// last count. A leaked popup never goes away on its own, so it's still over `want` at the deadline.
async fn page_targets_settle_at(endpoint: &str, want: usize) -> usize {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let n = page_target_count(endpoint).await;
        if n <= want || tokio::time::Instant::now() >= deadline {
            return n;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn closing_a_page_closes_the_popup_it_left_open() {
    let tmp = tempdir().unwrap();
    let Some((endpoint, _chrome)) = start_chrome(&tmp.path().join("chrome")).await else { return };
    let state = container_state(&tmp, endpoint.clone()).await;
    let team = state.db.list_kwants(&SpaceId::default_space()).await.unwrap()[0].id.clone();
    let key = job_page_key(&team, "k", "c0").unwrap();
    let base = serve().await;

    // the team's own page first, as every job page implicitly needs it: counted once, outside
    // the before/after numbers below
    get_or_create_browser_controller(&state, &team).await.expect("the team page opens");
    let before = page_target_count(&endpoint).await;

    let ctrl = get_or_create_browser_controller(&state, &key).await.expect("a job page opens");
    ctrl.navigate(&format!("{base}/opener")).await.unwrap();
    assert_eq!(title_becomes(&ctrl, "opener").await, "opener");
    click(&ctrl).await;
    assert_eq!(title_becomes(&ctrl, "popup").await, "popup", "the popup opened and loaded");

    let with_popup = page_target_count(&endpoint).await;
    assert_eq!(with_popup, before + 2, "the job page and the popup it opened: {with_popup} vs {before}");

    // The job page closes (an idle sweep, the budget evicting it) with its popup still open and
    // never answered: nobody but `BrowserService::close_page` closes it (#753)
    browser_pages::close_page(&state, &key).await;

    let after = page_targets_settle_at(&endpoint, before).await;
    assert_eq!(after, before, "the popup the page left open closed with it, not leaked");
}

#[tokio::test]
async fn closing_a_page_closes_its_popup_after_the_connection_was_dropped_first() {
    let tmp = tempdir().unwrap();
    let Some((endpoint, _chrome)) = start_chrome(&tmp.path().join("chrome")).await else { return };
    let state = container_state(&tmp, endpoint.clone()).await;
    let team = state.db.list_kwants(&SpaceId::default_space()).await.unwrap()[0].id.clone();
    let key = job_page_key(&team, "k", "c1").unwrap();
    let base = serve().await;

    get_or_create_browser_controller(&state, &team).await.expect("the team page opens");
    let before = page_target_count(&endpoint).await;

    let ctrl = get_or_create_browser_controller(&state, &key).await.expect("a job page opens");
    ctrl.navigate(&format!("{base}/opener")).await.unwrap();
    assert_eq!(title_becomes(&ctrl, "opener").await, "opener");
    click(&ctrl).await;
    assert_eq!(title_becomes(&ctrl, "popup").await, "popup", "the popup opened and loaded");

    let with_popup = page_target_count(&endpoint).await;
    assert_eq!(with_popup, before + 2, "the job page and the popup it opened: {with_popup} vs {before}");

    // What `close_idle_connections` does to a page idle past `CONN_IDLE_CLOSE`, well before
    // `sweep_idle` gets to it 20 minutes later: drops its cached controller, the only other
    // place that tracked the popup. The popup must still close with the page on this path, not
    // just when `close_page` runs straight after opening it (the previous test).
    assert!(state.browser_service.drop_connection(&key).await, "the job page had a cached controller to drop");

    browser_pages::close_page(&state, &key).await;

    let after = page_targets_settle_at(&endpoint, before).await;
    assert_eq!(after, before, "the popup closed with its page even though the page's connection was dropped first");
}
