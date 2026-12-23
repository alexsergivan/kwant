//! Ollama reads only as much as its context window and silently drops the start of the rest. After
//! a reply kwnt asks it for the window (`/api/ps`) and says once in the chat when it is too small
//! for what the bot sent. Its own test binary: it changes PATH, HOME and the process env.

use axum::{
    body::{to_bytes, Body},
    extract::State,
    http::{Request, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{models::Message, Database},
    drivers::RuntimeEvent,
    router::LayaRouter,
    server::{create_router, AppState},
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tower::ServiceExt;

/// The tests share the process env, so they run one at a time.
static ENV: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

const REPLY: &str = "Good morning to you too";
const MODEL: &str = "qwen-home:latest";

/// What the fake Ollama answers on `/api/ps`.
#[derive(Clone, Copy)]
enum Ps {
    Window(u64),
    NoWindow,
    NotFound,
    Never,
}

#[derive(Clone)]
struct Ollama {
    ps: Arc<Mutex<Ps>>,
    asked: Arc<AtomicUsize>,
}

async fn ps(State(o): State<Ollama>) -> Response {
    o.asked.fetch_add(1, Ordering::SeqCst);
    let answer = *o.ps.lock().unwrap();
    match answer {
        Ps::Window(n) => Json(json!({ "models": [{ "name": MODEL, "model": MODEL, "context_length": n }] })).into_response(),
        Ps::NoWindow => Json(json!({ "models": [{ "name": MODEL, "model": MODEL }] })).into_response(),
        Ps::NotFound => StatusCode::NOT_FOUND.into_response(),
        Ps::Never => std::future::pending().await,
    }
}

async fn chat() -> Json<Value> {
    Json(json!({
        "choices": [{ "message": { "role": "assistant", "content": REPLY } }],
        "usage": { "prompt_tokens": 4000, "completion_tokens": 5, "total_tokens": 4005 }
    }))
}

struct Home {
    app: Router,
    state: AppState,
    ollama: Ollama,
    bot: String,
    _tmp: tempfile::TempDir,
}

/// A fresh kwant whose only engine is a fake Ollama, and a bot pinned to its model.
async fn home(answer: Ps) -> Home {
    let ollama = Ollama { ps: Arc::new(Mutex::new(answer)), asked: Arc::default() };
    let server = Router::new()
        .route("/api/tags", get(|| async { Json(json!({ "models": [{ "name": MODEL }] })) }))
        .route("/api/version", get(|| async { Json(json!({ "version": "0.40.0" })) }))
        .route("/api/ps", get(ps))
        .route("/v1/chat/completions", post(chat))
        .with_state(ollama.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let root = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, server).await.unwrap() });

    let tmp = tempfile::tempdir().unwrap();
    let bin = tmp.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::env::set_var("PATH", format!("{}:/usr/bin:/bin", bin.display()));
    std::env::set_var("HOME", tmp.path());
    for var in ["ANTHROPIC_API_KEY", "OPENAI_API_KEY", "XAI_API_KEY", "MISTRAL_API_KEY", "OLLAMA_MODEL", "CLAUDE_CONFIG_DIR"] {
        std::env::remove_var(var);
    }
    std::env::set_var("OLLAMA_URL", &root);

    let data = tmp.path().join("data");
    let config = Config {
        data_dir: data.clone(),
        laya_url: "http://127.0.0.1:9".into(),
        browser_cdp_url: Some("http://127.0.0.1:9".into()),
        ..Config::default()
    };
    let state = AppState::new(
        config.clone(),
        Database::init(&data).await.unwrap(),
        ToolRunner::new(data.join("workspace")),
        PermissionBroker::new(),
        LayaRouter::new(config.laya_url.clone()),
    );
    let app = create_router(state.clone());
    let (s, _) = call(&app, "POST", "/api/engines/recheck", None).await;
    assert_eq!(s, StatusCode::OK);

    // A new bot, so its id is this test's own: kwnt remembers whom it told for the whole process
    let new = json!({
        "name": "Greeter", "title": "Greets", "persona_prompt": "You say hello.", "avatar_sprite": "mage",
        "driver_type": "api", "preferred_model": format!("ollama/{MODEL}"),
    });
    let (s, v) = call(&app, "POST", "/api/kwants", Some(new)).await;
    assert!(s.is_success(), "{s} {v}");
    let bot = v["id"].as_str().expect("the new bot's id").to_string();
    Home { app, state, ollama, bot, _tmp: tmp }
}

async fn call(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let body = body.map_or_else(Body::empty, |v| Body::from(v.to_string()));
    let req = Request::builder().method(method).uri(uri).header("content-type", "application/json").body(body).unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    let s = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (s, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

impl Home {
    /// Sends a message of about 10,000 tokens and waits for the turn's end; how long it took.
    async fn long_turn(&self) -> Duration {
        let mut rx = self.state.event_sender.subscribe();
        let started = Instant::now();
        let prompt = format!("Good morning {}", "and hello ".repeat(4_500));
        let send = json!({ "kwant_id": self.bot, "prompt": prompt, "sender_id": "user" });
        let (s, v) = call(&self.app, "POST", "/api/chat/send", Some(send)).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        tokio::time::timeout(Duration::from_secs(60), async {
            loop {
                match rx.recv().await {
                    Ok(e) => {
                        if matches!(e.unscoped(), RuntimeEvent::TurnEnded { kwant_id, .. } if *kwant_id == self.bot) {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(e) => panic!("{e}"),
                }
            }
        })
        .await
        .expect("turn did not end");
        started.elapsed()
    }

    async fn messages(&self) -> Vec<Message> {
        self.state.db.list_messages(&self.bot, 50).await.unwrap()
    }

    async fn replies(&self) -> usize {
        self.messages().await.iter().filter(|m| m.sender_role == "kwant" && m.text.contains(REPLY)).count()
    }

    /// The window notices in the chat, once there are `want` or 10 s have passed.
    async fn notices(&self, want: usize) -> Vec<String> {
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            let found: Vec<String> =
                self.messages().await.into_iter().filter(|m| m.sender_role == "system" && m.text.contains("Ollama")).map(|m| m.text).collect();
            if found.len() >= want || Instant::now() > until {
                return found;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// Waits until Ollama was asked `times` times (5 s at most), then `after` more for a notice.
    async fn settle(&self, times: usize, after: Duration) {
        let until = Instant::now() + Duration::from_secs(5);
        while self.ollama.asked.load(Ordering::SeqCst) < times && Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        tokio::time::sleep(after).await;
    }
}

#[tokio::test]
async fn a_window_smaller_than_the_prompt_is_told_under_the_reply() {
    let _env = ENV.lock().await;
    let home = home(Ps::Window(4096)).await;
    home.long_turn().await;
    let notices = home.notices(1).await;
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(notices[0].contains("4,096 tokens") && notices[0].contains("OLLAMA_CONTEXT_LENGTH=64000"), "{notices:?}");
    let last = home.messages().await.pop().unwrap();
    assert_eq!((last.sender_role.as_str(), last.sender_id.as_str()), ("system", "kwnt"), "after the reply: {}", last.text);
    assert_eq!(home.replies().await, 1);
}

#[tokio::test]
async fn the_same_window_is_told_once_and_a_changed_one_again() {
    let _env = ENV.lock().await;
    let home = home(Ps::Window(4096)).await;
    home.long_turn().await;
    assert_eq!(home.notices(1).await.len(), 1);
    home.long_turn().await;
    home.settle(2, Duration::from_millis(500)).await;
    assert_eq!(home.notices(1).await.len(), 1, "told already");
    *home.ollama.ps.lock().unwrap() = Ps::Window(8192);
    home.long_turn().await;
    let notices = home.notices(2).await;
    assert_eq!(notices.len(), 2, "{notices:?}");
    assert!(notices.iter().any(|n| n.contains("8,192 tokens")), "{notices:?}");
    assert_eq!(home.replies().await, 3);
}

#[tokio::test]
async fn a_large_enough_window_says_nothing() {
    says_nothing(Ps::Window(65_536), Duration::from_millis(500)).await;
}

#[tokio::test]
async fn an_ollama_that_does_not_report_its_window_says_nothing() {
    says_nothing(Ps::NoWindow, Duration::from_millis(500)).await;
}

#[tokio::test]
async fn an_ollama_without_the_page_says_nothing() {
    says_nothing(Ps::NotFound, Duration::from_millis(500)).await;
}

#[tokio::test]
async fn an_ollama_that_never_answers_says_nothing_and_holds_nothing_up() {
    // Longer than kwnt waits for the answer
    says_nothing(Ps::Never, Duration::from_secs(3)).await;
}

/// The reply arrives as always and no notice follows.
async fn says_nothing(answer: Ps, after: Duration) {
    let _env = ENV.lock().await;
    let home = home(answer).await;
    let took = home.long_turn().await;
    assert!(took < Duration::from_secs(20), "{took:?}");
    assert_eq!(home.replies().await, 1);
    home.settle(1, after).await;
    let notices = home.notices(0).await;
    assert!(notices.is_empty(), "{notices:?}");
}
