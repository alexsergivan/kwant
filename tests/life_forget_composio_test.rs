//! "Forget my Life data" and Composio (kwant Life onboarding spec §8.3): the sign-ins Life made at
//! Composio go with the data, each once and with Life's key; an app whose sign-in couldn't be
//! removed is named in `forgot.composio_left` and never keeps the data. What stops Forget (a locked
//! vault, a send on its way) stops it before Composio is asked. The bots' accounts are in
//! `life_bots_grant_test.rs`. A fake Composio API (`tests/life_fake`) answers; nothing here reaches
//! the network beyond 127.0.0.1, and no row carries personal data.

mod common;
mod life_fake;

use axum::{http::StatusCode, Router};
use chrono::Utc;
use common::call;
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{life_sources::LifeSourceRow, Database},
    life::composio as lc,
    mcp::composio::ComposioApi,
    router::LayaRouter,
    sandbox::credentials::CredentialStore,
    server::{create_router, AppState},
    tools::ToolRunner,
};
use life_fake::{hits, Seen, Shared};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tempfile::{tempdir, TempDir};

const LIFE_KEY: &str = "ak_LifeOwnProjectKey0123456789";
const ENV_VAR: &str = "KWNT_LIFE_COMPOSIO_KEY";
const INSTALL: &str = "0a1b2c3d";
const HOME: &str = "spc_default";

struct Kwant {
    app: Router,
    state: AppState,
    fake: Shared,
    _tmp: TempDir,
}

async fn kwant_with(url: &str, fake: Shared, cloud_key: Option<&str>, change: impl FnOnce(&mut AppState)) -> Kwant {
    common::no_network_scans();
    let tmp = tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    let mut config = Config { data_dir: tmp.path().to_path_buf(), browser_cdp_url: Some("http://127.0.0.1:9".into()), ..Config::default() };
    if let Some(key) = cloud_key {
        std::env::set_var(ENV_VAR, key);
        config.take_cloud_env();
        config.hosted = true;
    }
    let mut state =
        AppState::new(config.clone(), db, ToolRunner::new(tmp.path().join("workspace")), PermissionBroker::new(), LayaRouter::new(config.laya_url.clone()));
    state.composio_api = Arc::new(ComposioApi::new(url));
    state.db.set_setting(lc::INSTALL_SETTING, INSTALL).await.unwrap();
    change(&mut state);
    Kwant { app: create_router(state.clone()), state, fake, _tmp: tmp }
}

async fn save_life_key(k: &Kwant) {
    let store: &dyn CredentialStore = k.state.credentials.as_ref();
    store.save(kwnt::life::VAULT_OWNER, lc::KEY_ORIGIN, lc::KEY_NAME, LIFE_KEY).await.unwrap();
}

/// Whether Life's Composio key is still in the vault.
async fn life_key_kept(k: &Kwant) -> bool {
    let store: &dyn CredentialStore = k.state.credentials.as_ref();
    store.list(kwnt::life::VAULT_OWNER).await.unwrap().iter().any(|m| m.username == lc::KEY_NAME)
}

/// A kwant with the fake Composio and Life's key saved.
async fn kwant() -> Kwant {
    let (url, fake) = life_fake::start().await;
    let k = kwant_with(&url, fake, None, |_| {}).await;
    save_life_key(&k).await;
    k
}

fn life_user(space: &str) -> String {
    format!("kwant-life-{INSTALL}-{space}")
}

/// A Composio source of `space` as `sources::add` writes it, for Composio's user `user`.
async fn source_as(k: &Kwant, space: &str, kind: &str, toolkit: &str, user: &str) {
    let row = LifeSourceRow {
        id: format!("lsrc_{space}_{kind}"),
        space_id: space.into(),
        kind: kind.into(),
        label: toolkit.into(),
        config: json!({"toolkit": toolkit, "user": user, "key_source": "vault", "people": false}).to_string(),
        enabled: true,
        etag: None,
        last_sync_at: None,
        last_status: None,
        last_error: None,
        created_at: Utc::now(),
    };
    k.state.db.life_source_add(&row).await.unwrap();
}

/// A connected app: its source, and the account Life's user of `space` has at Composio.
async fn connected(k: &Kwant, space: &str, kind: &str, toolkit: &str, account: &str) {
    let user = life_user(space);
    source_as(k, space, kind, toolkit, &user).await;
    let mut f = k.fake.lock().unwrap();
    f.connected.insert((user.clone(), toolkit.into()));
    f.ids.insert((user, toolkit.into()), account.into());
}

async fn gmail_and_calendar(k: &Kwant) {
    connected(k, HOME, "composio_gmail", "gmail", "ca_gmail").await;
    connected(k, HOME, "composio_calendar", "googlecalendar", "ca_calendar").await;
}

async fn forget(k: &Kwant, space: &str) -> (StatusCode, Value) {
    call(&k.app, "DELETE", &format!("/api/spaces/{space}/life/data"), None).await
}

async fn sources_of(k: &Kwant, space: &str) -> usize {
    k.state.db.life_sources(space).await.unwrap().len()
}

/// The accounts removed at Composio, sorted; each one with Life's key.
fn removed(seen: &[Seen]) -> Vec<String> {
    let mut gone: Vec<String> = seen
        .iter()
        .filter(|s| s.method == "DELETE")
        .map(|s| {
            assert_eq!(s.key, LIFE_KEY, "Life's accounts go with Life's key: {s:?}");
            s.path.rsplit('/').next().unwrap().to_string()
        })
        .collect();
    gone.sort();
    gone
}

#[tokio::test]
async fn forget_removes_each_app_life_signed_in_to_once() {
    let k = kwant().await;
    gmail_and_calendar(&k).await;
    let (s, v) = forget(&k, HOME).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(removed(&hits(&k.fake)), ["ca_calendar", "ca_gmail"]);
    assert_eq!((&v["forgot"]["sources"], &v["forgot"]["composio_left"]), (&json!(2), &json!([])), "{v}");
    assert_eq!(sources_of(&k, HOME).await, 0);
    assert!(life_key_kept(&k).await, "Life's Composio key is the person's: Forget keeps it");
}

#[tokio::test]
async fn forget_removes_the_shared_outlook_account_once() {
    // Mail and calendar read through one account; neither may keep it for the other
    let k = kwant().await;
    connected(&k, HOME, "composio_outlook_mail", "outlook", "ca_outlook").await;
    connected(&k, HOME, "composio_outlook_calendar", "outlook", "ca_outlook").await;
    let (s, v) = forget(&k, HOME).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(removed(&hits(&k.fake)), ["ca_outlook"]);
    assert_eq!(v["forgot"]["composio_left"], json!([]), "{v}");
    assert_eq!(sources_of(&k, HOME).await, 0);
}

#[tokio::test]
async fn forget_without_composio_names_the_apps_left() {
    // Nothing listens there
    let k = kwant_with("http://127.0.0.1:1", Shared::default(), None, |_| {}).await;
    save_life_key(&k).await;
    gmail_and_calendar(&k).await;
    let (s, v) = forget(&k, HOME).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["forgot"]["composio_left"], json!(["gmail", "googlecalendar"]), "{v}");
    assert_eq!(sources_of(&k, HOME).await, 0, "the data goes all the same");
}

#[tokio::test]
async fn forget_without_a_life_key_names_the_apps_left() {
    let (url, fake) = life_fake::start().await;
    let k = kwant_with(&url, fake, None, |_| {}).await;
    gmail_and_calendar(&k).await;
    let (s, v) = forget(&k, HOME).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["forgot"]["composio_left"], json!(["gmail", "googlecalendar"]), "{v}");
    assert!(hits(&k.fake).is_empty(), "nothing is asked without a key: {:?}", hits(&k.fake));
    assert_eq!(sources_of(&k, HOME).await, 0);
}

#[tokio::test]
async fn forget_never_hangs_on_composio() {
    // One time limit for all apps together: with one each, two apps would take twice as long
    let k = kwant().await;
    gmail_and_calendar(&k).await;
    k.fake.lock().unwrap().slow_accounts = Some(Duration::from_secs(60));
    let began = Instant::now();
    let (s, v) = forget(&k, HOME).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(began.elapsed() < Duration::from_secs(17), "Forget took {:?}", began.elapsed());
    assert_eq!(v["forgot"]["composio_left"], json!(["gmail", "googlecalendar"]), "{v}");
    assert_eq!(sources_of(&k, HOME).await, 0, "the data goes all the same");
}

#[tokio::test]
async fn forget_finishes_when_the_screen_is_closed() {
    let k = kwant().await;
    gmail_and_calendar(&k).await;
    k.fake.lock().unwrap().slow_accounts = Some(Duration::from_secs(2));
    let left = tokio::time::timeout(Duration::from_secs(1), forget(&k, HOME)).await;
    assert!(left.is_err(), "the test needs a Forget that is still asking Composio");
    let began = Instant::now();
    while sources_of(&k, HOME).await > 0 {
        assert!(began.elapsed() < Duration::from_secs(20), "Forget stopped half way");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(removed(&hits(&k.fake)), ["ca_calendar", "ca_gmail"]);
}

#[tokio::test]
async fn forget_leaves_another_spaces_accounts() {
    let k = kwant().await;
    let (s, v) = call(&k.app, "POST", "/api/spaces", Some(json!({"name": "Work"}))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let work = v["id"].as_str().unwrap().to_string();
    connected(&k, HOME, "composio_gmail", "gmail", "ca_home").await;
    connected(&k, &work, "composio_gmail", "gmail", "ca_work").await;
    connected(&k, &work, "composio_calendar", "googlecalendar", "ca_work_calendar").await;
    // A row of this space that names the other one's user: this space's own account is meant
    source_as(&k, HOME, "composio_calendar", "googlecalendar", &life_user(&work)).await;
    {
        let mut f = k.fake.lock().unwrap();
        f.connected.insert((life_user(HOME), "googlecalendar".into()));
        f.ids.insert((life_user(HOME), "googlecalendar".into()), "ca_home_calendar".into());
    }

    let (s, v) = forget(&k, HOME).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let seen = hits(&k.fake);
    assert_eq!(removed(&seen), ["ca_home", "ca_home_calendar"]);
    assert!(seen.iter().all(|s| !s.path.contains(&work)), "the other space's user is never asked about: {seen:?}");
    assert_eq!(v["forgot"]["composio_left"], json!([]), "{v}");
    assert_eq!((sources_of(&k, HOME).await, sources_of(&k, &work).await), (0, 2));
}

#[tokio::test]
async fn a_locked_vault_stops_forget_before_composio() {
    // kwant Cloud's key comes from the environment, so Life could ask Composio although the vault
    // is locked: it must not
    let (url, fake) = life_fake::start().await;
    let k = kwant_with(&url, fake, Some(LIFE_KEY), |state| {
        use kwnt::sandbox::bitwarden::{BitwardenConfig, CONFIG_FILE};
        let data = state.config.data_dir.clone();
        let dir = data.join(kwnt::sandbox::credentials::VAULT_DIR);
        std::fs::create_dir_all(&dir).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o700)).unwrap();
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let cfg = BitwardenConfig {
            server_url: "https://vault.bitwarden.test".into(),
            email: "dummy@example.test".into(),
            client_id: None,
            device_id: "d".into(),
        };
        std::fs::write(dir.join(CONFIG_FILE), serde_json::to_vec(&cfg).unwrap()).unwrap();
        state.credentials = Arc::new(kwnt::sandbox::vault::PasswordVault::open(&data));
    })
    .await;
    assert!(k.state.credentials.is_locked().await, "the test needs a locked vault");
    assert!(lc::key(&k.state).await.secret().is_some(), "the test needs a Life key");
    gmail_and_calendar(&k).await;

    let (s, v) = forget(&k, HOME).await;
    assert_eq!((s, &v["code"]), (StatusCode::LOCKED, &json!("vault_locked")), "{v}");
    assert!(hits(&k.fake).is_empty(), "nothing is asked of Composio: {:?}", hits(&k.fake));
    assert_eq!(sources_of(&k, HOME).await, 2, "nothing is deleted");
}

#[tokio::test]
async fn a_send_on_its_way_stops_forget_before_composio() {
    let k = kwant().await;
    gmail_and_calendar(&k).await;
    let url = format!("sqlite://{}", k.state.config.data_dir.join("kwnt.db").display());
    let pool = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect(&url).await.unwrap();
    sqlx::query(
        "INSERT INTO life_sends (id, space_id, moment_id, step_key, kind, payload, hash, state, expires_at, created_at, updated_at) \
         VALUES ('lsnd_test', ?, 'mom_test', 'ooo', 'email.new', '{}', ?, 'held', ?, ?, ?)",
    )
    .bind(HOME)
    .bind("0".repeat(64))
    .bind(Utc::now() + chrono::Duration::hours(1))
    .bind(Utc::now())
    .bind(Utc::now())
    .execute(&pool)
    .await
    .unwrap();

    let (s, v) = forget(&k, HOME).await;
    assert_eq!((s, &v["code"]), (StatusCode::CONFLICT, &json!("sending")), "{v}");
    assert!(hits(&k.fake).is_empty(), "nothing is asked of Composio: {:?}", hits(&k.fake));
    assert_eq!(sources_of(&k, HOME).await, 2, "nothing is deleted");
}
