//! kwant Life S11, the wishlist kit: the owner never learns who claimed what (nor, by default,
//! what was claimed), only the phone that claimed a thing can undo it, and the spec's limits
//! (50 items, https-only links) hold on the person's API. Spec:
//! /home/maus/shared/ship-software-safely/autonomy/kwant-life/spec.md §8 and review R5c.
//! Kit-level cases are unit tests in `src/pocket/wishlist.rs`.

use axum::{
    body::{to_bytes, Body},
    extract::ConnectInfo,
    http::{HeaderMap, Request, StatusCode},
    Router,
};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::Database,
    pocket::{self, guest, listener},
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
use tower::ServiceExt;

/// What the kit stores for a claim: the first 12 bytes of sha256(token), as hex. Worked out here on
/// its own (not imported), so this file also builds on main for the red proof.
fn claim_key(token: &str) -> String {
    ring::digest::digest(&ring::digest::SHA256, token.as_bytes()).as_ref()[..12]
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}

const TOKEN: &str = "test-api-token-0123456789";
const LOCAL: &str = "127.0.0.1:50000";
const GHOST: &str = "pocket.example.net";

struct T {
    main: Router,
    guest: Router,
    state: AppState,
    _tmp: TempDir,
}

async fn setup() -> T {
    // The kit is registered only with this until its pages ship (src/pocket/kits.rs). Every test
    // in this binary sets the same value.
    std::env::set_var("KWNT_POCKET_WISHLIST", "1");
    let tmp = tempdir().unwrap();
    let data = tmp.path().join("data");
    let db = Database::init(&data).await.unwrap();
    let config = Config {
        data_dir: data.clone(),
        pocket_port: Some(0),
        browser_cdp_url: Some("http://127.0.0.1:9".into()),
        ..Config::default()
    };
    let mut state = AppState::new(
        config.clone(),
        db,
        ToolRunner::new(data.join("workspace")),
        PermissionBroker::new(),
        LayaRouter::new(config.laya_url.clone()),
    );
    state.api_token = Arc::new(ApiToken::for_tests(TOKEN, Require::Auto, config.port));
    state.db.set_setting(pocket::SETTING, "on").await.unwrap();
    listener::reconcile(&state).await;
    T {
        main: create_router(state.clone()),
        guest: guest::router(state.clone()),
        state,
        _tmp: tmp,
    }
}

struct Res {
    status: StatusCode,
    headers: HeaderMap,
    body: Value,
}

impl Res {
    fn cookie(&self, name: &str) -> Option<String> {
        self.headers
            .get_all("set-cookie")
            .iter()
            .filter_map(|v| v.to_str().ok())
            .find_map(|c| {
                let first = c.split(';').next()?;
                let (k, v) = first.split_once('=')?;
                (k == name).then(|| v.to_string())
            })
    }
}

#[derive(Default, Clone)]
struct Req<'a> {
    cookies: Vec<(String, String)>,
    bearer: Option<&'a str>,
    ip: Option<String>,
    peer: Option<&'a str>,
}

async fn send(app: &Router, method: &str, uri: &str, body: Option<Value>, r: &Req<'_>) -> Res {
    let host = match r.peer {
        Some(LOCAL) => "127.0.0.1:8799",
        Some(_) => "kwnt.example.com",
        None => GHOST,
    };
    let mut req = Request::builder()
        .method(method)
        .uri(uri)
        .header("host", host)
        .header("content-type", "application/json");
    if !r.cookies.is_empty() {
        req = req.header(
            "cookie",
            r.cookies
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join("; "),
        );
    }
    if let Some(b) = r.bearer {
        req = req.header("authorization", format!("Bearer {b}"));
    }
    if let Some(ip) = &r.ip {
        req = req.header("x-forwarded-for", ip.as_str());
    }
    let mut req = req
        .body(
            body.map(|b| Body::from(b.to_string()))
                .unwrap_or_else(Body::empty),
        )
        .unwrap();
    if let Some(p) = r.peer {
        req.extensions_mut()
            .insert(ConnectInfo(p.parse::<SocketAddr>().unwrap()));
    }
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    Res {
        status,
        headers,
        body: serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into())),
    }
}

static NEXT_IP: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);

fn fresh_ip() -> String {
    let n = NEXT_IP.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    format!("198.51.{}.{}", (n >> 8) & 255, n & 255)
}

fn person() -> Req<'static> {
    Req {
        peer: Some(LOCAL),
        ..Default::default()
    }
}

fn guest_req(code: &str, key: &str) -> Req<'static> {
    Req {
        cookies: vec![(guest::guest_cookie(code), key.to_string())],
        ..Default::default()
    }
}

fn host_req(key: &str) -> Req<'_> {
    Req {
        bearer: Some(key),
        ..Default::default()
    }
}

fn spec(extra: Value) -> Value {
    let mut s = json!({
        "title": "Mia's 30th",
        "owner_name": "Mia",
        "items": [
            { "id": "pasta", "title": "Pasta maker", "url": "https://shop.example/pasta", "price_hint": "€60" },
            { "id": "socks", "title": "Hiking socks", "note": "Size 38" },
            { "id": "book", "title": "A book about birds" },
            { "id": "tea", "title": "Green tea" },
        ],
    });
    for (k, v) in extra.as_object().unwrap() {
        s[k] = v.clone();
    }
    s
}

async fn create(t: &T, spec: Value) -> Res {
    send(
        &t.main,
        "POST",
        "/api/pockets",
        Some(json!({ "kit": "wishlist", "spec": spec })),
        &person(),
    )
    .await
}

/// Makes a wishlist through the person's API: (code, host key).
async fn make(t: &T, spec: Value) -> (String, String) {
    let r = create(t, spec).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    (
        r.body["pocket"]["code"].as_str().unwrap().to_string(),
        r.body["host_key"].as_str().unwrap().to_string(),
    )
}

/// Joins and returns (player id, guest key).
async fn joined(t: &T, code: &str, name: &str) -> (String, String) {
    let r = send(
        &t.guest,
        "POST",
        &format!("/api/pocket/{code}/join"),
        Some(json!({ "name": name })),
        &Req {
            ip: Some(fresh_ip()),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{name}: {}", r.body);
    (
        r.body["me"]["id"].as_str().unwrap().to_string(),
        r.cookie(&guest::guest_cookie(code)).unwrap(),
    )
}

async fn act(t: &T, code: &str, key: &str, name: &str, body: Value) -> Res {
    // Under the 10-a-second action limit, so that limit isn't what's tested
    tokio::time::sleep(std::time::Duration::from_millis(110)).await;
    send(
        &t.guest,
        "POST",
        &format!("/api/pocket/{code}/action"),
        Some(json!({ "name": name, "body": body })),
        &guest_req(code, key),
    )
    .await
}

async fn host_act(t: &T, code: &str, name: &str, body: Value) -> Res {
    send(
        &t.main,
        "POST",
        &format!("/api/pockets/{code}/action"),
        Some(json!({ "name": name, "body": body })),
        &person(),
    )
    .await
}

async fn guest_view(t: &T, code: &str, key: &str) -> Value {
    let r = send(
        &t.guest,
        "GET",
        &format!("/api/pocket/{code}/state"),
        None,
        &guest_req(code, key),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    r.body["view"].clone()
}

/// A response with the parts that change on every save (the version) taken out.
fn steady(mut v: Value) -> Value {
    fn strip(v: &mut Value) {
        match v {
            Value::Object(m) => {
                m.remove("version");
                m.values_mut().for_each(strip);
            }
            Value::Array(a) => a.iter_mut().for_each(strip),
            _ => {}
        }
    }
    strip(&mut v);
    v
}

/// Everything the owner can read about the pocket: the person's card (host view and summary)
/// and the host page on the guest port.
async fn host_sees(t: &T, code: &str, host_key: &str) -> Value {
    let card = send(
        &t.main,
        "GET",
        &format!("/api/pockets/{code}"),
        None,
        &person(),
    )
    .await;
    assert_eq!(card.status, StatusCode::OK, "{}", card.body);
    let page = send(
        &t.guest,
        "GET",
        &format!("/api/pocket/{code}/host/state"),
        None,
        &host_req(host_key),
    )
    .await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    steady(
        json!({ "host_view": card.body["host_view"], "summary": card.body["summary"], "page": page.body["view"] }),
    )
}

/// The host page's own state answer, whole (`query` is `""` or `?since=…` / `?seen=…`).
async fn host_page(t: &T, code: &str, host_key: &str, query: &str) -> Res {
    send(&t.guest, "GET", &format!("/api/pocket/{code}/host/state{query}"), None, &host_req(host_key)).await
}

const TA: &str = "0123456789abcdef0123456789abcdef";
const TB: &str = "fedcba9876543210fedcba9876543210";
const TC: &str = "00112233445566778899aabbccddeeff";

// ---- Red proof 1: no claim info in the host view ----

/// Three guests claim things, one with a note. Everything the owner reads stays byte-identical
/// to what it was before the first claim, and holds no claim key, token, guest note or claimer.
#[tokio::test]
async fn the_host_view_holds_no_claim_info() {
    let t = setup().await;
    let (code, host_key) = make(&t, spec(json!({}))).await;
    let (a_id, a) = joined(&t, &code, "Ana").await;
    let (b_id, b) = joined(&t, &code, "Ben").await;
    let (c_id, c) = joined(&t, &code, "Cleo").await;
    let before = host_sees(&t, &code, &host_key).await;
    let page_before = host_page(&t, &code, &host_key, "").await;
    assert_eq!(
        before["host_view"]["items"].as_array().map(Vec::len),
        Some(4),
        "{before}"
    );
    assert_eq!(before["host_view"]["guests"], json!(3), "{before}");

    for (key, item, token, note) in [
        (&a, "pasta", TA, Some("We're 3 chipping in")),
        (&b, "socks", TB, None),
        (&c, "book", TC, None),
    ] {
        let r = act(
            &t,
            &code,
            key,
            "claim",
            json!({ "item": item, "token": token, "note": note }),
        )
        .await;
        assert_eq!(r.status, StatusCode::OK, "{item}: {}", r.body);
    }
    // The claims are there, under the tokens' hashes and not a player id
    let stored: Value = serde_json::from_str(
        &t.state
            .db
            .pocket_get(&code)
            .await
            .unwrap()
            .unwrap()
            .kit_state,
    )
    .unwrap();
    assert_eq!(
        stored["claims"]["pasta"]["key"],
        json!(claim_key(TA)),
        "{stored}"
    );
    for id in [&a_id, &b_id, &c_id] {
        assert!(
            !stored["claims"].to_string().contains(id.as_str()),
            "{stored}"
        );
    }

    let after = host_sees(&t, &code, &host_key).await;
    assert_eq!(after, before, "the owner's view changed with the claims");
    // Rigel QA finding 1: not even *that* someone claimed. The host page carries no version (a
    // claim bumps it), its `seen` tag holds, and guessing `since` never reads the version back.
    let page_after = host_page(&t, &code, &host_key, "").await;
    assert!(page_after.body.get("version").is_none(), "version on the host page: {}", page_after.body);
    assert_eq!(page_after.body, page_before.body, "the host page changed with the claims");
    let tag = page_before.body["seen"].as_str().unwrap().to_string();
    let r = host_page(&t, &code, &host_key, &format!("?seen={tag}")).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "the claims moved the host's seen tag");
    let guest_version = send(&t.guest, "GET", &format!("/api/pocket/{code}/state"), None, &guest_req(&code, &a))
        .await
        .body["version"]
        .as_i64()
        .expect("a guest's state has a version");
    for v in 0..=guest_version + 3 {
        let r = host_page(&t, &code, &host_key, &format!("?since={v}")).await;
        assert_eq!(r.status, StatusCode::OK, "since={v} answered the host {}", r.status);
    }
    let text = after.to_string();
    for secret in [
        TA,
        TB,
        TC,
        &claim_key(TA),
        &claim_key(TB),
        &claim_key(TC),
        "chipping",
        "\"claimed\"",
        "guest_note",
    ] {
        assert!(!text.contains(secret), "{secret} in the host view: {text}");
    }

    // Removing a claimed item or resetting claims tells the owner nothing either
    let r = host_act(&t, &code, "reset_claims", json!({ "item": "socks" })).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let r2 = host_act(&t, &code, "reset_claims", json!({ "item": "tea" })).await;
    assert_eq!(
        (r2.status, steady(r2.body)),
        (StatusCode::OK, steady(r.body)),
        "a reset answers the same, claimed or not"
    );

    // A guest sees claimed or free, and the note, never a key or who
    let seen = guest_view(&t, &code, &b).await;
    let items = seen["items"].as_array().unwrap();
    let status = |id: &str| items.iter().find(|i| i["id"] == id).unwrap()["status"].clone();
    assert_eq!(
        (
            status("pasta"),
            status("socks"),
            status("book"),
            status("tea")
        ),
        (
            json!("claimed"),
            json!("free"),
            json!("claimed"),
            json!("free")
        ),
        "{seen}"
    );
    assert_eq!(
        items[0]["guest_note"],
        json!("We're 3 chipping in"),
        "{seen}"
    );
    let guest_text = seen.to_string();
    for secret in [
        TA,
        TC,
        &claim_key(TA),
        &claim_key(TC),
        a_id.as_str(),
        c_id.as_str(),
        "Ana",
        "Cleo",
    ] {
        assert!(
            !guest_text.contains(secret),
            "{secret} in Ben's view: {guest_text}"
        );
    }
}

/// With `show_claimed_to_owner` the owner gets a claimed-or-not flag per item and a count: still
/// no key, token, note or claimer.
#[tokio::test]
async fn show_claimed_to_owner_shows_flags_only() {
    let t = setup().await;
    let (code, host_key) = make(&t, spec(json!({ "show_claimed_to_owner": true }))).await;
    let (_, a) = joined(&t, &code, "Ana").await;
    let r = act(
        &t,
        &code,
        &a,
        "claim",
        json!({ "item": "pasta", "token": TA, "note": "Ben and I" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let seen = host_sees(&t, &code, &host_key).await;
    let flags: Vec<Value> = seen["host_view"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["claimed"].clone())
        .collect();
    assert_eq!(
        flags,
        vec![json!(true), json!(false), json!(false), json!(false)],
        "{seen}"
    );
    assert_eq!(seen["summary"]["claimed"], json!(1), "{seen}");
    let text = seen.to_string();
    for secret in [
        TA,
        &claim_key(TA),
        "Ben and I",
        "Ana",
        "guest_note",
    ] {
        assert!(!text.contains(secret), "{secret} in the host view: {text}");
    }
}

// ---- Red proof 2: a foreign unclaim is refused ----

#[tokio::test]
async fn a_foreign_unclaim_is_refused() {
    let t = setup().await;
    let (code, _) = make(&t, spec(json!({}))).await;
    let (_, a) = joined(&t, &code, "Ana").await;
    let (_, b) = joined(&t, &code, "Ben").await;
    let r = act(
        &t,
        &code,
        &a,
        "claim",
        json!({ "item": "pasta", "token": TA }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);

    // Ben, with his own token, can't undo, annotate or take Ana's claim
    let r = act(
        &t,
        &code,
        &b,
        "unclaim",
        json!({ "item": "pasta", "token": TB }),
    )
    .await;
    assert_eq!(
        (r.status, &r.body["error"]),
        (StatusCode::FORBIDDEN, &json!("not_yours")),
        "{}",
        r.body
    );
    let r = act(
        &t,
        &code,
        &b,
        "note",
        json!({ "item": "pasta", "token": TB, "note": "mine now" }),
    )
    .await;
    assert_eq!(
        (r.status, &r.body["error"]),
        (StatusCode::FORBIDDEN, &json!("not_yours")),
        "{}",
        r.body
    );
    let r = act(
        &t,
        &code,
        &b,
        "claim",
        json!({ "item": "pasta", "token": TB }),
    )
    .await;
    assert_eq!(
        (r.status, &r.body["error"]),
        (StatusCode::CONFLICT, &json!("taken")),
        "{}",
        r.body
    );
    // Without a token (an old page) nothing happens either
    let r = act(&t, &code, &b, "unclaim", json!({ "item": "pasta" })).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);
    assert_eq!(
        guest_view(&t, &code, &b).await["items"][0]["status"],
        json!("claimed")
    );

    // Ana's own phone can
    let r = act(
        &t,
        &code,
        &a,
        "unclaim",
        json!({ "item": "pasta", "token": TA }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(
        guest_view(&t, &code, &b).await["items"][0]["status"],
        json!("free")
    );
}

/// The 11th claim from one guest key is refused.
#[tokio::test]
async fn one_guest_holds_at_most_ten_claims() {
    let t = setup().await;
    let items: Vec<Value> = (0..12)
        .map(|i| json!({ "id": format!("x{i}"), "title": format!("Thing {i}") }))
        .collect();
    let (code, _) = make(&t, spec(json!({ "items": items }))).await;
    let (_, a) = joined(&t, &code, "Ana").await;
    for i in 0..10 {
        let r = act(
            &t,
            &code,
            &a,
            "claim",
            json!({ "item": format!("x{i}"), "token": TA }),
        )
        .await;
        assert_eq!(r.status, StatusCode::OK, "{i}: {}", r.body);
    }
    let r = act(
        &t,
        &code,
        &a,
        "claim",
        json!({ "item": "x10", "token": TB }),
    )
    .await;
    assert_eq!(
        (r.status, &r.body["error"]),
        (StatusCode::CONFLICT, &json!("too_many")),
        "{}",
        r.body
    );
    assert_eq!(guest_view(&t, &code, &a).await["claims_left"], json!(0));
}

// ---- Spec limits on the person's API ----

#[tokio::test]
async fn the_51st_item_is_refused() {
    let t = setup().await;
    let fifty_one: Vec<Value> = (0..51)
        .map(|i| json!({ "id": format!("x{i}"), "title": "t" }))
        .collect();
    let r = create(&t, spec(json!({ "items": fifty_one }))).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);
    assert!(r.body.to_string().contains("at most 50"), "{}", r.body);

    let fifty: Vec<Value> = (0..50)
        .map(|i| json!({ "id": format!("x{i}"), "title": "t" }))
        .collect();
    let (code, _) = make(&t, spec(json!({ "items": fifty }))).await;
    let r = host_act(&t, &code, "add_item", json!({ "title": "One more" })).await;
    assert_eq!(
        (r.status, &r.body["error"]),
        (StatusCode::CONFLICT, &json!("full")),
        "{}",
        r.body
    );
}

#[tokio::test]
async fn a_javascript_url_is_refused() {
    let t = setup().await;
    for url in [
        "javascript:alert(1)",
        " JAVASCRIPT:alert(document.cookie)",
        "http://shop.example/x",
        "data:text/html,<script>1</script>",
        "https://me:pw@shop.example/",
    ] {
        let r = create(
            &t,
            spec(json!({ "items": [{ "id": "a", "title": "t", "url": url }] })),
        )
        .await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{url}: {}", r.body);
    }
    let (code, _) = make(&t, spec(json!({}))).await;
    let r = host_act(
        &t,
        &code,
        "edit_item",
        json!({ "item": "pasta", "title": "Pasta maker", "url": "javascript:alert(1)" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);
    let r = host_act(
        &t,
        &code,
        "add_item",
        json!({ "title": "x", "url": "javascript:alert(1)" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);
}
