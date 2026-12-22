//! kwant Cloud AI4a: the hosted "kwant AI" engine. A hosted kwant (`KWNT_HOSTED=1`) gets one Custom
//! API account "kwant AI" on the gateway at `KWNT_AI_URL`, with the key from `KWNT_AI_KEY` moved
//! into the vault, and every bot runs on it with no setup: bots made later, in spaces made later,
//! and after a restart that no longer has the key in its environment. The engine asks the
//! gateway for `kwant-ai/hard` on a code change and `kwant-ai/everyday` otherwise, keeps the cost
//! the gateway reports, and shows the gateway's own sentence when it pauses, refuses a prompt
//! that is too long, or is unavailable. A kwant you run yourself changes nothing.
//!
//! hosted-ai-account-always-usable: a kwant brought to Cloud may already have an account called
//! "kwant AI" that is off, the Custom API engine off, or a bot kept on another account. The person
//! can't change any of those there, so seeding switches "kwant AI" back on and every turn runs on it.
//!
//! The gateway is a stub server inside the test: no real provider, no keys, no spend.

use axum::{
    body::{to_bytes, Body},
    extract::State,
    http::{HeaderMap, Request, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{
        custom_api::ProfileEndpoint,
        models::{LlmProfile, NewLlmProfile},
        spaces::SpaceId,
        Database,
    },
    drivers::{
        engines::{EngineId, DISABLED_SETTING},
        RuntimeEvent,
    },
    quizmaster::judge::JudgeModel,
    router::LayaRouter,
    server::{create_router, engine_routes, hosted_ai, quizmaster_tools::DriverJudgeModel, AppState},
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tempfile::TempDir;
use tower::ServiceExt;

const KEY: &str = "kai_test_HOSTEDAI0123456789abcdef";
const ACCOUNT: &str = "kwant AI";
const EVERYDAY: &str = "kwant-ai/everyday";
const HARD: &str = "kwant-ai/hard";
const COST: f64 = 0.0042;
const PAUSED: &str = "kwant's AI has reached this month's limit and pauses until January 1. Your kwant, files and automations stay; AI answers resume on January 1.";
const TOO_LONG: &str = "This conversation got too long for one answer. Start a new thread, or ask me to summarise it first.";
const UNAVAILABLE: &str = "kwant's AI provider is having trouble; kwant will try again";

/// What the stub gateway answers.
#[derive(Clone, Copy, PartialEq)]
enum Answer {
    Reply,
    Paused,
    TooLong,
    Unavailable,
}

#[derive(Clone)]
struct Gateway {
    seen: Arc<Mutex<Vec<(HeaderMap, Value)>>>,
    answer: Arc<Mutex<Answer>>,
}

impl Gateway {
    fn answer(&self, a: Answer) {
        *self.answer.lock().unwrap() = a;
    }
    fn calls(&self) -> Vec<(HeaderMap, Value)> {
        self.seen.lock().unwrap().clone()
    }
    fn forget(&self) {
        self.seen.lock().unwrap().clear();
    }
}

fn refusal(status: StatusCode, code: &str, message: &str) -> Response {
    let mut resp = (status, Json(json!({"type": "error", "error": {"type": code, "message": message}}))).into_response();
    if status == StatusCode::SERVICE_UNAVAILABLE {
        // kwant retries a 503 as transient; 0 keeps the test fast
        resp.headers_mut().insert("retry-after", "0".parse().unwrap());
    }
    resp
}

/// A reply naming the model it was asked for: streamed with the cost in its last
/// `message_delta`, or one JSON body with the cost in `x-kwant-ai-cost-usd` (§7.2).
fn reply(body: &Value) -> Response {
    let model = body["model"].as_str().unwrap_or("?").to_string();
    let text = format!("Hello from {model}");
    if body["stream"] == true {
        let events = [
            format!("event: message_start\ndata: {}", json!({"type": "message_start", "message": {"usage": {"input_tokens": 5}}})),
            format!(
                "event: content_block_delta\ndata: {}",
                json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": text}})
            ),
            format!(
                "event: message_delta\ndata: {}",
                json!({"type": "message_delta", "usage": {"output_tokens": 6, "kwant_cost_usd": COST}})
            ),
            format!("event: message_stop\ndata: {}", json!({"type": "message_stop"})),
        ];
        let sse: String = events.into_iter().map(|e| format!("{e}\n\n")).collect();
        return ([("content-type", "text/event-stream")], sse).into_response();
    }
    let mut resp = Json(json!({
        "type": "message", "role": "assistant", "model": model,
        "content": [{"type": "text", "text": text}],
        "stop_reason": "end_turn",
        "usage": {"input_tokens": 5, "output_tokens": 6},
    }))
    .into_response();
    resp.headers_mut().insert("x-kwant-ai-cost-usd", COST.to_string().parse().unwrap());
    resp
}

/// The stub gateway; its base URL (what `KWNT_AI_URL` holds) and its handle.
async fn gateway() -> (String, Gateway) {
    let gw = Gateway { seen: Arc::default(), answer: Arc::new(Mutex::new(Answer::Reply)) };
    let app = Router::new()
        .route("/v1/models", get(|| async { Json(json!({"data": [{"id": EVERYDAY}, {"id": HARD}]})) }))
        .route(
            "/v1/messages",
            post(|State(gw): State<Gateway>, headers: HeaderMap, Json(body): Json<Value>| async move {
                gw.seen.lock().unwrap().push((headers, body.clone()));
                let answer = *gw.answer.lock().unwrap();
                match answer {
                    Answer::Reply => reply(&body),
                    Answer::Paused => refusal(StatusCode::PAYMENT_REQUIRED, "kwant_ai_paused", PAUSED),
                    Answer::TooLong => refusal(StatusCode::PAYLOAD_TOO_LARGE, "kwant_ai_too_long", TOO_LONG),
                    Answer::Unavailable => refusal(StatusCode::SERVICE_UNAVAILABLE, "kwant_ai_unavailable", UNAVAILABLE),
                }
            }),
        )
        .with_state(gw.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (base, gw)
}

/// The environment is the process's: only one test at a time sets and reads it.
static ENV: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// A config as a hosted (or self-run) kwant starts with: `KWNT_AI_URL` and, when given,
/// `KWNT_AI_KEY` in its environment.
async fn config(dir: &Path, hosted: bool, url: &str, key: Option<&str>) -> Config {
    let file = dir.join("config.toml");
    std::fs::write(&file, if hosted { "hosted = true\n" } else { "" }).unwrap();
    let mut cfg = Config {
        data_dir: dir.join("data"),
        // Laya is unreachable: routing falls back to the bot's own setting
        laya_url: "http://127.0.0.1:9".into(),
        browser_cdp_url: Some("http://127.0.0.1:9".into()),
        ..Config::from_file(&file).unwrap()
    };
    let _held = ENV.lock().await;
    std::env::set_var("KWNT_AI_URL", url);
    match key {
        Some(k) => std::env::set_var("KWNT_AI_KEY", k),
        None => std::env::remove_var("KWNT_AI_KEY"),
    }
    cfg.take_cloud_env();
    std::env::remove_var("KWNT_AI_URL");
    std::env::remove_var("KWNT_AI_KEY");
    cfg
}

async fn call(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .body(body.map(|v| Body::from(v.to_string())).unwrap_or_else(Body::empty))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into())))
}

struct Kwant {
    app: Router,
    state: AppState,
}

/// A kwant started on `config` (a second start is a second call on the same data folder).
async fn start(config: Config) -> Kwant {
    let data = config.data_dir.clone();
    let db = Database::init(&data).await.unwrap();
    let state = AppState::new(
        config.clone(),
        db,
        ToolRunner::new(data.join("workspace")),
        PermissionBroker::new(),
        LayaRouter::new(config.laya_url.clone()),
    );
    Kwant { app: create_router(state.clone()), state }
}

impl Kwant {
    async fn space(&self, name: &str) -> String {
        let (s, v) = call(&self.app, "POST", "/api/spaces", Some(json!({"name": name, "icon": "🧪", "this_machine_enabled": false}))).await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
        v["id"].as_str().unwrap().to_string()
    }

    async fn bot(&self, space: &str, name: &str, model: &str) -> String {
        let (s, v) = call(
            &self.app,
            "POST",
            &format!("/api/kwants?space={space}"),
            Some(json!({
                "name": name, "title": "Tester", "persona_prompt": "Test persona",
                "avatar_sprite": "s", "driver_type": "api", "preferred_model": model,
            })),
        )
        .await;
        assert!(s.is_success(), "{s} {v}");
        v["id"].as_str().unwrap().to_string()
    }

    /// Sends `prompt` to the bot and waits for the turn to end.
    async fn turn(&self, kwant_id: &str, prompt: &str) {
        let mut rx = self.state.event_sender.subscribe();
        let (s, v) = call(&self.app, "POST", "/api/chat/send", Some(json!({"kwant_id": kwant_id, "prompt": prompt, "sender_id": "user"}))).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        tokio::time::timeout(Duration::from_secs(90), async {
            while let Ok(e) = rx.recv().await {
                if matches!(e.unscoped(), RuntimeEvent::TurnEnded { kwant_id: k, .. } if k == kwant_id) {
                    break;
                }
            }
        })
        .await
        .expect("the turn did not end");
    }

    /// The bot's newest saved reply and the account it ran on.
    async fn reply(&self, kwant_id: &str) -> (String, Value) {
        let saved = self.state.db.list_messages(kwant_id, 20).await.unwrap();
        let m = saved.iter().rev().find(|m| m.sender_role == "kwant").expect("a saved reply");
        let meta: Value = m.meta.as_deref().map(|s| serde_json::from_str(s).unwrap()).unwrap_or(Value::Null);
        (m.text.clone(), meta["ran_on"]["account"].clone())
    }

    /// Every "kwant AI" account of the space, by id.
    async fn kwant_ai(&self, space: &str) -> Vec<String> {
        let profiles = self.state.db.list_profiles(&SpaceId::new(space)).await.unwrap();
        profiles.into_iter().filter(|p| p.kind == "custom_api" && p.name == ACCOUNT).map(|p| p.id).collect()
    }
}

const DEFAULT: &str = kwnt::db::spaces::DEFAULT_SPACE_ID;

fn key_of(headers: &HeaderMap) -> String {
    let bearer = headers.get("authorization").and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")).map(str::to_string);
    headers.get("x-api-key").and_then(|v| v.to_str().ok()).map(str::to_string).or(bearer).unwrap_or_default()
}

#[tokio::test]
async fn reading_the_ai_key_takes_it_out_of_the_environment() {
    let _held = ENV.lock().await;
    std::env::set_var("KWNT_AI_URL", "https://ai.example.net/v1");
    std::env::set_var("KWNT_AI_KEY", KEY);
    let mut cfg = Config::default();
    cfg.take_cloud_env();
    let left = std::env::var_os("KWNT_AI_KEY");
    std::env::remove_var("KWNT_AI_URL");
    std::env::remove_var("KWNT_AI_KEY");
    assert!(left.is_none(), "the key is still readable from the environment");
    assert!(!format!("{cfg:?}").contains(KEY), "the key is printed with the config");
    assert!(!toml::to_string(&cfg).unwrap().contains(KEY), "the key would be saved in config.toml");
}

/// A fresh hosted kwant runs every bot on "kwant AI" with no setup, the key goes to the vault, a
/// second start without the key in its environment keeps exactly one account, and a bot made
/// later, in a space made later, runs on it too.
#[tokio::test]
async fn every_bot_of_a_hosted_kwant_runs_on_kwant_ai() {
    let tmp = TempDir::new().unwrap();
    let (url, gw) = gateway().await;
    let kwant = start(config(tmp.path(), true, &url, Some(KEY)).await).await;

    let quill = kwant.bot(DEFAULT, "Quill", "auto").await;
    kwant.turn(&quill, "hi").await;
    let (text, account) = kwant.reply(&quill).await;
    assert_eq!(text, format!("Hello from {EVERYDAY}"));
    assert_eq!(account, ACCOUNT);
    let calls = gw.calls();
    assert!(!calls.is_empty(), "nothing reached the gateway");
    for (headers, body) in &calls {
        assert_eq!(key_of(headers), KEY);
        assert_eq!(body["model"], EVERYDAY, "{body}");
    }

    let ids = kwant.kwant_ai(DEFAULT).await;
    assert_eq!(ids.len(), 1, "{ids:?}");
    let endpoint = kwant.state.db.get_profile_endpoint(&ids[0]).await.unwrap().expect("its server");
    assert_eq!(endpoint.protocol, "anthropic-messages");
    assert_eq!(endpoint.base_url, url);
    assert_eq!(endpoint.model.as_deref(), Some(EVERYDAY));
    let vaulted = kwant.state.db.get_profile_key(&ids[0]).await.unwrap().expect("the key in the vault");
    assert_eq!(vaulted.0, KEY);
    drop(kwant);

    // A second start: the key was dropped from the environment after the first one
    gw.forget();
    let again = start(config(tmp.path(), true, &url, None).await).await;
    let ink = again.bot(DEFAULT, "Ink", "auto").await;
    again.turn(&ink, "hi").await;
    assert_eq!(again.reply(&ink).await, (format!("Hello from {EVERYDAY}"), json!(ACCOUNT)));
    assert_eq!(again.kwant_ai(DEFAULT).await, ids, "a second start keeps the one account");
    let later = again.space("Later").await;
    let nib = again.bot(&later, "Nib", "auto").await;
    again.turn(&nib, "hi").await;
    assert_eq!(again.reply(&nib).await, (format!("Hello from {EVERYDAY}"), json!(ACCOUNT)));
    assert_eq!(again.kwant_ai(&later).await.len(), 1);
    assert!(gw.calls().iter().all(|(h, _)| key_of(h) == KEY), "every call carries the key from the vault");
}

/// `model_usage.cost_usd` is what the gateway said the call cost (the catalog has no price for
/// `kwant-ai/*`).
#[tokio::test]
async fn each_call_keeps_the_cost_the_gateway_reports() {
    let tmp = TempDir::new().unwrap();
    let (url, _gw) = gateway().await;
    let kwant = start(config(tmp.path(), true, &url, Some(KEY)).await).await;
    let quill = kwant.bot(DEFAULT, "Quill", "auto").await;
    kwant.turn(&quill, "hi").await;
    let rows = kwant.state.db.recent_usage(&quill, 10).await.unwrap();
    assert!(!rows.is_empty(), "no call was recorded");
    for row in rows {
        assert_eq!(row.cost_usd, Some(COST), "{} call", row.purpose);
    }
}

/// When the gateway pauses, refuses a prompt that is too long, or stays unavailable, the chat
/// shows its own sentence, never "API returned 402: …".
#[tokio::test]
async fn the_gateways_refusals_reach_the_chat_as_its_own_sentence() {
    let tmp = TempDir::new().unwrap();
    let (url, gw) = gateway().await;
    let kwant = start(config(tmp.path(), true, &url, Some(KEY)).await).await;
    let quill = kwant.bot(DEFAULT, "Quill", "auto").await;
    for (answer, sentence) in [(Answer::Paused, PAUSED), (Answer::TooLong, TOO_LONG), (Answer::Unavailable, UNAVAILABLE)] {
        gw.answer(answer);
        gw.forget();
        kwant.turn(&quill, "hi").await;
        let (text, _) = kwant.reply(&quill).await;
        assert_eq!(text.trim(), sentence);
        let tries = gw.calls().len();
        if answer == Answer::Unavailable {
            assert_eq!(tries, 3, "a 503 is tried again twice before the sentence");
        } else {
            assert!(tries >= 1, "nothing reached the gateway");
        }
    }
    // A pause isn't remembered as an account to skip: the next turn asks the gateway again
    gw.answer(Answer::Reply);
    gw.forget();
    kwant.turn(&quill, "hi").await;
    assert_eq!(kwant.reply(&quill).await.0, format!("Hello from {EVERYDAY}"));
}

/// A code change asks for `kwant-ai/hard`; an ordinary chat turn for `kwant-ai/everyday`.
#[tokio::test]
async fn a_code_change_asks_for_the_hard_model() {
    let tmp = TempDir::new().unwrap();
    let (url, gw) = gateway().await;
    let kwant = start(config(tmp.path(), true, &url, Some(KEY)).await).await;
    // The bot works in a git repository: a change there is a code change
    std::fs::create_dir_all(tmp.path().join(".git")).unwrap();
    let quill = kwant.bot(DEFAULT, "Quill", "auto").await;
    kwant.turn(&quill, "hi").await;
    let first = gw.calls().first().cloned().expect("a call");
    assert_eq!(first.1["model"], EVERYDAY, "{}", first.1);

    // Last: a change may be followed by its delivery check's own turn
    gw.forget();
    kwant.turn(&quill, "Fix the typo in README.md and commit it").await;
    let first = gw.calls().first().cloned().expect("a call");
    assert_eq!(first.1["model"], HARD, "{}", first.1);
}

/// A kwant run by its owner: no "kwant AI" account appears, even with the variables set, and a
/// Custom API account of its own sends its own model and keeps no gateway cost.
#[tokio::test]
async fn a_self_run_kwant_is_unchanged() {
    let tmp = TempDir::new().unwrap();
    let (url, gw) = gateway().await;
    let kwant = start(config(tmp.path(), false, &url, Some(KEY)).await).await;
    let (s, acct) = call(
        &kwant.app,
        "POST",
        "/api/profiles",
        Some(json!({
            "engine": "custom", "kind": "custom_api", "name": "My gateway",
            "protocol": "anthropic-messages", "base_url": url,
            "api_key": KEY, "model": "claude-haiku-5-5",
        })),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{acct}");
    let quill = kwant.bot(DEFAULT, "Quill", "custom").await;
    kwant.turn(&quill, "hi").await;
    assert_eq!(kwant.reply(&quill).await, ("Hello from claude-haiku-5-5".to_string(), json!("My gateway")));
    assert!(kwant.kwant_ai(DEFAULT).await.is_empty(), "a self-run kwant got the hosted account");
    assert!(gw.calls().iter().all(|(_, b)| b["model"] == "claude-haiku-5-5"));
    for row in kwant.state.db.recent_usage(&quill, 10).await.unwrap() {
        assert_eq!(row.cost_usd, None, "a self-run kwant took the gateway's cost");
    }
}

/// The model a brought account names, so a turn on it is told from one on "kwant AI".
const OWN_MODEL: &str = "own-model";

impl Kwant {
    /// A Custom API account of the default space, as a kwant brought to Cloud already has it.
    async fn brought(&self, name: &str, url: &str, priority: i64, enabled: bool, is_default: bool) -> String {
        let new = NewLlmProfile {
            engine: "custom".into(),
            name: name.into(),
            kind: "custom_api".into(),
            home_dir: None,
            priority,
            enabled,
            is_default,
        };
        let id = self.state.db.create_profile(&SpaceId::new(DEFAULT), &new).await.unwrap().id;
        let endpoint = ProfileEndpoint {
            profile_id: id.clone(),
            protocol: "anthropic-messages".into(),
            base_url: url.into(),
            model: Some(OWN_MODEL.into()),
        };
        self.state.db.set_profile_endpoint(&endpoint).await.unwrap();
        id
    }

    async fn account(&self, id: &str) -> LlmProfile {
        self.state.db.get_profile(id).await.unwrap().expect("the account")
    }

    /// The Custom API engine is off in Settings, as the brought kwant left it.
    async fn custom_api_off(&self) {
        self.state.db.set_setting(DISABLED_SETTING, r#"["custom_api"]"#).await.unwrap();
        engine_routes::load_disabled(&self.state).await;
        assert!(!self.state.engines.is_enabled(EngineId::CustomApi));
    }

    /// Whether the Custom API engine is on, as the next engine check reads it from Settings.
    async fn custom_api_on(&self) -> bool {
        engine_routes::load_disabled(&self.state).await;
        self.state.engines.is_enabled(EngineId::CustomApi)
    }
}

/// A brought kwant whose "kwant AI" is off, behind another account: seeding makes it on, default
/// and first, keeps it one account, and a bot's turn runs on it.
#[tokio::test]
async fn a_switched_off_kwant_ai_is_switched_on_again() {
    let tmp = TempDir::new().unwrap();
    let (url, _gw) = gateway().await;
    let kwant = start(config(tmp.path(), true, &url, Some(KEY)).await).await;
    let other = kwant.brought("My gateway", &url, 10, true, true).await;
    let ours = kwant.brought(ACCOUNT, &url, 50, false, false).await;

    hosted_ai::seed(&kwant.state).await;
    let p = kwant.account(&ours).await;
    assert_eq!((p.enabled, p.is_default, p.priority), (true, true, 0));
    assert!(!kwant.account(&other).await.is_default, "one default per engine");
    assert_eq!(kwant.kwant_ai(DEFAULT).await, [ours]);

    let quill = kwant.bot(DEFAULT, "Quill", "auto").await;
    kwant.turn(&quill, "hi").await;
    assert_eq!(kwant.reply(&quill).await, (format!("Hello from {EVERYDAY}"), json!(ACCOUNT)));
}

/// A brought kwant with the Custom API engine off: seeding switches it on and saves that, other
/// engines stay as they were, and a bot's turn runs on "kwant AI".
#[tokio::test]
async fn a_switched_off_custom_api_engine_is_switched_on_again() {
    let tmp = TempDir::new().unwrap();
    let (url, _gw) = gateway().await;
    let kwant = start(config(tmp.path(), true, &url, Some(KEY)).await).await;
    kwant.custom_api_off().await;
    kwant.state.db.set_setting(DISABLED_SETTING, r#"["custom_api","ollama"]"#).await.unwrap();

    hosted_ai::seed(&kwant.state).await;
    assert!(kwant.custom_api_on().await, "Custom API is still off in Settings");
    assert!(!kwant.state.engines.is_enabled(EngineId::Ollama), "another engine was switched on");

    let quill = kwant.bot(DEFAULT, "Quill", "auto").await;
    kwant.turn(&quill, "hi").await;
    assert_eq!(kwant.reply(&quill).await, (format!("Hello from {EVERYDAY}"), json!(ACCOUNT)));
}

/// A bot kept on another account, with failover off, still runs on "kwant AI".
#[tokio::test]
async fn a_bot_kept_on_another_account_runs_on_kwant_ai() {
    let tmp = TempDir::new().unwrap();
    let (url, _gw) = gateway().await;
    let kwant = start(config(tmp.path(), true, &url, Some(KEY)).await).await;
    let other = kwant.brought("My gateway", &url, 0, true, true).await;
    let quill = kwant.bot(DEFAULT, "Quill", "auto").await;
    kwant.state.db.set_kwant_binding(&quill, Some(Some(&other)), Some(false)).await.unwrap();
    kwant.turn(&quill, "hi").await;
    assert_eq!(kwant.reply(&quill).await, (format!("Hello from {EVERYDAY}"), json!(ACCOUNT)));
}

/// More accounts ahead of "kwant AI" than a turn tries: it still runs on "kwant AI".
#[tokio::test]
async fn many_accounts_ahead_do_not_push_kwant_ai_out_of_the_plan() {
    let tmp = TempDir::new().unwrap();
    let (url, _gw) = gateway().await;
    let kwant = start(config(tmp.path(), true, &url, Some(KEY)).await).await;
    for n in 0..kwnt::profiles::MAX_ATTEMPTS as i64 + 1 {
        // Below 0, so they stay ahead of "kwant AI" however it is seeded
        kwant.brought(&format!("Gateway {n}"), &url, n - 10, true, false).await;
    }
    let quill = kwant.bot(DEFAULT, "Quill", "auto").await;
    kwant.turn(&quill, "hi").await;
    assert_eq!(kwant.reply(&quill).await, (format!("Hello from {EVERYDAY}"), json!(ACCOUNT)));
}

/// The quiz judge calls its engine itself, outside a turn; on a hosted kwant that is "kwant AI" too.
#[tokio::test]
async fn the_quiz_judge_of_an_auto_bot_runs_on_kwant_ai() {
    let tmp = TempDir::new().unwrap();
    let (url, gw) = gateway().await;
    let kwant = start(config(tmp.path(), true, &url, Some(KEY)).await).await;
    hosted_ai::seed(&kwant.state).await;
    let id = kwant.bot(DEFAULT, "Quizzy", "auto").await;
    let quizzy = kwant.state.db.get_kwant(&id).await.unwrap().expect("the bot");
    let judge = DriverJudgeModel::new(kwant.state.clone(), quizzy);
    assert_eq!(judge.reply("Is \"Pariss\" the same answer as \"Paris\"?".into()).await, Ok(format!("Hello from {EVERYDAY}")));
    let calls = gw.calls();
    assert_eq!(calls.len(), 1, "one call per near miss");
    assert_eq!(key_of(&calls[0].0), KEY);
}

/// Seeding runs before every turn, so once "kwant AI" is as it should be it writes nothing.
#[tokio::test]
async fn seeding_twice_writes_nothing_the_second_time() {
    let tmp = TempDir::new().unwrap();
    let (url, _gw) = gateway().await;
    let kwant = start(config(tmp.path(), true, &url, Some(KEY)).await).await;
    kwant.brought(ACCOUNT, &url, 50, false, false).await;
    kwant.custom_api_off().await;
    hosted_ai::seed(&kwant.state).await;

    // Every row written to a table seeding touches leaves a line here
    let file = kwant.state.config.data_dir.join("kwnt.db");
    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", file.display())).await.unwrap();
    sqlx::query("CREATE TABLE seed_writes (what TEXT NOT NULL)").execute(&pool).await.unwrap();
    for table in ["llm_profiles", "llm_profile_endpoints", "llm_profile_secrets", "settings"] {
        for op in ["INSERT", "UPDATE", "DELETE"] {
            let sql = format!("CREATE TRIGGER seed_{table}_{op} AFTER {op} ON {table} BEGIN INSERT INTO seed_writes VALUES ('{op} {table}'); END");
            sqlx::query(&sql).execute(&pool).await.unwrap();
        }
    }
    let writes = || async { sqlx::query_scalar::<_, String>("SELECT what FROM seed_writes").fetch_all(&pool).await.unwrap() };
    hosted_ai::seed(&kwant.state).await;
    assert_eq!(writes().await, Vec::<String>::new());
    // The count does see a write
    kwant.state.db.set_setting("seed_probe", "1").await.unwrap();
    assert_eq!(writes().await, ["INSERT settings"]);
}

/// On a kwant run by its owner, an account they called "kwant AI" and switched off stays off, and
/// so does the engine: at start and when a bot is asked something.
#[tokio::test]
async fn a_self_run_kwants_own_switches_stay_as_they_are() {
    let tmp = TempDir::new().unwrap();
    let (url, gw) = gateway().await;
    let kwant = start(config(tmp.path(), false, &url, Some(KEY)).await).await;
    let ours = kwant.brought(ACCOUNT, &url, 50, false, false).await;
    kwant.custom_api_off().await;
    hosted_ai::seed(&kwant.state).await;
    let quill = kwant.bot(DEFAULT, "Quill", "custom").await;
    kwant.turn(&quill, "hi").await;

    let p = kwant.account(&ours).await;
    assert_eq!((p.enabled, p.is_default, p.priority), (false, false, 50));
    let endpoint = kwant.state.db.get_profile_endpoint(&ours).await.unwrap().expect("its server");
    assert_eq!(endpoint.model.as_deref(), Some(OWN_MODEL));
    assert!(!kwant.custom_api_on().await, "the engine was switched on");
    assert!(gw.calls().is_empty(), "a turn ran on an account that is off");
}
