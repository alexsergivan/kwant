//! kwant Cloud O2: `GET /api/ready` is 200 only when this kwant really works: the database takes
//! a write, the scheduler finished a pass recently, the version is the one a rollout expects
//! (`KWNT_EXPECT_VERSION`, when set) and the password vault opens with its key. Otherwise it is
//! 503 and names each failed check. `/api/health` stays as it was: always 200, `"status": "ok"`.

use axum::{
    body::Body,
    http::{Request, StatusCode},
    Router,
};
use chrono::Utc;
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::Database,
    router::LayaRouter,
    server::{
        auth::{ApiToken, Require},
        create_router, AppState,
    },
    tools::ToolRunner,
};
use serde_json::Value;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;
use tower::ServiceExt;

/// `KWNT_EXPECT_VERSION` is process-wide: every test here holds this while it reads or sets it.
/// An async mutex, so holding it across `.await` is fine and a failed test can't poison it.
static ENV: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn env_lock() -> tokio::sync::MutexGuard<'static, ()> {
    let g = ENV.lock().await;
    std::env::remove_var("KWNT_EXPECT_VERSION");
    g
}

async fn state_in(dir: &Path) -> AppState {
    let db = Database::init(dir).await.unwrap();
    let config = Config { data_dir: dir.to_path_buf(), browser_cdp_url: Some("http://127.0.0.1:9".into()), ..Config::default() };
    let tools = ToolRunner::new(dir.join("workspace"));
    let router = LayaRouter::new(config.laya_url.clone());
    AppState::new(config, db, tools, PermissionBroker::new(), router)
}

async fn setup() -> (TempDir, AppState, Router) {
    let tmp = tempfile::tempdir().unwrap();
    let state = state_in(tmp.path()).await;
    let app = create_router(state.clone());
    (tmp, state, app)
}

fn now_ms() -> i64 {
    Utc::now().timestamp_millis()
}

/// The scheduler started a minute ago and just finished a pass.
fn fresh(state: &AppState) {
    let now = now_ms();
    state.scheduler_heartbeat.set_for_tests(now - 60_000, now - 1_000, now - 500);
}

async fn get(app: &Router, uri: &str) -> (StatusCode, Value, axum::http::HeaderMap) {
    let req = Request::builder().uri(uri).body(Body::empty()).unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, json, headers)
}

fn failed(body: &Value) -> Vec<String> {
    body["failed"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default()
}

/// The red proof: a scheduler that stopped finishing passes makes `/api/ready` 503 naming
/// `scheduler`, while `/api/health` still says ok.
#[tokio::test]
async fn a_stale_scheduler_is_503_naming_scheduler_while_health_says_ok() {
    let _env = env_lock().await;
    let (_tmp, state, app) = setup().await;
    // Started 10 minutes ago, last finished a pass 5 minutes ago: well past the limit
    let now = now_ms();
    state.scheduler_heartbeat.set_for_tests(now - 600_000, now - 290_000, now - 300_000);

    let (status, body, headers) = get(&app, "/api/ready").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(body["ready"], false, "{body}");
    assert_eq!(failed(&body), vec!["scheduler"], "{body}");
    assert_eq!(body["checks"]["scheduler"]["ok"], false, "{body}");
    let reason = body["checks"]["scheduler"]["reason"].as_str().unwrap_or_default();
    assert!(reason.contains("scheduler"), "a plain reason: {body}");
    for other in ["db", "version", "vault"] {
        assert_eq!(body["checks"][other]["ok"], true, "{other}: {body}");
    }
    assert_eq!(body["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(headers.get("cache-control").and_then(|v| v.to_str().ok()), Some("no-store"));

    // Today's health check can't tell: it stays 200 and "ok"
    let (status, health, _) = get(&app, "/api/health").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(health["status"], "ok");
    assert_eq!(health["scheduler"]["stale"], true);
}

#[tokio::test]
async fn healthy_is_200_with_every_check_ok() {
    let _env = env_lock().await;
    let (_tmp, state, app) = setup().await;
    fresh(&state);
    let (status, body, _) = get(&app, "/api/ready").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["ready"], true);
    assert_eq!(body["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(failed(&body), Vec::<String>::new());
    for check in ["db", "scheduler", "version", "vault"] {
        assert_eq!(body["checks"][check]["ok"], true, "{check}: {body}");
        assert!(body["checks"][check].get("reason").is_none_or(Value::is_null), "{check}: {body}");
    }
    // No expected version set: the check passes and says so
    assert!(body["checks"]["version"]["expected"].is_null(), "{body}");

    // The scheduler going stale flips it at once (only the database and vault reads are reused)
    let now = now_ms();
    state.scheduler_heartbeat.set_for_tests(now - 600_000, now - 300_000, now - 300_000);
    let (status, body, _) = get(&app, "/api/ready").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(failed(&body), vec!["scheduler"]);
}

#[tokio::test]
async fn a_wrong_expected_version_is_503_naming_version() {
    let _env = env_lock().await;
    let (_tmp, state, app) = setup().await;
    fresh(&state);

    std::env::set_var("KWNT_EXPECT_VERSION", "0.0.0-not-this-one");
    let (status, body, _) = get(&app, "/api/ready").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(failed(&body), vec!["version"], "{body}");
    assert_eq!(body["checks"]["version"]["ok"], false);
    assert_eq!(body["checks"]["version"]["expected"], "0.0.0-not-this-one");
    let reason = body["checks"]["version"]["reason"].as_str().unwrap_or_default();
    assert!(reason.contains(env!("CARGO_PKG_VERSION")) && reason.contains("0.0.0-not-this-one"), "{body}");
    assert_eq!(body["version"], env!("CARGO_PKG_VERSION"));

    // The right one (spaces around it don't matter) is ready
    std::env::set_var("KWNT_EXPECT_VERSION", format!(" {} ", env!("CARGO_PKG_VERSION")));
    let (status, body, _) = get(&app, "/api/ready").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["checks"]["version"]["expected"], env!("CARGO_PKG_VERSION"));

    // Empty counts as not set
    std::env::set_var("KWNT_EXPECT_VERSION", "");
    let (status, body, _) = get(&app, "/api/ready").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body["checks"]["version"]["expected"].is_null(), "{body}");
    std::env::remove_var("KWNT_EXPECT_VERSION");
}

#[tokio::test]
async fn a_scheduler_that_is_not_running_or_has_not_finished_its_first_pass_is_not_ready() {
    let _env = env_lock().await;
    let (_tmp, state, app) = setup().await;
    // Never started (AppState without `serve`)
    let (status, body, _) = get(&app, "/api/ready").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(failed(&body), vec!["scheduler"], "{body}");
    // Started a second ago, no pass finished yet: not ready, though /api/health doesn't call it stale
    let now = now_ms();
    state.scheduler_heartbeat.set_for_tests(now - 1_000, now - 900, 0);
    let (status, body, _) = get(&app, "/api/ready").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(failed(&body), vec!["scheduler"], "{body}");
    let (_, health, _) = get(&app, "/api/health").await;
    assert_eq!(health["scheduler"]["stale"], false);
}

#[tokio::test]
async fn a_database_that_refuses_writes_is_503_naming_db() {
    let _env = env_lock().await;
    let (tmp, state, app) = setup().await;
    fresh(&state);
    // Another connection makes every heartbeat write fail, as a full disk or a read-only file would
    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", tmp.path().join("kwnt.db").display())).await.unwrap();
    for t in ["INSERT", "UPDATE"] {
        sqlx::query(&format!(
            "CREATE TRIGGER ready_refuse_{t} BEFORE {t} ON ready_heartbeat BEGIN SELECT RAISE(ABORT, 'secret-detail-xyz'); END"
        ))
        .execute(&pool)
        .await
        .unwrap();
    }
    let (status, body, _) = get(&app, "/api/ready").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(failed(&body), vec!["db"], "{body}");
    assert!(!body.to_string().contains("secret-detail-xyz"), "the database's own error stays in the log: {body}");
}

#[tokio::test]
async fn ready_writes_one_heartbeat_row_and_reuses_it_for_a_second() {
    let _env = env_lock().await;
    let (tmp, state, app) = setup().await;
    fresh(&state);
    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", tmp.path().join("kwnt.db").display())).await.unwrap();
    let rows = || async { sqlx::query_as::<_, (i64, String)>("SELECT id, at FROM ready_heartbeat").fetch_all(&pool).await.unwrap() };

    assert_eq!(get(&app, "/api/ready").await.0, StatusCode::OK);
    let first = rows().await;
    assert_eq!(first.len(), 1, "{first:?}");
    assert_eq!(first[0].0, 1);
    // Asked again at once: no second write
    for _ in 0..5 {
        assert_eq!(get(&app, "/api/ready").await.0, StatusCode::OK);
    }
    assert_eq!(rows().await, first);
    // After the cache window, one fresh write on the same row
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    assert_eq!(get(&app, "/api/ready").await.0, StatusCode::OK);
    let later = rows().await;
    assert_eq!(later.len(), 1);
    assert!(later[0].1 > first[0].1, "{first:?} then {later:?}");
}

/// Callers that hang up while another write holds the database leave one write waiting, not one
/// each: otherwise about ten of them hold every pooled connection and all of kwant's reads stall.
#[tokio::test]
async fn callers_that_give_up_do_not_use_up_the_database_connections() {
    let _env = env_lock().await;
    let (tmp, state, app) = setup().await;
    fresh(&state);
    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", tmp.path().join("kwnt.db").display())).await.unwrap();
    let mut writer = pool.acquire().await.unwrap();
    sqlx::query("BEGIN IMMEDIATE").execute(&mut *writer).await.unwrap();

    // Twice as many as the pool has connections; each is dropped mid-request, as on a hang-up
    for _ in 0..20 {
        let gave_up = tokio::time::timeout(Duration::from_millis(50), get(&app, "/api/ready")).await;
        assert!(gave_up.is_err(), "the write lock is held, so no call can have an answer yet");
    }
    let read = tokio::time::timeout(Duration::from_secs(2), state.db.get_setting("timezone")).await;
    assert!(read.is_ok(), "a plain read waited for the abandoned /api/ready calls");
    read.unwrap().unwrap();

    // Once the other write ends, it answers again (a write that ran out of time is reused for 1 s)
    sqlx::query("COMMIT").execute(&mut *writer).await.unwrap();
    let mut last = get(&app, "/api/ready").await;
    for _ in 0..20 {
        if last.0 == StatusCode::OK {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
        last = get(&app, "/api/ready").await;
    }
    assert_eq!(last.0, StatusCode::OK, "{}", last.1);
}

#[tokio::test]
async fn an_unreadable_vault_key_is_503_naming_vault() {
    let _env = env_lock().await;
    let tmp = tempfile::tempdir().unwrap();
    // A key of the wrong size: the vault refuses to open (and never replaces it)
    std::fs::write(tmp.path().join("kwnt-vault.key"), b"SECRET-KEY-BYTES-short").unwrap();
    let state = state_in(tmp.path()).await;
    let app = create_router(state.clone());
    fresh(&state);
    let (status, body, _) = get(&app, "/api/ready").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(failed(&body), vec!["vault"], "{body}");
    assert!(!body.to_string().contains("SECRET-KEY"), "{body}");
}

#[tokio::test]
async fn a_saved_password_file_the_key_cannot_open_is_503_naming_vault() {
    let _env = env_lock().await;
    let tmp = tempfile::tempdir().unwrap();
    // A good key, and a saved password file sealed with another one (a restore that mixed copies)
    let other = tempfile::tempdir().unwrap();
    {
        let s = state_in(other.path()).await;
        use kwnt::sandbox::credentials::CredentialStore;
        s.credentials.save("00000000-0000-4000-8000-000000000001", "https://example.com", "alice", "DUMMY-PW").await.unwrap();
    }
    let state = state_in(tmp.path()).await;
    let vault = tmp.path().join("kwnt-vault");
    std::fs::create_dir_all(&vault).unwrap();
    std::fs::copy(
        other.path().join("kwnt-vault/00000000-0000-4000-8000-000000000001.bin"),
        vault.join("00000000-0000-4000-8000-000000000001.bin"),
    )
    .unwrap();
    let app = create_router(state.clone());
    fresh(&state);
    let (status, body, _) = get(&app, "/api/ready").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(failed(&body), vec!["vault"], "{body}");
    assert!(!body.to_string().contains("DUMMY-PW") && !body.to_string().contains("alice"), "{body}");

    // With its own saved passwords it opens
    let tmp2 = tempfile::tempdir().unwrap();
    let state2 = state_in(tmp2.path()).await;
    {
        use kwnt::sandbox::credentials::CredentialStore;
        state2.credentials.save("00000000-0000-4000-8000-000000000002", "https://example.com", "bob", "DUMMY-PW").await.unwrap();
    }
    fresh(&state2);
    let (status, body, _) = get(&create_router(state2.clone()), "/api/ready").await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

/// Same exposure as `/api/health`: no token needed, even where every other route asks for one.
#[tokio::test]
async fn ready_needs_no_token() {
    let _env = env_lock().await;
    let (_tmp, mut state, _) = setup().await;
    state.api_token = Arc::new(ApiToken::for_tests("tok-ready-test", Require::Always, 8799));
    let app = create_router(state.clone());
    fresh(&state);
    let (status, body, _) = get(&app, "/api/ready").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // The control: a normal route does need it
    let (status, _, _) = get(&app, "/api/kwants").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
