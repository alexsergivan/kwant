//! named-model-on-an-own-key: a bot that names its model runs on that model on a space's own API key too, when the
//! server has no model list for the provider. Whole turns of the real server, and the model of the request that goes
//! out.
//!
//! The driver only calls the providers' own https addresses, so the stand-in is this process's HTTPS proxy and has a
//! certificate for their names that only this process trusts (`SSL_CERT_FILE`, which counts on Linux only). Made-up
//! keys; nothing leaves this computer. Its own test binary: it changes the process env.
#![cfg(target_os = "linux")]

#[path = "support/skip.rs"]
mod skip;

use axum::{
    body::{to_bytes, Body},
    http::{Request, Response},
    Router,
};
use http_body_util::{BodyExt, Full};
use hyper::body::{Bytes, Incoming};
use hyper_util::rt::TokioIo;
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::Database,
    drivers::{
        engines::{EngineId, EngineStatus, Probe, DISABLED_SETTING},
        RuntimeEvent,
    },
    router::LayaRouter,
    server::{create_router, engine_routes, AppState},
    tools::ToolRunner,
};
use serde_json::{json, Value};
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
use tower::ServiceExt;

const HOSTS: [&str; 2] = ["api.anthropic.com", "api.openai.com"];
/// In the bot's persona, so its own turns are told from any other call.
const PERSONA: &str = "Test persona of a made-up baker";
const ANSWER: &str = "hello from the made-up provider";
/// A key with this in it is refused, and one with [`NO_LIST`] gets no model list.
const REFUSED: &str = "refused";
const NO_LIST: &str = "no-list";

/// (id, created), newest first. The older Sonnet and GPT are never a tier's pick, only a name's.
const CLAUDE: [(&str, i64); 4] =
    [("claude-sonnet-5-6", 60), ("claude-opus-5-6", 50), ("claude-haiku-5-5", 40), ("claude-sonnet-5", 20)];
const GPT: [(&str, i64); 4] = [("gpt-6.1-sol", 60), ("gpt-6.1-luna", 50), ("gpt-6.1-astra", 40), ("gpt-6-sol", 30)];

/// The stand-in for both providers. Each test has keys of its own, so tests may run at once.
#[derive(Default)]
struct Providers {
    /// (key, model) of each call of the bot's own turns, oldest first.
    calls: Mutex<Vec<(String, String)>>,
}

impl Providers {
    /// The models that the bot's turns asked for with `key`.
    fn asked(&self, key: &str) -> Vec<String> {
        self.calls.lock().unwrap().iter().filter(|(k, _)| k == key).map(|(_, m)| m.clone()).collect()
    }

    async fn answer(&self, req: Request<Incoming>) -> Result<Response<Full<Bytes>>, Infallible> {
        let (head, body) = req.into_parts();
        let body = body.collect().await.map(|b| b.to_bytes()).unwrap_or_default();
        let header = |name: &str| head.headers.get(name).and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
        let bearer = header("authorization");
        let anthropic = bearer.is_empty();
        let key = if anthropic { header("x-api-key") } else { bearer.trim_start_matches("Bearer ").to_string() };
        let listing = head.uri.path() == "/v1/models";
        if !listing && String::from_utf8_lossy(&body).contains(PERSONA) {
            let body: Value = serde_json::from_slice(&body).unwrap_or_default();
            self.calls.lock().unwrap().push((key.clone(), body["model"].as_str().unwrap_or_default().to_string()));
        }
        let models = if anthropic { CLAUDE } else { GPT };
        let (status, body) = if key.contains(REFUSED) {
            (401, json!({"type": "error", "error": {"type": "authentication_error", "message": "invalid x-api-key"}}))
        } else if listing && key.contains(NO_LIST) {
            (500, json!({"error": {"message": "the list is down"}}))
        } else if listing {
            (200, json!({"data": models.iter().map(|(id, at)| json!({"id": id, "created": at})).collect::<Vec<_>>()}))
        } else if anthropic {
            let reply = json!({"id": "msg_1", "type": "message", "role": "assistant",
                "content": [{"type": "text", "text": ANSWER}], "stop_reason": "end_turn",
                "usage": {"input_tokens": 3, "output_tokens": 4}});
            (200, reply)
        } else {
            let reply = json!({"id": "chat_1", "object": "chat.completion",
                "choices": [{"index": 0, "message": {"role": "assistant", "content": ANSWER}, "finish_reason": "stop"}],
                "usage": {"prompt_tokens": 3, "completion_tokens": 4, "total_tokens": 7}});
            (200, reply)
        };
        let reply = Response::builder().status(status).header("content-type", "application/json");
        Ok(reply.body(Full::new(Bytes::from(body.to_string()))).unwrap())
    }

    /// One connection to the proxy: a tunnel to a provider ends here, any other host is unreachable.
    async fn tunnel(self: Arc<Self>, mut tcp: TcpStream, tls: TlsAcceptor) -> std::io::Result<()> {
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            head.push(tcp.read_u8().await?);
        }
        if !HOSTS.iter().any(|host| head.starts_with(format!("CONNECT {host}:443 ").as_bytes())) {
            return tcp.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n").await;
        }
        tcp.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n").await?;
        let tls = tls.accept(tcp).await?;
        let service = hyper::service::service_fn(|req| self.answer(req));
        let _ = hyper::server::conn::http1::Builder::new().serve_connection(TokioIo::new(tls), service).await;
        Ok(())
    }
}

/// A certificate for the providers' names, made for this run, and its key. `None` without the `openssl` command.
fn certificate(dir: &Path) -> Option<(CertificateDer<'static>, PrivateKeyDer<'static>)> {
    let (cert, key) = (dir.join("cert.pem"), dir.join("key.pem"));
    let names = HOSTS.map(|host| format!("DNS:{host}")).join(",");
    let made = Command::new("openssl")
        .args(["req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes", "-days", "2"])
        .args(["-subj", "/CN=made-up provider", "-addext", &format!("subjectAltName={names}")])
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
fn providers() -> Option<&'static Arc<Providers>> {
    static PROVIDERS: OnceLock<Option<Arc<Providers>>> = OnceLock::new();
    let started = PROVIDERS.get_or_init(|| {
        let dir = tempfile::tempdir().unwrap().keep();
        let (cert, key) = certificate(&dir)?;
        // The stand-in's own crypto is chosen here, as the process has no default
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
        let providers = Arc::new(Providers::default());
        let serving = providers.clone();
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
        Some(providers)
    });
    if started.is_none() {
        skip::skip_or_fail("the openssl command", "install openssl");
    }
    started.as_ref()
}

struct Env {
    app: Router,
    state: AppState,
    providers: &'static Providers,
    _tmp: tempfile::TempDir,
}

/// A computer without a CLI or a key of its own, with only the engines `on` turned on.
async fn setup(on: &[EngineId]) -> Option<Env> {
    let providers = providers()?;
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
    let env = Env { app, state, providers, _tmp: tmp };
    env.ok("POST", "/api/engines/recheck", None).await;
    Some(env)
}

impl Env {
    async fn ok(&self, method: &str, uri: &str, body: Option<Value>) -> Value {
        let req = Request::builder().method(method).uri(uri).header("content-type", "application/json");
        let body = body.map(|v| Body::from(v.to_string())).unwrap_or_else(Body::empty);
        let resp = self.app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
        let s = resp.status();
        let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        assert!(s.is_success(), "{method} {uri}: {s} {}", String::from_utf8_lossy(&bytes));
        serde_json::from_slice(&bytes).unwrap_or_default()
    }

    /// An account of `engine` with its own key, added as a person adds one.
    async fn add(&self, engine: &str, key: &str, priority: i64) {
        let account = json!({"engine": engine, "name": key, "kind": "api_key", "api_key": key, "priority": priority});
        self.ok("POST", "/api/profiles", Some(account)).await;
        for id in [EngineId::AnthropicApi, EngineId::OpenaiApi] {
            assert!(self.state.engines.report(id).models.is_empty(), "the server has no list");
        }
    }

    /// The models that a new bot set to `model` asks for with `key` when it answers "hi".
    async fn asked(&self, model: &str, key: &str) -> Vec<String> {
        let before = self.providers.asked(key).len();
        let bot = json!({"name": format!("Ann {before}"), "title": "Ann the tester", "persona_prompt": PERSONA, "avatar_sprite": "s",
            "driver_type": "cli", "preferred_model": model});
        let ann = self.ok("POST", "/api/kwants", Some(bot)).await["id"].as_str().unwrap().to_string();
        let mut rx = self.state.event_sender.subscribe();
        self.ok("POST", "/api/chat/send", Some(json!({"kwant_id": ann, "prompt": "hi", "sender_id": "user"}))).await;
        tokio::time::timeout(Duration::from_secs(60), async {
            while !matches!(rx.recv().await.unwrap(), RuntimeEvent::TurnEnded { kwant_id, .. } if kwant_id == ann) {}
        })
        .await
        .expect("the turn ends in 60 s");
        let chat = self.state.db.list_messages(&ann, 100).await.unwrap();
        let reply = chat.iter().rev().find(|m| m.sender_role == "kwant").expect("a saved reply");
        assert!(reply.text.contains(ANSWER), "{}", reply.text);
        self.providers.asked(key).split_off(before)
    }
}

#[tokio::test]
async fn a_named_claude_model_goes_out_as_named() {
    let Some(env) = setup(&[EngineId::AnthropicApi]).await else { return };
    let key = "made-up-key-claude-named";
    env.add("claude", key, 1).await;
    assert_eq!(env.asked("claude/claude-sonnet-5", key).await, ["claude-sonnet-5"]);
}

#[tokio::test]
async fn a_named_gpt_model_goes_out_as_named() {
    let Some(env) = setup(&[EngineId::OpenaiApi]).await else { return };
    let key = "made-up-key-gpt-named";
    env.add("codex", key, 1).await;
    assert_eq!(env.asked("codex/gpt-6-sol", key).await, ["gpt-6-sol"]);
}

/// A short name isn't a model the provider knows: the listed one of that name goes out.
#[tokio::test]
async fn a_short_name_gets_the_listed_model() {
    let Some(env) = setup(&[EngineId::AnthropicApi]).await else { return };
    let key = "made-up-key-short-names";
    env.add("claude", key, 1).await;
    // All three, as the effort alone would get one of them right
    let mut asked = Vec::new();
    for name in ["claude/sonnet", "claude/opus", "claude/haiku"] {
        asked.extend(env.asked(name, key).await);
    }
    assert_eq!(asked, ["claude-sonnet-5-6", "claude-opus-5-6", "claude-haiku-5-5"]);
}

/// What `choose_model` gives with the same list: the model of the name's tier.
#[tokio::test]
async fn a_name_the_provider_does_not_list_gets_its_tier() {
    let Some(env) = setup(&[EngineId::AnthropicApi]).await else { return };
    let key = "made-up-key-unlisted-names";
    env.add("claude", key, 1).await;
    let mut asked = Vec::new();
    for name in ["claude/claude-opus-5-1", "claude/claude-haiku-4-5"] {
        asked.extend(env.asked(name, key).await);
    }
    assert_eq!(asked, ["claude-opus-5-6", "claude-haiku-5-5"]);
}

/// Claude's key is refused, so an OpenAI key answers: with the tier of the bot's model, as when the server has the list.
#[tokio::test]
async fn a_turn_that_moves_to_another_engine_keeps_the_tier() {
    let Some(env) = setup(&[EngineId::Claude, EngineId::AnthropicApi, EngineId::OpenaiApi]).await else { return };
    // Claude Code is here but signed out: a bot whose engine isn't installed never moves
    let signed_out = Probe { status: EngineStatus::SignedOut, detail: None, version: None, models: Vec::new() };
    env.state.engines.store(vec![(EngineId::Claude, signed_out)]);
    let key = "made-up-key-gpt-after-a-move";
    env.add("claude", "made-up-key-refused", 1).await;
    env.add("codex", key, 2).await;
    let mut asked = Vec::new();
    for name in ["claude/claude-opus-5-6", "claude/claude-haiku-5-5"] {
        asked.extend(env.asked(name, key).await);
    }
    assert_eq!(asked, ["gpt-6.1-astra", "gpt-6.1-luna"]);
}

/// Guard: without the provider's list it is Claude's default, as before, and "sonnet" never goes out.
#[tokio::test]
async fn a_name_without_a_list_runs_the_default() {
    let Some(env) = setup(&[EngineId::AnthropicApi]).await else { return };
    let key = "made-up-key-no-list";
    env.add("claude", key, 1).await;
    for name in ["claude", "claude/sonnet", "claude/claude-sonnet-5"] {
        assert_eq!(env.asked(name, key).await, ["claude-opus-5-6"], "{name}");
    }
}
