//! kwant Life's own Composio reader (onboarding spec §5, slice G1e): the read allowlist and the
//! send list, one item per call, Life's own Composio user and sessions, the monthly read budget
//! (§5.8), the Life key sheet and the link/status routes, and the Cloud flag (env
//! `KWNT_LIFE_COMPOSIO_KEY`). A fake Composio API (`tests/life_fake`) stands in for the real one;
//! nothing here reaches the network beyond 127.0.0.1.

mod common;
mod life_fake;

use axum::{http::StatusCode, Router};
use chrono::{DateTime, TimeZone, Utc};
use common::call;
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{spaces::{SpaceId, DEFAULT_SPACE_ID as DEF}, Database},
    life::composio::{self as lc, LifeCall, LifeComposioError},
    life::sources::Kind,
    mcp::composio::{space_user_id, ComposioApi},
    router::LayaRouter,
    sandbox::credentials::CredentialStore,
    server::{create_router, AppState},
    tools::ToolRunner,
};
use life_fake::{hits, Shared};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use tempfile::{tempdir, TempDir};

/// A Life project key (self-hosted, saved by the key sheet).
const LIFE_KEY: &str = "ak_LifeOwnProjectKey0123456789";
/// kwant Cloud's Life project key (env).
const ENV_KEY: &str = "ak_CloudLifeEnvKey5566778899";
const ENV_VAR: &str = "KWNT_LIFE_COMPOSIO_KEY";
/// Tests that touch this process's environment take turns.
static ENV_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

const TOOLKITS: [(Kind, &str); 3] = [(Kind::ComposioGmail, "gmail"), (Kind::ComposioCalendar, "googlecalendar"), (Kind::ComposioNotion, "notion")];
const COMPOSIO_KINDS: [Kind; 5] = [Kind::ComposioGmail, Kind::ComposioCalendar, Kind::ComposioNotion, Kind::ComposioOutlookMail, Kind::ComposioOutlookCalendar];

fn fixture(toolkit: &str) -> Vec<String> {
    let path = format!("{}/tests/fixtures/life_composio/{toolkit}_tools.json", env!("CARGO_MANIFEST_DIR"));
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(v["toolkit"], toolkit, "{path}");
    let slugs: Vec<String> = v["items"].as_array().unwrap().iter().map(|i| i["slug"].as_str().unwrap().to_string()).collect();
    assert!(slugs.len() >= 5, "{path} holds the toolkit's full list");
    slugs
}

fn leak(s: &str) -> &'static str {
    Box::leak(s.to_string().into_boxed_str())
}

fn read(slug: &'static str) -> LifeCall {
    LifeCall { slug, args: json!({}) }
}

/// Life's executor against the fake, on its own database.
struct Bench {
    api: ComposioApi,
    db: Database,
    fake: Shared,
    _tmp: TempDir,
}

impl Bench {
    async fn new() -> Bench {
        let (url, fake) = life_fake::start().await;
        let tmp = tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        Bench { api: ComposioApi::new(&url), db, fake, _tmp: tmp }
    }

    fn life<'a>(&'a self, user: &'a str, cap: i64, now: DateTime<Utc>) -> lc::Life<'a> {
        lc::Life { api: &self.api, db: &self.db, key: LIFE_KEY, user, space: DEF, reads_cap: cap, now }
    }
}

const USER: &str = "kwant-life-0a1b2c3d-spc_default";

/// A kwant with the fake Composio, hosted or self-hosted.
struct Kwant {
    app: Router,
    state: AppState,
    fake: Shared,
    tmp: TempDir,
}

async fn kwant(hosted: bool, env_key: Option<&str>) -> Kwant {
    common::no_network_scans();
    let (url, fake) = life_fake::start().await;
    let tmp = tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    let mut config = Config { data_dir: tmp.path().to_path_buf(), hosted, ..Config::default() };
    if let Some(k) = env_key {
        std::env::set_var(ENV_VAR, k);
        config.take_cloud_env();
        config.hosted = hosted;
    }
    let mut state =
        AppState::new(config.clone(), db, ToolRunner::new(tmp.path().join("workspace")), PermissionBroker::new(), LayaRouter::new(config.laya_url.clone()));
    state.composio_api = Arc::new(ComposioApi::new(&url));
    Kwant { app: create_router(state.clone()), state, fake, tmp }
}

async fn save_life_key(k: &Kwant, key: &str) {
    let store: &dyn CredentialStore = k.state.credentials.as_ref();
    store.save(kwnt::life::VAULT_OWNER, lc::KEY_ORIGIN, lc::KEY_NAME, key).await.unwrap();
}

fn session_creates(f: &Shared) -> Vec<life_fake::Seen> {
    hits(f).into_iter().filter(|s| s.method == "POST" && s.path == "/api/v3.1/tool_router/session").collect()
}

/// Every file under `dir`, with its bytes.
fn files(dir: &std::path::Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                todo.push(p);
            } else if let Ok(bytes) = std::fs::read(&p) {
                out.push((p, bytes));
            }
        }
    }
    out
}

fn contains(hay: &[u8], needle: &str) -> bool {
    hay.windows(needle.len()).any(|w| w == needle.as_bytes())
}

// --- §5.4 ------------------------------------------------------------------------------------

#[tokio::test]
async fn allowlist_refuses_everything_else() {
    let b = Bench::new().await;
    let now = Utc::now();
    let life = b.life(USER, 3000, now);
    for (kind, toolkit) in TOOLKITS {
        let slugs = fixture(toolkit);
        let allowed = lc::allowed_slugs(kind);
        assert!(!allowed.is_empty(), "{toolkit}: Life reads something");
        for a in allowed {
            assert!(slugs.iter().any(|s| s == a), "{a} is pinned in the {toolkit} fixture");
            assert!(lc::allowed(kind, a));
        }
        let mut refused = 0;
        for s in slugs.iter().filter(|s| !allowed.contains(&s.as_str())) {
            assert!(!lc::allowed(kind, s), "{s}");
            assert_eq!(lc::run(&life, kind, Some("sess_1"), read(leak(s))).await, Err(LifeComposioError::Refused), "{s}");
            assert_eq!(lc::run(&life, kind, None, read(leak(s))).await, Err(LifeComposioError::Refused), "{s}");
            refused += 1;
        }
        assert!(refused > 0, "{toolkit}");
    }
    assert!(hits(&b.fake).is_empty(), "no request for a refused slug: {:?}", hits(&b.fake));
    assert_eq!(b.db.life_composio_calls(DEF, now).await.unwrap(), (0, 0), "a refusal claims no read");
}

#[test]
fn no_write_verbs_in_allowlist() {
    const VERBS: [&str; 14] = ["SEND", "CREATE", "UPDATE", "DELETE", "PATCH", "MOVE", "INVITE", "TRASH", "DRAFT", "REPLY", "FORWARD", "MODIFY", "ARCHIVE", "LABEL"];
    for kind in COMPOSIO_KINDS {
        assert!(!lc::allowed_slugs(kind).is_empty(), "{} has its read list", kind.as_str());
    }
    for (kind, slugs) in lc::ALLOWED {
        assert!(kind.is_composio(), "{}", kind.as_str());
        for s in *slugs {
            assert!(!VERBS.iter().any(|v| s.contains(v)), "{s} in ALLOWED looks like a write");
            assert!(kwnt::mcp::composio::valid_tool_slug(s), "{s}");
        }
    }
    assert_eq!(lc::allowed_slugs(Kind::Ics), &[] as &[&str]);
    assert_eq!(lc::allowed_slugs(Kind::NotionToken), &[] as &[&str]);
}

#[test]
fn send_after_yes_is_exactly() {
    let got: Vec<(Kind, Vec<&str>)> = lc::SEND_AFTER_YES.iter().map(|(k, s)| (*k, s.to_vec())).collect();
    assert_eq!(
        got,
        vec![
            (Kind::ComposioGmail, vec!["GMAIL_SEND_EMAIL", "GMAIL_REPLY_TO_THREAD"]),
            (Kind::ComposioCalendar, vec!["GOOGLECALENDAR_CREATE_EVENT"]),
        ],
        "a new write is a reviewed change of this test"
    );
    for (kind, slugs) in lc::SEND_AFTER_YES {
        for s in *slugs {
            assert!(lc::send_allowed(*kind, s));
            assert!(COMPOSIO_KINDS.iter().all(|k| !lc::allowed(*k, s)), "{s} is never a read");
            assert!(lc::ALLOWED.iter().all(|(_, read)| !read.contains(s)), "{s} is not in ALLOWED");
        }
    }
    assert!(!lc::send_allowed(Kind::ComposioCalendar, "GMAIL_SEND_EMAIL"), "each send stays with its kind");
    assert!(!lc::send_allowed(Kind::ComposioGmail, "GMAIL_FETCH_EMAILS"));
}

#[tokio::test]
async fn read_run_refuses_send_slugs() {
    let b = Bench::new().await;
    let life = b.life(USER, 3000, Utc::now());
    assert!(!lc::SEND_AFTER_YES.is_empty());
    for (kind, slugs) in lc::SEND_AFTER_YES {
        for s in *slugs {
            for k in COMPOSIO_KINDS {
                assert_eq!(lc::run(&life, k, Some("sess_1"), read(s)).await, Err(LifeComposioError::Refused), "{} {s}", kind.as_str());
            }
        }
    }
    assert!(hits(&b.fake).is_empty(), "the read path never sends: {:?}", hits(&b.fake));
    // The same path reads
    let ran = lc::run(&life, Kind::ComposioGmail, Some("sess_1"), read("GMAIL_FETCH_EMAILS")).await.unwrap();
    assert_eq!(ran.data, json!({"slug": "GMAIL_FETCH_EMAILS"}));
    assert_eq!(hits(&b.fake).len(), 1);
}

#[tokio::test]
async fn kind_cannot_borrow_another_kinds_slug() {
    let b = Bench::new().await;
    let life = b.life(USER, 3000, Utc::now());
    for (kind, slug) in [
        (Kind::ComposioNotion, "GMAIL_FETCH_EMAILS"),
        (Kind::ComposioCalendar, "NOTION_GET_PAGE_MARKDOWN"),
        (Kind::ComposioGmail, "GOOGLECALENDAR_EVENTS_LIST"),
        (Kind::ComposioOutlookMail, "GMAIL_FETCH_MESSAGE_BY_MESSAGE_ID"),
    ] {
        assert!(!lc::allowed(kind, slug));
        assert_eq!(lc::run(&life, kind, Some("sess_1"), read(slug)).await, Err(LifeComposioError::Refused), "{} {slug}", kind.as_str());
    }
    assert!(hits(&b.fake).is_empty());
    assert!(lc::run(&life, Kind::ComposioNotion, Some("sess_1"), read("NOTION_GET_PAGE_MARKDOWN")).await.is_ok());
    assert_eq!(hits(&b.fake).len(), 1);
}

#[tokio::test]
async fn one_item_per_call() {
    let b = Bench::new().await;
    let life = b.life(USER, 3000, Utc::now());
    let args = json!({"query": "newer_than:14d", "max_results": 50, "include_payload": false});
    let ran = lc::run(&life, Kind::ComposioGmail, None, LifeCall { slug: "GMAIL_FETCH_EMAILS", args: args.clone() }).await.unwrap();
    let seen = hits(&b.fake);
    let executes: Vec<_> = seen.iter().filter(|s| s.path.ends_with("/execute")).collect();
    assert_eq!(executes.len(), 1, "{seen:?}");
    assert_eq!(executes[0].path, format!("/api/v3.1/tool_router/session/{}/execute", ran.session_id));
    assert_eq!(executes[0].body, json!({"tool_slug": "GMAIL_FETCH_EMAILS", "arguments": args}), "exactly one slug, no inner slug");
    assert_eq!(executes[0].key, LIFE_KEY);
    for s in &seen {
        assert!(!s.body.to_string().contains("MULTI_EXECUTE"), "{s:?}");
        assert!(!s.path.contains("multi"), "{s:?}");
    }
    // A stale session is made again once, and the read is still one call of the budget
    b.fake.lock().unwrap().stale.insert(ran.session_id.clone());
    let again = lc::run(&life, Kind::ComposioGmail, Some(&ran.session_id), read("GMAIL_FETCH_EMAILS")).await.unwrap();
    assert_ne!(again.session_id, ran.session_id);
    assert_eq!(b.db.life_composio_calls(DEF, life.now).await.unwrap(), (2, 0));
}

#[tokio::test]
async fn life_user_is_not_the_bots_user() {
    let b = Bench::new().await;
    let install = lc::install_id(&b.db).await.unwrap();
    let user = lc::life_user(&install, DEF);
    assert_ne!(user, space_user_id(DEF));
    assert!(user.starts_with("kwant-life-"), "{user}");
    lc::run(&b.life(&user, 3000, Utc::now()), Kind::ComposioGmail, None, read("GMAIL_FETCH_EMAILS")).await.unwrap();
    let created = session_creates(&b.fake);
    assert_eq!(created.len(), 1);
    assert_eq!(created[0].body["user_id"], json!(user));

    // The link route: Life's user, Life's key
    let k = kwant(false, None).await;
    save_life_key(&k, LIFE_KEY).await;
    let (s, v) = call(&k.app, "POST", "/api/life/composio/gmail/link", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["url"], "https://connect.composio.dev/link/lk_1");
    let install = k.state.db.get_setting(lc::INSTALL_SETTING).await.unwrap().expect("an install id");
    let created = session_creates(&k.fake);
    assert_eq!(created.len(), 1, "{:?}", hits(&k.fake));
    assert_eq!(created[0].body["user_id"], json!(format!("kwant-life-{install}-{DEF}")));
    assert_ne!(created[0].body["user_id"], json!(space_user_id(DEF)));
    assert!(hits(&k.fake).iter().all(|h| h.key == LIFE_KEY));
    let (s, v) = call(&k.app, "GET", "/api/life/composio/gmail/status", None).await;
    assert_eq!((s, v["connected"].clone()), (StatusCode::OK, json!(false)), "{v}");
    k.fake.lock().unwrap().connected.insert((format!("kwant-life-{install}-{DEF}"), "gmail".into()));
    let (s, v) = call(&k.app, "GET", "/api/life/composio/gmail/status", None).await;
    assert_eq!((s, v["connected"].clone()), (StatusCode::OK, json!(true)), "{v}");
    let (s, v) = call(&k.app, "GET", "/api/life/composio/slack/status", None).await;
    assert_eq!((s, v["code"].as_str()), (StatusCode::NOT_FOUND, Some("unknown_app")), "{v}");
}

#[tokio::test]
async fn read_session_enables_only_allowed() {
    let b = Bench::new().await;
    let life = b.life(USER, 3000, Utc::now());
    for (kind, toolkit) in TOOLKITS {
        lc::run(&life, kind, None, read(lc::allowed_slugs(kind)[0])).await.unwrap();
        let body = session_creates(&b.fake).pop().unwrap().body;
        assert_eq!(body["user_id"], USER);
        assert_eq!(body["toolkits"]["enable"], json!([toolkit]), "{body}");
        assert_eq!(body["tools"], json!({toolkit: {"enable": lc::allowed_slugs(kind)}}), "{body}");
        assert_eq!(body["manage_connections"]["enable"], json!(false), "{body}");
        for (_, sends) in lc::SEND_AFTER_YES {
            for s in *sends {
                assert!(!body.to_string().contains(s), "{s}: {body}");
            }
        }
    }
}

// --- §5.8 ------------------------------------------------------------------------------------

#[tokio::test]
async fn budget_claimed_before_call() {
    let b = Bench::new().await;
    let now = Utc::now();
    let life = b.life(USER, 2, now);
    for _ in 0..2 {
        lc::run(&life, Kind::ComposioGmail, Some("sess_1"), read("GMAIL_FETCH_EMAILS")).await.unwrap();
    }
    assert_eq!(lc::run(&life, Kind::ComposioGmail, Some("sess_1"), read("GMAIL_FETCH_EMAILS")).await, Err(LifeComposioError::Budget));
    assert_eq!(hits(&b.fake).len(), 2, "the third read made no request");
    assert_eq!(b.db.life_composio_calls(DEF, now).await.unwrap(), (2, 0));
    assert_eq!(LifeComposioError::Budget.message(), "I've read a lot this month; I'll look again on the 1st.");
    assert_eq!(LifeComposioError::Budget.status(), "waiting");

    let none = Bench::new().await;
    assert_eq!(lc::run(&none.life(USER, 0, now), Kind::ComposioGmail, Some("sess_1"), read("GMAIL_FETCH_EMAILS")).await, Err(LifeComposioError::Budget));
    assert!(hits(&none.fake).is_empty());

    // The caps: 3000 self-hosted, 500 on Cloud unless the env says otherwise
    let mut config = Config::default();
    assert_eq!(lc::reads_cap(&config), 3000);
    config.hosted = true;
    assert_eq!(lc::reads_cap(&config), 500);
    config.life_composio_reads_per_month = Some(42);
    assert_eq!(lc::reads_cap(&config), 42);
}

#[tokio::test]
async fn budget_resets_monthly() {
    let b = Bench::new().await;
    let dec = Utc.with_ymd_and_hms(2026, 12, 31, 23, 59, 0).unwrap();
    let jan = Utc.with_ymd_and_hms(2027, 1, 1, 0, 0, 30).unwrap();
    assert_eq!(kwnt::db::life_composio::budget_month(dec), "2026-12");
    assert_eq!(kwnt::db::life_composio::budget_month(jan), "2027-01");
    lc::run(&b.life(USER, 1, dec), Kind::ComposioGmail, Some("sess_1"), read("GMAIL_FETCH_EMAILS")).await.unwrap();
    assert_eq!(lc::run(&b.life(USER, 1, dec), Kind::ComposioGmail, Some("sess_1"), read("GMAIL_FETCH_EMAILS")).await, Err(LifeComposioError::Budget));
    lc::run(&b.life(USER, 1, jan), Kind::ComposioGmail, Some("sess_1"), read("GMAIL_FETCH_EMAILS")).await.unwrap();
    assert_eq!(b.db.life_composio_calls(DEF, dec).await.unwrap(), (1, 0));
    assert_eq!(b.db.life_composio_calls(DEF, jan).await.unwrap(), (1, 0));
    assert_eq!(hits(&b.fake).len(), 2);
}

// --- §5.1 ------------------------------------------------------------------------------------

#[tokio::test]
async fn life_user_has_install_id() {
    let b = Bench::new().await;
    let id = lc::install_id(&b.db).await.unwrap();
    assert_eq!(id.len(), 8, "{id}");
    assert!(id.chars().all(|c| c.is_ascii_hexdigit()), "{id}");
    assert_eq!(lc::install_id(&b.db).await.unwrap(), id, "made once");
    assert_eq!(b.db.get_setting(lc::INSTALL_SETTING).await.unwrap().as_deref(), Some(id.as_str()));
    assert_eq!(lc::life_user(&id, "spc_x"), format!("kwant-life-{id}-spc_x"));
    let other = Bench::new().await;
    assert_ne!(lc::install_id(&other.db).await.unwrap(), id, "two installs, two users");
}

#[tokio::test]
async fn life_sessions_not_in_bots_session_setting() {
    let k = kwant(false, None).await;
    save_life_key(&k, LIFE_KEY).await;
    let (s, v) = call(&k.app, "POST", "/api/life/composio/googlecalendar/link", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let install = lc::install_id(&k.state.db).await.unwrap();
    let user = lc::life_user(&install, DEF);
    let lc::KeySource::Vault(key) = lc::key(&k.state).await else { panic!("Life's key comes from the vault") };
    let life = lc::Life { api: &k.state.composio_api, db: &k.state.db, key: &key, user: &user, space: DEF, reads_cap: 10, now: Utc::now() };
    lc::run(&life, Kind::ComposioCalendar, None, read("GOOGLECALENDAR_EVENTS_LIST")).await.unwrap();
    assert_eq!(session_creates(&k.fake).len(), 2);
    assert_eq!(k.state.db.get_setting(&format!("composio_session:{DEF}")).await.unwrap(), None, "the bots' session setting is untouched");
    assert!(k.state.db.list_mcp_servers(&SpaceId::default_space()).await.unwrap().is_empty());
}

#[tokio::test]
async fn forget_clears_life_composio_calls() {
    let tmp = tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    let now = Utc::now();
    let other = SpaceId::new("spc_other");
    assert!(db.life_composio_claim_read(DEF, 10, now).await.unwrap());
    db.life_composio_count_send(DEF, now).await.unwrap();
    assert!(db.life_composio_claim_read(other.as_str(), 10, now).await.unwrap());
    assert_eq!(db.life_composio_calls(DEF, now).await.unwrap(), (1, 1));
    db.life_forget(&SpaceId::default_space()).await.unwrap();
    assert_eq!(db.life_composio_calls(DEF, now).await.unwrap(), (0, 0), "Forget clears this space's counts");
    assert_eq!(db.life_composio_calls(other.as_str(), now).await.unwrap(), (1, 0), "another space keeps its own");
}

#[tokio::test]
async fn life_key_never_in_mcp_headers_or_cli_config() {
    let k = kwant(false, None).await;
    let (s, v) = call(&k.app, "PUT", "/api/life/composio/key", Some(json!({"key": format!("  {LIFE_KEY}  ")}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["saved"], true);
    assert!(!v.to_string().contains(LIFE_KEY), "{v}");
    assert_eq!(lc::key(&k.state).await.secret(), Some(LIFE_KEY), "trimmed and kept in the vault");
    for app in ["gmail", "notion"] {
        let (s, v) = call(&k.app, "POST", &format!("/api/life/composio/{app}/link"), None).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        let (s, v) = call(&k.app, "GET", &format!("/api/life/composio/{app}/status"), None).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        assert!(!v.to_string().contains(LIFE_KEY));
    }
    let (_, servers) = call(&k.app, "GET", "/api/mcp/servers", None).await;
    assert_eq!(servers, json!([]), "Life's key makes no MCP server");
    assert!(k.state.db.all_mcp_server_values().await.unwrap().is_empty());
    assert_eq!(k.state.db.get_setting(&format!("composio_session:{DEF}")).await.unwrap(), None);
    let (_, list) = call(&k.app, "GET", "/api/connections", None).await;
    assert!(!list.to_string().contains(LIFE_KEY));
    for (path, bytes) in files(k.tmp.path()) {
        assert!(!contains(&bytes, LIFE_KEY), "{} holds Life's key in the clear", path.display());
    }
    assert!(hits(&k.fake).iter().all(|h| h.key == LIFE_KEY), "every Composio call used Life's key");
}

// --- The key sheet and the Cloud flag --------------------------------------------------------

#[tokio::test]
async fn hosted_without_env_key_shows_link_routes_only() {
    let _env = ENV_LOCK.lock().await;
    std::env::remove_var(ENV_VAR);
    let k = kwant(true, None).await;
    assert!(k.state.config.life_composio_key.is_none());
    for (method, uri) in [("POST", "/api/life/composio/gmail/link"), ("GET", "/api/life/composio/gmail/status"), ("POST", "/api/life/composio/notion/link")] {
        let (s, v) = call(&k.app, method, uri, None).await;
        assert_eq!((s, v["code"].as_str()), (StatusCode::CONFLICT, Some("cloud_off")), "{uri}: {v}");
    }
    let (s, _) = call(&k.app, "PUT", "/api/life/composio/key", Some(json!({"key": LIFE_KEY}))).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "no key sheet on Cloud");
    assert!(hits(&k.fake).is_empty(), "{:?}", hits(&k.fake));
    let (s, v) = call(&k.app, "GET", "/api/life/sources", None).await;
    assert_eq!(s, StatusCode::OK, "Life itself still works: {v}");

    // With the env key: the same routes link, with kwant Cloud's Life project
    let k = kwant(true, Some(ENV_KEY)).await;
    let (s, v) = call(&k.app, "POST", "/api/life/composio/gmail/link", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(v["url"].as_str().unwrap().starts_with("https://connect.composio.dev/"), "{v}");
    let (s, v) = call(&k.app, "GET", "/api/life/composio/gmail/status", None).await;
    assert_eq!((s, v["connected"].clone()), (StatusCode::OK, json!(false)), "{v}");
    let seen = hits(&k.fake);
    assert!(!seen.is_empty() && seen.iter().all(|h| h.key == ENV_KEY), "{seen:?}");
    let (s, _) = call(&k.app, "PUT", "/api/life/composio/key", Some(json!({"key": LIFE_KEY}))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn hosted_key_route_404() {
    let k = kwant(true, None).await;
    let (s, _) = call(&k.app, "PUT", "/api/life/composio/key", Some(json!({"key": LIFE_KEY}))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = call(&k.app, "DELETE", "/api/life/composio/key", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let store: &dyn CredentialStore = k.state.credentials.as_ref();
    assert!(store.list(kwnt::life::VAULT_OWNER).await.unwrap().is_empty());
    assert!(hits(&k.fake).is_empty());

    // Self-hosted: the sheet is there, takes only a project key, and checks it with Composio
    let k = kwant(false, None).await;
    let (s, v) = call(&k.app, "PUT", "/api/life/composio/key", Some(json!({"key": "ck_ConnectKeyNotForLife01234"}))).await;
    assert_eq!((s, v["code"].as_str()), (StatusCode::UNPROCESSABLE_ENTITY, Some("needs_project_key")), "{v}");
    let (s, v) = call(&k.app, "PUT", "/api/life/composio/key", Some(json!({"key": ""}))).await;
    assert_eq!((s, v["code"].as_str()), (StatusCode::BAD_REQUEST, Some("needs_key")), "{v}");
    let (s, v) = call(&k.app, "PUT", "/api/life/composio/key", Some(json!({"key": "ak_badLifeKey0123456789"}))).await;
    assert_eq!((s, v["code"].as_str()), (StatusCode::CONFLICT, Some("key_refused")), "{v}");
    assert!(!v.to_string().contains("ak_badLifeKey"), "{v}");
    assert!(matches!(lc::key(&k.state).await, lc::KeySource::None { reason: "needs_key" }));
    let (s, v) = call(&k.app, "POST", "/api/life/composio/gmail/link", None).await;
    assert_eq!((s, v["code"].as_str()), (StatusCode::CONFLICT, Some("needs_key")), "{v}");
    let (s, v) = call(&k.app, "PUT", "/api/life/composio/key", Some(json!({"key": LIFE_KEY}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(matches!(lc::key(&k.state).await, lc::KeySource::Vault(_)));
    let (s, v) = call(&k.app, "DELETE", "/api/life/composio/key", None).await;
    assert_eq!((s, v["removed"].clone()), (StatusCode::OK, json!(true)), "{v}");
    assert!(matches!(lc::key(&k.state).await, lc::KeySource::None { reason: "needs_key" }));
}

/// The onboarding answer (G1a) says what Life's key (G1e) says: quick connect opens once a key is
/// saved and closes when it goes. The key itself is never in the answer.
#[tokio::test]
async fn onboarding_says_what_lifes_key_says() {
    let _env = ENV_LOCK.lock().await;
    async fn quick(k: &Kwant) -> (Value, Option<Value>) {
        let (s, v) = call(&k.app, "GET", "/api/life/onboarding", None).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        assert!(!v.to_string().contains(LIFE_KEY) && !v.to_string().contains(ENV_KEY), "{v}");
        let gmail = v["tiles"].as_array().unwrap().iter().find(|t| t["id"] == "gmail").map(|t| t["state"].clone());
        (v["can_quick_connect"].clone(), gmail)
    }
    let none = |reason: &str| json!({"mode": "none", "reason": reason});
    let open = |mode: &str| json!({"mode": mode, "reason": null});

    let k = kwant(false, None).await;
    assert_eq!(quick(&k).await, (none("needs_key"), Some(json!("needs_key"))));
    let (s, v) = call(&k.app, "PUT", "/api/life/composio/key", Some(json!({"key": LIFE_KEY}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(quick(&k).await, (open("vault"), Some(json!("not_connected"))));
    let (s, v) = call(&k.app, "DELETE", "/api/life/composio/key", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(quick(&k).await, (none("needs_key"), Some(json!("needs_key"))));

    // Cloud: off, with its quick tiles hidden, until kwant's own Life project key is set
    assert_eq!(quick(&kwant(true, None).await).await, (none("cloud_off"), None));
    assert_eq!(quick(&kwant(true, Some(ENV_KEY)).await).await, (open("env"), Some(json!("not_connected"))));
}

/// The tile `id` of the default space: (state, source_id).
async fn tile(k: &Kwant, id: &str) -> (String, Option<String>) {
    let (s, v) = call(&k.app, "GET", "/api/life/onboarding", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let t = v["tiles"].as_array().unwrap().iter().find(|t| t["id"] == id).unwrap_or_else(|| panic!("{id}: {v}")).clone();
    (t["state"].as_str().unwrap().to_string(), t["source_id"].as_str().map(str::to_string))
}

fn shows(state: &str) -> (String, Option<String>) {
    (state.to_string(), None)
}

/// A self-hosted kwant with Life's key, signed in to Gmail and Google Calendar, Gmail connected:
/// it, and the Gmail source's id.
async fn with_gmail() -> (Kwant, String) {
    let k = kwant(false, None).await;
    save_life_key(&k, LIFE_KEY).await;
    let user = lc::life_user(&lc::install_id(&k.state.db).await.unwrap(), DEF);
    for app in ["gmail", "googlecalendar"] {
        k.fake.lock().unwrap().connected.insert((user.clone(), app.to_string()));
    }
    let (s, v) = call(&k.app, "POST", "/api/life/sources", Some(json!({"kind": "composio_gmail"}))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let id = v["id"].as_str().unwrap().to_string();
    (k, id)
}

/// Life's saved key is there, but its file can't be opened until the returned bytes are back.
fn break_the_store(k: &Kwant) -> (std::path::PathBuf, Vec<u8>) {
    let file = k.tmp.path().join(kwnt::sandbox::credentials::VAULT_DIR).join(format!("{}.bin", kwnt::life::VAULT_OWNER));
    let good = std::fs::read(&file).unwrap();
    std::fs::write(&file, vec![7u8; 64]).unwrap();
    (file, good)
}

/// Removing Life's key makes a connected app wait for a new sign-in: its tile says what it would
/// say without a source, and connecting again turns the same source on.
#[tokio::test]
async fn a_removed_key_disconnects_the_tile_and_connecting_again_reuses_the_source() {
    let (k, id) = with_gmail().await;
    let connected = ("connected".to_string(), Some(id.clone()));
    assert_eq!(tile(&k, "gmail").await, connected);
    // What a source keeps in its config: the person's choice stays, the old session goes
    let mut config: Value = serde_json::from_str(&k.state.db.life_source(DEF, &id).await.unwrap().unwrap().config).unwrap();
    config["people"] = json!(true);
    config["session_id"] = json!("sess_old");
    k.state.db.life_source_set_config(DEF, &id, &config.to_string()).await.unwrap();

    let (s, v) = call(&k.app, "DELETE", "/api/life/composio/key", None).await;
    assert_eq!((s, v["removed"].clone()), (StatusCode::OK, json!(true)), "{v}");
    assert_eq!(tile(&k, "gmail").await, shows("needs_key"));
    // It was skipped once: the waiting source still wins
    let (s, v) = call(&k.app, "PUT", "/api/life/onboarding", Some(json!({"skip_tile": "gmail"}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(tile(&k, "gmail").await, shows("needs_key"));
    // Without a key it can't be connected, and it keeps waiting
    let (s, v) = call(&k.app, "POST", "/api/life/sources", Some(json!({"kind": "composio_gmail"}))).await;
    assert_eq!((s, v["code"].as_str()), (StatusCode::CONFLICT, Some("needs_key")), "{v}");
    save_life_key(&k, "ck_ConnectKeyNotForLife01234").await;
    assert_eq!(tile(&k, "gmail").await, shows("needs_project_key"));

    save_life_key(&k, LIFE_KEY).await;
    assert_eq!(tile(&k, "gmail").await, shows("not_connected"), "a key alone is not a sign-in");
    // A sync that fails for another reason says nothing about the sign-in
    k.state.db.life_source_sync_failed(&id, None, "error", "x", Utc::now()).await.unwrap();
    assert_eq!(tile(&k, "gmail").await, shows("not_connected"));

    let (s, v) = call(&k.app, "POST", "/api/life/sources", Some(json!({"kind": "composio_gmail"}))).await;
    assert_eq!((s, v["id"].as_str()), (StatusCode::CREATED, Some(id.as_str())), "{v}");
    assert_eq!(tile(&k, "gmail").await, connected);
    let rows = k.state.db.life_sources(DEF).await.unwrap();
    assert_eq!(rows.len(), 1, "one source, not two: {rows:?}");
    let row = &rows[0];
    assert!(row.enabled && row.last_status.is_none() && row.last_error.is_none() && row.last_sync_at.is_none(), "due at once: {row:?}");
    let config: Value = serde_json::from_str(&row.config).unwrap();
    assert_eq!((&config["account_id"], &config["people"], &config["session_id"]), (&json!("ca_gmail"), &json!(true), &Value::Null), "{config}");
    // Connected and fine: a second one is still refused
    let (s, v) = call(&k.app, "POST", "/api/life/sources", Some(json!({"kind": "composio_gmail"}))).await;
    assert_eq!((s, v["code"].as_str()), (StatusCode::CONFLICT, Some("already_added")), "{v}");
}

/// A password store that can't be read is not a missing key: nobody is told to paste one, no call
/// goes out, and a connected app stays connected.
#[tokio::test]
async fn an_unreadable_store_says_error_and_never_needs_key() {
    let (k, id) = with_gmail().await;
    let connected = ("connected".to_string(), Some(id.clone()));
    let before = hits(&k.fake).len();
    let (file, good) = break_the_store(&k);

    assert!(lc::vault_key(&k.state).await.is_err());
    assert!(lc::key(&k.state).await.secret().is_none());
    let (s, v) = call(&k.app, "GET", "/api/life/onboarding", None).await;
    assert_eq!((s, &v["can_quick_connect"]), (StatusCode::OK, &json!({"mode": "none", "reason": "error"})), "{v}");
    assert_eq!(tile(&k, "google_calendar").await, shows("error"));
    assert_eq!(tile(&k, "calendar_link").await, shows("not_connected"), "a link needs no key");
    assert_eq!(tile(&k, "gmail").await, connected);
    for (method, uri, body) in [
        ("POST", "/api/life/composio/googlecalendar/link", None),
        ("GET", "/api/life/composio/googlecalendar/status", None),
        ("POST", "/api/life/sources", Some(json!({"kind": "composio_calendar"}))),
    ] {
        let (s, v) = call(&k.app, method, uri, body).await;
        // `code` is the field the app reads
        assert_eq!((s, v["code"].as_str()), (StatusCode::INTERNAL_SERVER_ERROR, Some("vault")), "{uri}: {v}");
    }
    // A sync now: an error that passes, not a lost sign-in
    let row = k.state.db.life_source(DEF, &id).await.unwrap().unwrap();
    let synced = kwnt::life::sources::sync(&k.state, &row, &kwnt::life::sources::SyncCtx::background()).await;
    assert_eq!(synced.status, "error", "{synced:?}");
    assert_eq!(tile(&k, "gmail").await, connected);
    assert_eq!(hits(&k.fake).len(), before, "no key to use, no call");

    // Readable again: as before
    std::fs::write(&file, good).unwrap();
    assert!(matches!(lc::key(&k.state).await, lc::KeySource::Vault(_)));
    assert_eq!(tile(&k, "google_calendar").await, shows("not_connected"));
}

/// A log writer for one test.
#[derive(Clone, Default)]
struct Logs(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Logs {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn env_key_never_in_settings_or_logs() {
    let _env = ENV_LOCK.lock().await;
    let logs = Logs::default();
    let writer = logs.clone();
    let subscriber = tracing_subscriber::fmt().with_max_level(tracing::Level::TRACE).with_ansi(false).with_writer(move || writer.clone()).finish();
    let _logging = tracing::subscriber::set_default(subscriber);

    let k = kwant(true, Some(ENV_KEY)).await;
    assert!(std::env::var(ENV_VAR).is_err(), "taken out of this process's environment");
    assert_eq!(k.state.config.life_composio_key.as_ref().map(|t| t.expose()), Some(ENV_KEY));
    assert!(!format!("{:?}", k.state.config).contains(ENV_KEY), "the config never prints it");
    let mut answers = Vec::new();
    for (method, uri) in [("POST", "/api/life/composio/gmail/link"), ("GET", "/api/life/composio/gmail/status"), ("GET", "/api/life/sources"), ("GET", "/api/settings")] {
        let (_, v) = call(&k.app, method, uri, None).await;
        answers.push(v);
    }
    assert!(answers[0]["url"].is_string(), "{}", answers[0]);
    // A refused env key is reported without it
    let refused = kwant(true, Some("ak_badCloudKey99887766")).await;
    let (s, v) = call(&refused.app, "POST", "/api/life/composio/gmail/link", None).await;
    assert_eq!((s, v["code"].as_str()), (StatusCode::CONFLICT, Some("key_refused")), "{v}");
    assert!(!v.to_string().contains("ak_badCloudKey"));
    for a in &answers {
        assert!(!a.to_string().contains(ENV_KEY), "{a}");
    }
    assert_eq!(k.state.db.get_setting(lc::INSTALL_SETTING).await.unwrap().map(|v| v.len()), Some(8));
    for (path, bytes) in files(k.tmp.path()) {
        assert!(!contains(&bytes, ENV_KEY), "{} holds the env key", path.display());
    }
    let logged = String::from_utf8_lossy(&logs.0.lock().unwrap()).to_string();
    assert!(!logged.contains(ENV_KEY) && !logged.contains("ak_badCloudKey"), "the logs never hold the key");
}
