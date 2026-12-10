//! cb7: importing a browser's password export. The page parses the file; the server takes
//! `{logins: [{origin, username, password}]}` on a person-only route, adds what's new, skips what's
//! already saved or earlier in the batch (never overwrites), and no password reaches a log, an
//! error message or the answer.

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{models::NewTeam, spaces::SpaceId, Database},
    router::LayaRouter,
    server::{continuity::SelfScope, create_router, mcp_runtime, passwords, AppState},
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use tempfile::{tempdir, TempDir};
use tower::ServiceExt;

static LOG: OnceLock<Arc<Mutex<Vec<u8>>>> = OnceLock::new();

struct Capture(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Capture {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Every log line of this test binary, at trace.
fn capture_logs() -> Arc<Mutex<Vec<u8>>> {
    LOG.get_or_init(|| {
        let buf = Arc::new(Mutex::new(Vec::new()));
        let writer = buf.clone();
        let sub = tracing_subscriber::fmt()
            .with_env_filter(tracing_subscriber::EnvFilter::new("trace"))
            .with_ansi(false)
            .with_writer(move || Capture(writer.clone()))
            .finish();
        tracing::subscriber::set_global_default(sub).expect("no other subscriber in this binary");
        buf
    })
    .clone()
}

fn logs() -> String {
    String::from_utf8_lossy(&capture_logs().lock().unwrap()).into_owned()
}

struct Env {
    app: Router,
    state: AppState,
    _tmp: TempDir,
}

async fn setup() -> Env {
    capture_logs();
    let tmp = tempdir().unwrap();
    let data = tmp.path().join("data");
    let db = Database::init(&data).await.unwrap();
    // An asking install, so the built-in store takes passwords
    db.set_space_approvals(&SpaceId::default_space(), "ask").await.unwrap();
    let config = Config { data_dir: data.clone(), browser_cdp_url: Some("http://127.0.0.1:9".into()), ..Config::default() };
    let state = AppState::new(config.clone(), db, ToolRunner::new(data.join("workspace")), PermissionBroker::new(), LayaRouter::new(config.laya_url.clone()));
    Env { app: create_router(state.clone()), state, _tmp: tmp }
}

async fn send(app: &Router, method: &str, uri: &str, bearer: Option<&str>, host: Option<&str>, body: Option<String>) -> (StatusCode, String) {
    let mut req = Request::builder().method(method).uri(uri).header("content-type", "application/json");
    if let Some(t) = bearer {
        req = req.header("authorization", format!("Bearer {t}"));
    }
    if let Some(h) = host {
        req = req.header("host", h);
    }
    let resp = app.clone().oneshot(req.body(body.map(Body::from).unwrap_or_else(Body::empty)).unwrap()).await.unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

impl Env {
    fn token(&self) -> &str {
        self.state.api_token.reveal()
    }
    async fn person(&self, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        let (s, text) = send(&self.app, method, uri, Some(self.token()), None, body.map(|b| b.to_string())).await;
        (s, serde_json::from_str(&text).unwrap_or(Value::Null))
    }
    async fn team(&self, name: &str) -> String {
        let bot = self.state.db.list_kwants(&SpaceId::default_space()).await.unwrap().remove(0);
        let team = NewTeam {
            name: name.into(),
            description: None,
            icon: None,
            lead_kwant_id: bot.id.clone(),
            member_kwants: vec![bot.id],
            workspace_path: None,
            repo_url: None,
        };
        self.state.db.create_team(&SpaceId::default_space(), &team).await.unwrap().id
    }
    async fn turn_token(&self, folder: &Path) -> String {
        let bot = self.state.db.list_kwants(&SpaceId::default_space()).await.unwrap().remove(0);
        let scope = SelfScope { kwant_id: bot.id.clone(), kwant_name: bot.name.clone(), ..Default::default() };
        let (_, token) = mcp_runtime::prepare_turn_with_self(&self.state, &bot, None, Some(folder.to_path_buf()), Some(scope)).await.unwrap();
        token
    }
    async fn list(&self, team: &str) -> Vec<Value> {
        let (s, v) = self.person("GET", &format!("/api/sandbox/{team}/passwords"), None).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v["passwords"].as_array().unwrap().clone()
    }
    async fn reveal(&self, team: &str, origin: &str, username: &str) -> String {
        let list = self.list(team).await;
        let id = list.iter().find(|l| l["origin"] == origin && l["username"] == username).unwrap()["id"].as_str().unwrap().to_string();
        let (_, v) = self.person("POST", &format!("/api/sandbox/{team}/passwords/{id}/reveal"), None).await;
        v["password"].as_str().unwrap().to_string()
    }
}

#[tokio::test]
async fn import_adds_new_logins_and_skips_duplicates_without_overwriting() {
    let e = setup().await;
    let team = e.team("importteam").await;
    let (s, v) = e.person("POST", &format!("/api/sandbox/{team}/passwords"), Some(json!({"origin": "https://example.com", "username": "alice", "password": "DUMMY-KEEP-ME"}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");

    let logins = json!({"logins": [
        {"origin": "https://example.com", "username": "alice", "password": "DUMMY-IMPORT-OVERWRITE"},
        {"origin": "https://example.com/login?x=1", "username": " bob ", "password": "DUMMY-IMPORT-BOB"},
        {"origin": "https://shop.test:8443", "username": "", "password": "DUMMY-IMPORT-SHOP"},
        {"origin": "https://shop.test:8443/again", "username": "", "password": "DUMMY-IMPORT-SHOP-2"},
        {"origin": "android://abc@com.example.app/", "username": "carol", "password": "DUMMY-IMPORT-APP"},
        {"origin": "https://blank.test", "username": "dave", "password": ""},
    ]});
    let (s, v) = e.person("POST", &format!("/api/sandbox/{team}/passwords/import"), Some(logins)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["added"], 2, "{v}");
    assert_eq!(v["skipped_duplicates"], 2, "the saved alice and the second shop row: {v}");
    assert_eq!(
        v["failed"],
        json!([
            {"origin": "android://abc@com.example.app/", "username": "carol", "why": "not an http(s) address"},
            {"origin": "https://blank.test", "username": "dave", "why": "no password"},
        ])
    );
    assert!(!v.to_string().contains("DUMMY"), "the answer carries no password: {v}");

    let list = e.list(&team).await;
    let mut got: Vec<(String, String)> = list.iter().map(|l| (l["origin"].as_str().unwrap().into(), l["username"].as_str().unwrap().into())).collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            ("https://example.com".into(), "alice".into()),
            ("https://example.com".into(), "bob".into()),
            ("https://shop.test:8443".into(), "".into()),
        ]
    );
    // Never overwritten; the first row of the batch wins
    assert_eq!(e.reveal(&team, "https://example.com", "alice").await, "DUMMY-KEEP-ME");
    assert_eq!(e.reveal(&team, "https://shop.test:8443", "").await, "DUMMY-IMPORT-SHOP");

    // The same file again adds nothing
    let again = json!({"logins": [{"origin": "https://example.com", "username": "bob", "password": "DUMMY-IMPORT-BOB"}]});
    let (s, v) = e.person("POST", &format!("/api/sandbox/{team}/passwords/import"), Some(again)).await;
    assert_eq!((s, v["added"].clone(), v["skipped_duplicates"].clone()), (StatusCode::OK, json!(0), json!(1)), "{v}");
}

#[tokio::test]
async fn import_is_person_only() {
    let e = setup().await;
    let team = e.team("guarded").await;
    let uri = format!("/api/sandbox/{team}/passwords/import");
    let body = json!({"logins": [{"origin": "https://x.test", "username": "u", "password": "DUMMY-GUARD-PW"}]}).to_string();

    let (s, text) = send(&e.app, "POST", &uri, None, Some("kwnt.example.com"), Some(body.clone())).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "from another machine without the token: {text}");
    assert!(!text.contains("DUMMY"), "{text}");
    let folder = tempdir().unwrap();
    let turn = e.turn_token(folder.path()).await;
    let (s, text) = send(&e.app, "POST", &uri, Some(&turn), None, Some(body.clone())).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "a bot's turn token: {text}");
    let (s, _) = send(&e.app, "POST", &uri, Some("not-the-token"), None, Some(body)).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "a wrong token");
    assert!(e.list(&team).await.is_empty(), "nothing was imported");
}

#[tokio::test]
async fn import_caps_a_batch_and_refuses_a_bad_body_without_quoting_it() {
    let e = setup().await;
    let team = e.team("capped").await;
    let uri = format!("/api/sandbox/{team}/passwords/import");
    let many: Vec<Value> = (0..=passwords::IMPORT_MAX).map(|i| json!({"origin": format!("https://s{i}.test"), "username": "u", "password": "DUMMY-MANY"})).collect();
    let (s, v) = e.person("POST", &uri, Some(json!({"logins": many}))).await;
    assert_eq!(s, StatusCode::PAYLOAD_TOO_LARGE, "{v}");
    assert!(e.list(&team).await.is_empty());

    // A wrong type where serde would quote the string it choked on
    let (s, text) = send(&e.app, "POST", &uri, Some(e.token()), None, Some(r#"{"logins": "DUMMY-BAD-BODY-PW"}"#.into())).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{text}");
    assert!(!text.contains("DUMMY"), "{text}");
    let (s, text) = send(&e.app, "POST", &uri, Some(e.token()), None, Some(r#"{"logins": [{"origin": "https://a.test", "password": 7, "username": "DUMMY-BAD-BODY-USER"}]}"#.into())).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{text}");
    assert!(!text.contains("DUMMY"), "{text}");
}

#[tokio::test]
async fn no_imported_password_reaches_the_logs_even_on_a_failed_row() {
    let e = setup().await;
    let team = e.team("logged").await;
    let uri = format!("/api/sandbox/{team}/passwords/import");
    let body = json!({"logins": [
        {"origin": "https://ok.test", "username": "u1", "password": "DUMMY-LOG-OK-7f3a"},
        {"origin": "chrome://settings", "username": "u2", "password": "DUMMY-LOG-FAILED-9c1e"},
        {"origin": "", "username": "u3", "password": "DUMMY-LOG-BLANK-ORIGIN-2b4d"},
    ]});
    let (s, v) = e.person("POST", &uri, Some(body)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!((v["added"].clone(), v["failed"].as_array().unwrap().len()), (json!(1), 2), "{v}");
    // A bad body is logged by nobody either
    let _ = send(&e.app, "POST", &uri, Some(e.token()), None, Some(r#"{"logins": "DUMMY-LOG-BAD-BODY-5e6f"}"#.into())).await;
    let log = logs();
    assert!(log.contains("imported saved passwords from a browser export"), "the import is logged, with counts only:\n{log}");
    for secret in ["DUMMY-LOG-OK-7f3a", "DUMMY-LOG-FAILED-9c1e", "DUMMY-LOG-BLANK-ORIGIN-2b4d", "DUMMY-LOG-BAD-BODY-5e6f"] {
        assert!(!log.contains(secret), "{secret} reached the logs");
    }
}
