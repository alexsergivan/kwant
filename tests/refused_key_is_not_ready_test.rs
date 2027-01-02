//! refused-key-is-not-ready: an account whose API key the provider refused isn't shown as ready, in the sidebar's
//! engine list or in the space's count of accounts, until an answered turn or a new key. What may run stays as it was:
//! a message, a one-off call and a routine still try the key, as nothing else finds out that it works again.
//! kept-message-loose-ends: a message that met only a refused key is kept, and answered once the key is replaced.
//!
//! The real server and its real driver for API keys, with a stand-in for the provider. The driver only calls
//! `https://api.anthropic.com`, so the stand-in is this process's HTTPS proxy and has a certificate for that name that
//! only this process trusts (`SSL_CERT_FILE`, which counts on Linux only). Made-up keys; nothing leaves this computer.
//! Its own test binary: it changes the process env.
#![cfg(target_os = "linux")]

#[path = "support/skip.rs"]
mod skip;

use axum::{
    body::{to_bytes, Body},
    http::{Request, Response},
    Router,
};
use chrono::{DateTime, Duration as Span, Utc};
use http_body_util::{BodyExt, Full};
use hyper::body::{Bytes, Incoming};
use hyper_util::rt::TokioIo;
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{
        models::{NewLlmProfile, ProfileKey},
        spaces::SpaceId,
        Database,
    },
    drivers::{
        engines::{EngineId, EngineStatus, Probe, DISABLED_SETTING},
        RuntimeEvent,
    },
    profiles::ProfileStatus,
    router::LayaRouter,
    server::{continuity, create_router, engine_routes, scheduler, AppState},
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::convert::Infallible;
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::{
    rustls::{
        self,
        pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer},
    },
    TlsAcceptor,
};
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

const PROVIDER: &str = "api.anthropic.com";
const ANSWER: &str = "hello from the made-up provider";

/// The stand-in for the provider. Each test has keys of its own, so tests may run at once.
#[derive(Default)]
struct Provider {
    refused: Mutex<HashSet<String>>,
    /// The key of each model call, oldest first.
    calls: Mutex<Vec<String>>,
}

impl Provider {
    fn refuses(&self, key: &str) {
        self.refused.lock().unwrap().insert(key.into());
    }

    fn accepts(&self, key: &str) {
        self.refused.lock().unwrap().remove(key);
    }

    /// How many model calls came with `key`.
    fn calls(&self, key: &str) -> usize {
        self.calls.lock().unwrap().iter().filter(|k| *k == key).count()
    }

    async fn answer(&self, req: Request<Incoming>) -> Result<Response<Full<Bytes>>, Infallible> {
        let (head, body) = req.into_parts();
        let _ = body.collect().await;
        let key = head.headers.get("x-api-key").and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
        let turn = head.uri.path() == "/v1/messages";
        if turn {
            self.calls.lock().unwrap().push(key.clone());
        }
        let (status, body) = if self.refused.lock().unwrap().contains(&key) {
            (401, json!({"type": "error", "error": {"type": "authentication_error", "message": "invalid x-api-key"}}))
        } else if turn {
            let reply = json!({"id": "msg_1", "type": "message", "role": "assistant", "model": "claude-opus-5-6",
                "content": [{"type": "text", "text": ANSWER}], "stop_reason": "end_turn",
                "usage": {"input_tokens": 3, "output_tokens": 4}});
            (200, reply)
        } else {
            (200, json!({"data": []}))
        };
        let reply = Response::builder().status(status).header("content-type", "application/json");
        Ok(reply.body(Full::new(Bytes::from(body.to_string()))).unwrap())
    }

    /// One connection to the proxy: a tunnel to the provider ends here, any other host is unreachable.
    async fn tunnel(self: Arc<Self>, mut tcp: TcpStream, tls: TlsAcceptor) -> std::io::Result<()> {
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            head.push(tcp.read_u8().await?);
        }
        if !head.starts_with(format!("CONNECT {PROVIDER}:443 ").as_bytes()) {
            return tcp.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n").await;
        }
        tcp.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n").await?;
        let tls = tls.accept(tcp).await?;
        let service = hyper::service::service_fn(|req| self.answer(req));
        let _ = hyper::server::conn::http1::Builder::new().serve_connection(TokioIo::new(tls), service).await;
        Ok(())
    }
}

/// A certificate for the provider's name, made for this run, and its key.
fn certificate(dir: &Path) -> Option<(CertificateDer<'static>, PrivateKeyDer<'static>)> {
    let (cert, key) = (dir.join("cert.pem"), dir.join("key.pem"));
    let made = Command::new("openssl")
        .args(["req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes", "-days", "2"])
        .args(["-subj", "/CN=made-up provider", "-addext", &format!("subjectAltName=DNS:{PROVIDER}")])
        .arg("-keyout")
        .arg(&key)
        .arg("-out")
        .arg(&cert)
        .output();
    match made {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        made => {
            let made = made.unwrap();
            assert!(made.status.success(), "openssl: {}", String::from_utf8_lossy(&made.stderr));
        }
    }
    std::env::set_var("SSL_CERT_FILE", &cert);
    Some((CertificateDer::from_pem_file(&cert).unwrap(), PrivateKeyDer::from_pem_file(&key).unwrap()))
}

/// The stand-in, started once on a thread of its own as it outlives each test, with this process's env pointed at it.
/// `None` without the `openssl` command.
fn provider() -> Option<&'static Arc<Provider>> {
    static PROVIDER: OnceLock<Option<Arc<Provider>>> = OnceLock::new();
    let started = PROVIDER.get_or_init(|| {
        let dir = tempfile::tempdir().unwrap().keep();
        let (cert, key) = certificate(&dir)?;
        // The provider's own crypto is chosen here, as the process has no default
        #[allow(deprecated)]
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![cert], key)
            .unwrap();
        let tls = TlsAcceptor::from(Arc::new(config));
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let proxy = format!("http://{}", listener.local_addr().unwrap());
        let provider = Arc::new(Provider::default());
        let serving = provider.clone();
        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            rt.block_on(async move {
                let listener = TcpListener::from_std(listener).unwrap();
                loop {
                    let (tcp, _) = listener.accept().await.unwrap();
                    tokio::spawn(serving.clone().tunnel(tcp, tls.clone()));
                }
            });
        });
        for var in ["HTTPS_PROXY", "https_proxy"] {
            std::env::set_var(var, &proxy);
        }
        // No claude or codex of this computer, and no key of its own
        std::env::set_var("PATH", "/usr/bin:/bin");
        std::env::set_var("HOME", &dir);
        std::env::set_var("OLLAMA_URL", "http://127.0.0.1:9");
        for var in [
            "ALL_PROXY", "all_proxy", "NO_PROXY", "no_proxy", "ANTHROPIC_API_KEY", "OPENAI_API_KEY", "XAI_API_KEY", "MISTRAL_API_KEY",
            "OLLAMA_MODEL", "CLAUDE_CONFIG_DIR", "CLAUDE_CODE_OAUTH_TOKEN", "KWNT_TEST_KEY_CHECK_BASE",
        ] {
            std::env::remove_var(var);
        }
        Some(provider)
    });
    if started.is_none() {
        skip::skip_or_fail("the openssl command", "install openssl");
    }
    started.as_ref()
}

struct Env {
    app: Router,
    state: AppState,
    ann: String,
    provider: &'static Provider,
    _tmp: tempfile::TempDir,
}

/// Ann on Claude, on a computer without Claude Code or a key of its own, with only the engines `on` turned on.
async fn setup(on: &[EngineId]) -> Option<Env> {
    let provider = provider()?;
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    let config = Config {
        data_dir: tmp.path().to_path_buf(),
        laya_url: "http://127.0.0.1:9".into(),
        browser_cdp_url: Some("http://127.0.0.1:9".into()),
        ..Config::default()
    };
    let state = AppState::new(
        config.clone(),
        db,
        ToolRunner::new(tmp.path().join("workspace")),
        PermissionBroker::new(),
        LayaRouter::new(config.laya_url.clone()),
    );
    let app = create_router(state.clone());
    let off: Vec<&str> = EngineId::ALL.into_iter().filter(|e| !on.contains(e)).map(EngineId::as_str).collect();
    state.db.set_setting(DISABLED_SETTING, &json!(off).to_string()).await.unwrap();
    engine_routes::load_disabled(&state).await;
    ok(&app, "POST", "/api/engines/recheck", None).await;
    let bot = json!({"name": "Ann", "title": "Ann the tester", "persona_prompt": "Test persona", "avatar_sprite": "s",
        "driver_type": "cli", "preferred_model": "claude"});
    let ann = ok(&app, "POST", "/api/kwants", Some(bot)).await["id"].as_str().unwrap().to_string();
    Some(Env { app, state, ann, provider, _tmp: tmp })
}

async fn call(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (axum::http::StatusCode, Value) {
    let req = Request::builder().method(method).uri(uri).header("content-type", "application/json");
    let body = body.map(|v| Body::from(v.to_string())).unwrap_or_else(Body::empty);
    let resp = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let s = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (s, serde_json::from_slice(&bytes).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into())))
}

async fn ok(app: &Router, method: &str, uri: &str, body: Option<Value>) -> Value {
    let (s, v) = call(app, method, uri, body).await;
    assert!(s.is_success(), "{method} {uri}: {s} {v}");
    v
}

impl Env {
    /// An account with its own Claude key, added as a person adds one.
    async fn add(&self, name: &str, key: &str, priority: i64) -> String {
        let account = json!({"engine": "claude", "name": name, "kind": "api_key", "api_key": key, "priority": priority});
        ok(&self.app, "POST", "/api/profiles", Some(account)).await["id"].as_str().unwrap().to_string()
    }

    /// Ann's reply to "hi".
    async fn turn(&self) -> String {
        let mut rx = self.state.event_sender.subscribe();
        ok(&self.app, "POST", "/api/chat/send", Some(json!({"kwant_id": self.ann, "prompt": "hi", "sender_id": "user"}))).await;
        tokio::time::timeout(Duration::from_secs(60), async {
            while !matches!(rx.recv().await.unwrap(), RuntimeEvent::TurnEnded { kwant_id, .. } if kwant_id == self.ann) {}
        })
        .await
        .expect("the turn ends in 60 s");
        let chat = self.state.db.list_messages(&self.ann, 100).await.unwrap();
        chat.iter().rev().find(|m| m.sender_role == "kwant").expect("a saved reply").text.clone()
    }

    /// The account called `name`, as the app gets it.
    async fn account(&self, name: &str) -> Value {
        let all = ok(&self.app, "GET", "/api/profiles", None).await;
        all.as_array().unwrap().iter().find(|p| p["name"] == name).expect("the account").clone()
    }

    /// The engine that Claude keys run on, as the app gets it.
    async fn engine(&self) -> Value {
        let all = ok(&self.app, "GET", "/api/engines", None).await;
        all["engines"].as_array().unwrap().iter().find(|e| e["id"] == "anthropic_api").expect("the engine").clone()
    }

    /// How many accounts can run, as the space says it.
    async fn count(&self) -> Value {
        ok(&self.app, "GET", "/api/spaces/spc_default", None).await["counts"]["ready_accounts"].clone()
    }

    /// What the person is shown: whether the engine is ready, the account it names, and the space's count.
    async fn shown(&self) -> (Value, Value, Value) {
        let e = self.engine().await;
        (e["ready"].clone(), e["uses"]["label"].clone(), self.count().await)
    }

    /// An account "Work" whose key the provider just refused in a turn, and that turn's calls.
    async fn refused(&self, key: &str) -> usize {
        self.provider.refuses(key);
        self.add("Work", key, 1).await;
        let said = self.turn().await;
        assert!(!said.contains(ANSWER), "{said}");
        assert_eq!(self.account("Work").await["last_error"], "auth");
        let calls = self.provider.calls(key);
        assert!(calls > 0, "the provider was asked");
        calls
    }

    /// What each card of a failed reply in Ann's chat says about its message, oldest first.
    async fn cards(&self) -> Vec<Value> {
        let all = self.state.db.list_messages(&self.ann, 100).await.unwrap();
        let metas = all.iter().filter_map(|m| serde_json::from_str::<Value>(m.meta.as_deref()?).ok());
        metas.filter(|m| m["kind"] == "setup_needed" || m["kind"] == "turn_failed").map(|m| m["parked"].clone()).collect()
    }

    /// One whole scheduler pass that started after this call, and every turn it started in Ann's chat to its end.
    /// Its end must be later than its start: in the same millisecond, that end can be the pass before's.
    async fn pass(&self) {
        let asked = Utc::now();
        let time = |t: Option<String>| t.and_then(|t| DateTime::parse_from_rfc3339(&t).ok());
        let done = || {
            let s = self.state.scheduler_heartbeat.status_at(Utc::now().timestamp_millis());
            matches!((time(s.pass_started_at), time(s.last_tick_at)), (Some(from), Some(to)) if from > asked && to > from)
        };
        tokio::time::timeout(Duration::from_secs(60), async {
            while !done() {
                self.state.scheduler_wake.notify_one();
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            while self.state.turns.has_job(&self.ann) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("a scheduler pass in 60 s");
    }
}

fn ready_on(name: &str, accounts: usize) -> (Value, Value, Value) {
    (json!(true), json!(name), json!(accounts))
}

fn not_ready() -> (Value, Value, Value) {
    (json!(false), Value::Null, json!(0))
}

#[tokio::test]
async fn a_refused_key_is_not_ready_until_a_turn_is_answered() {
    let Some(env) = setup(&[EngineId::AnthropicApi]).await else { return };
    let key = "made-up-key-answered-later";
    env.provider.refuses(key);
    env.add("Work", key, 1).await;
    assert_eq!(env.shown().await, ready_on("Work", 1), "nothing refused it yet");
    let said = env.turn().await;
    assert!(!said.contains(ANSWER), "{said}");
    assert_eq!(env.shown().await, not_ready());

    // The provider takes the same key again: the next message finds out
    env.provider.accepts(key);
    assert_eq!(env.shown().await, not_ready(), "nothing has worked on it yet");
    assert_eq!(env.turn().await, ANSWER);
    assert_eq!(env.shown().await, ready_on("Work", 1));
}

#[tokio::test]
async fn a_new_key_is_ready_again_before_any_turn() {
    let Some(env) = setup(&[EngineId::AnthropicApi]).await else { return };
    env.refused("made-up-key-replaced").await;
    assert_eq!(env.shown().await, not_ready());
    let id = env.account("Work").await["id"].as_str().unwrap().to_string();
    ok(&env.app, "PUT", &format!("/api/profiles/{id}/key"), Some(json!({"api_key": "made-up-key-new"}))).await;
    assert_eq!(env.shown().await, ready_on("Work", 1));
    assert_eq!(env.turn().await, ANSWER);
    assert_eq!(env.shown().await, ready_on("Work", 1));
}

/// The account that answered instead is the one named, and the only one counted.
#[tokio::test]
async fn the_account_that_answered_instead_is_named() {
    let Some(env) = setup(&[EngineId::AnthropicApi]).await else { return };
    let (key, spare) = ("made-up-key-with-a-spare", "made-up-key-spare");
    env.provider.refuses(key);
    env.add("Work", key, 1).await;
    env.add("Spare", spare, 2).await;
    assert_eq!(env.shown().await, ready_on("Work", 2));
    assert!(env.turn().await.contains(ANSWER));
    assert!(env.provider.calls(key) > 0 && env.provider.calls(spare) > 0, "both were asked");
    assert_eq!(env.shown().await, ready_on("Spare", 1));
}

/// What `frontend/tests/signedOutInTheSidebar.test.mjs` gives the sidebar for a refused key is what the server says.
#[tokio::test]
async fn the_sidebars_answer_for_a_refused_key() {
    let Some(env) = setup(&[EngineId::AnthropicApi]).await else { return };
    env.refused("made-up-key-in-the-sidebar").await;
    let (e, a) = (env.engine().await, env.account("Work").await);
    let engine = json!({"name": e["name"], "kind": e["kind"], "enabled": e["enabled"], "status": e["status"],
        "detail": e["detail"], "models": e["models"], "ready": e["ready"], "uses": e["uses"]});
    let expected = json!({"name": "Anthropic API", "kind": "api", "enabled": true, "status": "not_installed",
        "detail": "No API key: add one in Settings", "models": [], "ready": false, "uses": null});
    assert_eq!(engine, expected);
    let account = json!({"engine": a["engine"], "kind": a["kind"], "enabled": a["enabled"], "has_key": a["has_key"],
        "signed_in": a["signed_in"], "account_label": a["account_label"], "last_error": a["last_error"]});
    let expected = json!({"engine": "claude", "kind": "api_key", "enabled": true, "has_key": true, "signed_in": true,
        "account_label": "API key", "last_error": "auth"});
    assert_eq!(account, expected);
}

/// The message is kept, so the notification asks for a new key instead of saying that Ann stopped.
#[tokio::test]
async fn the_notification_of_a_message_kept_for_a_refused_key_asks_for_a_new_key() {
    let Some(env) = setup(&[EngineId::AnthropicApi]).await else { return };
    let mut events = env.state.event_sender.subscribe();
    let notifier = continuity::spawn_notifier(env.state.clone());
    env.refused("made-up-key-notice").await;
    let (title, body) = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            if let RuntimeEvent::Notify { title, body, .. } = events.recv().await.unwrap() {
                return (title, body);
            }
        }
    })
    .await
    .expect("a notification");
    notifier.abort();
    assert_eq!(title, "Ann is waiting for a new key");
    assert_eq!(body, "Open kwant and update the key. Ann answers your message after that.");
    assert_eq!(env.cards().await, ["waiting"]);
}

/// The refused key alone doesn't start the kept message: it would only be refused again, and be lost.
#[tokio::test]
async fn a_message_that_met_a_refused_key_is_answered_once_after_the_new_key() {
    let Some(env) = setup(&[EngineId::AnthropicApi]).await else { return };
    let stop = CancellationToken::new();
    let running = scheduler::spawn(env.state.clone(), stop.clone());
    env.refused("made-up-key-kept").await;
    for _ in 0..2 {
        env.pass().await;
        assert_eq!(env.cards().await, ["waiting"], "it waits for the new key");
    }
    let id = env.account("Work").await["id"].as_str().unwrap().to_string();
    ok(&env.app, "PUT", &format!("/api/profiles/{id}/key"), Some(json!({"api_key": "made-up-key-kept-new"}))).await;
    for _ in 0..2 {
        env.pass().await;
    }
    stop.cancel();
    running.await.unwrap();
    assert_eq!(env.cards().await, ["ran"]);
    let chat = env.state.db.list_messages(&env.ann, 100).await.unwrap();
    assert_eq!(chat.iter().filter(|m| m.sender_role == "kwant" && m.text.contains(ANSWER)).count(), 1);
}

/// Guard: a message still tries a refused key, every time.
#[tokio::test]
async fn a_message_still_tries_a_refused_key() {
    let Some(env) = setup(&[EngineId::AnthropicApi]).await else { return };
    let key = "made-up-key-message";
    let before = env.refused(key).await;
    let said = env.turn().await;
    assert!(!said.contains(ANSWER), "{said}");
    assert!(env.provider.calls(key) > before, "the provider was asked again");
}

/// Guard: so does a one-off call, here a team drafted from the person's words.
#[tokio::test]
async fn a_one_off_call_still_tries_a_refused_key() {
    let Some(env) = setup(&[EngineId::AnthropicApi]).await else { return };
    let key = "made-up-key-one-off";
    let before = env.refused(key).await;
    let need = json!({"need": "I run a small bakery and drown in orders and emails."});
    let (_, said) = call(&env.app, "POST", "/api/teams/suggest", Some(need)).await;
    assert!(env.provider.calls(key) > before, "the provider was asked again: {said}");
}

/// Guard: so does a routine at its time, with the real scheduler; it doesn't wait for another key.
#[tokio::test]
async fn a_routine_still_tries_a_refused_key() {
    let Some(env) = setup(&[EngineId::AnthropicApi]).await else { return };
    let key = "made-up-key-routine";
    let before = env.refused(key).await;
    // Every day, twelve hours from now, so no real slot comes up during the test
    let time = (Utc::now() + Span::hours(12)).format("%H:%M").to_string();
    let routine = json!({"kwant_id": env.ann, "name": "Report", "instructions": "Write the report.",
        "schedule": {"type": "daily", "time": time, "tz": "UTC"}});
    let id = ok(&env.app, "POST", "/api/routines", Some(routine)).await["id"].as_str().unwrap().to_string();
    env.state.db.set_routine_schedule_state(&id, Some(Utc::now() - Span::seconds(5)), true, None).await.unwrap();
    let stop = CancellationToken::new();
    let running = scheduler::spawn(env.state.clone(), stop.clone());
    let ended = tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            env.state.scheduler_wake.notify_one();
            let runs = env.state.db.list_routine_runs(&id, 10).await.unwrap();
            // The oldest: a failed run may be tried once more
            if let Some(run) = runs.last().filter(|r| r.status != "running") {
                return run.status.clone();
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the run ends in 60 s");
    stop.cancel();
    running.await.unwrap();
    assert_ne!(ended, "skipped", "it ran");
    assert!(env.provider.calls(key) > before, "the provider was asked again");
}

/// Guard: This machine and a Custom API account are judged by their own checks, as before, whatever their last turn said.
#[tokio::test]
async fn this_machine_and_a_custom_api_account_count_as_before() {
    let Some(env) = setup(&[EngineId::Claude, EngineId::CustomApi]).await else { return };
    let signed_in = Probe { status: EngineStatus::Ready, detail: None, version: None, models: Vec::new() };
    env.state.engines.store(vec![(EngineId::Claude, signed_in)]);
    env.state.db.record_profile_failure("prf_system_claude", "auth", None).await.unwrap();
    assert_eq!(env.count().await, 1);
    let custom = NewLlmProfile {
        engine: "custom".into(),
        name: "My gateway".into(),
        kind: "custom_api".into(),
        home_dir: None,
        priority: 5,
        enabled: true,
        is_default: false,
    };
    let id = env.state.db.create_profile(&SpaceId::default_space(), &custom).await.unwrap().id;
    env.state.db.set_profile_key(&id, &ProfileKey("made-up-key-custom".into())).await.unwrap();
    env.state.profiles.set_status(&id, ProfileStatus { signed_in: Some(true), ..Default::default() });
    env.state.db.record_profile_failure(&id, "auth", None).await.unwrap();
    assert_eq!(env.count().await, 2);
}
