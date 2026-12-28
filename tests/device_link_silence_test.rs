//! mac-link S1a: a Mac that went silent is offline after 45 seconds, and one whose sign-in ended
//! some other way than signing out is let go within a minute. Its own binary, because the test
//! clock is process-wide; one test, so the steps run in order.

#[path = "common/fake_mac.rs"]
mod fake_mac;

use fake_mac::{FakeMac, PATIENCE};
use kwnt::{
    broker::PermissionBroker,
    clock,
    config::Config,
    db::Database,
    device_link::proto::{close, SESSION_CHECK_EVERY, SILENT_AFTER},
    router::LayaRouter,
    server::{create_router, signin, AppState},
    tools::ToolRunner,
};
use std::time::{Duration, Instant};
use tempfile::tempdir;

/// Waits until `connected` Macs are linked.
async fn until_connected(state: &AppState, connected: usize) {
    let start = Instant::now();
    while state.device_links.connected() != connected {
        assert!(start.elapsed() < PATIENCE, "still {} linked", state.device_links.connected());
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn a_silent_mac_goes_offline_and_a_lost_sign_in_ends_the_link() {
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
    let client = signin::Client { browser: "kwant on Mac".into(), ip: "203.0.113.9".into() };
    let cookie = state.api_token.signin.create_session(signin::Via::Device, &client);

    // Silent: the socket is open, but nothing comes (its lid is closed)
    let mut mac = FakeMac::new("Mac");
    mac.share_small("notes");
    let (mut asleep, linked) = mac.link(&base, &cookie).await.unwrap();
    let (id, _) = linked.only();
    assert!(state.device_links.online(&id).await.unwrap());
    clock::set_test_offset(SILENT_AFTER.as_secs() as i64 + 1);
    until_connected(&state, 0).await;
    assert!(!state.device_links.online(&id).await.unwrap());
    let shared = state.db.device_share(&id).await.unwrap().expect("still its server");
    assert!(shared.shared, "offline, not switched off");
    assert_ne!(asleep.closed().await, Some(close::SIGNED_OUT));

    // It wakes up and links again
    let (mut awake, linked) = mac.link(&base, &cookie).await.unwrap();
    assert!(linked.known);
    assert_eq!(linked.only().0, id);
    assert!(state.device_links.online(&id).await.unwrap());

    // Its sign-in ends without anyone signing it out: it ran out
    let session = state.api_token.signin.session_id(&cookie).unwrap();
    assert!(state.api_token.signin.revoke(&session));
    clock::set_test_offset((SILENT_AFTER + SESSION_CHECK_EVERY).as_secs() as i64 + 2);
    assert_eq!(awake.closed().await, Some(close::SIGNED_OUT));
    assert_eq!(state.device_links.connected(), 0);
    // The next look at the list forgets it
    assert!(state.device_links.devices().await.unwrap().is_empty());
    assert!(state.db.list_device_shares().await.unwrap().is_empty());
    clock::set_test_offset(0);
}
