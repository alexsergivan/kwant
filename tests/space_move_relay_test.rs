//! Away P1b: the Mac's kwant signs in to your own kwant server with a one-time link, previews a
//! move and carries it out as a job. The server here is a real kwnt on a loopback port that wants
//! a token for everything (so the session cookie is what lets the Mac in), reached through a
//! small TCP proxy that can go down or cut a connection mid-upload. The Mac is driven through its
//! routes in-process.

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    routing::{get, post},
    Json, Router,
};
use chrono::{TimeZone, Utc};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{
        continuity::NewRoutine,
        models::{MessageExtra, NewKwant, NewMessage},
        spaces::{space_data_dir, NewSpace, SpaceId},
        Database,
    },
    router::LayaRouter,
    server::{
        auth::{ApiToken, Require},
        create_router, scheduler, space_move_relay, AppState,
    },
    tools::{bot_workspace_path, ToolRunner},
};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tempfile::{tempdir, TempDir};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tower::ServiceExt;

const SERVER_TOKEN: &str = "server-api-token-0123456789abcdef";
const SPACE: &str = "Studio";

// --- Two kwants -----------------------------------------------------------------------------

struct Mac {
    app: Router,
    state: AppState,
    tmp: TempDir,
}

async fn mac() -> Mac {
    let tmp = tempdir().unwrap();
    let state = mac_state(tmp.path()).await;
    Mac { app: create_router(state.clone()), state, tmp }
}

async fn mac_state(dir: &std::path::Path) -> AppState {
    let db = Database::init(dir).await.unwrap();
    let config = Config { data_dir: dir.to_path_buf(), ..Config::default() };
    AppState::new(config.clone(), db, ToolRunner::new(dir.join("workspace")), PermissionBroker::new(), LayaRouter::new(config.laya_url.clone()))
}

struct Server {
    state: AppState,
    /// The server itself
    direct: String,
    /// Through the proxy: what the Mac knows it as
    proxy: Proxy,
    _tmp: TempDir,
}

async fn server() -> Server {
    let tmp = tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    let config = Config { data_dir: tmp.path().to_path_buf(), ..Config::default() };
    let mut state = AppState::new(
        config.clone(),
        db,
        ToolRunner::new(tmp.path().join("workspace")),
        PermissionBroker::new(),
        LayaRouter::new(config.laya_url.clone()),
    );
    state.api_token = Arc::new(ApiToken::for_tests(SERVER_TOKEN, Require::Always, config.port));
    let addr = serve(create_router(state.clone())).await;
    let proxy = proxy(addr).await;
    Server { state, direct: format!("http://{addr}"), proxy, _tmp: tmp }
}

async fn serve(app: Router) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await;
    });
    addr
}

/// A TCP proxy: `down` refuses new connections and drops open ones at their next request;
/// `cut_after` (bytes sent to the server on one connection, 0 = never) drops that connection
/// once, mid-request.
#[derive(Clone)]
struct Proxy {
    url: String,
    down: Arc<AtomicBool>,
    cut_after: Arc<AtomicU64>,
}

async fn proxy(target: SocketAddr) -> Proxy {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let p = Proxy {
        url: format!("http://{}", listener.local_addr().unwrap()),
        down: Arc::default(),
        cut_after: Arc::default(),
    };
    let (down, cut_after) = (p.down.clone(), p.cut_after.clone());
    tokio::spawn(async move {
        loop {
            let Ok((client, _)) = listener.accept().await else { return };
            if down.load(Ordering::SeqCst) {
                drop(client);
                continue;
            }
            let (down, cut_after) = (down.clone(), cut_after.clone());
            tokio::spawn(async move {
                let Ok(upstream) = tokio::net::TcpStream::connect(target).await else { return };
                let (mut cr, mut cw) = client.into_split();
                let (mut ur, mut uw) = upstream.into_split();
                let up = async {
                    let mut buf = vec![0u8; 16 * 1024];
                    let mut sent = 0u64;
                    loop {
                        let n = match cr.read(&mut buf).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => n,
                        };
                        if down.load(Ordering::SeqCst) {
                            return;
                        }
                        let cut = cut_after.load(Ordering::SeqCst);
                        if cut > 0 && sent + n as u64 > cut {
                            cut_after.store(0, Ordering::SeqCst);
                            return;
                        }
                        sent += n as u64;
                        if uw.write_all(&buf[..n]).await.is_err() {
                            return;
                        }
                    }
                };
                let down_stream = async {
                    let _ = tokio::io::copy(&mut ur, &mut cw).await;
                };
                tokio::select! {
                    _ = up => {}
                    _ = down_stream => {}
                }
            });
        }
    });
    p
}

/// A one-time sign-in link from the server, as `kwnt signin-link` prints it.
async fn signin_link(s: &Server, via: &str) -> String {
    let resp = reqwest::Client::new()
        .post(format!("{}/api/signin/links", s.direct))
        .bearer_auth(SERVER_TOKEN)
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success(), "signin link: {}", resp.status());
    let body: Value = resp.json().await.unwrap();
    let code = body["code"].as_str().unwrap();
    assert!(code.starts_with("kl1."), "{body}");
    format!("{via}/#kwnt_token={code}")
}

/// The server's own spaces (all, archived too), as the person sees them there.
async fn server_spaces(s: &Server) -> Vec<Value> {
    let mut out = Vec::new();
    for q in ["", "?archived=1"] {
        let resp = reqwest::Client::new().get(format!("{}/api/spaces{q}", s.direct)).bearer_auth(SERVER_TOKEN).send().await.unwrap();
        let list: Vec<Value> = resp.json().await.unwrap();
        out.extend(list);
    }
    out
}

/// Half copies on the server: spaces a move import made.
async fn moved_in_spaces(s: &Server) -> Vec<Value> {
    server_spaces(s).await.into_iter().filter(|v| !v["moved_in"].is_null()).collect()
}

// --- Calls on the Mac -----------------------------------------------------------------------

async fn call_with(m: &Mac, method: &str, uri: &str, body: Value, extra: &[(&str, &str)]) -> (StatusCode, Value) {
    let mut req = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {}", m.state.api_token.reveal()));
    for (k, v) in extra {
        req = req.header(*k, *v);
    }
    let body = if body.is_null() { Body::empty() } else { Body::from(body.to_string()) };
    let resp = m.app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn call(m: &Mac, method: &str, uri: &str, body: Value) -> (StatusCode, Value) {
    call_with(m, method, uri, body, &[]).await
}

/// Adds the server through the proxy; its `srv_…` id.
async fn add_server(m: &Mac, s: &Server) -> String {
    let link = signin_link(s, &s.proxy.url).await;
    let (st, body) = call(m, "POST", "/api/move/servers", json!({ "link": link })).await;
    assert_eq!(st, StatusCode::CREATED, "{body}");
    body["id"].as_str().unwrap().to_string()
}

async fn status(m: &Mac, space: &SpaceId) -> Value {
    let (st, body) = call(m, "GET", &format!("/api/spaces/{}/move/status", space.as_str()), Value::Null).await;
    assert_eq!(st, StatusCode::OK, "{body}");
    body
}

/// Status until the job ends (the test waits; the routes never do).
async fn wait_end(m: &Mac, space: &SpaceId) -> Value {
    for _ in 0..600 {
        let s = status(m, space).await;
        if matches!(s["state"].as_str(), Some("done" | "failed" | "stopped")) {
            return s;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the move didn't end: {}", status(m, space).await);
}

async fn start(m: &Mac, space: &SpaceId, server: &str, extra: Value) -> String {
    let mut body = json!({ "server": server });
    if let (Some(b), Some(e)) = (body.as_object_mut(), extra.as_object()) {
        b.extend(e.clone());
    }
    let (st, got) = call(m, "POST", &format!("/api/spaces/{}/move/start", space.as_str()), body).await;
    assert_eq!(st, StatusCode::ACCEPTED, "{got}");
    got["move_id"].as_str().unwrap().to_string()
}

async fn space_view(m: &Mac, space: &SpaceId) -> Value {
    let (st, v) = call(m, "GET", &format!("/api/spaces/{}", space.as_str()), Value::Null).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    v
}

async fn gate_reached(g: &space_move_relay::Gate) {
    tokio::time::timeout(Duration::from_secs(30), g.reached.notified()).await.expect("the job reached the gate");
}

// --- A space to move ------------------------------------------------------------------------

fn bot(name: &str) -> NewKwant {
    NewKwant {
        name: name.into(),
        title: "Helper".into(),
        persona_prompt: format!("You are {name}."),
        soul: String::new(),
        avatar_sprite: "fox".into(),
        driver_type: "claude".into(),
        preferred_model: "auto".into(),
    }
}

struct Seeded {
    space: SpaceId,
    bots: Vec<String>,
}

/// 2 bots, 3 routines due in 2031, memories, a thread, 2 files; `big` adds 1 MB that doesn't
/// compress, so an upload can be cut in the middle of its files.
async fn seed(m: &Mac, big: bool) -> Seeded {
    let db = &m.state.db;
    let space = db.create_space(&NewSpace { name: SPACE.into(), icon: "box".into(), color: Some("#336699".into()), this_machine_enabled: true }).await.unwrap();
    let space = SpaceId::new(&space.id);
    let ana = db.create_kwant(&space, &bot("Ana")).await.unwrap();
    let ben = db.create_kwant(&space, &bot("Ben")).await.unwrap();
    for (i, name) in ["Morning brief", "Weekly review", "Inbox sweep"].into_iter().enumerate() {
        db.create_routine(&NewRoutine {
            kwant_id: if i == 2 { ben.id.clone() } else { ana.id.clone() },
            name: name.into(),
            instructions: "Do the usual.".into(),
            schedule: json!({"type": "daily", "time": "07:30", "tz": "Europe/Berlin"}).to_string(),
            enabled: true,
            next_run_at: Some(Utc.with_ymd_and_hms(2031, 3, 31, 5 + i as u32, 30, 0).unwrap()),
            ..Default::default()
        })
        .await
        .unwrap();
    }
    db.add_memory(&ana.id, "Oleks likes short replies.", "user").await.unwrap();
    db.add_memory(&ben.id, "Launch is in May.", "user").await.unwrap();
    let t = db.create_thread(&ana.id, "Launch plan", "chat", None, "user").await.unwrap();
    for text in ["Hello there", "And another thing"] {
        db.insert_message_with(
            &NewMessage {
                channel_id: None,
                direct_kwant_id: Some(ana.id.clone()),
                sender_role: "user".into(),
                sender_id: "user".into(),
                text: text.into(),
                reasoning_content: None,
                tool_calls: None,
                tokens_used: 0,
            },
            &MessageExtra { thread_id: Some(t.id.clone()), meta: None },
        )
        .await
        .unwrap();
    }
    let dir = space_data_dir(&m.state.config.data_dir, &space);
    let ws = bot_workspace_path(&dir, &ana.id);
    std::fs::create_dir_all(&ws).unwrap();
    std::fs::write(ws.join("notes.md"), "# Notes\nShip it.\n").unwrap();
    std::fs::create_dir_all(dir.join("docs")).unwrap();
    std::fs::write(dir.join("docs/faq.md"), "Q: Where?\nA: Here.\n").unwrap();
    if big {
        let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
        let bytes: Vec<u8> = (0..1024 * 1024)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                x as u8
            })
            .collect();
        std::fs::write(dir.join("docs/big.bin"), bytes).unwrap();
    }
    Seeded { space, bots: vec![ana.id, ben.id] }
}

/// Every routine counts as running already, so a tick counts the due ones without an engine.
async fn hold_routines(m: &Mac, s: &Seeded) {
    for r in m.state.db.list_routines(&s.space).await.unwrap() {
        m.state.running_routines.lock().await.insert(r.id.clone());
    }
}

async fn due_routines(state: &AppState) -> usize {
    scheduler::tick(state, Utc.with_ymd_and_hms(2031, 4, 5, 0, 0, 0).unwrap()).await
}

/// The space runs here: no hold, not moved, routines come due, chat isn't refused.
async fn runs_here(m: &Mac, s: &Seeded) {
    let v = space_view(m, &s.space).await;
    assert!(v["moved"].is_null() && v["moving"].is_null(), "{v}");
    hold_routines(m, s).await;
    assert_eq!(due_routines(&m.state).await, 3, "all three routines come due here again");
}

fn pending_file(m: &Mac) -> Option<Value> {
    std::fs::read(m.tmp.path().join("move-pending.json")).ok().map(|b| serde_json::from_slice(&b).unwrap())
}

// --- (a) Servers ----------------------------------------------------------------------------

#[tokio::test]
async fn a_a_one_time_link_adds_the_server_and_the_secret_stays_in_the_private_file() {
    let (m, s) = (mac().await, server().await);
    let link = signin_link(&s, &s.proxy.url).await;
    let (st, added) = call(&m, "POST", "/api/move/servers", json!({ "link": link })).await;
    assert_eq!(st, StatusCode::CREATED, "{added}");
    assert!(added["id"].as_str().unwrap().starts_with("srv_"), "{added}");
    assert_eq!(added["url"], json!(s.proxy.url));
    assert_eq!(added["name"], "127.0.0.1");
    assert_eq!((added["reachable"].as_bool(), added["signed_in"].as_bool()), (Some(true), Some(true)), "{added}");
    assert_eq!(added["version"], env!("CARGO_PKG_VERSION"));

    // The session is in the 0600 file, and in no answer
    let path = m.tmp.path().join("move-servers.json");
    let file: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let secret = file["servers"][0]["secret"].as_str().unwrap().to_string();
    assert!(secret.starts_with("ks1."), "a session, not the link: {file}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    }
    assert!(!added.to_string().contains(&secret));
    let (st, list) = call(&m, "GET", "/api/move/servers", Value::Null).await;
    assert_eq!(st, StatusCode::OK);
    assert!(!list.to_string().contains(&secret) && !list.to_string().contains("ks1."), "{list}");
    assert_eq!(list["servers"].as_array().unwrap().len(), 1);
    assert_eq!(list["servers"][0]["signed_in"], true, "{list}");

    // The session counts as the person on the server
    let status: Value = reqwest::Client::new()
        .get(format!("{}/api/auth/status", s.direct))
        .header("cookie", format!("kwnt_token={secret}"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(status["person_authenticated"], true, "{status}");

    // The same link twice: used. A code the server never made: wrong. Junk: not a link.
    let (st, body) = call(&m, "POST", "/api/move/servers", json!({ "link": link })).await;
    assert_eq!((st, body["code"].as_str()), (StatusCode::CONFLICT, Some("link_used")), "{body}");
    let (st, body) = call(&m, "POST", "/api/move/servers", json!({ "link": format!("{}/#kwnt_token=kl1.nope", s.proxy.url) })).await;
    assert_eq!((st, body["code"].as_str()), (StatusCode::CONFLICT, Some("link_wrong")), "{body}");
    for junk in ["", "hello", "https://example.net/#nothing=1", "kl1.no-url-given"] {
        let (st, body) = call(&m, "POST", "/api/move/servers", json!({ "link": junk })).await;
        assert_eq!((st, body["code"].as_str()), (StatusCode::BAD_REQUEST, Some("bad_link")), "{junk}: {body}");
    }

    // Something that answers but isn't kwant; something that doesn't answer
    let other = serve(Router::new().route("/api/health", get(|| async { Json(json!({ "status": "ok" })) }))).await;
    let (st, body) = call(&m, "POST", "/api/move/servers", json!({ "link": format!("http://{other}/#kwnt_token=kl1.x") })).await;
    assert_eq!((st, body["code"].as_str()), (StatusCode::UNPROCESSABLE_ENTITY, Some("not_kwant")), "{body}");
    s.proxy.down.store(true, Ordering::SeqCst);
    let (st, body) = call(&m, "POST", "/api/move/servers", json!({ "link": signin_link(&s, &s.proxy.url).await })).await;
    assert_eq!((st, body["code"].as_str()), (StatusCode::BAD_GATEWAY, Some("unreachable")), "{body}");
    s.proxy.down.store(false, Ordering::SeqCst);

    // A bare code with the URL beside it; the same URL keeps its id
    let code = signin_link(&s, "").await.trim_start_matches("/#kwnt_token=").to_string();
    let (st, again) = call(&m, "POST", "/api/move/servers", json!({ "link": code, "url": s.proxy.url })).await;
    assert_eq!(st, StatusCode::CREATED, "{again}");
    assert_eq!(again["id"], added["id"]);
    let file: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(file["servers"].as_array().unwrap().len(), 1);
    let fresh = file["servers"][0]["secret"].as_str().unwrap().to_string();
    assert_ne!(fresh, secret);

    // Forgetting it ends the session on the server too
    let (st, body) = call(&m, "DELETE", &format!("/api/move/servers/{}", added["id"].as_str().unwrap()), Value::Null).await;
    assert_eq!((st, body["deleted"].as_bool()), (StatusCode::OK, Some(true)), "{body}");
    let status: Value = reqwest::Client::new()
        .get(format!("{}/api/auth/status", s.direct))
        .header("cookie", format!("kwnt_token={fresh}"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(status["person_authenticated"], false, "{status}");
    let (_, list) = call(&m, "GET", "/api/move/servers", Value::Null).await;
    assert_eq!(list["servers"], json!([]));
    let (st, body) = call(&m, "DELETE", "/api/move/servers/srv_unknown", Value::Null).await;
    assert_eq!((st, body["code"].as_str()), (StatusCode::NOT_FOUND, Some("no_server")));
}

// --- (b) Preview ----------------------------------------------------------------------------

#[tokio::test]
async fn b_the_preview_counts_like_the_archive_names_the_problems_and_records_nothing() {
    let (m, s) = (mac().await, server().await);
    let seeded = seed(&m, false).await;
    let srv = add_server(&m, &s).await;
    let uri = format!("/api/spaces/{}/move/preview?server={srv}", seeded.space.as_str());

    let (st, p) = call(&m, "GET", &uri, Value::Null).await;
    assert_eq!(st, StatusCode::OK, "{p}");
    assert_eq!(p["problems"], json!([]), "{p}");
    assert_eq!(p["running"], json!([]));
    assert_eq!(p["header"]["format"], "kwant.move/1");
    assert_eq!(p["header"]["source"]["name"], SPACE);
    assert_eq!(p["server"]["id"], json!(srv));
    assert_eq!(p["server"]["signed_in"], true);
    assert!(m.state.db.last_move_out(&seeded.space).await.unwrap().is_none(), "a preview records no move");

    // Its counts are the real archive's
    let (st, zip) = {
        let req = Request::builder()
            .uri(format!("/api/spaces/{}/move/archive", seeded.space.as_str()))
            .header("authorization", format!("Bearer {}", m.state.api_token.reveal()))
            .body(Body::empty())
            .unwrap();
        let resp = m.app.clone().oneshot(req).await.unwrap();
        (resp.status(), to_bytes(resp.into_body(), usize::MAX).await.unwrap())
    };
    assert_eq!(st, StatusCode::OK);
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(zip.to_vec())).unwrap();
    let header: Value = serde_json::from_reader(z.by_name("move.json").unwrap()).unwrap();
    assert_eq!(p["header"]["counts"], header["counts"], "the preview counts what the archive carries");
    assert_eq!(p["header"]["left_behind"], header["left_behind"]);

    // A bot mid-turn is named
    let _turn = m.state.turns.start_job([seeded.bots[0].clone()]);
    let (_, p) = call(&m, "GET", &uri, Value::Null).await;
    assert_eq!(p["running"], json!([{ "kwant_id": seeded.bots[0], "name": "Ana" }]), "{p}");

    // A space with that name on the server clashes; another name doesn't
    s.state.db.create_space(&NewSpace { name: "studio".into(), icon: "box".into(), color: None, this_machine_enabled: true }).await.unwrap();
    let (_, p) = call(&m, "GET", &uri, Value::Null).await;
    let codes: Vec<&str> = p["problems"].as_array().unwrap().iter().filter_map(|x| x["code"].as_str()).collect();
    assert_eq!(codes, ["name_clash"], "{p}");
    let (_, p) = call(&m, "GET", &format!("{uri}&name=Studio%20two"), Value::Null).await;
    assert_eq!(p["problems"], json!([]), "{p}");

    // Unreachable says only that
    s.proxy.down.store(true, Ordering::SeqCst);
    let (_, p) = call(&m, "GET", &uri, Value::Null).await;
    assert_eq!(p["problems"][0]["code"], "unreachable", "{p}");
    assert_eq!(p["problems"].as_array().unwrap().len(), 1, "{p}");
    s.proxy.down.store(false, Ordering::SeqCst);

    // An older server
    let old = serve(
        Router::new()
            .route("/api/health", get(|| async { Json(json!({ "status": "ok", "app": "kwnt", "version": "0.10.4" })) }))
            .route(
                "/api/auth/session",
                post(|| async { ([("set-cookie", "kwnt_token=ks1.old-server; HttpOnly; Path=/")], StatusCode::NO_CONTENT) }),
            )
            .route("/api/auth/status", get(|| async { Json(json!({ "person_authenticated": true })) }))
            .route("/api/spaces", get(|| async { Json(json!([])) })),
    )
    .await;
    let (st, added) = call(&m, "POST", "/api/move/servers", json!({ "link": format!("http://{old}/#kwnt_token=kl1.any") })).await;
    assert_eq!(st, StatusCode::CREATED, "{added}");
    let (_, p) = call(&m, "GET", &format!("/api/spaces/{}/move/preview?server={}", seeded.space.as_str(), added["id"].as_str().unwrap()), Value::Null).await;
    let too_old = &p["problems"][0];
    assert_eq!(too_old["code"], "too_old", "{p}");
    assert_eq!(too_old["server_version"], "0.10.4");
    assert_eq!(too_old["mac_version"], env!("CARGO_PKG_VERSION"));
    assert!(too_old["error"].as_str().unwrap().starts_with("127.0.0.1 runs kwant 0.10.4."), "{too_old}");

    // Unknown space, unknown server
    let (st, body) = call(&m, "GET", &format!("/api/spaces/spc_nope/move/preview?server={srv}"), Value::Null).await;
    assert_eq!((st, body["code"].as_str()), (StatusCode::NOT_FOUND, Some("not_found")));
    let (st, body) = call(&m, "GET", &format!("/api/spaces/{}/move/preview?server=srv_nope", seeded.space.as_str()), Value::Null).await;
    assert_eq!((st, body["code"].as_str()), (StatusCode::NOT_FOUND, Some("no_server")));
    assert!(m.state.db.last_move_out(&seeded.space).await.unwrap().is_some(), "only the archive call above recorded one");
}

// --- (c) The whole move ---------------------------------------------------------------------

#[tokio::test]
async fn c_the_job_moves_the_space_and_the_counts_agree() {
    let (m, s) = (mac().await, server().await);
    let seeded = seed(&m, true).await;
    let srv = add_server(&m, &s).await;
    let id = start(&m, &seeded.space, &srv, json!({})).await;
    assert!(id.starts_with("mv_"));
    let (st, body) = call(&m, "POST", &format!("/api/spaces/{}/move/start", seeded.space.as_str()), json!({ "server": srv })).await;
    assert!(st == StatusCode::CONFLICT && matches!(body["code"].as_str(), Some("move_running" | "space_moved")), "{st} {body}");

    let end = wait_end(&m, &seeded.space).await;
    assert_eq!(end["state"], "done", "{end}");
    assert_eq!(end["move_id"], json!(id));
    assert_eq!(end["error"], Value::Null);
    assert_eq!(end["rows_sent"], true);
    let total = end["files_total_bytes"].as_i64().unwrap();
    assert!(total > 1024 * 1024, "{end}");
    assert_eq!(end["files_done_bytes"].as_i64(), Some(total), "progress reaches the total: {end}");
    let archived = m.state.db.last_move_out(&seeded.space).await.unwrap().unwrap();
    assert_eq!(end["counts"], serde_json::to_value(archived).unwrap(), "the server holds what the archive carried");

    // The Mac's copy is paused and points at the copy on the server
    let v = space_view(&m, &seeded.space).await;
    assert_eq!(v["moved"]["server_url"], json!(s.proxy.url), "{v}");
    assert_eq!(v["moved"]["server_space_id"], end["server_space_id"]);
    assert!(v["moving"].is_null());
    let ins = moved_in_spaces(&s).await;
    assert_eq!(ins.len(), 1);
    assert_eq!(ins[0]["id"], end["server_space_id"]);
    assert_eq!(ins[0]["name"], SPACE);
    assert_eq!(ins[0]["moved_in"]["source_space_id"], json!(seeded.space.as_str()));
    assert_eq!(ins[0]["moved_in"]["source_version"], env!("CARGO_PKG_VERSION"));
    assert!(pending_file(&m).is_none(), "nothing waits to be deleted");

    let (st, body) = call(&m, "POST", &format!("/api/spaces/{}/move/stop", seeded.space.as_str()), Value::Null).await;
    assert_eq!((st, body["code"].as_str()), (StatusCode::CONFLICT, Some("too_late")));
    let (st, body) = call(&m, "POST", &format!("/api/spaces/{}/move/now", seeded.space.as_str()), Value::Null).await;
    assert_eq!((st, body["code"].as_str()), (StatusCode::CONFLICT, Some("not_waiting")));
    let (st, body) = call(&m, "POST", &format!("/api/spaces/{}/move/start", seeded.space.as_str()), json!({ "server": srv })).await;
    assert_eq!((st, body["code"].as_str()), (StatusCode::CONFLICT, Some("space_moved")), "{body}");
}

#[tokio::test]
async fn c_a_job_waits_for_a_running_turn_until_now() {
    let (m, s) = (mac().await, server().await);
    let seeded = seed(&m, false).await;
    let srv = add_server(&m, &s).await;
    let turn = m.state.turns.start_job([seeded.bots[1].clone()]);
    start(&m, &seeded.space, &srv, json!({ "name": "Studio moved" })).await;
    let mut waiting = Value::Null;
    for _ in 0..100 {
        waiting = status(&m, &seeded.space).await;
        if waiting["waiting_for"].as_array().is_some_and(|w| !w.is_empty()) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(waiting["state"], "waiting", "{waiting}");
    assert_eq!(waiting["waiting_for"], json!([{ "kwant_id": seeded.bots[1], "name": "Ben" }]));
    let (st, body) = call(&m, "POST", &format!("/api/spaces/{}/move/now", seeded.space.as_str()), Value::Null).await;
    assert_eq!(st, StatusCode::OK, "{body}");
    tokio::time::timeout(Duration::from_secs(10), turn.token.cancelled()).await.expect("now stops the turn it waited for");
    drop(turn);
    let end = wait_end(&m, &seeded.space).await;
    assert_eq!(end["state"], "done", "{end}");
    assert_eq!(moved_in_spaces(&s).await[0]["name"], "Studio moved", "the new name goes along");
}

// --- (d) The hold, and a server gone mid-upload ---------------------------------------------

#[tokio::test]
async fn d_the_hold_stops_routines_and_chat_and_a_server_gone_mid_upload_lifts_it() {
    let (m, s) = (mac().await, server().await);
    let seeded = seed(&m, true).await;
    let srv = add_server(&m, &s).await;
    let gate = m.state.moves.set_gate("uploading");
    start(&m, &seeded.space, &srv, json!({})).await;
    gate_reached(&gate).await;

    let st = status(&m, &seeded.space).await;
    assert_eq!(st["state"], "uploading", "{st}");
    assert_eq!(st["server"]["id"], json!(srv));
    let v = space_view(&m, &seeded.space).await;
    assert_eq!(v["moving"]["server_url"], json!(s.proxy.url), "{v}");
    assert!(v["moved"].is_null(), "held, not moved: {v}");

    // Held: a due routine doesn't fire, and chat gets space_moving
    hold_routines(&m, &seeded).await;
    assert_eq!(due_routines(&m.state).await, 0, "no routine of a held space fires");
    let (st, body) = call(&m, "POST", "/api/chat/send", json!({ "kwant_id": seeded.bots[0], "prompt": "Still there?", "sender_id": "user" })).await;
    assert_eq!((st, body["code"].as_str()), (StatusCode::CONFLICT, Some("space_moving")), "{body}");
    assert!(body["error"].as_str().unwrap().starts_with("This space is moving to 127.0.0.1."), "{body}");
    let (st, body) = call(&m, "POST", &format!("/api/spaces/{}/move/back", seeded.space.as_str()), Value::Null).await;
    assert_eq!((st, body["code"].as_str()), (StatusCode::CONFLICT, Some("space_moving")), "back doesn't lift a job's hold");

    // The server goes away 300 KB into the upload
    s.proxy.cut_after.store(300 * 1024, Ordering::SeqCst);
    gate.release.notify_one();
    let end = wait_end(&m, &seeded.space).await;
    assert_eq!(end["state"], "failed", "{end}");
    assert_eq!(end["error"]["code"], "unreachable", "{end}");
    assert_eq!(end["error"]["at"], "uploading");
    // What was written may run ahead of what the server got (socket buffers), never past the total
    assert!(end["error"]["files_done_bytes"].as_i64().unwrap() <= end["error"]["files_total_bytes"].as_i64().unwrap(), "{end}");
    assert!(end["error"]["error"].as_str().unwrap().starts_with("127.0.0.1 stopped answering at "), "{end}");

    // Here it runs again; there, nothing was left
    m.state.running_routines.lock().await.clear();
    runs_here(&m, &seeded).await;
    assert_eq!(moved_in_spaces(&s).await, Vec::<Value>::new());
    assert!(pending_file(&m).is_none());
}

// --- (e) Stop -------------------------------------------------------------------------------

#[tokio::test]
async fn e_stop_mid_upload_keeps_the_space_here() {
    let (m, s) = (mac().await, server().await);
    let seeded = seed(&m, false).await;
    let srv = add_server(&m, &s).await;
    let gate = m.state.moves.set_gate("uploading");
    start(&m, &seeded.space, &srv, json!({})).await;
    gate_reached(&gate).await;

    let (st, body) = call(&m, "POST", &format!("/api/spaces/{}/move/stop", seeded.space.as_str()), Value::Null).await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert_eq!(body["state"], "stopped", "{body}");
    assert_eq!(body["error"], Value::Null);
    runs_here(&m, &seeded).await;
    assert_eq!(moved_in_spaces(&s).await, Vec::<Value>::new());
    let (st, body) = call(&m, "POST", &format!("/api/spaces/{}/move/stop", seeded.space.as_str()), Value::Null).await;
    assert_eq!((st, body["code"].as_str()), (StatusCode::CONFLICT, Some("not_running")));
    let (st, body) = call(&m, "POST", "/api/spaces/spc_none/move/stop", Value::Null).await;
    assert_eq!((st, body["code"].as_str()), (StatusCode::CONFLICT, Some("not_running")));
}

// --- (f) Finish refused after the import ----------------------------------------------------

#[tokio::test]
async fn f_a_refused_finish_deletes_the_half_copy_or_keeps_it_pending_until_the_next_start() {
    let (m, s) = (mac().await, server().await);
    let seeded = seed(&m, false).await;
    let srv = add_server(&m, &s).await;
    let gate = m.state.moves.set_gate("checking");
    start(&m, &seeded.space, &srv, json!({})).await;
    gate_reached(&gate).await;

    // The import answered; then something changes here, and the server can't be reached
    let st = status(&m, &seeded.space).await;
    assert_eq!(st["state"], "checking", "{st}");
    let half = st["server_space_id"].as_str().unwrap().to_string();
    assert_eq!(moved_in_spaces(&s).await.len(), 1);
    m.state.db.add_memory(&seeded.bots[0], "Written during the move.", "user").await.unwrap();
    s.proxy.down.store(true, Ordering::SeqCst);
    gate.release.notify_one();
    let end = wait_end(&m, &seeded.space).await;
    assert_eq!(end["state"], "failed", "{end}");
    assert_eq!(end["error"]["code"], "changed_since_archive", "{end}");
    assert_eq!(end["error"]["at"], "checking");
    assert!(end["error"]["archive"].is_object() && end["error"]["now"].is_object(), "{end}");
    runs_here(&m, &seeded).await;

    // The half copy waits to be deleted
    let pending = pending_file(&m).expect("the delete waits in move-pending.json");
    assert_eq!(pending["pending"].as_array().unwrap().len(), 1, "{pending}");
    assert_eq!(pending["pending"][0]["server_space_id"], json!(half));
    assert_eq!(pending["pending"][0]["server_url"], json!(s.proxy.url));
    assert_eq!(moved_in_spaces(&s).await.len(), 1, "still on the server");

    // Back up: the preview doesn't count it as a clash, and the next start deletes it first
    s.proxy.down.store(false, Ordering::SeqCst);
    m.state.running_routines.lock().await.clear();
    let (_, p) = call(&m, "GET", &format!("/api/spaces/{}/move/preview?server={srv}", seeded.space.as_str()), Value::Null).await;
    assert_eq!(p["problems"], json!([]), "a half copy is no name_clash: {p}");
    m.state.moves.set_gate("none");
    start(&m, &seeded.space, &srv, json!({})).await;
    let end = wait_end(&m, &seeded.space).await;
    assert_eq!(end["state"], "done", "{end}");
    let ins = moved_in_spaces(&s).await;
    assert_eq!(ins.len(), 1, "{ins:?}");
    assert_ne!(ins[0]["id"], json!(half), "the half copy is gone, the new one stays");
    assert!(pending_file(&m).is_none());
}

#[tokio::test]
async fn f_a_count_mismatch_with_the_server_up_deletes_the_half_copy_at_once() {
    let (m, s) = (mac().await, server().await);
    let seeded = seed(&m, false).await;
    let srv = add_server(&m, &s).await;
    let gate = m.state.moves.set_gate("checking");
    start(&m, &seeded.space, &srv, json!({})).await;
    gate_reached(&gate).await;
    m.state.db.add_memory(&seeded.bots[1], "Another one.", "user").await.unwrap();
    gate.release.notify_one();
    let end = wait_end(&m, &seeded.space).await;
    assert_eq!(end["error"]["code"], "changed_since_archive", "{end}");
    assert_eq!(moved_in_spaces(&s).await, Vec::<Value>::new(), "deleted right away");
    assert!(pending_file(&m).is_none());
}

// --- (g) A restart mid-move -----------------------------------------------------------------

#[tokio::test]
async fn g_a_restart_mid_move_lifts_the_hold_and_deletes_the_half_copy() {
    let (m, s) = (mac().await, server().await);
    let seeded = seed(&m, false).await;
    let srv = add_server(&m, &s).await;
    let gate = m.state.moves.set_gate("checking");
    start(&m, &seeded.space, &srv, json!({})).await;
    gate_reached(&gate).await;
    assert_eq!(moved_in_spaces(&s).await.len(), 1);

    // kwant on the Mac starts again on the same data dir; the old process is gone
    let again = mac_state(m.tmp.path()).await;
    hold_routines(&m, &seeded).await;
    for r in again.db.list_routines(&seeded.space).await.unwrap() {
        again.running_routines.lock().await.insert(r.id.clone());
    }
    assert_eq!(due_routines(&again).await, 0, "the hold is in the database");
    space_move_relay::recover_after_restart(&again).await;
    let after = Mac { app: create_router(again.clone()), state: again, tmp: tempdir().unwrap() };
    let st = status(&after, &seeded.space).await;
    assert_eq!(st["state"], "failed", "{st}");
    assert_eq!(st["error"]["code"], "interrupted", "{st}");
    assert_eq!(st["server"]["id"], json!(srv));
    let v = space_view(&after, &seeded.space).await;
    assert!(v["moving"].is_null() && v["moved"].is_null(), "{v}");
    assert_eq!(due_routines(&after.state).await, 3, "routines come due again");

    // The half copy the import left is deleted in the background
    let pending = m.tmp.path().join("move-pending.json");
    let mut left = moved_in_spaces(&s).await;
    for _ in 0..200 {
        if left.is_empty() && !pending.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        left = moved_in_spaces(&s).await;
    }
    assert_eq!(left, Vec::<Value>::new());
    assert!(!pending.exists(), "nothing waits any more");
}

// --- (h) Only this computer -----------------------------------------------------------------

#[tokio::test]
async fn h_every_new_route_is_this_computer_only() {
    let m = mac().await;
    let seeded = seed(&m, false).await;
    let sp = seeded.space.as_str();
    let routes = [
        ("GET", "/api/move/servers".to_string(), Value::Null),
        ("POST", "/api/move/servers".to_string(), json!({ "link": "http://127.0.0.1:9/#kwnt_token=kl1.x" })),
        ("DELETE", "/api/move/servers/srv_x".to_string(), Value::Null),
        ("GET", format!("/api/spaces/{sp}/move/preview?server=srv_x"), Value::Null),
        ("POST", format!("/api/spaces/{sp}/move/start"), json!({ "server": "srv_x" })),
        ("POST", format!("/api/spaces/{sp}/move/now"), Value::Null),
        ("POST", format!("/api/spaces/{sp}/move/stop"), Value::Null),
        ("GET", format!("/api/spaces/{sp}/move/status"), Value::Null),
    ];
    for (method, uri, body) in routes {
        let (st, got) = call_with(&m, method, &uri, body, &[("x-forwarded-for", "203.0.113.9")]).await;
        assert_eq!(st, StatusCode::FORBIDDEN, "{method} {uri}: {got}");
    }
}
