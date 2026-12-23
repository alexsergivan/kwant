//! "My bots may use it too" (kwant Life onboarding spec §7, §8.3, slice G1i): the grant gives the
//! bots an app under the bots' **own** Composio project and user, never through Life's key, and
//! takes back only an account Life made, after checking Composio still says it is the bots'.
//! Life's own reads never need it, it is not offered on kwant Cloud, and Forget clears it. A fake
//! Composio API (`tests/life_fake`) answers; nothing here reaches the network beyond 127.0.0.1,
//! and no row carries personal data.

mod common;
mod life_fake;

use axum::{http::StatusCode, Router};
use chrono::Utc;
use common::call;
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{life_sources::LifeSourceRow, spaces::SpaceId, Database},
    life::composio as lc,
    life::sources::{self, google},
    mcp::composio::ComposioApi,
    router::LayaRouter,
    sandbox::credentials::CredentialStore,
    server::{create_router, AppState},
    tools::ToolRunner,
};
use life_fake::{hits, Seen, Shared};
use serde_json::{json, Value};
use std::sync::Arc;
use tempfile::{tempdir, TempDir};

const LIFE_KEY: &str = "ak_LifeOwnProjectKey0123456789";
const BOTS_KEY: &str = "ak_BotsProjectKey9876543210";
const INSTALL: &str = "0a1b2c3d";
const LIFE_USER: &str = "kwant-life-0a1b2c3d-spc_default";
const BOTS_USER: &str = "kwant-spc_default";
const GMAIL: &str = "lsrc_test_gmail";
const LIFE_ACCOUNT: &str = "ca_life_gmail";
/// The bots' account the person made themselves.
const BOTS_ACCOUNT: &str = "ca_bots_gmail";
/// The account Composio opens for a sign-in link of Life's (`tests/life_fake`).
const OPEN_ACCOUNT: &str = "ca_new";

struct Kwant {
    app: Router,
    state: AppState,
    fake: Shared,
    _tmp: TempDir,
}

/// A kwant with the fake Composio, Life's install id set and (self-hosted) Life's key saved.
async fn kwant(hosted: bool) -> Kwant {
    common::no_network_scans();
    let (url, fake) = life_fake::start().await;
    let tmp = tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    let config = Config { data_dir: tmp.path().to_path_buf(), hosted, browser_cdp_url: Some("http://127.0.0.1:9".into()), ..Config::default() };
    let mut state =
        AppState::new(config.clone(), db, ToolRunner::new(tmp.path().join("workspace")), PermissionBroker::new(), LayaRouter::new(config.laya_url.clone()));
    state.composio_api = Arc::new(ComposioApi::new(&url));
    state.db.set_setting(lc::INSTALL_SETTING, INSTALL).await.unwrap();
    if !hosted {
        let store: &dyn CredentialStore = state.credentials.as_ref();
        store.save(kwnt::life::VAULT_OWNER, lc::KEY_ORIGIN, lc::KEY_NAME, LIFE_KEY).await.unwrap();
    }
    {
        let mut f = fake.lock().unwrap();
        f.connected.insert((LIFE_USER.into(), "gmail".into()));
        f.ids.insert((LIFE_USER.into(), "gmail".into()), LIFE_ACCOUNT.into());
        f.ids.insert((BOTS_USER.into(), "gmail".into()), BOTS_ACCOUNT.into());
    }
    Kwant { app: create_router(state.clone()), state, fake, _tmp: tmp }
}

/// Life's Gmail source, as `sources::add` writes it.
async fn gmail_source(k: &Kwant) -> LifeSourceRow {
    let row = LifeSourceRow {
        id: GMAIL.into(),
        space_id: SpaceId::default_space().as_str().to_string(),
        kind: "composio_gmail".into(),
        label: "gmail".into(),
        config: json!({"toolkit": "gmail", "user": LIFE_USER, "key_source": "vault", "account_id": LIFE_ACCOUNT, "people": false}).to_string(),
        enabled: true,
        etag: None,
        last_sync_at: None,
        last_status: None,
        last_error: None,
        created_at: Utc::now(),
    };
    k.state.db.life_source_add(&row).await.unwrap();
    row
}

/// The bots' own Composio connector (the one-key setup, a key from a different project).
async fn add_bots_composio(k: &Kwant) {
    let (s, v) = call(&k.app, "POST", "/api/connections/composio", Some(json!({"api_key": BOTS_KEY}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
}

/// The person connects Gmail for their bots themselves, on the bots' project.
fn bots_signed_in(k: &Kwant) {
    k.fake.lock().unwrap().connected.insert((BOTS_USER.into(), "gmail".into()));
}

/// The person finishes the sign-in Life's link opened: that link's own account works now.
fn link_finished(k: &Kwant) {
    k.fake.lock().unwrap().more.push((BOTS_USER.into(), "gmail".into(), OPEN_ACCOUNT.into()));
}

async fn grant(k: &Kwant, body: Value) -> (StatusCode, Value) {
    call(&k.app, "PUT", &format!("/api/life/sources/{GMAIL}/bots"), Some(body)).await
}

/// `(source_id, toolkit, bots_account_id, created_by_life)` of every grant row.
async fn grants(k: &Kwant) -> Vec<(String, String, Option<String>, i64)> {
    let url = format!("sqlite://{}", k.state.config.data_dir.join("kwnt.db").display());
    let pool = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect(&url).await.unwrap();
    sqlx::query_as("SELECT source_id, toolkit, bots_account_id, created_by_life FROM life_composio_grants ORDER BY source_id")
        .fetch_all(&pool)
        .await
        .unwrap()
}

/// The exact failed answer: its reason as `code`, one sentence as `error` and `message`, and `on`
/// as saved now.
fn failed(got: &(StatusCode, Value), status: StatusCode, code: &str, on: bool) {
    let (s, v) = got;
    assert_eq!((*s, v["code"].as_str(), v["state"].as_str()), (status, Some(code), Some("failed")), "{v}");
    assert_eq!(v["on"], json!(on), "what is saved now: {v}");
    let said = v["error"].as_str().unwrap_or_default();
    assert!(said.contains(' ') && v["message"] == v["error"], "`error` is the sentence, not the code: {v}");
}

fn clear(fake: &Shared) {
    fake.lock().unwrap().seen.clear();
}

fn with_key<'a>(seen: &'a [Seen], key: &str) -> Vec<&'a Seen> {
    seen.iter().filter(|s| s.key == key).collect()
}

fn deletes(seen: &[Seen]) -> Vec<String> {
    seen.iter().filter(|s| s.method == "DELETE").map(|s| s.path.clone()).collect()
}

/// Nothing went to Composio with Life's key or for Life's user.
fn life_untouched(seen: &[Seen]) {
    assert!(with_key(seen, LIFE_KEY).is_empty(), "Life's key went out: {seen:?}");
    for s in seen {
        assert!(!s.path.contains(LIFE_USER) && !s.body.to_string().contains(LIFE_USER), "Life's user went out: {s:?}");
    }
}

/// The grant on, made by Life: the link, the sign-in, then `done`.
async fn life_made_grant(k: &Kwant) {
    let (s, v) = grant(k, json!({"on": true})).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(v["url"].as_str().is_some_and(|u| u.starts_with("https://")), "{v}");
    link_finished(k);
    let (s, v) = grant(k, json!({"on": true, "done": true})).await;
    assert_eq!((s, v["on"].as_bool()), (StatusCode::OK, Some(true)), "{v}");
    assert_eq!(grants(k).await, vec![(GMAIL.into(), "gmail".into(), Some(OPEN_ACCOUNT.into()), 1)]);
}

async fn gmail_tile(k: &Kwant) -> Value {
    let (s, v) = call(&k.app, "GET", "/api/life/sources", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v["sources"].as_array().unwrap().iter().find(|t| t["id"] == GMAIL).cloned().expect("the Gmail tile")
}

// ---- §7: Life's reads never depend on the grant ----

#[tokio::test]
async fn life_reads_without_bots_grant() {
    let k = kwant(false).await;
    let row = gmail_source(&k).await;
    k.fake.lock().unwrap().answers.insert(google::GMAIL_LIST.into(), json!({"messages": []}));
    // No bots' connector in the space at all
    assert!(k.state.db.list_mcp_servers(&SpaceId::default_space()).await.unwrap().is_empty());

    let synced = sources::sync(&k.state, &row, &sources::SyncCtx::background()).await;
    assert_eq!(synced.status, "ok", "{synced:?}");
    let seen = hits(&k.fake);
    assert!(!seen.is_empty() && seen.iter().all(|s| s.key == LIFE_KEY), "Life read with its own key only: {seen:?}");
    assert!(grants(&k).await.is_empty());
    // The tile offers the grant, off
    assert_eq!(gmail_tile(&k).await["bots"], json!({"offered": true, "on": false}));
}

// ---- §7 step 1: no key copy; the bots' own project or nothing ----

#[tokio::test]
async fn grant_never_uses_life_key() {
    let k = kwant(false).await;
    gmail_source(&k).await;
    clear(&k.fake);

    // The bots have no Composio of their own: 409, and nothing is added or asked
    let got = grant(&k, json!({"on": true})).await;
    failed(&got, StatusCode::CONFLICT, "bots_need_composio", false);
    let v = got.1;
    assert!(v["message"].as_str().unwrap().contains("different"), "{v}");
    assert!(hits(&k.fake).is_empty(), "no Composio call without the bots' own key");
    assert!(k.state.db.list_mcp_servers(&SpaceId::default_space()).await.unwrap().is_empty(), "no connector was added with Life's key");
    assert!(grants(&k).await.is_empty());

    // With the bots' own connector: the link is the bots' user's, on the bots' key
    add_bots_composio(&k).await;
    clear(&k.fake);
    let (s, v) = grant(&k, json!({"on": true})).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(v["url"].as_str().is_some_and(|u| u.starts_with("https://")), "{v}");
    assert_eq!(v["on"], json!(false), "not on until the sign-in is done: {v}");
    assert!(grants(&k).await.is_empty());
    let seen = hits(&k.fake);
    assert!(!seen.is_empty() && seen.iter().all(|s| s.key == BOTS_KEY), "{seen:?}");
    assert!(seen.iter().any(|s| s.path.contains(&format!("user_ids={BOTS_USER}"))), "it asked about the bots' user: {seen:?}");
    life_untouched(&seen);

    // Signed in: done records the bots' account, still with the bots' key only
    link_finished(&k);
    let (s, v) = grant(&k, json!({"on": true, "done": true})).await;
    assert_eq!((s, v["on"].as_bool(), v["created_by_life"].as_bool()), (StatusCode::OK, Some(true), Some(true)), "{v}");
    assert_eq!(grants(&k).await, vec![(GMAIL.into(), "gmail".into(), Some(OPEN_ACCOUNT.into()), 1)]);
    let seen = hits(&k.fake);
    life_untouched(&seen);
    assert_eq!(gmail_tile(&k).await["bots"], json!({"offered": true, "on": true}));
}

// ---- §7 off, §8.3: only what Life made is removed ----

#[tokio::test]
async fn grant_off_removes_only_life_created_bots_account() {
    // Made by Life: off removes the bots' account Life made, nothing of Life's
    let k = kwant(false).await;
    gmail_source(&k).await;
    add_bots_composio(&k).await;
    life_made_grant(&k).await;
    clear(&k.fake);
    let (s, v) = grant(&k, json!({"on": false})).await;
    assert_eq!((s, v["on"].as_bool()), (StatusCode::OK, Some(false)), "{v}");
    let seen = hits(&k.fake);
    assert_eq!(deletes(&seen), vec![format!("/api/v3.1/connected_accounts/{OPEN_ACCOUNT}")]);
    assert!(seen.iter().filter(|s| s.method == "DELETE").all(|s| s.key == BOTS_KEY));
    life_untouched(&seen);
    assert!(grants(&k).await.is_empty());
    assert!(k.state.db.life_source(SpaceId::default_space().as_str(), GMAIL).await.unwrap().is_some(), "Life's source stays");

    // The bots had Gmail before: on records it as theirs, off only forgets the row
    let k = kwant(false).await;
    gmail_source(&k).await;
    add_bots_composio(&k).await;
    bots_signed_in(&k);
    clear(&k.fake);
    let (s, v) = grant(&k, json!({"on": true})).await;
    assert_eq!((s, v["on"].as_bool(), v["created_by_life"].as_bool()), (StatusCode::OK, Some(true), Some(false)), "{v}");
    assert!(v["url"].is_null(), "no second sign-in: {v}");
    assert_eq!(grants(&k).await, vec![(GMAIL.into(), "gmail".into(), None, 0)]);
    let (s, v) = grant(&k, json!({"on": false})).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(v["message"].as_str().unwrap().contains("still have Gmail"), "{v}");
    let seen = hits(&k.fake);
    assert!(deletes(&seen).is_empty(), "the person's own connection is never removed: {seen:?}");
    life_untouched(&seen);
    assert!(grants(&k).await.is_empty());

    // Removing the source takes the grant with it, and the bots' account Life made
    let k = kwant(false).await;
    gmail_source(&k).await;
    add_bots_composio(&k).await;
    life_made_grant(&k).await;
    clear(&k.fake);
    let (s, v) = call(&k.app, "DELETE", &format!("/api/life/sources/{GMAIL}"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT, "{v}");
    let seen = hits(&k.fake);
    let mut gone = deletes(&seen);
    gone.sort();
    assert_eq!(gone, vec![format!("/api/v3.1/connected_accounts/{LIFE_ACCOUNT}"), format!("/api/v3.1/connected_accounts/{OPEN_ACCOUNT}")]);
    for s in seen.iter().filter(|s| s.method == "DELETE") {
        let want = if s.path.ends_with(OPEN_ACCOUNT) { BOTS_KEY } else { LIFE_KEY };
        assert_eq!(s.key, want, "each account goes with its own project's key: {s:?}");
    }
    assert!(grants(&k).await.is_empty());
}

#[tokio::test]
async fn grant_off_checks_account_owner_before_delete() {
    // The account Life made now names someone else, another app, or nobody (404)
    for owner in [Some(("kwant-someone-else", "gmail")), Some((BOTS_USER, "notion")), None] {
        let k = kwant(false).await;
        gmail_source(&k).await;
        add_bots_composio(&k).await;
        life_made_grant(&k).await;
        {
            let mut f = k.fake.lock().unwrap();
            f.more.clear();
            if let Some((user, tk)) = owner {
                f.owners.insert(OPEN_ACCOUNT.into(), (user.into(), tk.into()));
            }
        }
        clear(&k.fake);
        let (s, v) = grant(&k, json!({"on": false})).await;
        assert_eq!((s, v["on"].as_bool()), (StatusCode::OK, Some(false)), "{owner:?}: {v}");
        assert!(v["message"].as_str().unwrap().contains("couldn't match"), "{owner:?}: {v}");
        let seen = hits(&k.fake);
        assert!(
            seen.iter().any(|s| s.method == "GET" && s.path == format!("/api/v3.1/connected_accounts/{OPEN_ACCOUNT}") && s.key == BOTS_KEY),
            "{owner:?}: kwant checked the account first: {seen:?}"
        );
        assert!(deletes(&seen).is_empty(), "{owner:?}: nothing on Composio is touched: {seen:?}");
        life_untouched(&seen);
        assert!(grants(&k).await.is_empty(), "{owner:?}: the row goes");
    }

    // The negative: still the bots' Gmail account, so it is checked and then removed
    let k = kwant(false).await;
    gmail_source(&k).await;
    add_bots_composio(&k).await;
    life_made_grant(&k).await;
    clear(&k.fake);
    let (s, v) = grant(&k, json!({"on": false})).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let seen = hits(&k.fake);
    let order: Vec<(&str, &str)> = seen.iter().filter(|s| s.path.ends_with(OPEN_ACCOUNT)).map(|s| (s.method.as_str(), s.path.as_str())).collect();
    let path = format!("/api/v3.1/connected_accounts/{OPEN_ACCOUNT}");
    assert_eq!(order, vec![("GET", path.as_str()), ("DELETE", path.as_str())], "checked, then removed");
}

// ---- §7 Hosted ----

#[tokio::test]
async fn grant_hidden_on_cloud() {
    let k = kwant(true).await;
    gmail_source(&k).await;
    clear(&k.fake);
    for body in [json!({"on": true}), json!({"on": true, "done": true}), json!({"on": false})] {
        failed(&grant(&k, body).await, StatusCode::NOT_FOUND, "not_offered", false);
    }
    assert!(hits(&k.fake).is_empty(), "nothing asked of Composio");
    assert!(grants(&k).await.is_empty());
    assert_eq!(gmail_tile(&k).await["bots"], json!({"offered": false, "on": false}));
}

// ---- §1.2 Forget ----

#[tokio::test]
async fn forget_clears_life_composio_grants() {
    let k = kwant(false).await;
    gmail_source(&k).await;
    add_bots_composio(&k).await;
    bots_signed_in(&k);
    let (s, v) = grant(&k, json!({"on": true})).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(grants(&k).await.len(), 1);
    // Another space's grant (synthetic row) is not this Forget's
    let url = format!("sqlite://{}", k.state.config.data_dir.join("kwnt.db").display());
    let pool = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect(&url).await.unwrap();
    sqlx::query(
        "INSERT INTO life_composio_grants (id, space_id, source_id, toolkit, bots_account_id, created_by_life, granted_at) \
         VALUES ('lgrt_other', 'spc_other', 'lsrc_other', 'gmail', NULL, 0, '2026-12-01T00:00:00Z')",
    )
    .execute(&pool)
    .await
    .unwrap();

    k.state.db.life_forget(&SpaceId::default_space()).await.unwrap();
    let left = grants(&k).await;
    assert_eq!(left.len(), 1, "Forget left this space's grant or took another's: {left:?}");
    assert_eq!(left[0].0, "lsrc_other");
}

// ---- QA round 1 (B1, M8, N1, N2) ----

/// A grant row written straight to the table, as an older or Connect-mode `done` leaves it.
async fn raw_grant(k: &Kwant, created_by_life: i64, account: Option<&str>) {
    let url = format!("sqlite://{}", k.state.config.data_dir.join("kwnt.db").display());
    let pool = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect(&url).await.unwrap();
    sqlx::query(
        "INSERT INTO life_composio_grants (id, space_id, source_id, toolkit, bots_account_id, created_by_life, granted_at) \
         VALUES ('lgrt_raw', 'spc_default', ?, 'gmail', ?, ?, '2026-12-01T00:00:00Z')",
    )
    .bind(GMAIL)
    .bind(account)
    .bind(created_by_life)
    .execute(&pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn early_done_keeps_life_link_pending() {
    // B1: a client polls `done` before Composio shows the sign-in. That must not use up the link,
    // or the account Life made is later taken for the bots' own and never removed
    let k = kwant(false).await;
    gmail_source(&k).await;
    add_bots_composio(&k).await;
    let (s, v) = grant(&k, json!({"on": true})).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(v["url"].as_str().is_some_and(|u| u.starts_with("https://")), "{v}");
    for _ in 0..2 {
        let (s, v) = grant(&k, json!({"on": true, "done": true})).await;
        assert_eq!((s, v["state"].as_str(), v["on"].as_bool()), (StatusCode::OK, Some("waiting"), Some(false)), "{v}");
        assert!(grants(&k).await.is_empty());
    }

    link_finished(&k);
    let (s, v) = grant(&k, json!({"on": true, "done": true})).await;
    assert_eq!((s, v["on"].as_bool(), v["created_by_life"].as_bool()), (StatusCode::OK, Some(true), Some(true)), "{v}");
    assert_eq!(grants(&k).await, vec![(GMAIL.into(), "gmail".into(), Some(OPEN_ACCOUNT.into()), 1)]);

    // Off takes back the account Life made: checked by id, then removed, with the bots' key
    clear(&k.fake);
    let (s, v) = grant(&k, json!({"on": false})).await;
    assert_eq!((s, v["on"].as_bool()), (StatusCode::OK, Some(false)), "{v}");
    assert!(v["message"].is_null(), "{v}");
    let seen = hits(&k.fake);
    let path = format!("/api/v3.1/connected_accounts/{OPEN_ACCOUNT}");
    let order: Vec<(&str, &str)> = seen.iter().filter(|s| s.path == path).map(|s| (s.method.as_str(), s.path.as_str())).collect();
    assert_eq!(order, vec![("GET", path.as_str()), ("DELETE", path.as_str())], "checked, then removed: {seen:?}");
    assert!(seen.iter().filter(|s| s.path == path).all(|s| s.key == BOTS_KEY), "{seen:?}");
    life_untouched(&seen);
    assert!(grants(&k).await.is_empty());
}

#[tokio::test]
async fn done_without_life_link_keeps_bots_own_account() {
    // M8: `done` with no link Life handed out, while the bots already have Gmail: the account is
    // the bots' own, so off must never remove it
    let k = kwant(false).await;
    gmail_source(&k).await;
    add_bots_composio(&k).await;
    bots_signed_in(&k);
    let (s, v) = grant(&k, json!({"on": true, "done": true})).await;
    assert_eq!((s, v["on"].as_bool(), v["created_by_life"].as_bool()), (StatusCode::OK, Some(true), Some(false)), "{v}");
    assert!(v["url"].is_null(), "{v}");
    assert_eq!(grants(&k).await, vec![(GMAIL.into(), "gmail".into(), None, 0)]);

    clear(&k.fake);
    let (s, v) = grant(&k, json!({"on": false})).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(v["message"].as_str().unwrap().contains("still have Gmail"), "{v}");
    let seen = hits(&k.fake);
    assert!(deletes(&seen).is_empty(), "the bots' own account is never removed: {seen:?}");
    assert!(grants(&k).await.is_empty());
}

#[tokio::test]
async fn grant_error_paths() {
    // 422 same_as_life: the bots' connector carries Life's key (Life's saved key changed under
    // it), so nothing is asked of Composio and nothing is recorded
    let k = kwant(false).await;
    gmail_source(&k).await;
    add_bots_composio(&k).await;
    let store: &dyn CredentialStore = k.state.credentials.as_ref();
    store.save(kwnt::life::VAULT_OWNER, lc::KEY_ORIGIN, lc::KEY_NAME, BOTS_KEY).await.unwrap();
    clear(&k.fake);
    let got = grant(&k, json!({"on": true})).await;
    failed(&got, StatusCode::UNPROCESSABLE_ENTITY, "same_as_life", false);
    let v = got.1;
    assert!(!v.to_string().contains(BOTS_KEY), "the key is never echoed: {v}");
    assert!(hits(&k.fake).is_empty(), "{:?}", hits(&k.fake));
    assert!(grants(&k).await.is_empty());

    // 409 switch: a URL-only Composio connector with a key but no user_id
    let k = kwant(false).await;
    gmail_source(&k).await;
    let body = json!({
        "name": "composio", "transport": "http", "enabled": false,
        "url": "https://backend.composio.dev/v3/mcp/srv_test/mcp",
        "headers": {"x-api-key": BOTS_KEY},
    });
    let (s, v) = call(&k.app, "POST", "/api/mcp/servers", Some(body)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    clear(&k.fake);
    let got = grant(&k, json!({"on": true})).await;
    failed(&got, StatusCode::CONFLICT, "switch", false);
    assert!(hits(&k.fake).is_empty(), "{:?}", hits(&k.fake));
    assert!(grants(&k).await.is_empty());

    // 502 try_again: Composio fails the take-back, so the row stays and off can be tried again
    let k = kwant(false).await;
    gmail_source(&k).await;
    add_bots_composio(&k).await;
    life_made_grant(&k).await;
    k.fake.lock().unwrap().fail_delete = true;
    let got = grant(&k, json!({"on": false})).await;
    failed(&got, StatusCode::BAD_GATEWAY, "try_again", true);
    assert_eq!(grants(&k).await, vec![(GMAIL.into(), "gmail".into(), Some(OPEN_ACCOUNT.into()), 1)], "the row stays");
    assert_eq!(gmail_tile(&k).await["bots"], json!({"offered": true, "on": true}));
    k.fake.lock().unwrap().fail_delete = false;
    clear(&k.fake);
    let (s, v) = grant(&k, json!({"on": false})).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(deletes(&hits(&k.fake)), vec![format!("/api/v3.1/connected_accounts/{OPEN_ACCOUNT}")]);
    assert!(grants(&k).await.is_empty());
}

#[tokio::test]
async fn life_made_grant_without_account_id_says_it_is_left() {
    // N2 (Composio Connect: Life made the account but has no id for it). Off touches nothing on
    // Composio and says the bots still have it
    let k = kwant(false).await;
    gmail_source(&k).await;
    add_bots_composio(&k).await;
    raw_grant(&k, 1, None).await;
    clear(&k.fake);
    let (s, v) = grant(&k, json!({"on": false})).await;
    assert_eq!((s, v["on"].as_bool()), (StatusCode::OK, Some(false)), "{v}");
    let message = v["message"].as_str().unwrap();
    assert!(message.contains("still have the Gmail Life connected") && message.contains("Plugins & MCPs"), "{v}");
    assert!(hits(&k.fake).is_empty(), "{:?}", hits(&k.fake));
    assert!(grants(&k).await.is_empty());

    // Disconnect and forget: Life's own account goes, the bots' one is named as left, and the
    // grant row goes with the source
    raw_grant(&k, 1, None).await;
    clear(&k.fake);
    let (s, v) = call(&k.app, "DELETE", &format!("/api/life/sources/{GMAIL}?forget=true"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["composio_left"], json!(["gmail"]), "{v}");
    let seen = hits(&k.fake);
    assert_eq!(deletes(&seen), vec![format!("/api/v3.1/connected_accounts/{LIFE_ACCOUNT}")], "{seen:?}");
    assert!(seen.iter().filter(|s| s.method == "DELETE").all(|s| s.key == LIFE_KEY), "{seen:?}");
    assert!(grants(&k).await.is_empty(), "the forget path deletes the grant too");
    assert!(k.state.db.life_source(SpaceId::default_space().as_str(), GMAIL).await.unwrap().is_none());
}

// ---- On only once confirmed: the answer's `state` ----

#[tokio::test]
async fn grant_answer_says_on_waiting_or_off() {
    let k = kwant(false).await;
    gmail_source(&k).await;
    add_bots_composio(&k).await;

    // The link is not the grant: waiting, off, nothing saved, and the tile says off
    let (s, v) = grant(&k, json!({"on": true})).await;
    let url = v["url"].as_str().expect("the bots' sign-in link").to_string();
    let sentence = "Finish signing in to Gmail for your bots. It's off until then.";
    assert_eq!((s, &v), (StatusCode::OK, &json!({"state": "waiting", "on": false, "url": url, "created_by_life": null, "message": sentence})));
    assert_eq!(gmail_tile(&k).await["bots"], json!({"offered": true, "on": false}));

    // Asked again before the sign-in: still waiting, on the link that is already open
    let (s, v) = grant(&k, json!({"on": true, "done": true})).await;
    assert_eq!((s, &v), (StatusCode::OK, &json!({"state": "waiting", "on": false, "url": null, "created_by_life": null, "message": sentence})));
    assert!(grants(&k).await.is_empty());

    // Signed in: on, and only now saved
    link_finished(&k);
    let (s, v) = grant(&k, json!({"on": true, "done": true})).await;
    assert_eq!((s, &v), (StatusCode::OK, &json!({"state": "on", "on": true, "url": null, "created_by_life": true, "message": null})));
    assert_eq!(gmail_tile(&k).await["bots"], json!({"offered": true, "on": true}));

    // Off, and off again
    for _ in 0..2 {
        let (s, v) = grant(&k, json!({"on": false})).await;
        assert_eq!((s, &v), (StatusCode::OK, &json!({"state": "off", "on": false, "url": null, "created_by_life": null, "message": null})));
    }
}

#[tokio::test]
async fn grant_done_with_no_link_waiting_fails_with_its_reason() {
    // The link ran out or kwant restarted: waiting would never end, so it says to start again
    let k = kwant(false).await;
    gmail_source(&k).await;
    add_bots_composio(&k).await;
    failed(&grant(&k, json!({"on": true, "done": true})).await, StatusCode::CONFLICT, "not_signed_in", false);
    assert!(grants(&k).await.is_empty());

    // An app that isn't connected any more
    let got = call(&k.app, "PUT", "/api/life/sources/lsrc_gone/bots", Some(json!({"on": true}))).await;
    failed(&got, StatusCode::NOT_FOUND, "not_found", false);
}

// ---- "Forget my Life data" and what Life made for the bots (§8.3) ----

async fn forget_all(k: &Kwant) -> Value {
    let (s, v) = call(&k.app, "DELETE", "/api/spaces/spc_default/life/data", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(grants(k).await.is_empty(), "the grant rows go");
    assert!(k.state.db.life_source("spc_default", GMAIL).await.unwrap().is_none(), "the source goes");
    v
}

/// The accounts removed at Composio with the key each went with, sorted.
fn removed(k: &Kwant) -> Vec<(String, String)> {
    let mut gone: Vec<_> = hits(&k.fake)
        .iter()
        .filter(|s| s.method == "DELETE")
        .map(|s| (s.path.rsplit('/').next().unwrap().to_string(), s.key.clone()))
        .collect();
    gone.sort();
    gone
}

fn gone(account: &str, key: &str) -> (String, String) {
    (account.into(), key.into())
}

/// Life hands out the bots' sign-in link; the account Composio opened for it is `owner`'s.
async fn open_sign_in(k: &Kwant, owner: (&str, &str)) {
    let (s, v) = grant(k, json!({"on": true})).await;
    assert_eq!((s, v["state"].as_str()), (StatusCode::OK, Some("waiting")), "{v}");
    k.fake.lock().unwrap().owners.insert(OPEN_ACCOUNT.into(), (owner.0.into(), owner.1.into()));
    clear(&k.fake);
}

#[tokio::test]
async fn forget_removes_the_bots_account_life_made() {
    let k = kwant(false).await;
    gmail_source(&k).await;
    add_bots_composio(&k).await;
    life_made_grant(&k).await;
    clear(&k.fake);
    let v = forget_all(&k).await;
    assert_eq!(removed(&k), [gone(LIFE_ACCOUNT, LIFE_KEY), gone(OPEN_ACCOUNT, BOTS_KEY)], "each with its own project's key");
    assert_eq!(v["forgot"]["composio_left"], json!([]), "{v}");
}

#[tokio::test]
async fn forget_keeps_the_account_the_bots_had() {
    let k = kwant(false).await;
    gmail_source(&k).await;
    add_bots_composio(&k).await;
    bots_signed_in(&k);
    let (s, v) = grant(&k, json!({"on": true})).await;
    assert_eq!((s, v["created_by_life"].as_bool()), (StatusCode::OK, Some(false)), "{v}");
    clear(&k.fake);
    let v = forget_all(&k).await;
    assert_eq!(removed(&k), [gone(LIFE_ACCOUNT, LIFE_KEY)], "only Life's own account goes");
    assert_eq!(v["forgot"]["composio_left"], json!([]), "{v}");
}

#[tokio::test]
async fn forget_cancels_the_bots_sign_in_that_is_still_open() {
    let k = kwant(false).await;
    gmail_source(&k).await;
    add_bots_composio(&k).await;
    open_sign_in(&k, (BOTS_USER, "gmail")).await;
    let v = forget_all(&k).await;
    assert_eq!(removed(&k), [gone(LIFE_ACCOUNT, LIFE_KEY), gone(OPEN_ACCOUNT, BOTS_KEY)]);
    assert_eq!(v["forgot"]["composio_left"], json!([]), "{v}");
}

// ---- "Life made it" is never lost (G1i F1) ----

#[tokio::test]
async fn on_again_after_the_sign_in_is_still_lifes() {
    // The screen was closed during the sign-in, so the tick comes again without `done`
    let k = kwant(false).await;
    gmail_source(&k).await;
    add_bots_composio(&k).await;
    open_sign_in(&k, (BOTS_USER, "gmail")).await;
    link_finished(&k);
    let (s, v) = grant(&k, json!({"on": true})).await;
    assert_eq!((s, v["on"].as_bool(), v["created_by_life"].as_bool()), (StatusCode::OK, Some(true), Some(true)), "{v}");
    assert_eq!(grants(&k).await, vec![(GMAIL.into(), "gmail".into(), Some(OPEN_ACCOUNT.into()), 1)]);
}

#[tokio::test]
async fn composio_failing_during_done_keeps_it_lifes() {
    let k = kwant(false).await;
    gmail_source(&k).await;
    add_bots_composio(&k).await;
    open_sign_in(&k, (BOTS_USER, "gmail")).await;
    link_finished(&k);
    // The first look finds the account; the second, for its id, fails
    k.fake.lock().unwrap().fail_list_after = Some(1);
    failed(&grant(&k, json!({"on": true, "done": true})).await, StatusCode::BAD_GATEWAY, "try_again", false);
    assert!(grants(&k).await.is_empty());
    let (s, v) = grant(&k, json!({"on": true, "done": true})).await;
    assert_eq!((s, v["on"].as_bool(), v["created_by_life"].as_bool()), (StatusCode::OK, Some(true), Some(true)), "{v}");
    assert_eq!(grants(&k).await, vec![(GMAIL.into(), "gmail".into(), Some(OPEN_ACCOUNT.into()), 1)]);
}

#[tokio::test]
async fn a_late_second_done_keeps_it_lifes() {
    // Two `done` at once: the second one saves after the first cleared the mark
    let k = kwant(false).await;
    gmail_source(&k).await;
    let db = &k.state.db;
    assert!(db.life_grant_set("spc_default", GMAIL, "gmail", Some(BOTS_ACCOUNT), true, Utc::now()).await.unwrap());
    assert!(db.life_grant_set("spc_default", GMAIL, "gmail", None, false, Utc::now()).await.unwrap());
    assert_eq!(grants(&k).await, vec![(GMAIL.into(), "gmail".into(), Some(BOTS_ACCOUNT.into()), 1)]);
}

// ---- Off while the bots' sign-in is still open ----

#[tokio::test]
async fn off_cancels_the_sign_in_that_is_still_open() {
    // The account the link opened goes, unless Composio says it is someone else's by now
    for (owner, want) in [((BOTS_USER, "gmail"), vec![gone(OPEN_ACCOUNT, BOTS_KEY)]), (("kwant-someone-else", "gmail"), vec![])] {
        let k = kwant(false).await;
        gmail_source(&k).await;
        add_bots_composio(&k).await;
        open_sign_in(&k, owner).await;
        let (s, v) = grant(&k, json!({"on": false})).await;
        assert_eq!((s, v["state"].as_str()), (StatusCode::OK, Some("off")), "{owner:?}: {v}");
        assert_eq!(removed(&k), want, "{owner:?}");
        life_untouched(&hits(&k.fake));
        // The link counts no longer
        failed(&grant(&k, json!({"on": true, "done": true})).await, StatusCode::CONFLICT, "not_signed_in", false);
    }
}

#[tokio::test]
async fn off_that_cannot_cancel_the_sign_in_can_be_tried_again() {
    let k = kwant(false).await;
    gmail_source(&k).await;
    add_bots_composio(&k).await;
    open_sign_in(&k, (BOTS_USER, "gmail")).await;
    k.fake.lock().unwrap().fail_delete = true;
    failed(&grant(&k, json!({"on": false})).await, StatusCode::BAD_GATEWAY, "try_again", false);
    k.fake.lock().unwrap().fail_delete = false;
    clear(&k.fake);
    let (s, v) = grant(&k, json!({"on": false})).await;
    assert_eq!((s, v["state"].as_str()), (StatusCode::OK, Some("off")), "{v}");
    assert_eq!(removed(&k), [gone(OPEN_ACCOUNT, BOTS_KEY)]);
}

// ---- Only the account Life's own link opened is Life's ----

/// Life's link is open, the person connects Gmail for their bots themselves instead, and the tick
/// is sent again (`done` or not): what is saved is theirs.
async fn own_account_while_the_link_is_open(k: &Kwant, done: bool) {
    gmail_source(k).await;
    add_bots_composio(k).await;
    open_sign_in(k, (BOTS_USER, "gmail")).await;
    bots_signed_in(k);
    let (s, v) = grant(k, json!({"on": true, "done": done})).await;
    assert_eq!((s, v["on"].as_bool(), v["created_by_life"].as_bool()), (StatusCode::OK, Some(true), Some(false)), "done {done}: {v}");
    assert_eq!(grants(k).await, vec![(GMAIL.into(), "gmail".into(), None, 0)], "done {done}");
    clear(&k.fake);
}

#[tokio::test]
async fn off_leaves_the_account_the_person_made_while_the_link_was_open() {
    for done in [false, true] {
        let k = kwant(false).await;
        own_account_while_the_link_is_open(&k, done).await;
        let (s, v) = grant(&k, json!({"on": false})).await;
        assert_eq!((s, v["state"].as_str()), (StatusCode::OK, Some("off")), "done {done}: {v}");
        assert!(v["message"].as_str().unwrap().contains("still have Gmail"), "done {done}: {v}");
        assert_eq!(removed(&k), [gone(OPEN_ACCOUNT, BOTS_KEY)], "done {done}: only the sign-in Life opened is cancelled");
        assert!(grants(&k).await.is_empty());
    }
}

#[tokio::test]
async fn forget_leaves_the_account_the_person_made_while_the_link_was_open() {
    for done in [false, true] {
        let k = kwant(false).await;
        own_account_while_the_link_is_open(&k, done).await;
        let v = forget_all(&k).await;
        assert_eq!(removed(&k), [gone(LIFE_ACCOUNT, LIFE_KEY), gone(OPEN_ACCOUNT, BOTS_KEY)], "done {done}: the person's own stays");
        assert_eq!(v["forgot"]["composio_left"], json!([]), "done {done}: {v}");
    }
}

#[tokio::test]
async fn of_two_working_accounts_only_the_links_own_is_lifes() {
    // Composio lists the person's own account first
    for forget in [false, true] {
        let k = kwant(false).await;
        gmail_source(&k).await;
        add_bots_composio(&k).await;
        open_sign_in(&k, (BOTS_USER, "gmail")).await;
        bots_signed_in(&k);
        link_finished(&k);
        let (s, v) = grant(&k, json!({"on": true, "done": true})).await;
        assert_eq!((s, v["created_by_life"].as_bool()), (StatusCode::OK, Some(true)), "{v}");
        assert_eq!(grants(&k).await, vec![(GMAIL.into(), "gmail".into(), Some(OPEN_ACCOUNT.into()), 1)]);
        clear(&k.fake);
        if forget {
            let v = forget_all(&k).await;
            assert_eq!(removed(&k), [gone(LIFE_ACCOUNT, LIFE_KEY), gone(OPEN_ACCOUNT, BOTS_KEY)]);
            assert_eq!(v["forgot"]["composio_left"], json!([]), "{v}");
        } else {
            let (s, v) = grant(&k, json!({"on": false})).await;
            assert_eq!((s, v["state"].as_str()), (StatusCode::OK, Some("off")), "{v}");
            assert_eq!(removed(&k), [gone(OPEN_ACCOUNT, BOTS_KEY)]);
        }
    }
}

#[tokio::test]
async fn a_link_without_an_account_never_removes_one() {
    // Nothing says which account the link made, so none is removed and the person is told
    let k = kwant(false).await;
    gmail_source(&k).await;
    add_bots_composio(&k).await;
    k.fake.lock().unwrap().link_without_account = true;
    let (s, v) = grant(&k, json!({"on": true})).await;
    assert_eq!((s, v["state"].as_str()), (StatusCode::OK, Some("waiting")), "{v}");
    bots_signed_in(&k);
    let (s, v) = grant(&k, json!({"on": true, "done": true})).await;
    assert_eq!((s, v["on"].as_bool()), (StatusCode::OK, Some(true)), "{v}");
    assert_eq!(grants(&k).await, vec![(GMAIL.into(), "gmail".into(), None, 1)]);
    clear(&k.fake);
    let v = forget_all(&k).await;
    assert_eq!(removed(&k), [gone(LIFE_ACCOUNT, LIFE_KEY)]);
    assert_eq!(v["forgot"]["composio_left"], json!(["gmail"]), "{v}");
}

// ---- The bots' Composio connection is gone: kwant can't look, so it says so ----

/// The person removes the bots' Composio connector in Plugins & MCPs.
async fn remove_bots_composio(k: &Kwant) {
    let servers = k.state.db.list_mcp_servers(&SpaceId::default_space()).await.unwrap();
    assert_eq!(servers.len(), 1, "the test needs the bots' connector and nothing else");
    let (s, v) = call(&k.app, "DELETE", &format!("/api/mcp/servers/{}", servers[0].id), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    clear(&k.fake);
}

#[tokio::test]
async fn forget_names_the_app_when_the_bots_composio_is_gone() {
    // Signed in, or the sign-in Life opened is still open
    for finished in [true, false] {
        let k = kwant(false).await;
        gmail_source(&k).await;
        add_bots_composio(&k).await;
        if finished {
            life_made_grant(&k).await;
        } else {
            open_sign_in(&k, (BOTS_USER, "gmail")).await;
        }
        remove_bots_composio(&k).await;
        let v = forget_all(&k).await;
        assert_eq!(removed(&k), [gone(LIFE_ACCOUNT, LIFE_KEY)], "finished {finished}");
        assert_eq!(v["forgot"]["composio_left"], json!(["gmail"]), "finished {finished}: {v}");
    }
}

#[tokio::test]
async fn removing_a_source_names_the_app_when_the_bots_composio_is_gone() {
    let k = kwant(false).await;
    gmail_source(&k).await;
    add_bots_composio(&k).await;
    life_made_grant(&k).await;
    remove_bots_composio(&k).await;
    let (s, v) = call(&k.app, "DELETE", &format!("/api/life/sources/{GMAIL}"), None).await;
    assert_eq!((s, &v["composio_left"]), (StatusCode::OK, &json!(["gmail"])), "{v}");
    assert_eq!(removed(&k), [gone(LIFE_ACCOUNT, LIFE_KEY)]);
}

#[tokio::test]
async fn forget_names_nothing_when_the_bots_account_is_already_gone() {
    // Composio, asked with the bots' key, doesn't know the account any more: really gone
    let k = kwant(false).await;
    gmail_source(&k).await;
    add_bots_composio(&k).await;
    life_made_grant(&k).await;
    k.fake.lock().unwrap().more.clear();
    clear(&k.fake);
    let v = forget_all(&k).await;
    assert_eq!(removed(&k), [gone(LIFE_ACCOUNT, LIFE_KEY)]);
    assert_eq!(v["forgot"]["composio_left"], json!([]), "{v}");
}
