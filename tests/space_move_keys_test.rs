//! Away P1c: a move can carry the space's saved keys, sealed to the server's move key. The Mac
//! asks with `keys: "send_encrypted"`; the account keys and connection settings travel in one
//! `sealed_keys.json` part only that server can open, and land there with the same values. A box
//! that doesn't open (another server's key, a deleted key, changed bytes, junk) never stops the
//! move: the move lands and the keys are listed as left. The plain move is exactly what it was.
//!
//! The server is a real kwnt on a loopback port that wants a token for everything, reached
//! through a TCP proxy that keeps a copy of every byte the Mac sends, so the test reads the
//! archive exactly as it went over the wire.

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{
        custom_api::ProfileEndpoint,
        models::{McpOAuthToken, McpServer, NewKwant, NewLlmProfile, ProfileKey},
        spaces::{space_data_dir, NewSpace, SpaceId},
        Database,
    },
    router::LayaRouter,
    server::{
        auth::{ApiToken, Require},
        create_router, space_move_relay, AppState,
    },
    tools::{bot_workspace_path, ToolRunner},
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tempfile::{tempdir, TempDir};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tower::ServiceExt;

const SERVER_TOKEN: &str = "server-api-token-0123456789abcdef";
const SPACE: &str = "Studio";

// The saved values. Each is long and unlike anything else in the space, so finding one in the
// archive can only mean it leaked.
const ACCOUNT_KEY: &str = "sk-ant-api03-SEALEDaccountKEY-9f3c1e7a5b2d4f60aa11";
const CUSTOM_KEY: &str = "gw-live-SEALEDcustomKEY-0b7e2c94d1a35f86ee22";
const MCP_HEADER: &str = "Bearer mcp-SEALEDheaderVALUE-5d1f0a8c3e6b9472bb33";
const MCP_ENV: &str = "mcp-SEALEDenvVALUE-2a6c8e0f4b1d3957cc44";
const OAUTH_TOKEN: &str = "oauth-access-NEVERmoves-71c3e5a9f2b4d608dd55";
const SECRETS: [&str; 5] = [ACCOUNT_KEY, CUSTOM_KEY, MCP_HEADER, MCP_ENV, OAUTH_TOKEN];

// --- Two kwants -----------------------------------------------------------------------------

struct Mac {
    app: Router,
    state: AppState,
    _tmp: TempDir,
}

async fn mac() -> Mac {
    let tmp = tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    let config = Config { data_dir: tmp.path().to_path_buf(), ..Config::default() };
    let state =
        AppState::new(config.clone(), db, ToolRunner::new(tmp.path().join("workspace")), PermissionBroker::new(), LayaRouter::new(config.laya_url.clone()));
    Mac { app: create_router(state.clone()), state, _tmp: tmp }
}

struct Server {
    state: AppState,
    direct: String,
    proxy: Proxy,
    tmp: TempDir,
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
    Server { state, direct: format!("http://{addr}"), proxy, tmp }
}

impl Server {
    fn key_file(&self) -> std::path::PathBuf {
        self.tmp.path().join("move-key.json")
    }
}

async fn serve(app: Router) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await;
    });
    addr
}

/// The bytes sent on one connection.
type Sent = Arc<Mutex<Vec<u8>>>;

/// A TCP proxy that keeps every byte sent to the server, one buffer per connection.
#[derive(Clone)]
struct Proxy {
    url: String,
    sent: Arc<Mutex<Vec<Sent>>>,
}

async fn proxy(target: SocketAddr) -> Proxy {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let p = Proxy { url: format!("http://{}", listener.local_addr().unwrap()), sent: Arc::default() };
    let sent = p.sent.clone();
    tokio::spawn(async move {
        loop {
            let Ok((client, _)) = listener.accept().await else { return };
            let buf: Sent = Arc::default();
            sent.lock().unwrap().push(buf.clone());
            tokio::spawn(async move {
                let Ok(upstream) = tokio::net::TcpStream::connect(target).await else { return };
                let (mut cr, mut cw) = client.into_split();
                let (mut ur, mut uw) = upstream.into_split();
                let up = async {
                    let mut b = vec![0u8; 16 * 1024];
                    loop {
                        let n = match cr.read(&mut b).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => n,
                        };
                        buf.lock().unwrap().extend_from_slice(&b[..n]);
                        if uw.write_all(&b[..n]).await.is_err() {
                            return;
                        }
                    }
                };
                let down = async {
                    let _ = tokio::io::copy(&mut ur, &mut cw).await;
                };
                tokio::select! {
                    _ = up => {}
                    _ = down => {}
                }
            });
        }
    });
    p
}

impl Proxy {
    /// Everything the Mac sent, every connection one after another.
    fn wire(&self) -> Vec<u8> {
        self.sent.lock().unwrap().iter().flat_map(|b| b.lock().unwrap().clone()).collect()
    }

    /// The body of the Mac's `POST /api/spaces/move/import`: the archive as it went over the wire.
    fn uploaded_archive(&self) -> Vec<u8> {
        for conn in self.sent.lock().unwrap().iter() {
            let raw = conn.lock().unwrap().clone();
            if let Some(at) = find(&raw, b"POST /api/spaces/move/import") {
                return http_body(&raw[at..]);
            }
        }
        panic!("the Mac sent no import");
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// One HTTP/1.1 request's body (chunked or with a length).
fn http_body(req: &[u8]) -> Vec<u8> {
    let end = find(req, b"\r\n\r\n").expect("a whole request head") + 4;
    let head = String::from_utf8_lossy(&req[..end]).to_ascii_lowercase();
    let mut rest = &req[end..];
    if let Some(len) = head.lines().find_map(|l| l.strip_prefix("content-length:")).map(|v| v.trim().parse::<usize>().unwrap()) {
        return rest[..len].to_vec();
    }
    assert!(head.contains("transfer-encoding: chunked"), "{head}");
    let mut out = Vec::new();
    loop {
        let line_end = find(rest, b"\r\n").unwrap();
        let size_text = String::from_utf8_lossy(&rest[..line_end]).to_string();
        let size = usize::from_str_radix(size_text.split(';').next().unwrap().trim(), 16).unwrap();
        rest = &rest[line_end + 2..];
        if size == 0 {
            return out;
        }
        out.extend_from_slice(&rest[..size]);
        rest = &rest[size + 2..];
    }
}

/// Every entry of a zip, by name, decompressed, in the zip's order.
fn entries(zip_bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(zip_bytes)).unwrap();
    (0..z.len())
        .map(|i| {
            let mut e = z.by_index(i).unwrap();
            let name = e.name().unwrap().to_string();
            let mut b = Vec::new();
            e.read_to_end(&mut b).unwrap();
            (name, b)
        })
        .collect()
}

/// The archive written from `entries` exactly as P1a writes one: a streamed zip, deflated
/// entries, nothing else.
fn rezip(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new_stream(Vec::new());
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, bytes) in entries {
        z.start_file(name.as_str(), opts).unwrap();
        z.write_all(bytes).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn assert_no_secret(what: &str, bytes: &[u8]) {
    for s in SECRETS {
        assert!(find(bytes, s.as_bytes()).is_none(), "{what} carries a saved value in the clear");
        // Nor its base64 (a value tucked into a JSON string some other way)
        assert!(find(bytes, B64.encode(s).as_bytes()).is_none(), "{what} carries a saved value as base64");
    }
}

/// A one-time sign-in link from the server, as `kwnt signin-link` prints it.
async fn signin_link(s: &Server) -> String {
    let resp = reqwest::Client::new().post(format!("{}/api/signin/links", s.direct)).bearer_auth(SERVER_TOKEN).send().await.unwrap();
    assert!(resp.status().is_success(), "signin link: {}", resp.status());
    let body: Value = resp.json().await.unwrap();
    format!("{}/#kwnt_token={}", s.proxy.url, body["code"].as_str().unwrap())
}

async fn call(m: &Mac, method: &str, uri: &str, body: Value) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {}", m.state.api_token.reveal()));
    let body = if body.is_null() { Body::empty() } else { Body::from(body.to_string()) };
    let resp = m.app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn add_server(m: &Mac, s: &Server) -> String {
    let link = signin_link(s).await;
    let (st, body) = call(m, "POST", "/api/move/servers", json!({ "link": link })).await;
    assert_eq!(st, StatusCode::CREATED, "{body}");
    body["id"].as_str().unwrap().to_string()
}

async fn status(m: &Mac, space: &SpaceId) -> Value {
    let (st, body) = call(m, "GET", &format!("/api/spaces/{}/move/status", space.as_str()), Value::Null).await;
    assert_eq!(st, StatusCode::OK, "{body}");
    body
}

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

async fn start(m: &Mac, space: &SpaceId, server: &str, extra: Value) {
    let mut body = json!({ "server": server });
    if let (Some(b), Some(e)) = (body.as_object_mut(), extra.as_object()) {
        b.extend(e.clone());
    }
    let (st, got) = call(m, "POST", &format!("/api/spaces/{}/move/start", space.as_str()), body).await;
    assert_eq!(st, StatusCode::ACCEPTED, "{got}");
}

async fn gate_reached(g: &space_move_relay::Gate) {
    tokio::time::timeout(Duration::from_secs(30), g.reached.notified()).await.expect("the job reached the gate");
}

/// The server's move key, read as the signed-in person.
async fn move_key(s: &Server) -> Value {
    let resp = reqwest::Client::new().get(format!("{}/api/spaces/move/key", s.direct)).bearer_auth(SERVER_TOKEN).send().await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK, "the server hands out its move key");
    resp.json().await.unwrap()
}

/// `POST /api/spaces/move/import[?name=]` on the server, as the signed-in person.
async fn import(s: &Server, archive: Vec<u8>, name: &str) -> (StatusCode, Value) {
    let resp = reqwest::Client::new()
        .post(format!("{}/api/spaces/move/import?name={}", s.direct, url::form_urlencoded::byte_serialize(name.as_bytes()).collect::<String>()))
        .bearer_auth(SERVER_TOKEN)
        .header("content-type", "application/zip")
        .body(archive)
        .send()
        .await
        .unwrap();
    let st = resp.status();
    (st, resp.json().await.unwrap_or(Value::Null))
}

// --- A space with saved keys ----------------------------------------------------------------

struct Seeded {
    space: SpaceId,
}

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

fn mcp(name: &str, transport: &str, env: &[(&str, &str)], headers: &[(&str, &str)]) -> McpServer {
    let map = |kv: &[(&str, &str)]| kv.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<BTreeMap<_, _>>();
    McpServer {
        id: String::new(),
        name: name.into(),
        transport: transport.into(),
        command: (transport == "stdio").then(|| "npx".to_string()),
        args: if transport == "stdio" { vec!["-y".into(), "@example/files-mcp".into()] } else { vec![] },
        url: (transport == "http").then(|| "https://mcp.example.net/notion".to_string()),
        env: map(env),
        headers: map(headers),
        enabled: true,
        timeout_secs: 45,
        created_at: None,
    }
}

/// Two bots (Ben pinned to the API key account), a Claude API key account (the default), a
/// Custom API account, an http connection with a header and an OAuth sign-in, and a stdio
/// connection with a setting.
async fn seed(m: &Mac) -> Seeded {
    let db = &m.state.db;
    let space = db.create_space(&NewSpace { name: SPACE.into(), icon: "box".into(), color: None, this_machine_enabled: true }).await.unwrap();
    let space = SpaceId::new(&space.id);
    let ana = db.create_kwant(&space, &bot("Ana")).await.unwrap();
    let ben = db.create_kwant(&space, &bot("Ben")).await.unwrap();
    let work = db
        .create_profile(
            &space,
            &NewLlmProfile { engine: "claude".into(), name: "Work key".into(), kind: "api_key".into(), home_dir: None, priority: 5, enabled: true, is_default: true },
        )
        .await
        .unwrap();
    db.set_profile_key(&work.id, &ProfileKey(ACCOUNT_KEY.into())).await.unwrap();
    db.set_kwant_binding(&ben.id, Some(Some(&work.id)), Some(false)).await.unwrap();
    let gw = db
        .create_profile(
            &space,
            &NewLlmProfile { engine: "custom".into(), name: "Gateway".into(), kind: "custom_api".into(), home_dir: None, priority: 100, enabled: true, is_default: false },
        )
        .await
        .unwrap();
    db.set_profile_key(&gw.id, &ProfileKey(CUSTOM_KEY.into())).await.unwrap();
    db.set_profile_endpoint(&ProfileEndpoint {
        profile_id: gw.id.clone(),
        protocol: "openai-chat".into(),
        base_url: "https://gateway.example.net/v1".into(),
        model: Some("house-model-1".into()),
    })
    .await
    .unwrap();
    let notion = db.create_mcp_server(&space, &mcp("Notion", "http", &[], &[("Authorization", MCP_HEADER)])).await.unwrap();
    db.save_mcp_oauth_token(&McpOAuthToken {
        server_id: notion.id.clone(),
        access_token: OAUTH_TOKEN.into(),
        refresh_token: None,
        expires_at: None,
        token_endpoint: "https://mcp.example.net/token".into(),
        client_id: "client-1".into(),
        client_secret: None,
        auth_method: "none".into(),
        resource: "https://mcp.example.net/notion".into(),
    })
    .await
    .unwrap();
    db.create_mcp_server(&space, &mcp("Files", "stdio", &[("API_TOKEN", MCP_ENV)], &[])).await.unwrap();
    db.create_thread(&ana.id, "Plan", "chat", None, "user").await.unwrap();
    let dir = space_data_dir(&m.state.config.data_dir, &space);
    let ws = bot_workspace_path(&dir, &ana.id);
    std::fs::create_dir_all(&ws).unwrap();
    std::fs::write(ws.join("notes.md"), "# Notes\nShip it.\n").unwrap();
    Seeded { space }
}

/// The keys the archive's `left_behind` names, in its order.
fn named(kind_name: &[(&str, &str)]) -> Value {
    json!(kind_name.iter().map(|(k, n)| json!({ "kind": k, "name": n })).collect::<Vec<_>>())
}

fn all_keys() -> Value {
    named(&[
        ("account key", "Gateway (custom)"),
        ("account key", "Work key (claude)"),
        ("connection setting", "Files: API_TOKEN"),
        ("connection header", "Notion: Authorization"),
        ("connection sign-in", "Notion"),
    ])
}

/// What the server holds for the moved space: accounts (not This machine) with their keys and
/// endpoints, and connections.
async fn landed(s: &Server, server_space: &str) -> (Vec<(String, String, Option<String>, bool)>, Vec<McpServer>) {
    let db = &s.state.db;
    let sp = SpaceId::new(server_space);
    let mut accounts = Vec::new();
    for p in db.list_profiles(&sp).await.unwrap().into_iter().filter(|p| p.kind != "system") {
        let key = db.get_profile_key(&p.id).await.unwrap().map(|k| k.0);
        accounts.push((p.id.clone(), format!("{} ({}) {}", p.name, p.engine, p.kind), key, p.is_default));
    }
    (accounts, db.list_mcp_servers(&sp).await.unwrap())
}

// --- Tests ----------------------------------------------------------------------------------

#[tokio::test]
async fn keys_a_the_server_hands_out_its_public_move_key_only_and_only_to_the_person() {
    let s = server().await;
    // No sign-in, no key
    let resp = reqwest::Client::new().get(format!("{}/api/spaces/move/key", s.direct)).send().await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    assert!(!s.key_file().exists(), "an unauthenticated call makes no key");

    let k = move_key(&s).await;
    assert_eq!(k["alg"], "x25519-hkdf-sha256-chacha20poly1305", "{k}");
    assert!(k["key_id"].as_str().unwrap().starts_with("mk_"), "{k}");
    assert_eq!(B64.decode(k["public_key"].as_str().unwrap()).unwrap().len(), 32, "{k}");
    assert_eq!(k.as_object().unwrap().len(), 3, "alg, key_id and public_key only: {k}");
    assert_eq!(move_key(&s).await, k, "one long-lived key");

    // The private half: in a 0600 file in the data dir, in no answer
    let file: Value = serde_json::from_slice(&std::fs::read(s.key_file()).unwrap()).unwrap();
    let secret = file["secret"].as_str().unwrap().to_string();
    assert_eq!(file["key_id"], k["key_id"]);
    assert_ne!(secret, k["public_key"].as_str().unwrap());
    assert!(!k.to_string().contains(&secret));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(s.key_file()).unwrap().permissions().mode() & 0o777, 0o600);
    }
}

#[tokio::test]
async fn keys_b_a_sealed_move_lands_the_keys_with_the_same_values_and_none_in_the_clear() {
    let (m, s) = (mac().await, server().await);
    let seeded = seed(&m).await;
    let srv = add_server(&m, &s).await;
    start(&m, &seeded.space, &srv, json!({ "keys": "send_encrypted" })).await;
    let end = wait_end(&m, &seeded.space).await;
    assert_eq!(end["state"], "done", "{end}");

    // What the Done step reads: four sent, four opened, only the OAuth sign-in left
    assert_eq!(end["keys"]["sent"], 4, "{end}");
    assert_eq!(end["keys"]["opened"], 4, "{end}");
    assert_eq!(end["keys"]["left"], named(&[("connection sign-in", "Notion")]), "{end}");
    assert!(end["keys"]["refused"].is_null(), "{end}");
    assert_no_secret("the job's status", end.to_string().as_bytes());

    // On the server, under new ids, with the same values
    let sid = end["server_space_id"].as_str().unwrap();
    let (accounts, conns) = landed(&s, sid).await;
    let work = accounts.iter().find(|a| a.1 == "Work key (claude) api_key").unwrap_or_else(|| panic!("{accounts:?}"));
    assert_eq!(work.2.as_deref(), Some(ACCOUNT_KEY));
    assert!(work.3, "it stays the Claude default there");
    let gw = accounts.iter().find(|a| a.1 == "Gateway (custom) custom_api").unwrap_or_else(|| panic!("{accounts:?}"));
    assert_eq!(gw.2.as_deref(), Some(CUSTOM_KEY));
    let ep = s.state.db.get_profile_endpoint(&gw.0).await.unwrap().expect("the Custom API endpoint came too");
    assert_eq!((ep.protocol.as_str(), ep.base_url.as_str(), ep.model.as_deref()), ("openai-chat", "https://gateway.example.net/v1", Some("house-model-1")));
    assert_eq!(accounts.len(), 2, "{accounts:?}");
    let all = s.state.db.list_profiles(&SpaceId::new(sid)).await.unwrap();
    assert_eq!(all.iter().filter(|p| p.engine == "claude" && p.is_default).count(), 1, "one Claude default");
    let ids: Vec<&str> = accounts.iter().map(|a| a.0.as_str()).collect();
    assert!(m.state.db.list_profiles(&seeded.space).await.unwrap().iter().all(|p| !ids.contains(&p.id.as_str())), "new ids");

    let notion = conns.iter().find(|c| c.name == "Notion").expect("the Notion connection");
    assert_eq!(notion.headers.get("Authorization").map(String::as_str), Some(MCP_HEADER));
    assert_eq!((notion.transport.as_str(), notion.url.as_deref(), notion.timeout_secs), ("http", Some("https://mcp.example.net/notion"), 45));
    assert!(s.state.db.get_mcp_oauth_token(&notion.id).await.unwrap().is_none(), "an OAuth sign-in never moves");
    let files = conns.iter().find(|c| c.name == "Files").expect("the Files connection");
    assert_eq!(files.env.get("API_TOKEN").map(String::as_str), Some(MCP_ENV));
    assert_eq!((files.command.as_deref(), files.args.clone()), (Some("npx"), vec!["-y".to_string(), "@example/files-mcp".to_string()]));

    // Ben still uses the Work key, the new one
    let bots = s.state.db.list_kwants(&SpaceId::new(sid)).await.unwrap();
    let ben = bots.iter().find(|k| k.name == "Ben").unwrap();
    let ana = bots.iter().find(|k| k.name == "Ana").unwrap();
    assert_eq!(s.state.db.get_kwant_binding(&ben.id).await.unwrap().unwrap().0.as_deref(), Some(work.0.as_str()));
    assert_eq!(s.state.db.get_kwant_binding(&ana.id).await.unwrap().unwrap().0, None);

    // The wire: no saved value in any byte the Mac sent, nor in any entry of the archive
    assert_no_secret("the bytes sent to the server", &s.proxy.wire());
    let archive = s.proxy.uploaded_archive();
    let list = entries(&archive);
    for (name, bytes) in &list {
        assert_no_secret(name, bytes);
    }
    let names: Vec<&str> = list.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names[0], "move.json");
    let sealed_at = names.iter().position(|n| *n == "sealed_keys.json").expect("one sealed part");
    assert_eq!(names.iter().filter(|n| **n == "sealed_keys.json").count(), 1);
    assert!(names[..sealed_at].iter().all(|n| !n.starts_with("files/")) && names[sealed_at + 1..].iter().all(|n| n.starts_with("files/")), "{names:?}");
    let sealed: Value = serde_json::from_slice(&list[sealed_at].1).unwrap();
    let key = move_key(&s).await;
    assert_eq!(sealed["format"], "kwant.sealed/1", "{sealed}");
    assert_eq!(sealed["alg"], key["alg"]);
    assert_eq!(sealed["key_id"], key["key_id"]);
    assert_eq!(sealed["count"], 4);
    for f in ["epk", "nonce", "ciphertext"] {
        assert!(B64.decode(sealed[f].as_str().unwrap()).is_ok(), "{f}: {sealed}");
    }
    // move.json is the plain move's: scrubbed, and every key still named in left_behind
    let header: Value = serde_json::from_slice(&list[0].1).unwrap();
    assert_eq!(header["format"], "kwant.move/2");
    assert_eq!(header["left_behind"]["keys"], all_keys(), "{header}");

    // The same box with one byte changed: the move lands, the keys don't
    let mut flipped = list.clone();
    let mut ct = B64.decode(sealed["ciphertext"].as_str().unwrap()).unwrap();
    ct[3] ^= 0x01;
    let mut tampered = sealed.clone();
    tampered["ciphertext"] = json!(B64.encode(ct));
    flipped[sealed_at].1 = serde_json::to_vec(&tampered).unwrap();
    let (st, body) = import(&s, rezip(&flipped), "Studio changed").await;
    assert_eq!(st, StatusCode::CREATED, "{body}");
    assert_eq!(body["keys"]["sent"], 4, "{body}");
    assert_eq!(body["keys"]["opened"], 0, "{body}");
    assert_eq!(body["keys"]["left"], all_keys(), "{body}");
    assert_eq!(body["keys"]["refused"]["code"], "keys_tampered", "{body}");
    assert_no_secret("the refusal", body.to_string().as_bytes());
    let (accounts, conns) = landed(&s, body["space_id"].as_str().unwrap()).await;
    assert!(accounts.is_empty() && conns.is_empty(), "no half-written keys: {accounts:?}");
    assert!(!s.state.db.list_kwants(&SpaceId::new(body["space_id"].as_str().unwrap())).await.unwrap().is_empty(), "the move landed");

    // The box from this archive in another archive: refused too (it's bound to its archive)
    let mut moved = list.clone();
    let mut h: Value = serde_json::from_slice(&moved[0].1).unwrap();
    h["exported_at"] = json!("2030-01-01T00:00:00+00:00");
    moved[0].1 = serde_json::to_vec_pretty(&h).unwrap();
    let (st, body) = import(&s, rezip(&moved), "Studio replayed").await;
    assert_eq!(st, StatusCode::CREATED, "{body}");
    assert_eq!((body["keys"]["opened"].as_i64(), body["keys"]["refused"]["code"].as_str()), (Some(0), Some("keys_tampered")), "{body}");
}

/// A sealed move whose box the server can't open when it arrives: the move lands, nothing of
/// the keys is written, and every key is listed as left.
async fn sealed_move_with_server_key(change: impl FnOnce(&Server)) -> (Server, Value) {
    let (m, s) = (mac().await, server().await);
    let seeded = seed(&m).await;
    let srv = add_server(&m, &s).await;
    let gate = m.state.moves.set_gate("uploading");
    start(&m, &seeded.space, &srv, json!({ "keys": "send_encrypted" })).await;
    gate_reached(&gate).await;
    // Sealed already (the archive is made before the upload): now the server's key changes
    change(&s);
    gate.release.notify_one();
    let end = wait_end(&m, &seeded.space).await;
    assert_eq!(end["state"], "done", "the move lands: {end}");
    assert_eq!(end["keys"]["sent"], 4, "{end}");
    assert_eq!(end["keys"]["opened"], 0, "{end}");
    assert_eq!(end["keys"]["left"], all_keys(), "{end}");
    assert_no_secret("the job's status", end.to_string().as_bytes());
    let (accounts, conns) = landed(&s, end["server_space_id"].as_str().unwrap()).await;
    assert!(accounts.is_empty() && conns.is_empty(), "no half-written keys: {accounts:?} {}", conns.len());
    (s, end)
}

#[tokio::test]
async fn keys_c_another_servers_key_lands_the_move_and_lists_the_keys_as_left() {
    let other = server().await;
    move_key(&other).await;
    let other_file = std::fs::read(other.key_file()).unwrap();
    let (_s, end) = sealed_move_with_server_key(|s| std::fs::write(s.key_file(), &other_file).unwrap()).await;
    assert_eq!(end["keys"]["refused"]["code"], "keys_other_key", "{end}");
}

#[tokio::test]
async fn keys_d_a_missing_private_key_lands_the_move_and_lists_the_keys_as_left() {
    let (s, end) = sealed_move_with_server_key(|s| std::fs::remove_file(s.key_file()).unwrap()).await;
    assert_eq!(end["keys"]["refused"]["code"], "keys_no_key", "{end}");
    assert!(!s.key_file().exists(), "an import never makes a new key: a box sealed to the old one can't open with it");
}

#[tokio::test]
async fn keys_e_a_sealed_part_that_isnt_one_lands_the_move_and_lists_the_keys_as_left() {
    let (m, s) = (mac().await, server().await);
    let seeded = seed(&m).await;
    let req = Request::builder()
        .method("GET")
        .uri(format!("/api/spaces/{}/move/archive", seeded.space.as_str()))
        .header("authorization", format!("Bearer {}", m.state.api_token.reveal()))
        .body(Body::empty())
        .unwrap();
    let resp = m.app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let plain = entries(&to_bytes(resp.into_body(), usize::MAX).await.unwrap());
    let key = move_key(&s).await;
    let rnd = |n: usize| B64.encode((0..n).map(|i| (i * 37 + 11) as u8).collect::<Vec<u8>>());
    let good_shape = json!({
        "format": "kwant.sealed/1", "alg": key["alg"], "key_id": key["key_id"], "count": 4,
        "epk": rnd(32), "nonce": rnd(12), "ciphertext": rnd(96),
    });
    let cases: Vec<(&str, Vec<u8>, &str)> = vec![
        ("not json", b"{ this isn't".to_vec(), "keys_unreadable"),
        ("random bytes in a box's shape", serde_json::to_vec(&good_shape).unwrap(), "keys_tampered"),
        ("another key id", serde_json::to_vec(&{ let mut v = good_shape.clone(); v["key_id"] = json!("mk_0000000000000000"); v }).unwrap(), "keys_other_key"),
        ("another method", serde_json::to_vec(&{ let mut v = good_shape.clone(); v["alg"] = json!("rot13"); v }).unwrap(), "keys_unreadable"),
        ("a short nonce", serde_json::to_vec(&{ let mut v = good_shape.clone(); v["nonce"] = json!(rnd(4)); v }).unwrap(), "keys_tampered"),
    ];
    for (i, (what, part, code)) in cases.into_iter().enumerate() {
        let mut list = plain.clone();
        let at = list.iter().position(|(n, _)| n.starts_with("files/")).unwrap_or(list.len());
        list.insert(at, ("sealed_keys.json".into(), part));
        let (st, body) = import(&s, rezip(&list), &format!("Studio {i}")).await;
        assert_eq!(st, StatusCode::CREATED, "{what}: {body}");
        assert_eq!(body["keys"]["opened"], 0, "{what}: {body}");
        assert_eq!(body["keys"]["left"], all_keys(), "{what}: {body}");
        assert_eq!(body["keys"]["refused"]["code"], code, "{what}: {body}");
        assert!(body["keys"]["refused"]["error"].as_str().is_some_and(|e| !e.is_empty()), "{what}: {body}");
        let (accounts, conns) = landed(&s, body["space_id"].as_str().unwrap()).await;
        assert!(accounts.is_empty() && conns.is_empty(), "{what}: no half-written keys");
    }
}

#[tokio::test]
async fn keys_f_the_plain_move_is_byte_for_byte_what_it_was() {
    for ask in [json!({}), json!({ "keys": "enter_again" })] {
        let (m, s) = (mac().await, server().await);
        let seeded = seed(&m).await;
        let srv = add_server(&m, &s).await;
        start(&m, &seeded.space, &srv, ask.clone()).await;
        let end = wait_end(&m, &seeded.space).await;
        assert_eq!(end["state"], "done", "{ask}: {end}");
        assert_eq!(end["keys"], json!({ "sent": 0, "opened": 0, "left": all_keys() }), "{ask}: {end}");

        let archive = s.proxy.uploaded_archive();
        let list = entries(&archive);
        assert!(list.iter().all(|(n, _)| n != "sealed_keys.json"), "{ask}: no sealed part");
        assert_eq!(archive, rezip(&list), "{ask}: the archive is P1a's writer's, byte for byte");
        assert_no_secret("the plain archive", &archive);
        for (name, bytes) in &list {
            assert_no_secret(name, bytes);
        }
        let header: Value = serde_json::from_slice(&list[0].1).unwrap();
        assert_eq!(header["left_behind"]["keys"], all_keys());
        assert_eq!(header["counts"]["bots"], 2);
        let (accounts, conns) = landed(&s, end["server_space_id"].as_str().unwrap()).await;
        assert!(accounts.is_empty() && conns.is_empty(), "{ask}: a plain move carries no account or connection");
        assert!(!s.key_file().exists(), "{ask}: a plain move never asks for the move key");
    }
}

#[tokio::test]
async fn keys_g_send_encrypted_to_a_server_without_a_move_key_fails_before_the_hold() {
    let (m, s) = (mac().await, server().await);
    let seeded = seed(&m).await;
    let srv = add_server(&m, &s).await;
    // A server that can't hand out a move key (an older kwant answers 404; this one has a key
    // file it can't read, and never replaces it on its own)
    std::fs::write(s.key_file(), "{\"alg\": \"rot13\"}").unwrap();
    let resp = reqwest::Client::new().get(format!("{}/api/spaces/move/key", s.direct)).bearer_auth(SERVER_TOKEN).send().await.unwrap();
    assert!(resp.status().is_server_error(), "{}", resp.status());
    assert_eq!(std::fs::read_to_string(s.key_file()).unwrap(), "{\"alg\": \"rot13\"}");
    start(&m, &seeded.space, &srv, json!({ "keys": "send_encrypted" })).await;
    let end = wait_end(&m, &seeded.space).await;
    assert_eq!(end["state"], "failed", "{end}");
    assert_eq!(end["error"]["code"], "no_move_key", "{end}");
    assert_eq!(end["error"]["at"], "waiting", "nothing was paused: {end}");
    let v = call(&m, "GET", &format!("/api/spaces/{}", seeded.space.as_str()), Value::Null).await.1;
    assert!(v["moved"].is_null() && v["moving"].is_null(), "{v}");
    assert!(s.state.db.list_spaces().await.unwrap().iter().all(|sp| sp.name != SPACE), "nothing went to the server");
}

// --- kwant Life's key (onboarding spec §5.1, N1d, slice G1e) --------------------------------

/// A sealed move to a server whose kwant Life holds `life_key`; how the job ended.
async fn sealed_move_with_life_key(life_key: &str) -> (Server, Value) {
    use kwnt::sandbox::credentials::CredentialStore;
    let (m, s) = (mac().await, server().await);
    let store: &dyn CredentialStore = s.state.credentials.as_ref();
    store
        .save(kwnt::life::VAULT_OWNER, kwnt::life::composio::KEY_ORIGIN, kwnt::life::composio::KEY_NAME, life_key)
        .await
        .unwrap();
    let seeded = seed(&m).await;
    let srv = add_server(&m, &s).await;
    start(&m, &seeded.space, &srv, json!({ "keys": "send_encrypted" })).await;
    let end = wait_end(&m, &seeded.space).await;
    assert_no_secret("the job's status", end.to_string().as_bytes());
    (s, end)
}

/// No half copy of the space on the server: no space by its name, no connection rows, no
/// staging folder.
async fn nothing_landed(s: &Server) {
    let spaces = s.state.db.list_spaces().await.unwrap();
    assert!(spaces.iter().all(|sp| !sp.name.starts_with(SPACE)), "{:?}", spaces.iter().map(|s| &s.name).collect::<Vec<_>>());
    for sp in &spaces {
        assert!(s.state.db.list_mcp_servers(&SpaceId::new(&sp.id)).await.unwrap().is_empty(), "a connection was written");
    }
    let dir = s.tmp.path().join("spaces");
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            assert!(!e.file_name().to_string_lossy().ends_with(".moving"), "a staging folder was left: {:?}", e.file_name());
        }
    }
}

#[tokio::test]
async fn move_import_refuses_life_key_in_connection() {
    // In a connection's header (Bearer form) and in a stdio connection's setting
    for life_key in [MCP_HEADER.trim_start_matches("Bearer "), MCP_ENV] {
        let (s, end) = sealed_move_with_life_key(life_key).await;
        assert_eq!(end["state"], "failed", "{end}");
        assert!(end.to_string().contains("same_as_life"), "the person sees why: {end}");
        assert!(end.to_string().contains(kwnt::life::key_guard::MOVE_SAME_AS_LIFE), "{end}");
        nothing_landed(&s).await;
    }
    // The negative: a Life key no connection holds lets the move land with its keys
    let (s, end) = sealed_move_with_life_key("ak_LifeKeyNotInThisSpace0042").await;
    assert_eq!(end["state"], "done", "{end}");
    assert_eq!(end["keys"]["opened"], 4, "{end}");
    let (_, conns) = landed(&s, end["server_space_id"].as_str().unwrap()).await;
    assert_eq!(conns.len(), 2);
}
