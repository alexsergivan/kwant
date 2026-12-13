//! pa1 Pocket core: the guest port, keys, PINs, limits, the sweeper and the switch. Brief:
//! /home/maus/shared/ship-software-safely/autonomy/pocket-apps/pa1/brief.md ("Done when").

use axum::{
    body::{to_bytes, Body},
    extract::ConnectInfo,
    http::{HeaderMap, Request, StatusCode},
    Router,
};
use chrono::{Duration, Utc};
use futures::{SinkExt, StreamExt};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::Database,
    pocket::{self, guest, keys, listener, CreateRequest},
    router::LayaRouter,
    server::{
        auth::{ApiToken, Require},
        create_router, AppState,
    },
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::Arc;
use tempfile::{tempdir, TempDir};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;
use tower::ServiceExt;

const TOKEN: &str = "test-api-token-0123456789";
const LOCAL: &str = "127.0.0.1:50000";
const REMOTE: &str = "203.0.113.9:50000";
const GHOST: &str = "pocket.example.net";

struct T {
    main: Router,
    guest: Router,
    state: AppState,
    _tmp: TempDir,
}

async fn setup(on: bool) -> T {
    let tmp = tempdir().unwrap();
    let data = tmp.path().join("data");
    let db = Database::init(&data).await.unwrap();
    let config = Config { data_dir: data.clone(), pocket_port: Some(0), browser_cdp_url: Some("http://127.0.0.1:9".into()), ..Config::default() };
    let mut state = AppState::new(config.clone(), db, ToolRunner::new(data.join("workspace")), PermissionBroker::new(), LayaRouter::new(config.laya_url.clone()));
    state.api_token = Arc::new(ApiToken::for_tests(TOKEN, Require::Auto, config.port));
    // pocket-default-on: a missing switch is on, so "off" is stored, not left out
    state.db.set_setting(pocket::SETTING, if on { "on" } else { "off" }).await.unwrap();
    listener::reconcile(&state).await;
    T { main: create_router(state.clone()), guest: guest::router(state.clone()), state, _tmp: tmp }
}

struct Res {
    status: StatusCode,
    headers: HeaderMap,
    body: Value,
}

impl Res {
    /// The value a `Set-Cookie` gives `name`: the last line for it, as a browser keeps it
    /// (pocket-telegram: the D1 cookie comes after a line that ends the Lax one).
    fn cookie(&self, name: &str) -> Option<String> {
        self.headers
            .get_all("set-cookie")
            .iter()
            .filter_map(|v| v.to_str().ok())
            .filter_map(|c| {
                let first = c.split(';').next()?;
                let (k, v) = first.split_once('=')?;
                (k == name).then(|| v.to_string())
            })
            .next_back()
    }
}

#[derive(Default, Clone)]
struct Req<'a> {
    cookies: Vec<(String, String)>,
    bearer: Option<&'a str>,
    ip: Option<&'a str>,
    origin: Option<&'a str>,
    peer: Option<&'a str>,
    proto: Option<&'a str>,
    /// pocket-telegram relay: the guest key as `X-Pocket-Key`
    pocket_key: Option<&'a str>,
}

async fn send(app: &Router, method: &str, uri: &str, body: Option<Value>, r: &Req<'_>) -> Res {
    // The main port is reached as this computer (loopback peer and name) or from afar; the guest
    // port through its public name
    let host = match r.peer {
        Some(LOCAL) => "127.0.0.1:8799",
        Some(_) => "kwnt.example.com",
        None => GHOST,
    };
    let mut req = Request::builder().method(method).uri(uri).header("host", host).header("content-type", "application/json");
    if !r.cookies.is_empty() {
        req = req.header("cookie", r.cookies.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; "));
    }
    if let Some(b) = r.bearer {
        req = req.header("authorization", format!("Bearer {b}"));
    }
    if let Some(ip) = r.ip {
        req = req.header("x-forwarded-for", ip);
    }
    if let Some(o) = r.origin {
        req = req.header("origin", o);
    }
    if let Some(p) = r.proto {
        req = req.header("x-forwarded-proto", p);
    }
    if let Some(k) = r.pocket_key {
        req = req.header(guest::GUEST_KEY_HEADER, k);
    }
    let mut req = req.body(body.map(|b| Body::from(b.to_string())).unwrap_or_else(Body::empty)).unwrap();
    if let Some(p) = r.peer {
        req.extensions_mut().insert(ConnectInfo(p.parse::<SocketAddr>().unwrap()));
    }
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    Res { status, headers, body: serde_json::from_slice(&bytes).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into())) }
}

fn guest_req(code: &str, key: &str) -> Req<'static> {
    Req { cookies: vec![(guest::guest_cookie(code), key.to_string())], ..Default::default() }
}

fn host_req(key: &str) -> Req<'_> {
    Req { bearer: Some(key), ..Default::default() }
}

/// A pocket made through the person's API on the main port: (code, host key).
async fn make(t: &T, spec: Value) -> (String, String) {
    let r = send(&t.main, "POST", "/api/pockets", Some(json!({ "kit": "test", "spec": spec })), &Req { peer: Some(LOCAL), ..Default::default() }).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    (r.body["pocket"]["code"].as_str().unwrap().to_string(), r.body["host_key"].as_str().unwrap().to_string())
}

static NEXT_IP: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);

/// Each guest from its own address, so the per-address sign-in limit isn't what's tested.
fn fresh_ip() -> String {
    let n = NEXT_IP.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    format!("198.51.{}.{}", (n >> 8) & 255, n & 255)
}

async fn join(t: &T, code: &str, body: Value) -> Res {
    let ip = fresh_ip();
    send(&t.guest, "POST", &format!("/api/pocket/{code}/join"), Some(body), &Req { ip: Some(ip.as_str()), ..Default::default() }).await
}

/// Joins and returns (player id, guest key).
async fn joined(t: &T, code: &str, name: &str) -> (String, String) {
    let r = join(t, code, json!({ "name": name })).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    (r.body["me"]["id"].as_str().unwrap().to_string(), r.cookie(&guest::guest_cookie(code)).unwrap())
}

async fn rejoin(t: &T, code: &str, body: Value) -> Res {
    let ip = fresh_ip();
    send(&t.guest, "POST", &format!("/api/pocket/{code}/rejoin"), Some(body), &Req { ip: Some(ip.as_str()), ..Default::default() }).await
}

async fn guest_state(t: &T, code: &str, key: &str) -> Res {
    send(&t.guest, "GET", &format!("/api/pocket/{code}/state"), None, &guest_req(code, key)).await
}

// ---- Every main-port route refuses pocket keys ----

/// Every route path the main router registers, collected from the source at test time so routes
/// added later are walked too: `.route("…")` and `"/api/…"` literals, parameters filled in.
fn main_routes() -> Vec<String> {
    let mut out = std::collections::BTreeSet::new();
    let mut stack = vec![std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src")];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let p = entry.path();
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            if p.extension().and_then(|e| e.to_str()) != Some("rs") || p.starts_with(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/pocket/guest.rs")) {
                continue;
            }
            let text = std::fs::read_to_string(&p).unwrap_or_default();
            for marker in [".route(\"", "\"/api/"] {
                let mut rest = text.as_str();
                while let Some(i) = rest.find(marker) {
                    // Start at the path's leading slash
                    let start = if marker.starts_with('"') { i + 1 } else { i + marker.len() };
                    let tail = &rest[start..];
                    let end = tail.find('"').unwrap_or(0);
                    let lit = &tail[..end];
                    rest = &rest[start + end.max(1)..];
                    if !lit.starts_with('/') || lit.contains(char::is_whitespace) || lit.contains('\\') {
                        continue;
                    }
                    let lit = lit.split('?').next().unwrap_or(lit);
                    let path: Vec<String> = lit
                        .split('/')
                        .map(|s| if s.starts_with(':') || s.starts_with('*') || s.contains('{') { "x".to_string() } else { s.to_string() })
                        .collect();
                    let path = path.join("/");
                    if path.chars().all(|c| c.is_ascii_alphanumeric() || "/-_.~".contains(c)) {
                        out.insert(path);
                    }
                }
            }
        }
    }
    out.into_iter().collect()
}

#[tokio::test]
async fn main_port_routes_never_take_a_pocket_key() {
    let t = setup(true).await;
    let (code, host_key) = make(&t, json!({ "title": "Walk" })).await;
    let (_, guest_key) = joined(&t, &code, "Mia").await;
    let routes = main_routes();
    assert!(routes.len() > 100, "found only {} routes", routes.len());
    for p in ["/api/pockets", "/api/pockets/x", "/api/pockets/x/end", "/api/pockets/x/host-key", "/api/pockets/x/link", "/api/pockets/x/tunnel", "/api/health"] {
        assert!(routes.iter().any(|r| r == p), "the walk misses {p}");
    }
    let creds: Vec<(&str, Req)> = vec![
        ("guest cookie", Req { cookies: vec![(guest::guest_cookie(&code), guest_key.clone())], ..Default::default() }),
        ("host cookie", Req { cookies: vec![(guest::host_cookie(&code), host_key.clone())], ..Default::default() }),
        ("guest key as kwnt_token", Req { cookies: vec![("kwnt_token".into(), guest_key.clone())], ..Default::default() }),
        ("host key as kwnt_token", Req { cookies: vec![("kwnt_token".into(), host_key.clone())], ..Default::default() }),
        ("guest key as bearer", Req { bearer: Some(guest_key.as_str()), ..Default::default() }),
        ("host key as bearer", Req { bearer: Some(host_key.as_str()), ..Default::default() }),
    ];
    let mut walked = 0;
    for route in &routes {
        let route = route.replace("/pockets/x", &format!("/pockets/{code}"));
        for method in ["GET", "POST", "PUT", "PATCH", "DELETE"] {
            let body = (method != "GET" && method != "DELETE").then(|| json!({}));
            let base = send(&t.main, method, &route, body.clone(), &Req { peer: Some(REMOTE), ..Default::default() }).await;
            if base.status.is_success() {
                // Public without any key (health, sign-in, the app's pages): a key changes nothing
                continue;
            }
            for (label, c) in &creds {
                let r = send(&t.main, method, &route, body.clone(), &Req { peer: Some(REMOTE), ..c.clone() }).await;
                assert!(!r.status.is_success(), "{method} {route} with a {label} answered {}", r.status);
                walked += 1;
            }
        }
    }
    assert!(walked > 500, "walked only {walked}");
    // From this computer the person needs no token at all; a pocket key there changes nothing
    for path in ["/api/pockets".to_string(), format!("/api/pockets/{code}"), "/api/auth/status".to_string()] {
        let plain = send(&t.main, "GET", &path, None, &Req { peer: Some(LOCAL), ..Default::default() }).await;
        for key in [&guest_key, &host_key] {
            let r = send(&t.main, "GET", &path, None, &Req { peer: Some(LOCAL), bearer: Some(key.as_str()), ..Default::default() }).await;
            assert!(r.status == plain.status || !r.status.is_success(), "GET {path} from loopback with a pocket bearer: {}", r.status);
        }
    }
    // The pocket is untouched by all of that
    let r = send(&t.guest, "GET", &format!("/api/pocket/{code}/host/state"), None, &host_req(&host_key)).await;
    assert_eq!(r.status, StatusCode::OK, "the host key still works on the guest port");
}

#[tokio::test]
async fn the_person_api_lists_reads_ends_and_deletes() {
    let t = setup(true).await;
    let local = Req { peer: Some(LOCAL), ..Default::default() };
    let (code, _) = make(&t, json!({ "title": "Quiz night", "days": 7 })).await;
    joined(&t, &code, "Mia").await;
    let r = send(&t.main, "GET", "/api/pockets", None, &local).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["enabled"], true);
    assert_eq!(r.body["pockets"][0]["code"], code.as_str());
    assert_eq!(r.body["pockets"][0]["players"], 1);
    assert_eq!(r.body["pockets"][0]["path"], format!("/p/{code}"));
    assert!(!r.body.to_string().contains("Mia"), "the list names no guest");
    // Remote callers need the person's token
    let r = send(&t.main, "GET", "/api/pockets", None, &Req { peer: Some(REMOTE), ..Default::default() }).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    let r = send(&t.main, "GET", "/api/pockets", None, &Req { peer: Some(REMOTE), bearer: Some(TOKEN), ..Default::default() }).await;
    assert_eq!(r.status, StatusCode::OK);
    // Bad requests
    let r = send(&t.main, "POST", "/api/pockets", Some(json!({ "kit": "nope", "spec": {} })), &local).await;
    assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::BAD_REQUEST, Some("unknown_kit")));
    let r = send(&t.main, "POST", "/api/pockets", Some(json!({ "kit": "test", "spec": {} })), &local).await;
    assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::BAD_REQUEST, Some("bad_spec")));
    // Read, end
    let r = send(&t.main, "GET", &format!("/api/pockets/{code}"), None, &local).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["summary"]["round"], 0);
    let r = send(&t.main, "POST", &format!("/api/pockets/{code}/end"), None, &local).await;
    assert_eq!(r.body["pocket"]["state"], "ended");
    let ended = chrono::DateTime::parse_from_rfc3339(r.body["pocket"]["ended_at"].as_str().unwrap()).unwrap();
    let expires = chrono::DateTime::parse_from_rfc3339(r.body["pocket"]["expires_at"].as_str().unwrap()).unwrap();
    assert_eq!(expires - ended, Duration::days(7));
    let r = join(&t, &code, json!({ "name": "Late" })).await;
    assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::GONE, Some("ended")));
    // Delete is final
    let r = send(&t.main, "DELETE", &format!("/api/pockets/{code}"), None, &local).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert_eq!(t.state.db.pocket_row_counts(&code).await.unwrap(), [0, 0, 0, 0]);
    let r = send(&t.main, "GET", &format!("/api/pockets/{code}"), None, &local).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}

// ---- The guest port ----

#[tokio::test]
async fn the_guest_port_answers_only_its_routes_and_one_pocket_per_key() {
    let t = setup(true).await;
    let (a, host_a) = make(&t, json!({ "title": "A <b>" })).await;
    let (b, host_b) = make(&t, json!({ "title": "B" })).await;
    let (_, key_a) = joined(&t, &a, "Mia").await;
    let none = Req::default();
    let r = send(&t.guest, "GET", &format!("/p/{a}"), None, &none).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.headers["content-security-policy"], guest::CSP);
    let html = r.body.as_str().unwrap();
    if guest::has_page() {
        assert!(html.contains(r#"id="pocket-boot">{"#) && !html.contains("A <b>"), "{html}");
    } else {
        assert!(html.contains("A &lt;b&gt;") && !html.contains("<script") && !html.contains("style="), "{html}");
    }
    for (method, path) in [
        ("GET", "/".to_string()),
        ("GET", "/index.html".into()),
        ("GET", "/api/health".into()),
        ("GET", "/api/pockets".into()),
        ("GET", "/api/auth/status".into()),
        ("GET", "/p/zzzzzz".into()),
        ("GET", "/p/NOTACODE".into()),
        ("GET", "/p/_a".into()),
        ("GET", "/p/_a/".into()),
        ("GET", "/p/_a/index.html".into()),
        ("GET", "/p/_a/..%2Fx".into()),
        ("GET", "/p/_a/..%2F..%2Findex.html".into()),
        ("GET", "/p/_a/g-nosuchfile.js".into()),
        ("POST", "/p/_a/g-nosuchfile.js".into()),
        ("GET", format!("/p/{a}/x")),
        ("GET", format!("/api/pocket/{a}")),
        ("GET", format!("/api/pocket/{a}/nope")),
        ("DELETE", format!("/api/pocket/{a}/join")),
        ("GET", format!("/api/pocket/{a}/join")),
        ("GET", "/api/pocket/zzzzzz/info".into()),
        ("POST", "/api/pockets".into()),
    ] {
        let r = send(&t.guest, method, &path, None, &none).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{method} {path}");
        assert_eq!(r.headers["content-security-policy"], guest::CSP);
    }
    // A's guest key is nobody in B, under either pocket's cookie name
    assert_eq!(guest_state(&t, &a, &key_a).await.status, StatusCode::OK);
    assert_eq!(guest_state(&t, &b, &key_a).await.status, StatusCode::UNAUTHORIZED);
    let r = send(&t.guest, "GET", &format!("/api/pocket/{b}/state"), None, &Req { cookies: vec![(guest::guest_cookie(&a), key_a.clone())], ..Default::default() }).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    let r = send(&t.guest, "POST", &format!("/api/pocket/{b}/action"), Some(json!({ "name": "tap" })), &guest_req(&b, &key_a)).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    // A's host key is nobody in B, and a guest key is no host
    for (code, key) in [(&b, &host_a), (&a, &host_b), (&a, &key_a)] {
        let r = send(&t.guest, "GET", &format!("/api/pocket/{code}/host/state"), None, &host_req(key)).await;
        assert_eq!(r.status, StatusCode::UNAUTHORIZED);
        let r = send(&t.guest, "POST", &format!("/api/pocket/{code}/host/action"), Some(json!({ "name": "advance" })), &host_req(key)).await;
        assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    }
    // The host's remote trades its link key for the host cookie
    let r = send(&t.guest, "POST", &format!("/api/pocket/{a}/host/signin"), Some(json!({ "key": host_a })), &none).await;
    assert_eq!(r.status, StatusCode::OK);
    let host_cookie = r.cookie(&guest::host_cookie(&a)).unwrap();
    let set = r.headers["set-cookie"].to_str().unwrap();
    assert!(set.contains("HttpOnly") && set.contains("SameSite=Lax") && set.contains(&format!("Path=/api/pocket/{a}")), "{set}");
    let r = send(&t.guest, "GET", &format!("/api/pocket/{a}/host/state"), None, &Req { cookies: vec![(guest::host_cookie(&a), host_cookie)], ..Default::default() }).await;
    assert_eq!((r.status, r.body["viewer"].as_str()), (StatusCode::OK, Some("host")));
    // Another site's page can't write
    let r = send(&t.guest, "POST", &format!("/api/pocket/{a}/join"), Some(json!({ "name": "Evil" })), &Req { origin: Some("https://evil.example"), ..Default::default() }).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let origin = format!("https://{GHOST}");
    let r = send(&t.guest, "POST", &format!("/api/pocket/{a}/join"), Some(json!({ "name": "Ok" })), &Req { origin: Some(origin.as_str()), ip: Some("198.18.0.1"), ..Default::default() }).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
}

#[tokio::test]
async fn join_and_rejoin_with_the_cookie_and_the_name_filter() {
    let t = setup(true).await;
    let (code, _) = make(&t, json!({ "title": "Join" })).await;
    let r = join(&t, &code, json!({ "name": "  Mia ", "avatar": "fox" })).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    assert_eq!(r.body["me"]["name"], "Mia");
    assert_eq!(r.body["api"], "pocket/1");
    let set = r.headers["set-cookie"].to_str().unwrap().to_string();
    assert!(set.starts_with(&format!("kp_{code}=")) && set.contains("HttpOnly") && set.contains("SameSite=Lax") && set.contains(&format!("Path=/api/pocket/{code}")), "{set}");
    let key = r.cookie(&guest::guest_cookie(&code)).unwrap();
    assert_eq!(key.len(), 43, "32 random bytes");
    let id = r.body["me"]["id"].as_str().unwrap().to_string();
    // Only the hash is kept
    assert!(t.state.db.pocket_key_player(&code, &key).await.unwrap().is_none());
    assert!(t.state.db.pocket_key_player(&code, &keys::hash_key(&key)).await.unwrap().is_some());
    let r = guest_state(&t, &code, &key).await;
    assert_eq!((r.status, r.body["me"]["id"].as_str()), (StatusCode::OK, Some(id.as_str())));
    // Joining again from the same phone is the same player
    let r = send(&t.guest, "POST", &format!("/api/pocket/{code}/join"), Some(json!({ "name": "Someone else" })), &guest_req(&code, &key)).await;
    assert_eq!((r.status, r.body["me"]["id"].as_str()), (StatusCode::OK, Some(id.as_str())));
    assert_eq!(r.body["pocket"]["players"], 1);
    // The name is taken (any case); rejoining by name gives a second key, both work
    let r = join(&t, &code, json!({ "name": "MIA" })).await;
    assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::CONFLICT, Some("name_taken")));
    let r = rejoin(&t, &code, json!({ "name": "mia" })).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let key2 = r.cookie(&guest::guest_cookie(&code)).unwrap();
    assert_ne!(key, key2);
    assert_eq!(guest_state(&t, &code, &key).await.status, StatusCode::OK);
    assert_eq!(guest_state(&t, &code, &key2).await.body["me"]["id"], id.as_str());
    let r = rejoin(&t, &code, json!({ "name": "Nobody" })).await;
    assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::NOT_FOUND, Some("no_such_name")));
    // No cookie, no state
    let r = send(&t.guest, "GET", &format!("/api/pocket/{code}/state"), None, &Req::default()).await;
    assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::UNAUTHORIZED, Some("signed_out")));
    // The name filter
    for (name, err) in [("", "name_empty"), ("   ", "name_empty"), ("abcdefghijklmnopqrstu", "name_too_long"), ("fuckface", "name_not_allowed"), ("www.spam.io", "name_not_allowed"), ("sh1t", "name_not_allowed")] {
        let r = join(&t, &code, json!({ "name": name })).await;
        assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::BAD_REQUEST, Some(err)), "{name:?}");
    }
    let r = join(&t, &code, json!({ "name": "Ok", "team": "big dick energy" })).await;
    assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::BAD_REQUEST, Some("bad_team")));
    let r = join(&t, &code, json!({ "name": "Ok", "avatar": "<img>" })).await;
    assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::BAD_REQUEST, Some("bad_avatar")));
    assert_eq!(join(&t, &code, json!({ "name": "Scunthorpe" })).await.status, StatusCode::CREATED);
}

#[tokio::test]
async fn the_host_removes_a_player() {
    let t = setup(true).await;
    let (code, host) = make(&t, json!({ "title": "Remove" })).await;
    let (id, key) = joined(&t, &code, "Spammer").await;
    joined(&t, &code, "Mia").await;
    let r = send(&t.guest, "POST", &format!("/api/pocket/{code}/host/remove"), Some(json!({ "player_id": id })), &host_req(&host)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["pocket"]["players"], 1);
    assert_eq!(guest_state(&t, &code, &key).await.status, StatusCode::UNAUTHORIZED);
    let r = rejoin(&t, &code, json!({ "name": "Spammer" })).await;
    assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::FORBIDDEN, Some("removed")));
    let r = join(&t, &code, json!({ "name": "spammer" })).await;
    assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::FORBIDDEN, Some("removed")));
    let r = send(&t.guest, "POST", &format!("/api/pocket/{code}/host/remove"), Some(json!({ "player_id": id })), &host_req(&host)).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    // A guest can't remove anyone
    let r = send(&t.guest, "POST", &format!("/api/pocket/{code}/host/remove"), Some(json!({ "player_id": id })), &guest_req(&code, &key)).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn sixty_players_then_full() {
    let t = setup(true).await;
    let (code, _) = make(&t, json!({ "title": "Full", "max_players": 500 })).await;
    for i in 0..60 {
        joined(&t, &code, &format!("Player {i}")).await;
    }
    let r = join(&t, &code, json!({ "name": "Player 61" })).await;
    assert_eq!((r.status, r.body["error"].as_str(), r.body["max_players"].as_u64()), (StatusCode::CONFLICT, Some("full"), Some(60)), "a kit can't go past 60");
    let (small, _) = make(&t, json!({ "title": "Small", "max_players": 2 })).await;
    joined(&t, &small, "A").await;
    joined(&t, &small, "B").await;
    assert_eq!(join(&t, &small, json!({ "name": "C" })).await.status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn signins_and_actions_are_limited() {
    let t = setup(true).await;
    let (code, _) = make(&t, json!({ "title": "Limits" })).await;
    // One address: a burst of 30 sign-in tries, then 429 (rejoin of a missing name costs a try too)
    let mut statuses = Vec::new();
    for _ in 0..32 {
        statuses.push(send(&t.guest, "POST", &format!("/api/pocket/{code}/rejoin"), Some(json!({ "name": "x" })), &Req { ip: Some("192.0.2.7"), ..Default::default() }).await.status);
    }
    assert!(statuses[..30].iter().all(|s| *s == StatusCode::NOT_FOUND), "{statuses:?}");
    assert_eq!(statuses[31], StatusCode::TOO_MANY_REQUESTS);
    // Actions: 10 a second per guest
    let (_, key) = joined(&t, &code, "Tapper").await;
    let mut statuses = Vec::new();
    for _ in 0..25 {
        statuses.push(send(&t.guest, "POST", &format!("/api/pocket/{code}/action"), Some(json!({ "name": "tap" })), &guest_req(&code, &key)).await.status);
    }
    assert!(statuses[..10].iter().all(|s| *s == StatusCode::OK), "{statuses:?}");
    assert!(statuses.contains(&StatusCode::TOO_MANY_REQUESTS), "{statuses:?}");
    // Named actions only, and only the ones for that side
    let (_, key2) = joined(&t, &code, "Other").await;
    for name in ["advance", "nope", ""] {
        let r = send(&t.guest, "POST", &format!("/api/pocket/{code}/action"), Some(json!({ "name": name })), &guest_req(&code, &key2)).await;
        assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::BAD_REQUEST, Some("unknown_action")), "{name:?}");
    }
    let r = send(&t.guest, "POST", &format!("/api/pocket/{code}/action"), Some(json!({ "name": "set_secret", "body": { "secret": "x".repeat(51) } })), &guest_req(&code, &key2)).await;
    assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::BAD_REQUEST, Some("bad_action")));
    // Big bodies stop at 16 KB
    let r = send(&t.guest, "POST", &format!("/api/pocket/{code}/action"), Some(json!({ "name": "tap", "body": { "pad": "x".repeat(20_000) } })), &guest_req(&code, &key2)).await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE);
}

// ---- PINs ----

#[tokio::test]
async fn pin_lock_after_five_hard_lock_after_ten_and_the_reset_code() {
    let t = setup(true).await;
    let (code, host) = make(&t, json!({ "title": "Santa", "pin": true })).await;
    let r = join(&t, &code, json!({ "name": "Mia" })).await;
    assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::BAD_REQUEST, Some("pin_required")));
    let r = join(&t, &code, json!({ "name": "Mia", "pin": "12345" })).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    let r = join(&t, &code, json!({ "name": "Mia", "pin": "4821" })).await;
    assert_eq!(r.status, StatusCode::CREATED);
    let id = r.body["me"]["id"].as_str().unwrap().to_string();
    let first_key = r.cookie(&guest::guest_cookie(&code)).unwrap();
    let row = t.state.db.pocket_player(&code, &id).await.unwrap().unwrap();
    // The stored value is the argon2 hash of the PIN with this player's salt, not the PIN. (Not
    // `!h.contains("4821")`: four hex digits turn up in a random 64-character hash about 1 run in 1,075.)
    let (hash, salt) = (row.pin_hash.as_deref().unwrap_or_default(), row.pin_salt.as_deref().unwrap_or_default());
    assert!(hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) && hash == keys::hash_secret("4821", salt), "only an argon2 hash is kept: {hash}");
    // 4 wrong tries: the page is told how many are left
    for left in [4, 3, 2, 1] {
        let r = rejoin(&t, &code, json!({ "name": "Mia", "pin": "0000" })).await;
        assert_eq!((r.status, r.body["error"].as_str(), r.body["tries_left"].as_i64()), (StatusCode::UNAUTHORIZED, Some("wrong_pin"), Some(left)));
    }
    // The signed-in phone hears about it
    let r = guest_state(&t, &code, &first_key).await;
    assert_eq!(r.body["me"]["notices"][0]["kind"], "wrong_pin");
    // The 5th: a 10-minute wait, and even the right PIN waits
    let r = rejoin(&t, &code, json!({ "name": "Mia", "pin": "0000" })).await;
    assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::LOCKED, Some("locked")));
    let until = chrono::DateTime::parse_from_rfc3339(r.body["until"].as_str().unwrap()).unwrap().with_timezone(&Utc);
    assert!((until - Utc::now() - Duration::minutes(10)).num_seconds().abs() < 30, "{until}");
    let r = rejoin(&t, &code, json!({ "name": "Mia", "pin": "4821" })).await;
    assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::LOCKED, Some("locked")));
    // 10 minutes later (the wait moved into the past)
    let mut c = after(&t, &code, &id).await;
    c.locked_until = Some(Utc::now() - Duration::seconds(1));
    t.state.db.pocket_set_pin_counters(&code, &id, &c).await.unwrap();
    for left in [4, 3, 2, 1] {
        let r = rejoin(&t, &code, json!({ "name": "Mia", "pin": "1111" })).await;
        assert_eq!((r.status, r.body["tries_left"].as_i64()), (StatusCode::UNAUTHORIZED, Some(left)));
    }
    // The 10th wrong try in total: locked until the host makes a reset code
    let r = rejoin(&t, &code, json!({ "name": "Mia", "pin": "1111" })).await;
    assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::LOCKED, Some("hard_locked")));
    let mut c = after(&t, &code, &id).await;
    c.locked_until = None;
    t.state.db.pocket_set_pin_counters(&code, &id, &c).await.unwrap();
    let r = rejoin(&t, &code, json!({ "name": "Mia", "pin": "4821" })).await;
    assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::LOCKED, Some("hard_locked")), "waiting doesn't open a hard lock");
    // The host's reset: a code once, 24 hours, nothing else about the player
    let r = send(&t.guest, "POST", &format!("/api/pocket/{code}/host/reset-pin"), Some(json!({ "player_id": id })), &host_req(&host)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body.as_object().unwrap().len(), 2, "only the code and its expiry: {}", r.body);
    let reset = r.body["code"].as_str().unwrap().to_string();
    assert_eq!(reset.len(), 4);
    let expires = chrono::DateTime::parse_from_rfc3339(r.body["expires_at"].as_str().unwrap()).unwrap().with_timezone(&Utc);
    assert!((expires - Utc::now() - Duration::hours(24)).num_seconds().abs() < 30);
    // The old PIN and every key of the player stop working
    assert_eq!(guest_state(&t, &code, &first_key).await.status, StatusCode::UNAUTHORIZED);
    let r = rejoin(&t, &code, json!({ "name": "Mia", "pin": "4821" })).await;
    assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::CONFLICT, Some("reset_pending")));
    // A wrong code counts as a wrong try
    let wrong = if reset == "AAAA" { "BBBB" } else { "AAAA" };
    let r = rejoin(&t, &code, json!({ "name": "Mia", "reset_code": wrong, "new_pin": "2468" })).await;
    assert_eq!((r.status, r.body["tries_left"].as_i64()), (StatusCode::UNAUTHORIZED, Some(4)));
    let r = rejoin(&t, &code, json!({ "name": "Mia", "reset_code": reset, "new_pin": "12" })).await;
    assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::BAD_REQUEST, Some("pin_required")));
    let r = rejoin(&t, &code, json!({ "name": "Mia", "reset_code": reset.to_lowercase(), "new_pin": "2468" })).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let kinds: Vec<&str> = r.body["notices"].as_array().unwrap().iter().filter_map(|n| n["kind"].as_str()).collect();
    assert_eq!(kinds, ["wrong_pin", "pin_reset"], "the next sign-in says someone tried a wrong PIN, and that the host reset it");
    let new_key = r.cookie(&guest::guest_cookie(&code)).unwrap();
    assert_eq!(guest_state(&t, &code, &new_key).await.body["me"]["notices"], json!([]));
    // Single use
    let r = rejoin(&t, &code, json!({ "name": "Mia", "reset_code": reset, "new_pin": "1357" })).await;
    assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::CONFLICT, Some("no_reset")));
    assert_eq!(rejoin(&t, &code, json!({ "name": "Mia", "pin": "4821" })).await.status, StatusCode::UNAUTHORIZED, "the old PIN is gone");
    assert_eq!(rejoin(&t, &code, json!({ "name": "Mia", "pin": "2468" })).await.status, StatusCode::OK);
    // An unused code expires after 24 hours
    let r = send(&t.guest, "POST", &format!("/api/pocket/{code}/host/reset-pin"), Some(json!({ "player_id": id })), &host_req(&host)).await;
    let reset = r.body["code"].as_str().unwrap().to_string();
    let salt = t.state.db.pocket_player(&code, &id).await.unwrap().unwrap().pin_salt.unwrap();
    let issued = Utc::now() - Duration::hours(25);
    t.state.db.pocket_pin_reset(&code, &id, &keys::hash_secret(&reset, &salt), issued + Duration::hours(24), issued).await.unwrap();
    let r = rejoin(&t, &code, json!({ "name": "Mia", "reset_code": reset, "new_pin": "1357" })).await;
    assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::GONE, Some("reset_expired")));
    // A pocket without PINs has no resets
    let (plain, plain_host) = make(&t, json!({ "title": "Plain" })).await;
    let (pid, _) = joined(&t, &plain, "Jo").await;
    let r = send(&t.guest, "POST", &format!("/api/pocket/{plain}/host/reset-pin"), Some(json!({ "player_id": pid })), &host_req(&plain_host)).await;
    assert_eq!(r.status, StatusCode::CONFLICT);
}

async fn after(t: &T, code: &str, id: &str) -> kwnt::db::pocket::PinCounters {
    let p = t.state.db.pocket_player(code, id).await.unwrap().unwrap();
    kwnt::db::pocket::PinCounters { wrong_tries: p.wrong_tries, total_wrong: p.total_wrong, locked_until: p.locked_until, pin_locked: p.pin_locked, last_wrong_at: p.last_wrong_at }
}

#[tokio::test]
async fn seen_notices_stop_showing_but_keep_the_counters() {
    let t = setup(true).await;
    let (code, _) = make(&t, json!({ "title": "Santa", "pin": true })).await;
    let r = join(&t, &code, json!({ "name": "Mia", "pin": "4821" })).await;
    let key = r.cookie(&guest::guest_cookie(&code)).unwrap();
    let id = r.body["me"]["id"].as_str().unwrap().to_string();
    for _ in 0..3 {
        rejoin(&t, &code, json!({ "name": "Mia", "pin": "0000" })).await;
    }
    let r = send(&t.guest, "POST", &format!("/api/pocket/{code}/notices/seen"), None, &guest_req(&code, &key)).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert_eq!(guest_state(&t, &code, &key).await.body["me"]["notices"], json!([]));
    let c = after(&t, &code, &id).await;
    assert_eq!((c.wrong_tries, c.total_wrong), (3, 3), "seeing a notice gives a guesser no fresh tries");
}

// ---- Views: polling and WebSocket, and nothing private leaks ----

type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn ws_connect(addr: SocketAddr, code: &str, cookie: Option<(String, String)>, bearer: Option<&str>, view: Option<&str>) -> Ws {
    let q = view.map(|v| format!("?view={v}")).unwrap_or_default();
    let mut req = format!("ws://{addr}/api/pocket/{code}/ws{q}").into_client_request().unwrap();
    req.headers_mut().insert("origin", format!("http://{addr}").parse().unwrap());
    if let Some((k, v)) = cookie {
        req.headers_mut().insert("cookie", format!("{k}={v}").parse().unwrap());
    }
    if let Some(b) = bearer {
        req.headers_mut().insert("authorization", format!("Bearer {b}").parse().unwrap());
    }
    tokio_tungstenite::connect_async(req).await.expect("ws connects").0
}

async fn next_state(ws: &mut Ws) -> Value {
    loop {
        let msg = tokio::time::timeout(std::time::Duration::from_secs(5), ws.next()).await.expect("a message within 5 s").unwrap().unwrap();
        if let Message::Text(t) = msg {
            let mut v: Value = serde_json::from_str(&t).unwrap();
            if let Some(o) = v.as_object_mut() {
                if let Some(ty) = o.remove("type") {
                    assert!(ty == "state" || o.is_empty(), "{t}");
                }
            }
            return v;
        }
    }
}

/// The next text frame as sent (with its `type`), skipping pings.
async fn next_frame(ws: &mut Ws) -> Value {
    loop {
        let msg = tokio::time::timeout(std::time::Duration::from_secs(5), ws.next()).await.expect("a message within 5 s").unwrap().unwrap();
        if let Message::Text(t) = msg {
            return serde_json::from_str(&t).unwrap();
        }
    }
}

#[tokio::test]
async fn polling_and_websocket_deliver_the_same_state() {
    let t = setup(true).await;
    let (code, host) = make(&t, json!({ "title": "Live" })).await;
    let addr = t.state.pocket.listener.addr().expect("the guest listener runs");
    let (_, key) = joined(&t, &code, "Mia").await;
    let mut ws = ws_connect(addr, &code, Some((guest::guest_cookie(&code), key.clone())), None, None).await;
    let first = next_state(&mut ws).await;
    assert_eq!(first, guest_state(&t, &code, &key).await.body);
    // A tap, then the host's advance: each arrives over ws exactly as polling shows it
    let r = send(&t.guest, "POST", &format!("/api/pocket/{code}/action"), Some(json!({ "name": "tap" })), &guest_req(&code, &key)).await;
    assert_eq!(r.status, StatusCode::OK);
    let pushed = next_state(&mut ws).await;
    assert_eq!(pushed["view"]["me"]["taps"], 1);
    assert_eq!(pushed, guest_state(&t, &code, &key).await.body);
    send(&t.guest, "POST", &format!("/api/pocket/{code}/host/action"), Some(json!({ "name": "advance" })), &host_req(&host)).await;
    let pushed = next_state(&mut ws).await;
    assert_eq!(pushed["view"]["round"], 1);
    let polled = guest_state(&t, &code, &key).await.body;
    assert_eq!(pushed, polled);
    // Polling with the version it has: 204, no body
    let v = polled["version"].as_i64().unwrap();
    let r = send(&t.guest, "GET", &format!("/api/pocket/{code}/state?since={v}"), None, &guest_req(&code, &key)).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    // The real listener answers the same (and only its routes)
    let http = reqwest::Client::new();
    let r = http.get(format!("http://{addr}/api/pocket/{code}/state")).header("cookie", format!("kp_{code}={key}")).send().await.unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(r.json::<Value>().await.unwrap(), polled);
    assert_eq!(http.get(format!("http://{addr}/api/health")).send().await.unwrap().status(), 404);
    // A WebSocket from another site, or without a key, doesn't open
    let mut req = format!("ws://{addr}/api/pocket/{code}/ws").into_client_request().unwrap();
    req.headers_mut().insert("origin", "https://evil.example".parse().unwrap());
    req.headers_mut().insert("cookie", format!("kp_{code}={key}").parse().unwrap());
    assert!(tokio_tungstenite::connect_async(req).await.is_err());
    let mut req = format!("ws://{addr}/api/pocket/{code}/ws").into_client_request().unwrap();
    req.headers_mut().insert("origin", format!("http://{addr}").parse().unwrap());
    assert!(tokio_tungstenite::connect_async(req).await.is_err());
    // Removed by the host: the socket says removed (not signed_out), so the page shows it at once
    let id = polled["me"]["id"].as_str().unwrap().to_string();
    send(&t.guest, "POST", &format!("/api/pocket/{code}/host/remove"), Some(json!({ "player_id": id })), &host_req(&host)).await;
    assert_eq!(next_frame(&mut ws).await, json!({ "type": "removed" }), "removed carries nothing but its type");
    // A PIN reset isn't a removal: that guest's socket says signed_out
    let (pin_code, pin_host) = make(&t, json!({ "title": "Santa", "pin": true })).await;
    let r = join(&t, &pin_code, json!({ "name": "Ola", "pin": "4821" })).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    let (ola, ola_key) = (r.body["me"]["id"].as_str().unwrap().to_string(), r.cookie(&guest::guest_cookie(&pin_code)).unwrap());
    let mut ows = ws_connect(addr, &pin_code, Some((guest::guest_cookie(&pin_code), ola_key)), None, None).await;
    next_state(&mut ows).await;
    let r = send(&t.guest, "POST", &format!("/api/pocket/{pin_code}/host/reset-pin"), Some(json!({ "player_id": ola })), &host_req(&pin_host)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(next_frame(&mut ows).await, json!({ "type": "signed_out" }));
    // Deleted: a host socket hears gone
    let mut hws = ws_connect(addr, &code, None, Some(host.as_str()), Some("host")).await;
    let hstate = next_state(&mut hws).await;
    assert_eq!(hstate["viewer"], "host");
    let _ = ws.send(Message::Close(None)).await;
    pocket::delete(&t.state, &code).await.unwrap();
    let mut gone = false;
    while let Ok(Some(Ok(m))) = tokio::time::timeout(std::time::Duration::from_secs(5), hws.next()).await {
        if let Message::Text(txt) = m {
            gone |= txt.contains("\"gone\"");
        }
    }
    assert!(gone);
}

#[tokio::test]
async fn no_private_field_reaches_another_guest_the_host_or_the_screen() {
    let t = setup(true).await;
    let (code, host) = make(&t, json!({ "title": "Secrets" })).await;
    let addr = t.state.pocket.listener.addr().unwrap();
    let (_, key_a) = joined(&t, &code, "Alice").await;
    let (_, key_b) = joined(&t, &code, "Bob").await;
    let mut ws_b = ws_connect(addr, &code, Some((guest::guest_cookie(&code), key_b.clone())), None, None).await;
    let mut ws_screen = ws_connect(addr, &code, None, Some(host.as_str()), Some("screen")).await;
    next_state(&mut ws_b).await;
    next_state(&mut ws_screen).await;
    const SECRET: &str = "pear-tree-42";
    let r = send(&t.guest, "POST", &format!("/api/pocket/{code}/action"), Some(json!({ "name": "set_secret", "body": { "secret": SECRET } })), &guest_req(&code, &key_a)).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["view"]["me"]["secret"], SECRET, "the owner sees it");
    // A tap so every socket has something to send after the secret was set
    send(&t.guest, "POST", &format!("/api/pocket/{code}/action"), Some(json!({ "name": "tap" })), &guest_req(&code, &key_a)).await;
    let b_ws = next_state(&mut ws_b).await;
    let screen_ws = next_state(&mut ws_screen).await;
    let b_poll = guest_state(&t, &code, &key_b).await.body;
    let host_poll = send(&t.guest, "GET", &format!("/api/pocket/{code}/host/state"), None, &host_req(&host)).await.body;
    let screen_poll = send(&t.guest, "GET", &format!("/api/pocket/{code}/host/state?view=screen"), None, &host_req(&host)).await.body;
    let info = send(&t.guest, "GET", &format!("/api/pocket/{code}/info"), None, &Req::default()).await.body;
    let main_read = send(&t.main, "GET", &format!("/api/pockets/{code}"), None, &Req { peer: Some(LOCAL), ..Default::default() }).await.body;
    let main_list = send(&t.main, "GET", "/api/pockets", None, &Req { peer: Some(LOCAL), ..Default::default() }).await.body;
    for (label, v) in [("B over ws", &b_ws), ("B polling", &b_poll), ("screen over ws", &screen_ws), ("host", &host_poll), ("screen", &screen_poll), ("info", &info), ("main read", &main_read), ("main list", &main_list)] {
        assert!(!v.to_string().contains(SECRET), "{label} leaks the secret: {v}");
    }
    assert_eq!(b_ws["view"]["total_taps"], 1, "B's socket did get the change");
    assert_eq!(host_poll["view"]["secrets_set"], 1, "the host sees a count");
    assert!(!info.to_string().contains("Alice"), "the join page names nobody");
    // The page's PIN hash, salt and keys never go out
    for v in [&b_poll, &host_poll] {
        let s = v.to_string();
        // "key" is checked on field names only: a random code or player id can spell "key" by chance.
        assert!(!s.contains("pin_hash") && !s.contains("salt") && !field_names(v).iter().any(|n| n.contains("key")), "{s}");
    }
}

// ---- The sweeper and the switch ----

async fn create(t: &T, spec: Value) -> String {
    let (s, _) = pocket::create(&t.state, CreateRequest { kit: "test".into(), spec, ..Default::default() }).await.unwrap();
    s.row.code.clone()
}

#[tokio::test]
async fn the_sweeper_deletes_by_each_retention_kind() {
    let t = setup(true).await;
    let now = Utc::now();
    // after_end: 7 days after the end
    let after_end = create(&t, json!({ "title": "Quiz", "retention": "after_end", "days": 7 })).await;
    let (_, key) = joined(&t, &after_end, "Mia").await;
    send(&t.guest, "POST", &format!("/api/pocket/{after_end}/action"), Some(json!({ "name": "tap" })), &guest_req(&after_end, &key)).await;
    // after_date: 7 days after the reveal, ended or not
    let reveal = now + Duration::days(3);
    let after_date = create(&t, json!({ "title": "Santa", "retention": "after_date", "days": 7, "reveal_at": reveal.to_rfc3339() })).await;
    joined(&t, &after_date, "Jo").await;
    // at_end: nothing kept after the end
    let at_end = create(&t, json!({ "title": "Class", "retention": "at_end" })).await;
    joined(&t, &at_end, "Kid").await;
    // closes_at: the sweeper ends it, then its retention runs
    let (closing, _) = pocket::create(&t.state, CreateRequest { kit: "test".into(), spec: json!({ "title": "Vote", "days": 1 }), closes_at: Some(now + Duration::hours(1)), ..Default::default() }).await.unwrap();
    let closing = closing.row.code.clone();

    assert_eq!(pocket::sweep(&t.state, now).await, pocket::Swept::default(), "nothing is due yet");
    pocket::end(&t.state, &after_end).await.unwrap();
    pocket::end(&t.state, &at_end).await.unwrap();
    assert_eq!(t.state.db.pocket_row_counts(&after_end).await.unwrap(), [1, 1, 1, 1]);

    let swept = pocket::sweep(&t.state, Utc::now() + Duration::seconds(1)).await;
    assert_eq!(swept.deleted, 1, "at_end goes at the next sweep");
    assert_eq!(t.state.db.pocket_row_counts(&at_end).await.unwrap(), [0, 0, 0, 0]);

    let swept = pocket::sweep(&t.state, now + Duration::hours(2)).await;
    assert_eq!((swept.ended, swept.deleted), (1, 0), "past closing time it ends");
    assert_eq!(t.state.db.pocket_get(&closing).await.unwrap().unwrap().state, "ended");

    assert_eq!(pocket::sweep(&t.state, now + Duration::hours(23)).await.deleted, 0);
    assert_eq!(pocket::sweep(&t.state, now + Duration::days(2)).await.deleted, 1, "the closed vote, 1 day after it ended");
    assert_eq!(t.state.db.pocket_row_counts(&closing).await.unwrap()[0], 0);
    assert_eq!(pocket::sweep(&t.state, now + Duration::days(6)).await.deleted, 0);
    assert_eq!(t.state.db.pocket_row_counts(&after_end).await.unwrap(), [1, 1, 1, 1]);
    let swept = pocket::sweep(&t.state, now + Duration::days(7) + Duration::minutes(1)).await;
    assert_eq!(swept.deleted, 1, "after_end, 7 days after it ended");
    assert_eq!(t.state.db.pocket_row_counts(&after_end).await.unwrap(), [0, 0, 0, 0], "players, keys and events go too");
    assert_eq!(guest_state(&t, &after_end, &key).await.status, StatusCode::NOT_FOUND);

    assert_eq!(pocket::sweep(&t.state, reveal + Duration::days(7) - Duration::minutes(1)).await.deleted, 0);
    assert_eq!(t.state.db.pocket_get(&after_date).await.unwrap().unwrap().state, "open");
    assert_eq!(pocket::sweep(&t.state, reveal + Duration::days(7) + Duration::minutes(1)).await.deleted, 1, "reveal + 7 days, though still open");
    assert_eq!(t.state.db.pocket_row_counts(&after_date).await.unwrap(), [0, 0, 0, 0]);
}

#[tokio::test]
async fn switched_off_nothing_starts_and_nothing_answers() {
    let t = setup(false).await;
    let local = Req { peer: Some(LOCAL), ..Default::default() };
    assert!(t.state.pocket.listener.addr().is_none(), "no guest listener");
    assert!(!listener::reconcile(&t.state).await);
    assert!(t.state.pocket.listener.addr().is_none());
    // The list is empty; everything else on the main port is 404
    let r = send(&t.main, "GET", "/api/pockets", None, &local).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body, json!({ "enabled": false, "pocket_port": null, "kits": [], "make": false, "pockets": [] }));
    let r = send(&t.main, "POST", "/api/pockets", Some(json!({ "kit": "test", "spec": { "title": "x" } })), &local).await;
    assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::NOT_FOUND, Some("pocket_apps_off")));
    // A pocket left from before: the sweeper leaves it alone and the guest router answers nothing
    let code = create(&t, json!({ "title": "Old", "retention": "at_end" })).await;
    pocket::end(&t.state, &code).await.unwrap();
    assert_eq!(pocket::sweep(&t.state, Utc::now() + Duration::days(30)).await, pocket::Swept::default());
    assert_eq!(t.state.db.pocket_row_counts(&code).await.unwrap()[0], 1);
    for path in [format!("/p/{code}"), format!("/api/pocket/{code}/info"), format!("/tg/?tgWebAppStartParam={code}"), "/tg/go.js".to_string()] {
        assert_eq!(send(&t.guest, "GET", &path, None, &Req::default()).await.status, StatusCode::NOT_FOUND, "{path}");
    }
    for path in [format!("/api/pockets/{code}"), format!("/api/pockets/{code}/end")] {
        let method = if path.ends_with("end") { "POST" } else { "GET" };
        assert_eq!(send(&t.main, method, &path, None, &local).await.status, StatusCode::NOT_FOUND);
    }
    // On: the listener starts and answers; off again: it stops
    t.state.db.set_setting(pocket::SETTING, "on").await.unwrap();
    assert!(listener::reconcile(&t.state).await);
    let addr = t.state.pocket.listener.addr().expect("started");
    let http = reqwest::Client::new();
    assert_eq!(http.get(format!("http://{addr}/p/{code}")).send().await.unwrap().status(), 200);
    t.state.db.set_setting(pocket::SETTING, "off").await.unwrap();
    assert!(!listener::reconcile(&t.state).await);
    assert!(t.state.pocket.listener.addr().is_none());
    let mut refused = false;
    for _ in 0..50 {
        match http.get(format!("http://{addr}/p/{code}")).send().await {
            Err(_) => {
                refused = true;
                break;
            }
            Ok(r) => assert_eq!(r.status(), 404, "a request still in flight finds the switch off"),
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert!(refused, "the port closes");
}

/// pa5's page: the same page for every code, never cached stale; its files are hashed and
/// immutable (unit tests in `guest.rs` serve a fake build); the boot carries only public facts.
#[tokio::test]
async fn the_page_is_no_cache_and_its_boot_is_public() {
    let t = setup(true).await;
    let (code, _) = make(&t, json!({ "title": "Quiz </script><script>x()</script>" })).await;
    let (_, key) = joined(&t, &code, "Mia").await;
    for r in [send(&t.guest, "GET", &format!("/p/{code}"), None, &Req::default()).await, send(&t.guest, "GET", &format!("/p/{code}"), None, &guest_req(&code, &key)).await] {
        assert_eq!(r.status, StatusCode::OK);
        assert_eq!(r.headers["content-security-policy"], guest::CSP);
        assert_eq!(r.headers["cache-control"], "no-cache");
        assert_eq!(r.headers["content-type"], "text/html; charset=utf-8");
        let html = r.body.as_str().unwrap();
        assert!(!html.contains("<script>x()"), "{html}");
        if guest::has_page() {
            let open = r#"<script type="application/json" id="pocket-boot">"#;
            let start = html.find(open).unwrap() + open.len();
            let boot: Value = serde_json::from_str(&html[start..start + html[start..].find("</script>").unwrap()]).unwrap();
            assert_eq!(boot["pocket"]["code"], code.as_str());
        }
    }
    // An unknown code is 404 (and still no-cache, so a later pocket with it isn't hidden)
    let r = send(&t.guest, "GET", "/p/zzzzzz", None, &Req::default()).await;
    assert_eq!((r.status, r.headers["cache-control"].to_str().unwrap()), (StatusCode::NOT_FOUND, "no-cache"));
    // API answers keep no-store
    let r = send(&t.guest, "GET", &format!("/api/pocket/{code}/info"), None, &Req::default()).await;
    assert_eq!(r.headers["cache-control"], "no-store");
    assert_eq!(r.body["pocket"]["code"], code.as_str());
    // The kit's pre-join facts ride along as `view` (the test kit: round and a head count, no names)
    assert_eq!(r.body["view"], json!({ "round": 0, "players": 1 }));
    assert!(!r.body.to_string().contains("Mia"), "{}", r.body);
    if guest::has_page() {
        let r = send(&t.guest, "GET", &format!("/p/{code}"), None, &Req::default()).await;
        let html = r.body.as_str().unwrap();
        let open = r#"<script type="application/json" id="pocket-boot">"#;
        let start = html.find(open).unwrap() + open.len();
        let boot: Value = serde_json::from_str(&html[start..start + html[start..].find("</script>").unwrap()]).unwrap();
        assert_eq!(boot["view"], json!({ "round": 0, "players": 1 }), "the boot is the info JSON");
    }
    // Off: the files are 404 like everything else
    t.state.db.set_setting(pocket::SETTING, "off").await.unwrap();
    assert!(!listener::reconcile(&t.state).await);
    for path in [format!("/p/{code}"), "/p/_a/g-nosuchfile.js".to_string()] {
        assert_eq!(send(&t.guest, "GET", &path, None, &Req::default()).await.status, StatusCode::NOT_FOUND, "{path}");
    }
}

/// santa-gone-page: a link whose pocket was deleted (Delete now, the expiry) or never existed gets the
/// guest page with a boot of exactly `{"gone":true}` and status 404, under the same headers as a
/// live page; nothing about the pocket is in it. A build without the page keeps the placeholder.
#[tokio::test]
async fn a_deleted_or_unknown_link_gets_the_gone_page() {
    let t = setup(true).await;
    let (code, _) = make(&t, json!({ "title": "Office Santa Kriss" })).await;
    let (_, key) = joined(&t, &code, "Mia").await;
    pocket::delete(&t.state, &code).await.unwrap();
    for (path, req) in [
        (format!("/p/{code}"), Req::default()),
        (format!("/p/{code}"), guest_req(&code, &key)),
        ("/p/zzzzzz".to_string(), Req::default()),
        ("/p/NOTACODE".to_string(), Req::default()),
        (format!("/p/{}", "a".repeat(300)), Req::default()),
    ] {
        let r = send(&t.guest, "GET", &path, None, &req).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{path}");
        assert_eq!(r.headers["content-type"], "text/html; charset=utf-8", "{path}");
        assert_eq!(r.headers["cache-control"], "no-cache", "{path}");
        assert_eq!(r.headers["content-security-policy"], guest::CSP, "{path}");
        assert_eq!(r.headers["x-frame-options"], "DENY", "{path}");
        let html = r.body.as_str().unwrap();
        assert!(!html.contains("Kriss") && !html.contains("Mia"), "{path}: {html}");
        if guest::has_page() {
            let open = r#"<script type="application/json" id="pocket-boot">"#;
            let start = html.find(open).expect("the guest page") + open.len();
            let boot: Value = serde_json::from_str(&html[start..start + html[start..].find("</script>").unwrap()]).unwrap();
            assert_eq!(boot, json!({ "gone": true }), "{path}");
        } else {
            assert!(html.contains("There&#39;s no pocket app here.") || html.contains("There's no pocket app here."), "{path}: {html}");
            assert!(!html.contains("<script"), "{path}: {html}");
        }
    }
    // The switch off still answers nothing: no page, gone or not
    t.state.db.set_setting(pocket::SETTING, "off").await.unwrap();
    assert!(!listener::reconcile(&t.state).await);
    let r = send(&t.guest, "GET", &format!("/p/{code}"), None, &Req::default()).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert!(!r.body.to_string().contains("pocket-boot"), "{}", r.body);
}

/// santa-gone-page F1: when the box can't read its own database, a link answers that error's status
/// with the "Try again" placeholder, never the gone page: the pocket may well still be there.
#[tokio::test]
async fn a_link_the_box_cant_read_says_try_again_never_gone() {
    let t = setup(true).await;
    let path = "/p/zzzzzz";
    assert!(keys::valid_code("zzzzzz"));
    // Control: a readable database with no such pocket is the gone page
    assert_eq!(send(&t.guest, "GET", path, None, &Req::default()).await.status, StatusCode::NOT_FOUND);
    // Another connection takes the pockets table away, so the next read fails (not "no such pocket")
    let opts = sqlx::sqlite::SqliteConnectOptions::new().filename(t._tmp.path().join("data").join("kwnt.db"));
    let raw = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect_with(opts).await.unwrap();
    sqlx::query("ALTER TABLE pocket_apps RENAME TO pocket_apps_away").execute(&raw).await.unwrap();
    raw.close().await;
    let r = send(&t.guest, "GET", path, None, &Req::default()).await;
    assert_eq!(r.status, StatusCode::INTERNAL_SERVER_ERROR, "{}", r.body);
    assert_eq!(r.headers["content-type"], "text/html; charset=utf-8");
    assert_eq!(r.headers["content-security-policy"], guest::CSP);
    let html = r.body.as_str().unwrap();
    assert!(html.contains("<title>Try again</title>") && html.contains("Reload in a moment."), "{html}");
    assert!(!html.contains("pocket-boot") && !html.contains("gone") && !html.contains("<script"), "never the gone boot: {html}");
}

/// Every object field name in `v`, at any depth.
fn field_names(v: &Value) -> Vec<String> {
    match v {
        Value::Object(m) => m.iter().flat_map(|(k, v)| std::iter::once(k.clone()).chain(field_names(v))).collect(),
        Value::Array(a) => a.iter().flat_map(field_names).collect(),
        _ => vec![],
    }
}

// ---- pa12 SE4: a poll or a socket doesn't tell a guest when someone did something private ----

/// One guest's poll and socket, around another guest's write only that guest can see (the test
/// kit's `set_secret`): with `seen` the poll answers 204 and the socket stays quiet; a change both
/// can see (a tap counts in `total_taps`) answers 200 with a new tag. A page that sends no `seen`
/// gets today's answer by version (old pages keep working).
#[tokio::test]
async fn another_guests_private_write_is_not_news_to_a_poll_or_a_socket() {
    let t = setup(true).await;
    let (code, host) = make(&t, json!({ "title": "Quiet" })).await;
    let addr = t.state.pocket.listener.addr().expect("the guest listener runs");
    let (_, ana) = joined(&t, &code, "Ana").await;
    let (_, ben) = joined(&t, &code, "Ben").await;
    let first = guest_state(&t, &code, &ana).await.body;
    let v = first["version"].as_i64().unwrap();
    let tag = first["seen"].as_str().expect("the state carries seen").to_string();
    assert_eq!(tag.len(), 16, "{tag}");
    assert!(tag.chars().all(|c| c.is_ascii_hexdigit()), "{tag}");
    assert_eq!(guest_state(&t, &code, &ana).await.body["seen"], tag.as_str(), "the same tag while nothing changed");
    let mut ws = ws_connect(addr, &code, Some((guest::guest_cookie(&code), ana.clone())), None, None).await;
    assert_eq!(next_state(&mut ws).await["seen"], tag.as_str());
    let screen = send(&t.guest, "GET", &format!("/api/pocket/{code}/host/state?view=screen"), None, &host_req(&host)).await.body;
    let remote = send(&t.guest, "GET", &format!("/api/pocket/{code}/host/state"), None, &host_req(&host)).await.body;

    // Ben sets a secret: only Ben's view (and the host's count) shows it
    let r = send(&t.guest, "POST", &format!("/api/pocket/{code}/action"), Some(json!({ "name": "set_secret", "body": { "secret": "blue" } })), &guest_req(&code, &ben)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert!(r.body["version"].as_i64().unwrap() > v, "the write moved the version: {}", r.body);
    let poll = |q: String| {
        let (t, code, ana) = (&t, code.clone(), ana.clone());
        async move { send(&t.guest, "GET", &format!("/api/pocket/{code}/state?{q}"), None, &guest_req(&code, &ana)).await }
    };
    let r = poll(format!("since={v}&seen={tag}")).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "nothing Ana can see changed: {}", r.body);
    assert_eq!(poll(format!("seen={tag}")).await.status, StatusCode::NO_CONTENT, "seen alone works too");
    // An old page (no seen) still hears of the new version, as before
    let r = poll(format!("since={v}")).await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(r.body["version"].as_i64().unwrap() > v);
    assert_eq!(r.body["seen"], tag.as_str(), "Ana's view is the same");
    // A tag that isn't Ana's current one gets the state
    assert_eq!(poll(format!("since={v}&seen=0000000000000000")).await.status, StatusCode::OK);

    // The host's state: the big screen shows no secrets (204), the remote counts them (200)
    let q = |view: &str, s: &Value| format!("/api/pocket/{code}/host/state?{view}since={v}&seen={}", s["seen"].as_str().unwrap());
    assert_eq!(send(&t.guest, "GET", &q("view=screen&", &screen), None, &host_req(&host)).await.status, StatusCode::NO_CONTENT);
    let r = send(&t.guest, "GET", &q("", &remote), None, &host_req(&host)).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["view"]["secrets_set"], 1);
    assert_ne!(r.body["seen"], remote["seen"]);

    // Ben taps: everyone sees total_taps, so Ana's poll and socket both get it, with a new tag.
    // The socket's next frame is this one: the secret before it sent nothing.
    let r = send(&t.guest, "POST", &format!("/api/pocket/{code}/action"), Some(json!({ "name": "tap" })), &guest_req(&code, &ben)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let pushed = next_state(&mut ws).await;
    assert_eq!(pushed["view"]["total_taps"], 1, "{pushed}");
    let r = poll(format!("since={v}&seen={tag}")).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["view"]["total_taps"], 1);
    assert_ne!(r.body["seen"], tag.as_str());
    assert_eq!(r.body, pushed, "polling and the socket still agree");
}

/// The tag leaves out the version and the fields that move with the clock alone, and nothing else.
#[test]
fn the_seen_tag_ignores_the_version_and_clock_only_fields() {
    let a = json!({ "api": 1, "version": 3, "me": null, "view": { "now": "2026-12-04T22:00:00Z", "timer": { "ends_at": "x", "seconds_left": 30 }, "time": { "remaining_ms": 9000 }, "round": 1 } });
    let b = json!({ "api": 1, "version": 9, "me": null, "view": { "now": "2026-12-04T22:00:07Z", "timer": { "ends_at": "x", "seconds_left": 23 }, "time": { "remaining_ms": 2000 }, "round": 1 } });
    assert_eq!(pocket::seen_tag(&a), pocket::seen_tag(&b));
    let mut c = b.clone();
    c["view"]["round"] = json!(2);
    assert_ne!(pocket::seen_tag(&b), pocket::seen_tag(&c));
    let mut d = b.clone();
    d["view"]["timer"]["ends_at"] = json!("y");
    assert_ne!(pocket::seen_tag(&b), pocket::seen_tag(&d), "a new deadline is news");
    let mut e = b.clone();
    e["seen"] = json!(pocket::seen_tag(&b));
    assert_eq!(pocket::seen_tag(&b), pocket::seen_tag(&e), "the tag doesn't hash itself");
}

// ---- pa12 #14 (DS5): a cap on open sockets ----

/// A socket the server refuses before the upgrade: (status, JSON body).
async fn ws_refused(addr: SocketAddr, code: &str, cookie: (String, String)) -> (u16, Value) {
    let mut req = format!("ws://{addr}/api/pocket/{code}/ws").into_client_request().unwrap();
    req.headers_mut().insert("origin", format!("http://{addr}").parse().unwrap());
    req.headers_mut().insert("cookie", format!("{}={}", cookie.0, cookie.1).parse().unwrap());
    match tokio_tungstenite::connect_async(req).await {
        Err(tokio_tungstenite::tungstenite::Error::Http(res)) => {
            let body = res.body().as_deref().and_then(|b| serde_json::from_slice(b).ok()).unwrap_or(Value::Null);
            (res.status().as_u16(), body)
        }
        Err(e) => panic!("expected an HTTP refusal, got {e}"),
        Ok(_) => panic!("expected an HTTP refusal, but the socket opened"),
    }
}

/// Waits (at most 5 s) until `viewer` holds `n` open sockets on `code`.
async fn open_sockets_become(t: &T, code: &str, viewer: &str, n: usize) {
    for _ in 0..100 {
        if t.state.pocket.sockets.open(code, viewer).1 == n {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("{viewer} still holds {:?} sockets on {code}, not {n}", t.state.pocket.sockets.open(code, viewer));
}

#[tokio::test]
async fn a_fifth_socket_for_one_guest_is_refused_and_closing_one_frees_its_place() {
    let t = setup(true).await;
    let (code, host) = make(&t, json!({ "title": "Tabs" })).await;
    let addr = t.state.pocket.listener.addr().expect("the guest listener runs");
    let (id, key) = joined(&t, &code, "Mia").await;
    // Ola joins before Mia's tabs open: a join pushes a roster frame to every open socket,
    // which the tabs would otherwise read in place of the advance below
    let (_, ola_key) = joined(&t, &code, "Ola").await;
    let mia = (guest::guest_cookie(&code), key.clone());
    let viewer = format!("g:{id}");
    assert_eq!(pocket::sockets::PER_VIEWER, 4);
    let mut tabs = Vec::new();
    for _ in 0..pocket::sockets::PER_VIEWER {
        let mut ws = ws_connect(addr, &code, Some(mia.clone()), None, None).await;
        next_state(&mut ws).await;
        tabs.push(ws);
    }
    assert_eq!(t.state.pocket.sockets.open(&code, &viewer), (4, 4));
    // The fifth: 429 slow_down with the existing busy sentence, before any upgrade
    let (status, body) = ws_refused(addr, &code, mia.clone()).await;
    assert_eq!(status, 429, "{body}");
    assert_eq!(body["error"], "slow_down", "{body}");
    assert_eq!(body["message"], pocket::limits::POCKET_BUSY, "{body}");
    assert_eq!(t.state.pocket.sockets.open(&code, &viewer), (4, 4), "a refused socket takes no place");
    // Polling still answers her, as the page falls back to it
    assert_eq!(guest_state(&t, &code, &key).await.status, StatusCode::OK);
    // Another guest and the host have their own count
    let mut ola = ws_connect(addr, &code, Some((guest::guest_cookie(&code), ola_key)), None, None).await;
    next_state(&mut ola).await;
    let mut hws = ws_connect(addr, &code, None, Some(host.as_str()), Some("host")).await;
    next_state(&mut hws).await;
    // The first four keep working
    send(&t.guest, "POST", &format!("/api/pocket/{code}/host/action"), Some(json!({ "name": "advance" })), &host_req(&host)).await;
    for ws in tabs.iter_mut() {
        assert_eq!(next_state(ws).await["view"]["round"], 1);
    }
    // Closing one frees its place, and the next one opens
    let mut first = tabs.remove(0);
    first.send(Message::Close(None)).await.unwrap();
    drop(first);
    open_sockets_become(&t, &code, &viewer, 3).await;
    let mut again = ws_connect(addr, &code, Some(mia.clone()), None, None).await;
    assert_eq!(next_state(&mut again).await["view"]["round"], 1);
    assert_eq!(ws_refused(addr, &code, mia.clone()).await.0, 429, "full again");
    // A socket dropped without a close (a tab killed) frees its place too
    drop(again);
    open_sockets_become(&t, &code, &viewer, 3).await;
    drop((tabs, ola, hws));
    open_sockets_become(&t, &code, &viewer, 0).await;
    for _ in 0..100 {
        if t.state.pocket.sockets.open(&code, "").0 == 0 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(t.state.pocket.sockets.open(&code, "").0, 0, "every place is free once all close");
}

/// tg-mini-app: `pocket_telegram_bot` (off by default) names the box's Telegram bot in `/info` and lets
/// Telegram's web client frame guest pages: `frame-ancestors https://web.telegram.org` and no
/// X-Frame-Options, with the rest of the CSP byte for byte. Off, every header is today's; the owner
/// app never changes; a value that isn't a bot username is refused with a sentence.
#[tokio::test]
async fn a_telegram_bot_lets_telegram_web_frame_guest_pages_and_nothing_else() {
    let t = setup(true).await;
    let (code, _) = make(&t, json!({ "title": "Santa" })).await;
    let local = Req { peer: Some(LOCAL), ..Default::default() };
    let pages = [format!("/p/{code}"), "/p/zzzzzz".to_string()];
    let info = format!("/api/pocket/{code}/info");
    async fn owner_headers(t: &T) -> HeaderMap {
        let mut h = send(&t.main, "GET", "/", None, &Req { peer: Some(LOCAL), ..Default::default() }).await.headers;
        h.remove("date");
        h
    }
    fn csp(r: &Res) -> Vec<String> {
        r.headers.get_all("content-security-policy").iter().map(|v| v.to_str().unwrap().to_string()).collect()
    }
    async fn off_checks(t: &T, pages: &[String], info: &str, label: &str) {
        for path in pages.iter().map(String::as_str).chain([info]) {
            let r = send(&t.guest, "GET", path, None, &Req::default()).await;
            assert_eq!(csp(&r), vec![guest::CSP.to_string()], "{label} {path}");
            assert_eq!(r.headers.get_all("x-frame-options").iter().collect::<Vec<_>>(), vec!["DENY"], "{label} {path}");
        }
        let r = send(&t.guest, "GET", info, None, &Req::default()).await;
        assert!(r.body.get("telegram").is_none(), "{label}: {}", r.body);
    }
    assert_eq!(guest::CSP_TELEGRAM, guest::CSP.replace("frame-ancestors 'none'", "frame-ancestors https://web.telegram.org"), "only frame-ancestors differs");

    // Off (the default): today's headers everywhere, no `telegram` in /info
    assert_eq!(send(&t.main, "GET", "/api/settings", None, &local).await.body["pocket_telegram_bot"], "off");
    let owner_off = owner_headers(&t).await;
    off_checks(&t, &pages, &info, "default").await;

    // A value that isn't a bot username is refused with its sentence, and nothing is stored
    let long = format!("{}Bot", "a".repeat(30));
    for bad in ["kwantSanta", "@x", "Bot", "1kwantSantaBot", "_kwantSantaBot", "kwant-SantaBot", "kwant SantaBot", "kwantSantaBOT", long.as_str(), "https://t.me/kwantSantaBot", "on", "@"] {
        let r = send(&t.main, "POST", "/api/settings", Some(json!({ "pocket_telegram_bot": bad })), &local).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{bad}");
        let e = r.body["error"].as_str().unwrap();
        assert!(e.starts_with("pocket_telegram_bot must be off or a Telegram bot username like kwantSantaBot") && e.ends_with(bad.trim()), "{bad}: {e}");
    }
    assert_eq!(t.state.db.get_setting(pocket::TELEGRAM_BOT_SETTING).await.unwrap(), None);
    for (good, stored) in [("abcbot", "abcbot"), (" @kwant_2Bot ", "kwant_2Bot"), (&format!("{}Bot", "a".repeat(29)) as &str, &format!("{}Bot", "a".repeat(29)) as &str)] {
        assert_eq!(pocket::telegram_bot_setting_value(good).as_deref(), Ok(stored), "{good}");
    }
    // A bad value written past the API (by hand) reads as off
    t.state.db.set_setting(pocket::TELEGRAM_BOT_SETTING, "not a bot").await.unwrap();
    off_checks(&t, &pages, &info, "bad stored value").await;

    // On: guest pages may be framed by web.telegram.org only; JSON keeps today's headers
    let r = send(&t.main, "POST", "/api/settings", Some(json!({ "pocket_telegram_bot": "@kwantSantaBot" })), &local).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(t.state.db.get_setting(pocket::TELEGRAM_BOT_SETTING).await.unwrap().as_deref(), Some("kwantSantaBot"));
    assert_eq!(send(&t.main, "GET", "/api/settings", None, &local).await.body["pocket_telegram_bot"], "kwantSantaBot");
    for path in &pages {
        let r = send(&t.guest, "GET", path, None, &Req::default()).await;
        assert_eq!(r.headers["content-type"], "text/html; charset=utf-8", "{path}");
        assert_eq!(csp(&r), vec![guest::CSP_TELEGRAM.to_string()], "{path}");
        assert!(r.headers.get("x-frame-options").is_none(), "{path}");
        assert_eq!(r.headers["x-content-type-options"], "nosniff", "{path}");
        assert_eq!(r.headers["referrer-policy"], "no-referrer", "{path}");
    }
    let r = send(&t.guest, "GET", &info, None, &Req::default()).await;
    // pocket-telegram: `link` beside it, the invite the page's button sends
    assert_eq!(r.body["telegram"], json!({ "bot": "kwantSantaBot", "link": format!("https://t.me/kwantSantaBot?startapp={code}") }), "{}", r.body);
    assert_eq!(csp(&r), vec![guest::CSP.to_string()]);
    assert_eq!(r.headers["x-frame-options"], "DENY");
    assert_eq!(owner_headers(&t).await, owner_off, "the owner app's headers don't change");

    // Off again: today's headers once more
    let r = send(&t.main, "POST", "/api/settings", Some(json!({ "pocket_telegram_bot": "OFF" })), &local).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(t.state.db.get_setting(pocket::TELEGRAM_BOT_SETTING).await.unwrap().as_deref(), Some("off"));
    off_checks(&t, &pages, &info, "off again").await;
    assert_eq!(owner_headers(&t).await, owner_off);
}

/// tg-mini-app D1: while the box names a Telegram bot, the guest and host session cookies set over
/// https are `SameSite=None; Secure; Partitioned` (web.telegram.org's iframe drops a Lax one);
/// over plain http, or with the setting off, they are exactly today's Lax cookie. A write from
/// another site, Telegram's own included, is still refused by the Origin check.
#[tokio::test]
async fn a_telegram_bot_lets_the_session_cookies_into_a_telegram_frame_only_over_https() {
    let t = setup(true).await;
    let (code, host_key) = make(&t, json!({ "title": "Santa" })).await;
    let path = format!("Path=/api/pocket/{code}; Max-Age=7776000; HttpOnly");
    // pocket-telegram: `pocket_telegram` on (the default) over https is a third way in
    for (n, (bot, shared, proto, tail)) in [
        ("kwantSantaBot", "off", Some("https"), "SameSite=None; Secure; Partitioned"),
        ("kwantSantaBot", "off", None, "SameSite=Lax"),
        ("kwantSantaBot", "off", Some("http"), "SameSite=Lax"),
        ("off", "off", Some("https"), "SameSite=Lax; Secure"),
        ("off", "off", None, "SameSite=Lax"),
        ("off", "on", Some("https"), "SameSite=None; Secure; Partitioned"),
        ("off", "on", None, "SameSite=Lax"),
        ("off", "on", Some("http"), "SameSite=Lax"),
    ]
    .into_iter()
    .enumerate()
    {
        t.state.db.set_setting(pocket::TELEGRAM_BOT_SETTING, bot).await.unwrap();
        t.state.db.set_setting(pocket::TELEGRAM_SETTING, shared).await.unwrap();
        let d1 = tail.ends_with("Partitioned");
        let ip = fresh_ip();
        let r = send(&t.guest, "POST", &format!("/api/pocket/{code}/join"), Some(json!({ "name": format!("Guest {n}") })), &Req { ip: Some(&ip), proto, ..Default::default() }).await;
        assert_eq!(r.status, StatusCode::CREATED, "{bot} {proto:?}: {}", r.body);
        let key = r.cookie(&guest::guest_cookie(&code)).unwrap();
        // pocket-telegram: a D1 cookie comes after a line that ends an older Lax one of its name
        let lines = |r: &Res| r.headers.get_all("set-cookie").iter().map(|v| v.to_str().unwrap().to_string()).collect::<Vec<_>>();
        let want = |name: String, value: &str| {
            let set = format!("{name}={value}; {path}; {tail}");
            if d1 {
                vec![format!("{name}=; Path=/api/pocket/{code}; Max-Age=0; HttpOnly; SameSite=Lax; Secure"), set]
            } else {
                vec![set]
            }
        };
        assert_eq!(lines(&r), want(guest::guest_cookie(&code), &key), "{bot} {shared} {proto:?}");
        let ip = fresh_ip();
        let r = send(&t.guest, "POST", &format!("/api/pocket/{code}/host/signin"), Some(json!({ "key": host_key })), &Req { ip: Some(&ip), proto, ..Default::default() }).await;
        assert_eq!(r.status, StatusCode::OK, "{bot} {proto:?}: {}", r.body);
        assert_eq!(lines(&r), want(guest::host_cookie(&code), &host_key), "{bot} {shared} {proto:?}");
        // The cookie no longer stops a write from another site: the Origin check does
        for (uri, body) in [("join", json!({ "name": "Frame" })), ("action", json!({})), ("host/signin", json!({ "key": host_key }))] {
            let r = send(&t.guest, "POST", &format!("/api/pocket/{code}/{uri}"), Some(body), &Req { cookies: vec![(guest::guest_cookie(&code), key.clone())], origin: Some("https://web.telegram.org"), proto, ..Default::default() }).await;
            assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::FORBIDDEN, Some("bad_origin")), "{uri} {bot} {proto:?}");
        }
    }
}

/// pocket-telegram: with nothing set up, `pocket_telegram` is on, and a guest page that came over
/// https may be opened by Telegram (CSP_TELEGRAM, no X-Frame-Options); over plain http (Same
/// Wi-Fi) or with the switch off, every header is today's. The owner app never changes. The
/// switch reads and saves through /api/settings, and anything but on/off is refused.
#[tokio::test]
async fn telegram_is_on_by_default_for_guest_pages_over_https_only() {
    let t = setup(true).await;
    let (code, _) = make(&t, json!({ "title": "Quiz night" })).await;
    let local = Req { peer: Some(LOCAL), ..Default::default() };
    let https = Req { proto: Some("https"), ..Default::default() };
    let page = format!("/p/{code}");
    let info = format!("/api/pocket/{code}/info");
    fn csp(r: &Res) -> Vec<String> {
        r.headers.get_all("content-security-policy").iter().map(|v| v.to_str().unwrap().to_string()).collect()
    }
    async fn owner_headers(t: &T) -> HeaderMap {
        let mut h = send(&t.main, "GET", "/", None, &Req { peer: Some(LOCAL), ..Default::default() }).await.headers;
        h.remove("date");
        h
    }
    async fn today(t: &T, page: &str, info: &str, r: &Req<'_>, label: &str) {
        for path in [page, "/p/zzzzzz", info] {
            let res = send(&t.guest, "GET", path, None, r).await;
            assert_eq!(csp(&res), vec![guest::CSP.to_string()], "{label} {path}");
            assert_eq!(res.headers.get_all("x-frame-options").iter().collect::<Vec<_>>(), vec!["DENY"], "{label} {path}");
        }
    }
    let owner_before = owner_headers(&t).await;
    assert_eq!(t.state.db.get_setting(pocket::TELEGRAM_SETTING).await.unwrap(), None);
    assert_eq!(send(&t.main, "GET", "/api/settings", None, &local).await.body["pocket_telegram"], "on");

    // Default on, over https: the page may be framed by web.telegram.org and (relay) the shared
    // bot's kwant.si/tg/ launcher only; JSON keeps today's
    for path in [page.as_str(), "/p/zzzzzz"] {
        let r = send(&t.guest, "GET", path, None, &https).await;
        assert_eq!(r.headers["content-type"], "text/html; charset=utf-8", "{path}");
        assert_eq!(csp(&r), vec![guest::CSP_TELEGRAM_RELAY.to_string()], "{path}");
        assert!(r.headers.get("x-frame-options").is_none(), "{path}");
        assert_eq!((r.headers["x-content-type-options"].to_str().unwrap(), r.headers["referrer-policy"].to_str().unwrap()), ("nosniff", "no-referrer"));
    }
    let r = send(&t.guest, "GET", &info, None, &https).await;
    assert_eq!((csp(&r), r.headers["x-frame-options"].to_str().unwrap()), (vec![guest::CSP.to_string()], "DENY"));
    // Plain http (Same Wi-Fi), and other proto values: today's headers
    today(&t, &page, &info, &Req::default(), "http").await;
    today(&t, &page, &info, &Req { proto: Some("http"), ..Default::default() }, "proto http").await;
    assert_eq!(owner_headers(&t).await, owner_before, "the owner app's headers don't change");

    // Anything but on/off is refused with its sentence, and nothing is stored
    for bad in ["yes", "true", "1", "kwantAppsBot", "of"] {
        let r = send(&t.main, "POST", "/api/settings", Some(json!({ "pocket_telegram": bad })), &local).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{bad}");
        assert_eq!(r.body["error"], format!("pocket_telegram must be on or off, not {bad}"), "{bad}");
    }
    assert_eq!(t.state.db.get_setting(pocket::TELEGRAM_SETTING).await.unwrap(), None);

    // Off: today's headers over https too, byte for byte
    let r = send(&t.main, "POST", "/api/settings", Some(json!({ "pocket_telegram": " OFF " })), &local).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(t.state.db.get_setting(pocket::TELEGRAM_SETTING).await.unwrap().as_deref(), Some("off"));
    assert_eq!(send(&t.main, "GET", "/api/settings", None, &local).await.body["pocket_telegram"], "off");
    today(&t, &page, &info, &https, "off over https").await;
    let off_https = send(&t.guest, "GET", &page, None, &https).await.headers;
    t.state.db.set_setting(pocket::TELEGRAM_SETTING, "on").await.unwrap();
    let mut on_http = send(&t.guest, "GET", &page, None, &Req::default()).await.headers;
    let mut off_https = off_https;
    for h in [&mut on_http, &mut off_https] {
        h.remove("date");
    }
    assert_eq!(off_https, on_http, "off over https = today's page headers");
    // ...but the box's own bot still wins over the switch
    t.state.db.set_setting(pocket::TELEGRAM_SETTING, "off").await.unwrap();
    t.state.db.set_setting(pocket::TELEGRAM_BOT_SETTING, "kwantSantaBot").await.unwrap();
    assert_eq!(csp(&send(&t.guest, "GET", &page, None, &https).await), vec![guest::CSP_TELEGRAM.to_string()]);
    // On again
    t.state.db.set_setting(pocket::TELEGRAM_BOT_SETTING, "off").await.unwrap();
    let r = send(&t.main, "POST", "/api/settings", Some(json!({ "pocket_telegram": "on" })), &local).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(csp(&send(&t.guest, "GET", &page, None, &https).await), vec![guest::CSP_TELEGRAM_RELAY.to_string()]);
}

/// pocket-telegram relay: kwant's shared bot opens kwant.si/tg/, which shows the guest page in its
/// own full-screen frame, so over https with the switch on the page's frame-ancestors are
/// web.telegram.org and https://kwant.si, nothing else, and the rest of the CSP is byte for byte
/// today's. The box's own bot opens the box itself: web.telegram.org only, even with the switch on.
/// JSON, http and off never change.
#[tokio::test]
async fn the_shared_bot_launcher_may_frame_guest_pages_and_an_own_bot_keeps_web_telegram_only() {
    let t = setup(true).await;
    let (code, _) = make(&t, json!({ "title": "Quiz night" })).await;
    let page = format!("/p/{code}");
    let info = format!("/api/pocket/{code}/info");
    fn csp(r: &Res) -> Vec<String> {
        r.headers.get_all("content-security-policy").iter().map(|v| v.to_str().unwrap().to_string()).collect()
    }
    assert_eq!(
        guest::CSP_TELEGRAM_RELAY,
        guest::CSP.replace("frame-ancestors 'none'", "frame-ancestors https://web.telegram.org https://kwant.si"),
        "only frame-ancestors differs"
    );
    assert!(!guest::CSP_TELEGRAM.contains("kwant.si"));
    for (bot, shared, proto, want) in [
        ("off", "on", Some("https"), Some(guest::CSP_TELEGRAM_RELAY)),
        ("off", "on", None, None),
        ("off", "on", Some("http"), None),
        ("off", "off", Some("https"), None),
        ("kwantSantaBot", "on", Some("https"), Some(guest::CSP_TELEGRAM)),
        ("kwantSantaBot", "off", Some("https"), Some(guest::CSP_TELEGRAM)),
        ("kwantSantaBot", "on", None, Some(guest::CSP_TELEGRAM)),
    ] {
        t.state.db.set_setting(pocket::TELEGRAM_BOT_SETTING, bot).await.unwrap();
        t.state.db.set_setting(pocket::TELEGRAM_SETTING, shared).await.unwrap();
        let r = Req { proto, ..Default::default() };
        for path in [page.as_str(), "/p/zzzzzz"] {
            let res = send(&t.guest, "GET", path, None, &r).await;
            assert_eq!(csp(&res), vec![want.unwrap_or(guest::CSP).to_string()], "{bot} {shared} {proto:?} {path}");
            let xfo = res.headers.get_all("x-frame-options").iter().map(|v| v.to_str().unwrap().to_string()).collect::<Vec<_>>();
            assert_eq!(xfo, if want.is_some() { vec![] } else { vec!["DENY".to_string()] }, "{bot} {shared} {proto:?} {path}");
        }
        let res = send(&t.guest, "GET", &info, None, &r).await;
        assert_eq!((csp(&res), res.headers["x-frame-options"].to_str().unwrap()), (vec![guest::CSP.to_string()], "DENY"), "{bot} {shared} {proto:?} json");
    }
}

/// pocket-telegram owner UI: an own bot's Main Mini App is `<pocket_public_url>/tg/`. Telegram
/// opens it with `?tgWebAppStartParam=<code>` (and its launch params in the `#`); the box sends the
/// browser on to `/p/<code>` on the same origin with a Location that has no fragment, framed like
/// the page. No code in the query: a small page whose script looks in the `#`. Never a lookup, a
/// `k1` param, another site or a `#host=`.
#[tokio::test]
async fn an_own_bots_mini_app_address_goes_on_to_the_guest_page() {
    let t = setup(true).await;
    let (code, _) = make(&t, json!({ "title": "Quiz night" })).await;
    fn all(r: &Res, name: &str) -> Vec<String> {
        r.headers.get_all(name).iter().map(|v| v.to_str().unwrap().to_string()).collect()
    }
    t.state.db.set_setting(pocket::TELEGRAM_BOT_SETTING, "yourshop_bot").await.unwrap();
    let https = Req { proto: Some("https"), ..Default::default() };
    for uri in [
        format!("/tg/?tgWebAppStartParam={code}"),
        format!("/tg?tgWebAppStartParam={code}"),
        format!("/tg/?startapp={code}"),
        format!("/tg/?tgWebAppStartParam={code}&startapp={code}&tgWebAppVersion=8.0"),
    ] {
        let r = send(&t.guest, "GET", &uri, None, &https).await;
        assert_eq!(r.status, StatusCode::SEE_OTHER, "{uri}");
        assert_eq!(all(&r, "location"), vec![format!("/p/{code}")], "{uri}: same origin, no fragment");
        assert_eq!(all(&r, "content-security-policy"), vec![guest::CSP_TELEGRAM.to_string()], "{uri}");
        assert!(all(&r, "x-frame-options").is_empty(), "{uri}");
        assert_eq!(all(&r, "cache-control"), vec!["no-store".to_string()], "{uri}");
        assert!(all(&r, "set-cookie").is_empty(), "{uri}");
        // where it lands is the guest page, framed the same way
        let page = send(&t.guest, "GET", &all(&r, "location")[0], None, &https).await;
        assert_eq!(page.status, StatusCode::OK);
        assert_eq!(all(&page, "content-security-policy"), vec![guest::CSP_TELEGRAM.to_string()]);
    }
    // A well-formed code with no pocket goes on too: /p/<code> answers it (the gone page), so /tg/
    // tells nobody more than /p/ does
    let r = send(&t.guest, "GET", "/tg/?tgWebAppStartParam=zzzzzz", None, &https).await;
    assert_eq!((r.status, all(&r, "location")), (StatusCode::SEE_OTHER, vec!["/p/zzzzzz".to_string()]));
    // Anything else: the page that reads the `#`, framed like the guest page, and its script
    let shared = guest::tg_start_code("tgWebAppStartParam=k1YS5leGFtcGxlL2FiY2RlZg");
    assert_eq!(shared, None, "a shared-bot param belongs to kwant.si/tg/");
    for uri in [
        "/tg/".to_string(),
        "/tg".to_string(),
        "/tg/?tgWebAppStartParam=k1YS5leGFtcGxlL2FiY2RlZg".to_string(),
        format!("/tg/?tgWebAppStartParam={code}%23host%3Dsecret"),
        "/tg/?tgWebAppStartParam=ABCDEF".to_string(),
        "/tg/?tgWebAppStartParam=https%3A%2F%2Fevil.example%2Fp%2Fabcdef".to_string(),
    ] {
        let r = send(&t.guest, "GET", &uri, None, &https).await;
        assert_eq!(r.status, StatusCode::OK, "{uri}");
        assert!(all(&r, "location").is_empty(), "{uri}");
        assert_eq!(r.body, Value::String(guest::TG_PAGE.to_string()), "{uri}");
        assert_eq!(all(&r, "content-security-policy"), vec![guest::CSP_TELEGRAM.to_string()], "{uri}");
        assert!(all(&r, "x-frame-options").is_empty(), "{uri}");
    }
    let r = send(&t.guest, "GET", "/tg/go.js", None, &https).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.headers["content-type"], "application/javascript; charset=utf-8");
    assert_eq!(r.body, Value::String(guest::TG_SCRIPT.to_string()));
    assert_eq!(r.headers["x-content-type-options"], "nosniff");
    // Without a Telegram bot or over plain http the hop still works, with the page's usual headers
    t.state.db.set_setting(pocket::TELEGRAM_BOT_SETTING, "").await.unwrap();
    t.state.db.set_setting(pocket::TELEGRAM_SETTING, "off").await.unwrap();
    let r = send(&t.guest, "GET", &format!("/tg/?tgWebAppStartParam={code}"), None, &https).await;
    assert_eq!((r.status, all(&r, "location")), (StatusCode::SEE_OTHER, vec![format!("/p/{code}")]));
    assert_eq!((all(&r, "content-security-policy"), all(&r, "x-frame-options")), (vec![guest::CSP.to_string()], vec!["DENY".to_string()]));
    // Only GET: a write is 404, like any path the guest port doesn't take
    let same = Req { origin: Some("https://pocket.example.net"), proto: Some("https"), ..Default::default() };
    assert_eq!(send(&t.guest, "POST", "/tg/", None, &same).await.status, StatusCode::NOT_FOUND);
}

/// pocket-telegram relay: inside kwant.si/tg/'s frame the session cookie is a third-party cookie.
/// Over https with the switch on it is set `SameSite=None; Secure; Partitioned` (a browser with
/// third-party cookies on keeps it, partitioned under the top page), and an iOS webview that keeps
/// none still has the session: while Telegram is allowed, join/rejoin/host signin also answer the
/// key in `session`, and the page sends it back as `X-Pocket-Key` (guest) or `Authorization: Bearer`
/// (host), or as a `kwnt-key.` subprotocol on the socket. It is checked exactly like the cookie:
/// another pocket's key, a made-up one or an empty one is signed out, the Origin check still
/// refuses a foreign write, and it is never read from the URL. Off, or plain http with no own bot,
/// the answers carry no `session`, as today.
#[tokio::test]
async fn a_guest_without_its_third_party_cookie_keeps_its_session_with_the_header_key() {
    let t = setup(true).await;
    let (code, host_key) = make(&t, json!({ "title": "Quiz night", "pin": true })).await;
    let (other, _) = make(&t, json!({ "title": "Other" })).await;
    let https = Some("https");
    let join_as = |name: &str, proto: Option<&'static str>| {
        let (t, code, name) = (&t, code.clone(), name.to_string());
        async move {
            let ip = fresh_ip();
            send(&t.guest, "POST", &format!("/api/pocket/{code}/join"), Some(json!({ "name": name, "pin": "4821" })), &Req { ip: Some(&ip), proto, ..Default::default() }).await
        }
    };

    // Shared bot (the default) over https: the D1 cookie and the same key in `session`
    let r = join_as("Mia", https).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    let key = r.cookie(&guest::guest_cookie(&code)).unwrap();
    let last = r.headers.get_all("set-cookie").iter().next_back().unwrap().to_str().unwrap().to_string();
    assert!(last.ends_with("; HttpOnly; SameSite=None; Secure; Partitioned"), "{last}");
    assert_eq!(r.body["session"], json!(key), "{}", r.body);
    let me = r.body["me"]["id"].clone();

    // No cookie at all, the header only: state, action, notices and a second join (the same seat)
    let hk = Req { pocket_key: Some(&key), proto: https, ..Default::default() };
    let r = send(&t.guest, "GET", &format!("/api/pocket/{code}/state"), None, &hk).await;
    assert_eq!((r.status, r.body["me"]["id"].clone()), (StatusCode::OK, me.clone()), "{}", r.body);
    let r = send(&t.guest, "POST", &format!("/api/pocket/{code}/action"), Some(json!({ "name": "tap" })), &hk).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let r = send(&t.guest, "POST", &format!("/api/pocket/{code}/notices/seen"), None, &hk).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    let ip = fresh_ip();
    let r = send(&t.guest, "POST", &format!("/api/pocket/{code}/join"), Some(json!({ "name": "Mia again" })), &Req { ip: Some(&ip), ..hk.clone() }).await;
    assert_eq!((r.status, r.body["me"]["id"].clone()), (StatusCode::OK, me.clone()), "already joined: no second seat");
    assert!(r.headers.get("set-cookie").is_none());

    // Checked like the cookie: a made-up key, an empty one, another pocket's, and the URL are signed out
    let (_, other_key) = joined(&t, &other, "Ann").await;
    let made_up = "A".repeat(43);
    for bad in [made_up.as_str(), "", "   ", other_key.as_str()] {
        let r = send(&t.guest, "GET", &format!("/api/pocket/{code}/state"), None, &Req { pocket_key: Some(bad), ..Default::default() }).await;
        assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::UNAUTHORIZED, Some("signed_out")), "{bad:?}");
    }
    for q in ["key", "session", "pocket_key", "x-pocket-key"] {
        let r = send(&t.guest, "GET", &format!("/api/pocket/{code}/state?{q}={key}"), None, &Req::default()).await;
        assert_eq!(r.status, StatusCode::UNAUTHORIZED, "?{q}=");
    }
    // A stale stored key doesn't hide a cookie that works
    let r = send(&t.guest, "GET", &format!("/api/pocket/{code}/state"), None, &Req { pocket_key: Some(&made_up), ..guest_req(&code, &key) }).await;
    assert_eq!(r.status, StatusCode::OK);
    // The header doesn't get a foreign write past the Origin check
    let r = send(&t.guest, "POST", &format!("/api/pocket/{code}/action"), Some(json!({ "name": "tap" })), &Req { origin: Some("https://kwant.si"), ..hk.clone() }).await;
    assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::FORBIDDEN, Some("bad_origin")));

    // Rejoin (name + PIN) answers the key too
    let ip = fresh_ip();
    let r = send(&t.guest, "POST", &format!("/api/pocket/{code}/rejoin"), Some(json!({ "name": "Mia", "pin": "4821" })), &Req { ip: Some(&ip), proto: https, ..Default::default() }).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["session"], json!(r.cookie(&guest::guest_cookie(&code)).unwrap()));
    // The host remote: its session in `session`, then the bearer alone
    let ip = fresh_ip();
    let r = send(&t.guest, "POST", &format!("/api/pocket/{code}/host/signin"), Some(json!({ "key": host_key })), &Req { ip: Some(&ip), proto: https, ..Default::default() }).await;
    assert_eq!((r.status, r.body["session"].as_str()), (StatusCode::OK, Some(host_key.as_str())), "{}", r.body);
    assert_eq!(send(&t.guest, "GET", &format!("/api/pocket/{code}/host/state"), None, &host_req(&host_key)).await.status, StatusCode::OK);

    // The socket: a `kwnt-key.` subprotocol beside `kwnt-pocket`; the box answers `kwnt-pocket` only
    let addr = t.state.pocket.listener.addr().expect("the guest listener runs");
    async fn ws_with(addr: SocketAddr, code: &str, protocols: &str, view: &str) -> Result<(Ws, Option<String>), String> {
        let mut req = format!("ws://{addr}/api/pocket/{code}/ws{view}").into_client_request().unwrap();
        req.headers_mut().insert("origin", format!("http://{addr}").parse().unwrap());
        if !protocols.is_empty() {
            req.headers_mut().insert("sec-websocket-protocol", protocols.parse().unwrap());
        }
        match tokio_tungstenite::connect_async(req).await {
            Ok((ws, res)) => Ok((ws, res.headers().get("sec-websocket-protocol").map(|v| v.to_str().unwrap().to_string()))),
            Err(e) => Err(e.to_string()),
        }
    }
    let (mut ws, chosen) = ws_with(addr, &code, &format!("{}, {}{key}", guest::WS_PROTOCOL, guest::WS_KEY_PREFIX), "").await.expect("ws with the key");
    assert_eq!(chosen.as_deref(), Some(guest::WS_PROTOCOL), "the key is never echoed");
    assert_eq!(next_state(&mut ws).await["me"]["id"], me);
    drop(ws);
    let (mut ws, chosen) = ws_with(addr, &code, &format!("{}, {}{host_key}", guest::WS_PROTOCOL, guest::WS_KEY_PREFIX), "?view=host").await.expect("host ws with the key");
    assert_eq!(chosen.as_deref(), Some(guest::WS_PROTOCOL));
    next_state(&mut ws).await;
    drop(ws);
    // Without `kwnt-pocket` the key is ignored; a wrong key is signed out
    for protocols in [format!("{}{key}", guest::WS_KEY_PREFIX), format!("{}, {}{made_up}", guest::WS_PROTOCOL, guest::WS_KEY_PREFIX)] {
        let e = ws_with(addr, &code, &protocols, "").await.expect_err("refused");
        assert!(e.contains("401"), "{protocols}: {e}");
    }

    // Off, and plain http with no own bot: no `session`, today's answer
    for (shared, proto) in [("off", https), ("on", None)] {
        t.state.db.set_setting(pocket::TELEGRAM_SETTING, shared).await.unwrap();
        let r = join_as(&format!("Guest {shared}"), proto).await;
        assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
        assert!(r.body.get("session").is_none(), "{shared} {proto:?}: {}", r.body);
        let ip = fresh_ip();
        let r = send(&t.guest, "POST", &format!("/api/pocket/{code}/host/signin"), Some(json!({ "key": host_key })), &Req { ip: Some(&ip), proto, ..Default::default() }).await;
        assert!(r.body.get("session").is_none(), "{shared} {proto:?}: {}", r.body);
    }
    // ...but the header still works there (it is the same key; nothing hands it out)
    let r = send(&t.guest, "GET", &format!("/api/pocket/{code}/state"), None, &Req { pocket_key: Some(&key), ..Default::default() }).await;
    assert_eq!(r.status, StatusCode::OK);
    // The box's own bot (Telegram allowed even over http): `session` too
    t.state.db.set_setting(pocket::TELEGRAM_BOT_SETTING, "kwantSantaBot").await.unwrap();
    let r = join_as("Own bot", None).await;
    assert_eq!(r.body["session"], json!(r.cookie(&guest::guest_cookie(&code)).unwrap()), "{}", r.body);
}

/// pocket-telegram: the person's `join` block and a guest's `/info` carry the Telegram link. With
/// an anywhere address it is kwant's shared bot with a `k1` param that reads back to that address
/// and code; the box's own bot wins; Same Wi-Fi only, or the switch off, gives none. The organizer
/// key never travels, and `/info.telegram.bot` stays the box's own bot (0.12.4's page builds its
/// link from it), so the shared link is in `link` only.
#[tokio::test]
async fn the_join_block_and_info_carry_the_telegram_link() {
    let t = setup(true).await;
    let (code, _) = make(&t, json!({ "title": "Quiz night" })).await;
    let local = Req { peer: Some(LOCAL), ..Default::default() };
    let card = format!("/api/pockets/{code}");
    let info = format!("/api/pocket/{code}/info");
    let join = |t: &'_ T| {
        let main = t.main.clone();
        let card = card.clone();
        async move { send(&main, "GET", &card, None, &Req { peer: Some(LOCAL), ..Default::default() }).await.body["join"].clone() }
    };

    // No anywhere address (this test box answers 127.0.0.1 only): no Telegram link anywhere
    let j = join(&t).await;
    assert_eq!(j["mode"], "none", "{j}");
    assert!(j["telegram_url"].is_null(), "{j}");
    assert!(send(&t.guest, "GET", &info, None, &Req::default()).await.body.get("telegram").is_none());

    // Own https address: the shared bot's k1 link to it
    let r = send(&t.main, "POST", "/api/settings", Some(json!({ "pocket_public_url": "https://Quiz.Example.com:8443/" })), &local).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let j = join(&t).await;
    assert_eq!(j["anywhere_url"], format!("https://quiz.example.com:8443/p/{code}"), "{j}");
    let link = j["telegram_url"].as_str().unwrap_or_else(|| panic!("{j}")).to_string();
    let param = link.strip_prefix("https://t.me/kwantAppsBot?startapp=").unwrap_or_else(|| panic!("{link}"));
    assert_eq!(pocket::address::read_start_param(param), Some(("quiz.example.com:8443".to_string(), code.clone())));
    assert!(!link.contains("host") && !link.contains('#'), "never the organizer key: {link}");
    for r in [Req::default(), Req { proto: Some("https"), ..Default::default() }] {
        let b = send(&t.guest, "GET", &info, None, &r).await.body;
        assert_eq!(b["telegram"], json!({ "bot": null, "link": link }), "{b}");
    }

    // The box's own bot wins, in both
    t.state.db.set_setting(pocket::TELEGRAM_BOT_SETTING, "kwantSantaBot").await.unwrap();
    let own = format!("https://t.me/kwantSantaBot?startapp={code}");
    assert_eq!(join(&t).await["telegram_url"], own);
    assert_eq!(send(&t.guest, "GET", &info, None, &Req::default()).await.body["telegram"], json!({ "bot": "kwantSantaBot", "link": own }));
    // ...even with the switch off
    t.state.db.set_setting(pocket::TELEGRAM_SETTING, "off").await.unwrap();
    assert_eq!(join(&t).await["telegram_url"], own);

    // Switch off and no own bot: none
    t.state.db.set_setting(pocket::TELEGRAM_BOT_SETTING, "off").await.unwrap();
    let j = join(&t).await;
    assert!(j["telegram_url"].is_null() && j["anywhere_url"].is_string(), "{j}");
    assert!(send(&t.guest, "GET", &info, None, &Req::default()).await.body.get("telegram").is_none());
    // On again: back
    t.state.db.set_setting(pocket::TELEGRAM_SETTING, "on").await.unwrap();
    assert_eq!(join(&t).await["telegram_url"], link);
}
