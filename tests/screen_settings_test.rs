//! screen-control S3a: the pinned screen helper is downloaded only when it matches its sha256,
//! screen control is off until the person turns it on (for kwant and for each bot), only on a Mac
//! off the VM computer, and no bot can reach any of it. Everything here talks to a local fake of
//! the release download; nothing is downloaded from the internet and no helper runs.
mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use common::*;
use kwnt::screen::helper::{Helper, HelperError, HelperState};
use kwnt::screen::{self, Screen};
use kwnt::server::{continuity::SelfScope, mcp_runtime};
use serde_json::json;
use sha2::{Digest, Sha256};

const P: &str = "cua-driver-rs-0.73.7-darwin-universal";
/// A helper that can't answer as an MCP server, so a check finds nothing (and runs nothing real).
const FAKE_BIN: &[u8] = b"#!/bin/sh\nexit 3\n";

/// A tarball shaped like the release: the three files kwant takes, and things it must leave.
fn release() -> Vec<u8> {
    release_with(FAKE_BIN)
}

fn release_with(bin: &[u8]) -> Vec<u8> {
    let mut b = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast()));
    for (name, data) in [
        ("cua-driver", bin),
        ("LICENSE", &b"MIT License\n\nCopyright (c) 2026 Cua AI, Inc.\n"[..]),
        ("THIRD_PARTY_NOTICES.md", &b"# Third-party notices\n"[..]),
        ("install.sh", &b"#!/bin/sh\necho never run\n"[..]),
        ("CuaDriver.app/Contents/MacOS/cua-driver", &b"app"[..]),
    ] {
        let mut h = tar::Header::new_gnu();
        h.set_path(format!("{P}/{name}")).unwrap();
        h.set_size(data.len() as u64);
        h.set_mode(0o755);
        h.set_cksum();
        b.append(&h, data).unwrap();
    }
    b.into_inner().unwrap().finish().unwrap()
}

fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

#[derive(Clone)]
struct Fake {
    body: Arc<Mutex<Result<Vec<u8>, u16>>>,
    hits: Arc<AtomicUsize>,
    elsewhere_hits: Arc<AtomicUsize>,
    base: String,
}

async fn asset(State(f): State<Fake>) -> Response {
    f.hits.fetch_add(1, Ordering::SeqCst);
    match f.body.lock().unwrap().clone() {
        Ok(b) => b.into_response(),
        Err(code) => StatusCode::from_u16(code).unwrap().into_response(),
    }
}

async fn moved(State(f): State<Fake>) -> Response {
    // Same server, other origin (and not GitHub): must not be followed
    let to = format!("{}/elsewhere/x.tar.gz", f.base.replace("127.0.0.1", "localhost"));
    Response::builder().status(StatusCode::FOUND).header("location", to).body(axum::body::Body::empty()).unwrap()
}

async fn elsewhere(State(f): State<Fake>) -> Response {
    f.elsewhere_hits.fetch_add(1, Ordering::SeqCst);
    release().into_response()
}

async fn fake(body: Result<Vec<u8>, u16>) -> Fake {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let f = Fake { body: Arc::new(Mutex::new(body)), hits: Arc::default(), elsewhere_hits: Arc::default(), base };
    let app = Router::new()
        .route("/release.tar.gz", get(asset))
        .route("/moved.tar.gz", get(moved))
        .route("/elsewhere/x.tar.gz", get(elsewhere))
        .with_state(f.clone());
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    f
}

fn helper(root: &std::path::Path, f: &Fake, path: &str, sha256: &str) -> Helper {
    Helper::new(root.to_path_buf(), format!("{}{path}", f.base), sha256, None)
}

#[tokio::test]
async fn a_matching_download_installs_only_the_helper_and_its_licences() {
    let tmp = tempfile::tempdir().unwrap();
    let body = release();
    let f = fake(Ok(body.clone())).await;
    let h = helper(tmp.path(), &f, "/release.tar.gz", &sha(&body));
    assert_eq!(h.view().state, HelperState::None);
    let bin = h.ensure().await.unwrap();
    assert_eq!(bin, h.install_dir().join("cua-driver"));
    assert_eq!(std::fs::read(&bin).unwrap(), FAKE_BIN);
    let mut names: Vec<String> = std::fs::read_dir(h.install_dir()).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    assert_eq!(names, vec!["LICENSE", "THIRD_PARTY_NOTICES.md", "cua-driver"]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&bin).unwrap().permissions().mode() & 0o777, 0o755);
    }
    // nothing else left in the folder: no tarball, no staging
    let left: Vec<String> = std::fs::read_dir(tmp.path()).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(left, vec![format!("cua-driver-{}", screen::CUA_DRIVER_VERSION)]);
    let v = h.view();
    assert_eq!((v.state, v.error), (HelperState::Ready, None));
    // a second ask doesn't download again
    h.ensure().await.unwrap();
    assert_eq!(f.hits.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_download_that_doesnt_match_the_pin_installs_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let f = fake(Ok(release())).await;
    // the real pin: the fake release isn't Cua's tarball
    let h = helper(tmp.path(), &f, "/release.tar.gz", screen::CUA_DRIVER_SHA256);
    assert_eq!(h.ensure().await, Err(HelperError::Checksum));
    assert!(!h.install_dir().exists());
    assert_eq!(h.path(), None);
    assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0, "no tarball or staging left behind");
    let v = h.view();
    assert_eq!((v.state, v.error), (HelperState::Failed, Some(HelperError::Checksum)));
    assert_eq!(serde_json::to_value(&v).unwrap()["error"], "checksum");
}

#[tokio::test]
async fn an_unreachable_or_failing_download_is_a_network_failure() {
    let tmp = tempfile::tempdir().unwrap();
    let f = fake(Err(503)).await;
    let h = helper(tmp.path(), &f, "/release.tar.gz", screen::CUA_DRIVER_SHA256);
    assert_eq!(h.ensure().await, Err(HelperError::Network));
    assert_eq!(serde_json::to_value(h.view()).unwrap()["error"], "network");
    let nowhere = Helper::new(tmp.path().join("b"), "http://127.0.0.1:9/x.tar.gz".into(), screen::CUA_DRIVER_SHA256, None);
    assert_eq!(nowhere.ensure().await, Err(HelperError::Network));
    assert!(!tmp.path().join("b").join(format!("cua-driver-{}", screen::CUA_DRIVER_VERSION)).exists());
}

#[tokio::test]
async fn a_screen_folder_that_cant_be_made_or_written_is_a_disk_failure() {
    let tmp = tempfile::tempdir().unwrap();
    let body = release();
    let f = fake(Ok(body.clone())).await;
    let failed_on_disk = |h: Helper| async move {
        assert_eq!(h.ensure().await, Err(HelperError::Disk));
        let v = h.view();
        assert_eq!((v.state, v.error), (HelperState::Failed, Some(HelperError::Disk)));
        assert_eq!(serde_json::to_value(&v).unwrap()["error"], "disk");
        assert_eq!(h.path(), None);
    };
    // can't be made: a file is in its place
    let file = tmp.path().join("file");
    std::fs::write(&file, b"x").unwrap();
    failed_on_disk(helper(&file, &f, "/release.tar.gz", &sha(&body))).await;
    assert_eq!(f.hits.load(Ordering::SeqCst), 0, "nothing is fetched with nowhere to put it");
    // the download can't be written: a folder is in its place (holds for root too, unlike a mode)
    let blocked = tmp.path().join("blocked");
    std::fs::create_dir_all(blocked.join(format!(".download.{}.tar.gz", std::process::id()))).unwrap();
    failed_on_disk(helper(&blocked, &f, "/release.tar.gz", &sha(&body))).await;
    // it can't be put in place: a file is where its folder goes
    let taken = tmp.path().join("taken");
    let h = helper(&taken, &f, "/release.tar.gz", &sha(&body));
    std::fs::create_dir_all(&taken).unwrap();
    std::fs::write(h.install_dir(), b"x").unwrap();
    failed_on_disk(h).await;
}

#[tokio::test]
async fn a_redirect_off_the_download_and_off_github_isnt_followed() {
    let tmp = tempfile::tempdir().unwrap();
    let body = release();
    let f = fake(Ok(body.clone())).await;
    let h = helper(tmp.path(), &f, "/moved.tar.gz", &sha(&body));
    assert_eq!(h.ensure().await, Err(HelperError::Network));
    assert_eq!(f.elsewhere_hits.load(Ordering::SeqCst), 0);
    assert_eq!(h.path(), None);
}

#[tokio::test]
async fn a_download_larger_than_the_release_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let body = release();
    let f = fake(Ok(body.clone())).await;
    let h = helper(tmp.path(), &f, "/release.tar.gz", &sha(&body)).max_bytes(body.len() as u64 - 1);
    assert_eq!(h.ensure().await, Err(HelperError::Checksum));
    assert_eq!(h.path(), None);
}

/// kwnt with its screen helper pointed at `f`.
async fn env_with(f: &Fake, sha256: String) -> Env {
    let base = f.base.clone();
    setup_with(move |state| {
        let root = state.config.data_dir.join("screen");
        state.screen = Arc::new(Screen::new(Helper::new(root, format!("{base}/release.tar.gz"), &sha256, None)));
    })
    .await
}

#[tokio::test]
async fn off_until_the_person_turns_it_on_and_only_on_a_mac() {
    let body = release();
    let f = fake(Ok(body.clone())).await;
    let env = env_with(&f, sha(&body)).await;
    let here = screen::availability(std::env::consts::OS, false);

    let (s, v) = call(&env.app, "GET", "/api/screen", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["enabled"], false);
    assert_eq!(v["available"], here.available);
    assert_eq!(v["reason"], json!(here.reason));
    assert_eq!(v["os"], json!(here.os));
    assert_eq!(v["helper"], json!({"state": "none", "got_mb": 0.0, "total_mb": null, "error": null}));
    assert_eq!(v["permissions"], json!({"accessibility": "missing", "screen_recording": "missing"}));
    assert_eq!(v["bots_on"], json!([]));
    assert_eq!(v["sessions"], json!([]));

    // nothing but {enabled: bool}
    for bad in [json!({}), json!({"enabled": "yes"}), json!({"enabled": true, "bots": ["x"]})] {
        let (s, v) = call(&env.app, "POST", "/api/screen", Some(bad.clone())).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{bad}: {v}");
    }

    let (s, v) = call(&env.app, "POST", "/api/screen", Some(json!({"enabled": true}))).await;
    if here.available {
        assert_eq!(s, StatusCode::OK, "{v}");
        assert_eq!(v["enabled"], true);
        wait_for("the helper download", || async { env.state.screen.helper.view().state == HelperState::Ready }).await;
        assert_eq!(f.hits.load(Ordering::SeqCst), 1);
    } else {
        assert_eq!(s, StatusCode::CONFLICT, "{v}");
        assert_eq!(v["reason"], "not_mac");
        assert_eq!(v["error"], "Screen control works only on a Mac.");
        let (_, v) = call(&env.app, "GET", "/api/screen", None).await;
        assert_eq!(v["enabled"], false, "a refused switch stays off");
        assert_eq!(f.hits.load(Ordering::SeqCst), 0, "nothing downloaded where it can't run");
        assert_eq!(env.state.db.get_setting(screen::SETTING_KEY).await.unwrap(), None);
    }

    let (s, v) = call(&env.app, "POST", "/api/screen", Some(json!({"enabled": false}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["enabled"], false);

    // only the two panes, and only on a Mac
    for bad in [json!({}), json!({"pane": "full_disk"}), json!({"pane": "accessibility; open -a Terminal"})] {
        let (s, _) = call(&env.app, "POST", "/api/screen/open-settings", Some(bad)).await;
        assert_eq!(s, StatusCode::BAD_REQUEST);
    }
    if !here.available {
        let (s, _) = call(&env.app, "POST", "/api/screen/open-settings", Some(json!({"pane": "accessibility"}))).await;
        assert_eq!(s, StatusCode::CONFLICT);
        let (s, v) = call(&env.app, "POST", "/api/screen/check", None).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        assert_eq!(v["permissions"], json!({"accessibility": "missing", "screen_recording": "missing"}));
    }
}

/// On a Mac (as if: `on_os`), with a helper that starts, says nothing useful and stops: looking
/// asks it once, however many look; only "Check again" starts it again; a new download is asked once.
#[cfg(unix)]
#[tokio::test]
async fn looking_starts_a_helper_that_never_answers_only_once() {
    let tmp = tempfile::tempdir().unwrap();
    let log = tmp.path().join("starts");
    let starts = || std::fs::read_to_string(&log).map(|s| s.lines().count()).unwrap_or(0);
    let body = release_with(format!("#!/bin/sh\necho \"$*\" >> '{}'\nsleep 1\nexit 3\n", log.display()).as_bytes());
    let f = fake(Ok(body.clone())).await;
    let (url, sha256) = (format!("{}/release.tar.gz", f.base), sha(&body));
    let env = setup_with(move |state| {
        let root = state.config.data_dir.join("screen");
        state.screen = Arc::new(Screen::new(Helper::new(root, url, &sha256, None)).on_os("macos"));
    })
    .await;
    env.state.db.set_setting(kwnt::sandbox::computer::SETTING_KEY, "local").await.unwrap();

    // no helper yet: nothing to ask, and that doesn't count as asking
    let (s, v) = call(&env.app, "GET", "/api/screen", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["available"], true);
    assert_eq!(starts(), 0);

    env.state.screen.helper.ensure().await.unwrap();
    let look = || call(&env.app, "GET", "/api/screen", None);
    let ((a, _), (b, _)) = tokio::join!(look(), look());
    assert_eq!((a, b), (StatusCode::OK, StatusCode::OK));
    let (_, v) = look().await;
    assert_eq!(v["permissions"], json!({"accessibility": "missing", "screen_recording": "missing"}));
    assert_eq!(starts(), 1, "two looks at once and a third start the helper once");
    assert_eq!(std::fs::read_to_string(&log).unwrap().trim(), "mcp --direct");

    let (s, v) = call(&env.app, "POST", "/api/screen/check", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(starts(), 2, "Check again asks again, once");
    let again = || call(&env.app, "POST", "/api/screen/check", None);
    let _ = tokio::join!(again(), again());
    assert_eq!(starts(), 3, "two Check agains at once share one answer");

    // downloaded again: the new helper is asked once, by the first look
    std::fs::remove_dir_all(env.state.screen.helper.install_dir()).unwrap();
    env.state.screen.helper.ensure().await.unwrap();
    look().await;
    look().await;
    assert_eq!(starts(), 4);
}

#[tokio::test]
async fn each_bot_is_off_until_the_person_turns_it_on_and_goes_with_its_bot() {
    let f = fake(Err(404)).await;
    let env = env_with(&f, screen::CUA_DRIVER_SHA256.into()).await;
    let uri = |id: &str| format!("/api/kwants/{id}/screen");

    let (s, v) = call(&env.app, "GET", &uri(&env.a), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v, json!({"agent_id": env.a, "screen_enabled": false}));

    let (s, v) = call(&env.app, "PUT", &uri(&env.a), Some(json!({"enabled": true}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["screen_enabled"], true);
    let (_, v) = call(&env.app, "GET", &uri(&env.b), None).await;
    assert_eq!(v["screen_enabled"], false, "turning one bot on leaves the others off");
    let (_, v) = call(&env.app, "GET", "/api/screen", None).await;
    assert_eq!(v["bots_on"], json!([env.a]));
    assert_eq!(v["enabled"], false, "a bot's switch doesn't turn screen control on");

    for bad in [json!({}), json!({"enabled": 1}), json!({"enabled": true, "kwant_id": "other"})] {
        let (s, _) = call(&env.app, "PUT", &uri(&env.b), Some(bad)).await;
        assert_eq!(s, StatusCode::BAD_REQUEST);
    }
    let (s, _) = call(&env.app, "PUT", &uri("nobody"), Some(json!({"enabled": true}))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = call(&env.app, "GET", &uri("nobody"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // An export carries no screen switch
    let space = env.state.db.get_kwant(&env.a).await.unwrap().unwrap().space_id;
    for u in [format!("/api/kwants/{}/export?space={space}", env.a), format!("/api/export?space={space}")] {
        let (s, v) = call(&env.app, "GET", &u, None).await;
        assert_eq!(s, StatusCode::OK, "{u}: {v}");
        let text = v.to_string();
        assert!(!text.contains("screen_bots") && !text.contains("screen_enabled") && !text.contains(screen::SETTING_KEY), "{u}: {text}");
    }

    // off again
    let (_, v) = call(&env.app, "PUT", &uri(&env.a), Some(json!({"enabled": false}))).await;
    assert_eq!(v["screen_enabled"], false);
    let (_, v) = call(&env.app, "GET", "/api/screen", None).await;
    assert_eq!(v["bots_on"], json!([]));

    // a deleted bot takes its switch with it
    call(&env.app, "PUT", &uri(&env.b), Some(json!({"enabled": true}))).await;
    let (s, v) = call(&env.app, "DELETE", &format!("/api/kwants/{}", env.b), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(!env.state.db.screen_bot_on(&env.b).await.unwrap());
    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", env.state.config.data_dir.join("kwnt.db").display())).await.unwrap();
    let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM screen_bots").fetch_one(&pool).await.unwrap();
    pool.close().await;
    assert_eq!(n, 0, "the bot's row went with it");
}

#[tokio::test]
async fn no_bot_can_reach_screen_control() {
    let f = fake(Err(404)).await;
    let env = env_with(&f, screen::CUA_DRIVER_SHA256.into()).await;
    let bot = env.state.db.get_kwant(&env.a).await.unwrap().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let scope = SelfScope { kwant_id: bot.id.clone(), kwant_name: bot.name.clone(), ..Default::default() };
    let (_, token) = mcp_runtime::prepare_turn_with_self(&env.state, &bot, None, Some(folder.path().to_path_buf()), Some(scope)).await.unwrap();
    let own = format!("/api/kwants/{}/screen", env.a);
    let routes = [
        ("GET", "/api/screen", None),
        ("POST", "/api/screen", Some(json!({"enabled": true}))),
        ("POST", "/api/screen/check", None),
        ("POST", "/api/screen/open-settings", Some(json!({"pane": "accessibility"}))),
        ("POST", "/api/screen/stop", Some(json!({"agent_id": env.b}))),
        ("GET", own.as_str(), None),
        ("PUT", own.as_str(), Some(json!({"enabled": true}))),
    ];
    for bearer in [token.as_str(), "not-the-api-token"] {
        let auth = format!("Bearer {bearer}");
        for (method, uri, body) in &routes {
            let (s, v) = call_with(&env.app, method, uri, body.clone(), &[("authorization", &auth)]).await;
            assert_eq!(s, StatusCode::FORBIDDEN, "{method} {uri}: {v}");
        }
    }
    for (method, uri, _) in &routes {
        assert_eq!(call_remote(&env.app, method, uri).await, StatusCode::UNAUTHORIZED, "{method} {uri}");
    }
    assert_eq!(env.state.db.get_setting(screen::SETTING_KEY).await.unwrap(), None);
    assert!(!env.state.db.screen_bot_on(&env.a).await.unwrap());
    assert_eq!(f.hits.load(Ordering::SeqCst), 0);
}
