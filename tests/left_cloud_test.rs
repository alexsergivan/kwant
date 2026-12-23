//! left-cloud-drops-kwant-ai: "kwant AI" stays with kwant Cloud. Someone who leaves takes their
//! data home, and Cloud switches the key off. Their own kwant, started on that data, drops the
//! account with its key and address; an account of their own is never taken for it. A space moved
//! away from Cloud with its keys sealed carries every key but Cloud's.
//!
//! The starts are the real program on a folder a hosted kwant made. No test calls the gateway.

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{
        custom_api::ProfileEndpoint,
        models::{NewKwant, NewLlmProfile, ProfileKey},
        spaces::{NewSpace, SpaceId},
        Database,
    },
    router::LayaRouter,
    server::{
        auth::{ApiToken, Require},
        create_router, hosted_ai, AppState,
    },
    tools::ToolRunner,
};
use serde_json::{json, Value};
use sqlx::{sqlite::SqliteConnectOptions, ConnectOptions, SqliteConnection};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tempfile::{tempdir, TempDir};
use tower::ServiceExt;

/// The gateway Cloud sets, which is also the one kwant knows without being told.
const GATEWAY: &str = "https://ai.kwant.si/v1";
const CLOUD_KEY: &str = "kai_test_LEFTCLOUDkey-3f9b1d7a5c2e4860aa11";
const OWN_KEY: &str = "sk-test-OWNaccountKEY-8d2c6e0a4b1f3957bb22";
const SERVER_TOKEN: &str = "server-api-token-0123456789abcdef";

// --- A folder with accounts -------------------------------------------------------------------

async fn state(dir: &Path, hosted: bool) -> AppState {
    let db = Database::init(dir).await.unwrap();
    let config = Config { data_dir: dir.to_path_buf(), hosted, ai_url: hosted.then(|| GATEWAY.to_string()), ..Config::default() };
    AppState::new(config.clone(), db, ToolRunner::new(dir.join("workspace")), PermissionBroker::new(), LayaRouter::new(config.laya_url.clone()))
}

/// A Custom API account with its address and key, as the app saves one.
async fn account(db: &Database, space: &SpaceId, name: &str, url: &str, key: &str) -> String {
    let new = NewLlmProfile {
        engine: "custom".into(),
        name: name.into(),
        kind: "custom_api".into(),
        home_dir: None,
        priority: 50,
        enabled: true,
        is_default: false,
    };
    let id = db.create_profile(space, &new).await.unwrap().id;
    let endpoint = ProfileEndpoint { profile_id: id.clone(), protocol: "anthropic-messages".into(), base_url: url.into(), model: Some("house-model-1".into()) };
    db.set_profile_endpoint(&endpoint).await.unwrap();
    db.set_profile_key(&id, &ProfileKey(key.into())).await.unwrap();
    id
}

async fn new_space(db: &Database, name: &str) -> SpaceId {
    let new = NewSpace { name: name.into(), icon: "box".into(), color: None, this_machine_enabled: true };
    SpaceId::new(&db.create_space(&new).await.unwrap().id)
}

/// The id of the space's account called `name`.
async fn named(db: &Database, space: &SpaceId, name: &str) -> Option<String> {
    db.list_profiles(space).await.unwrap().into_iter().find(|p| p.kind == "custom_api" && p.name == name).map(|p| p.id)
}

/// Gives the space's seeded "kwant AI" Cloud's key, as a first start with the key in its env does.
async fn cloud_account(state: &AppState, space: &SpaceId) -> String {
    let id = named(&state.db, space, hosted_ai::ACCOUNT).await.expect("seeding made kwant AI");
    state.db.set_profile_key(&id, &ProfileKey(CLOUD_KEY.into())).await.unwrap();
    id
}

async fn bot(db: &Database, space: &SpaceId, name: &str, account: Option<&str>) -> String {
    let new = NewKwant {
        name: name.into(),
        title: "Helper".into(),
        persona_prompt: String::new(),
        soul: String::new(),
        avatar_sprite: "fox".into(),
        driver_type: "claude".into(),
        preferred_model: "auto".into(),
    };
    let id = db.create_kwant(space, &new).await.unwrap().id;
    if account.is_some() {
        db.set_kwant_binding(&id, Some(account), None).await.unwrap();
    }
    id
}

/// What a kwant leaves in its folder after a time on Cloud: two spaces, each with "kwant AI", and
/// in the second one an account of the person's own. Ana is kept on kwant AI, Ben on their own.
struct Folder {
    dir: PathBuf,
    ana: String,
    ben: String,
    own: String,
    tmp: TempDir,
}

async fn from_cloud() -> Folder {
    let tmp = tempdir().unwrap();
    let dir = tmp.path().join("data");
    let state = state(&dir, true).await;
    let second = new_space(&state.db, "Studio").await;
    hosted_ai::seed(&state).await;
    let first = cloud_account(&state, &SpaceId::default_space()).await;
    cloud_account(&state, &second).await;
    let own = account(&state.db, &second, "Gateway", "https://gateway.example.net/v1", OWN_KEY).await;
    let ana = bot(&state.db, &SpaceId::default_space(), "Ana", Some(&first)).await;
    let ben = bot(&state.db, &second, "Ben", Some(&own)).await;
    drop(state);
    Folder { dir, ana, ben, own, tmp }
}

// --- The real program on a folder ---------------------------------------------------------------

struct Kwant(Child);

impl Drop for Kwant {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

/// Starts `kwnt serve` on `dir`, waits until it answers, and stops it.
async fn start_once(home: &Path, dir: &Path, env: &[(&str, &str)]) {
    let (log, port) = (home.join("serve.log"), free_port());
    let out = std::fs::File::create(&log).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_kwnt"));
    for unset in ["KWNT_DOMAIN", "KWNT_HOSTED", "KWNT_AI_URL", "KWNT_AI_KEY", "KWNT_CLOUD_URL", "KWNT_CLOUD_TOKEN", "RUST_LOG"] {
        cmd.env_remove(unset);
    }
    cmd.args(["serve", "--no-laya"])
        .env("HOME", home)
        .env("KWNT_DATA_DIR", dir)
        .env("KWNT_HOST", "127.0.0.1")
        .env("KWNT_PORT", port.to_string())
        .env("KWNT_POCKET_PORT", free_port().to_string())
        .env("KWNT_BROWSER_CDP_URL", "http://127.0.0.1:9")
        .env("KWNT_UPDATE_CHECK", "off")
        .env("KWNT_SCHEDULER", "off")
        .envs(env.iter().copied())
        .stdin(Stdio::null())
        .stdout(out.try_clone().unwrap())
        .stderr(out);
    let mut kwant = Kwant(cmd.spawn().unwrap());
    let client = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(5)).build().unwrap();
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        if client.get(format!("http://127.0.0.1:{port}/api/health")).send().await.is_ok_and(|r| r.status() == 200) {
            return;
        }
        let up = kwant.0.try_wait().unwrap().is_none() && Instant::now() < end;
        assert!(up, "kwnt didn't start\n{}", std::fs::read_to_string(&log).unwrap_or_default());
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

async fn open(dir: &Path) -> SqliteConnection {
    SqliteConnectOptions::new().filename(dir.join("kwnt.db")).connect().await.unwrap()
}

/// Every Custom API account: its name, its address and its key.
async fn accounts(conn: &mut SqliteConnection) -> Vec<(String, String, String)> {
    sqlx::query_as(
        "SELECT p.name, COALESCE(e.base_url, ''), COALESCE(s.api_key, '') FROM llm_profiles p
         LEFT JOIN llm_profile_endpoints e ON e.profile_id = p.id
         LEFT JOIN llm_profile_secrets s ON s.profile_id = p.id
         WHERE p.kind = 'custom_api' ORDER BY p.name, e.base_url",
    )
    .fetch_all(conn)
    .await
    .unwrap()
}

fn row(name: &str, url: &str, key: &str) -> (String, String, String) {
    (name.into(), url.into(), key.into())
}

/// The account a bot is kept on.
async fn kept_on(conn: &mut SqliteConnection, bot: &str) -> Option<String> {
    sqlx::query_scalar("SELECT profile_id FROM kwants WHERE id = ?").bind(bot).fetch_one(conn).await.unwrap()
}

/// Every table and column with `text` anywhere in a value.
async fn holding(conn: &mut SqliteConnection, text: &str) -> Vec<String> {
    let columns: Vec<(String, String)> = sqlx::query_as(
        "SELECT m.name, c.name FROM sqlite_master m JOIN pragma_table_info(m.name) c
         WHERE m.type = 'table' AND m.sql NOT LIKE 'CREATE VIRTUAL%' ORDER BY m.name, c.cid",
    )
    .fetch_all(&mut *conn)
    .await
    .unwrap();
    assert!(columns.iter().any(|(t, c)| t == "llm_profile_secrets" && c == "api_key"), "the keys' table is looked at");
    let mut found = Vec::new();
    for (table, column) in columns {
        let sql = format!("SELECT COUNT(*) FROM \"{table}\" WHERE instr(CAST(\"{column}\" AS TEXT), ?) > 0");
        let n: i64 = sqlx::query_scalar(&sql).bind(text).fetch_one(&mut *conn).await.unwrap();
        if n > 0 {
            found.push(format!("{table}.{column}"));
        }
    }
    found
}

/// The accounts (not This machine), their addresses and keys, and the bots' ties to them, row by row.
async fn accounts_dump(conn: &mut SqliteConnection) -> Vec<String> {
    let mut all = Vec::new();
    for sql in [
        "SELECT 'account ' || id || ' ' || space_id || ' ' || engine || ' ' || kind || ' ' || name || ' ' || priority || ' ' || enabled || ' ' || is_default FROM llm_profiles WHERE kind <> 'system' ORDER BY id",
        "SELECT 'address ' || profile_id || ' ' || protocol || ' ' || base_url || ' ' || COALESCE(model, '') FROM llm_profile_endpoints ORDER BY profile_id",
        "SELECT 'key ' || profile_id || ' ' || api_key FROM llm_profile_secrets ORDER BY profile_id",
        "SELECT 'bot ' || id || ' ' || COALESCE(profile_id, '') FROM kwants ORDER BY id",
    ] {
        all.extend(sqlx::query_scalar::<_, String>(sql).fetch_all(&mut *conn).await.unwrap());
    }
    all
}

// --- After leaving ------------------------------------------------------------------------------

#[tokio::test]
async fn a_kwant_that_left_cloud_keeps_no_kwant_ai_account_key_or_address() {
    let f = from_cloud().await;
    let mut db = open(&f.dir).await;
    assert_eq!(accounts(&mut db).await.iter().filter(|a| **a == row("kwant AI", GATEWAY, CLOUD_KEY)).count(), 2, "one in each space");
    assert!(kept_on(&mut db, &f.ana).await.is_some());
    assert_eq!(holding(&mut db, CLOUD_KEY).await, ["llm_profile_secrets.api_key"]);
    drop(db);

    start_once(f.tmp.path(), &f.dir, &[]).await;
    let mut db = open(&f.dir).await;
    assert_eq!(accounts(&mut db).await, [row("Gateway", "https://gateway.example.net/v1", OWN_KEY)], "only the person's own is left");
    assert_eq!(holding(&mut db, CLOUD_KEY).await, Vec::<String>::new(), "the key is nowhere");
    assert_eq!(holding(&mut db, "ai.kwant.si").await, Vec::<String>::new(), "nor the address");
    assert_eq!(kept_on(&mut db, &f.ana).await, None, "a bot kept on it goes back to its engine's accounts");
    assert_eq!(kept_on(&mut db, &f.ben).await.as_ref(), Some(&f.own), "a bot kept on another account stays there");
    let before = accounts_dump(&mut db).await;
    drop(db);

    start_once(f.tmp.path(), &f.dir, &[]).await;
    assert_eq!(accounts_dump(&mut open(&f.dir).await).await, before, "a second start changes nothing");
}

#[tokio::test]
async fn the_gateway_is_the_one_this_kwant_is_set_to() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path().join("data");
    let db = Database::init(&dir).await.unwrap();
    // The name's case never matters: seeding takes such an account over on Cloud
    account(&db, &SpaceId::default_space(), "Kwant ai", "http://127.0.0.1:9/v1", CLOUD_KEY).await;
    let other = new_space(&db, "Studio").await;
    account(&db, &other, "kwant AI", "http://127.0.0.1:10/v1", OWN_KEY).await;
    drop(db);

    start_once(tmp.path(), &dir, &[("KWNT_AI_URL", "http://127.0.0.1:9/v1")]).await;
    assert_eq!(accounts(&mut open(&dir).await).await, [row("kwant AI", "http://127.0.0.1:10/v1", OWN_KEY)]);
}

#[tokio::test]
async fn an_own_account_with_the_same_name_or_the_same_address_stays() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path().join("data");
    let db = Database::init(&dir).await.unwrap();
    let space = SpaceId::default_space();
    account(&db, &space, "kwant AI", "https://gateway.example.net/v1", OWN_KEY).await;
    account(&db, &space, "My gateway", GATEWAY, OWN_KEY).await;
    drop(db);
    let before = accounts_dump(&mut open(&dir).await).await;

    start_once(tmp.path(), &dir, &[]).await;
    let mut db = open(&dir).await;
    assert_eq!(accounts(&mut db).await, [row("My gateway", GATEWAY, OWN_KEY), row("kwant AI", "https://gateway.example.net/v1", OWN_KEY)]);
    assert_eq!(accounts_dump(&mut db).await, before);
}

#[tokio::test]
async fn on_cloud_every_space_keeps_its_kwant_ai() {
    let f = from_cloud().await;
    let before = accounts_dump(&mut open(&f.dir).await).await;
    start_once(f.tmp.path(), &f.dir, &[("KWNT_HOSTED", "1"), ("KWNT_AI_URL", GATEWAY)]).await;
    assert_eq!(accounts_dump(&mut open(&f.dir).await).await, before);
}

// --- A space moved away -------------------------------------------------------------------------

struct Side {
    app: Router,
    state: AppState,
    _tmp: TempDir,
}

async fn side(hosted: bool) -> Side {
    let tmp = tempdir().unwrap();
    let state = state(tmp.path(), hosted).await;
    Side { app: create_router(state.clone()), state, _tmp: tmp }
}

/// The person's own server, on a loopback port.
async fn server() -> (AppState, String, TempDir) {
    let tmp = tempdir().unwrap();
    let mut state = state(tmp.path(), false).await;
    state.api_token = Arc::new(ApiToken::for_tests(SERVER_TOKEN, Require::Always, state.config.port));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let app = create_router(state.clone());
    tokio::spawn(async move {
        let _ = axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await;
    });
    (state, url, tmp)
}

async fn call(s: &Side, method: &str, uri: &str, body: Value) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {}", s.state.api_token.reveal()));
    let body = if body.is_null() { Body::empty() } else { Body::from(body.to_string()) };
    let resp = s.app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

/// Moves `space` to the server at `url` with its keys sealed, and returns how the move ended.
async fn move_sealed(from: &Side, space: &SpaceId, url: &str) -> Value {
    let resp = reqwest::Client::new().post(format!("{url}/api/signin/links")).bearer_auth(SERVER_TOKEN).send().await.unwrap();
    let link: Value = resp.json().await.unwrap();
    let link = format!("{url}/#kwnt_token={}", link["code"].as_str().unwrap());
    let (st, added) = call(from, "POST", "/api/move/servers", json!({ "link": link })).await;
    assert_eq!(st, StatusCode::CREATED, "{added}");
    let ask = json!({ "server": added["id"], "keys": "send_encrypted" });
    let (st, started) = call(from, "POST", &format!("/api/spaces/{}/move/start", space.as_str()), ask).await;
    assert_eq!(st, StatusCode::ACCEPTED, "{started}");
    let mut last = Value::Null;
    for _ in 0..600 {
        last = call(from, "GET", &format!("/api/spaces/{}/move/status", space.as_str()), Value::Null).await.1;
        if matches!(last["state"].as_str(), Some("done" | "failed" | "stopped")) {
            assert_eq!(last["state"], "done", "{last}");
            return last;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the move didn't end: {last}");
}

/// The Custom API accounts that landed in the server's copy of the space.
async fn landed(server: &AppState, end: &Value) -> Vec<(String, String, String)> {
    let space = SpaceId::new(end["server_space_id"].as_str().unwrap());
    let mut all = Vec::new();
    for p in server.db.list_profiles(&space).await.unwrap().into_iter().filter(|p| p.kind == "custom_api") {
        let url = server.db.get_profile_endpoint(&p.id).await.unwrap().map(|e| e.base_url).unwrap_or_default();
        let key = server.db.get_profile_key(&p.id).await.unwrap().map(|k| k.0.clone()).unwrap_or_default();
        all.push(row(&p.name, &url, &key));
    }
    all.sort();
    all
}

#[tokio::test]
async fn a_space_moved_away_from_cloud_leaves_kwant_ai_behind() {
    let (cloud, (own, url, _tmp)) = (side(true).await, server().await);
    let space = new_space(&cloud.state.db, "Studio").await;
    hosted_ai::seed(&cloud.state).await;
    let id = cloud_account(&cloud.state, &space).await;
    bot(&cloud.state.db, &space, "Ana", Some(&id)).await;
    account(&cloud.state.db, &space, "Gateway", "https://gateway.example.net/v1", OWN_KEY).await;

    let end = move_sealed(&cloud, &space, &url).await;
    assert_eq!(landed(&own, &end).await, [row("Gateway", "https://gateway.example.net/v1", OWN_KEY)], "{end}");
    assert_eq!((&end["keys"]["sent"], &end["keys"]["opened"]), (&json!(1), &json!(1)), "{end}");
    assert_eq!(end["keys"]["left"], json!([{ "kind": "account key", "name": "kwant AI (custom)" }]), "named as a key that stayed: {end}");
    let mut db = open(&own.config.data_dir).await;
    assert_eq!(holding(&mut db, CLOUD_KEY).await, Vec::<String>::new(), "Cloud's key never got there");
    let bots = own.db.list_kwants(&SpaceId::new(end["server_space_id"].as_str().unwrap())).await.unwrap();
    assert_eq!(bots.len(), 1);
    assert_eq!(kept_on(&mut db, &bots[0].id).await, None, "the bot came along, kept on no account");
}

#[tokio::test]
async fn a_space_moved_from_an_own_kwant_takes_every_account_along() {
    let (mac, (own, url, _tmp)) = (side(false).await, server().await);
    let space = new_space(&mac.state.db, "Studio").await;
    account(&mac.state.db, &space, "kwant AI", "https://ai.example.net/v1", OWN_KEY).await;
    account(&mac.state.db, &space, "Gateway", "https://gateway.example.net/v1", OWN_KEY).await;

    let end = move_sealed(&mac, &space, &url).await;
    let both = [row("Gateway", "https://gateway.example.net/v1", OWN_KEY), row("kwant AI", "https://ai.example.net/v1", OWN_KEY)];
    assert_eq!(landed(&own, &end).await, both, "{end}");
    assert_eq!((&end["keys"]["sent"], &end["keys"]["left"]), (&json!(2), &json!([])), "{end}");
}
