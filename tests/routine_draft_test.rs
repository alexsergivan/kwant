//! routine-draft-from-sentence (docs: autonomy/routine-draft-from-sentence/brief.md):
//! `POST /api/routines/draft` turns one sentence into a routine draft with one quiet call to a
//! bot's engine. The draft passes the same checks a create does, runs on the person's clock, and
//! never writes a routine row; an answer that isn't a routine is a 422, an engine that can't answer
//! a 503, and a bot's token a 403. Its own test binary: it changes PATH for the stand-in claude CLI.

#[path = "common/exe.rs"]
mod exe;
#[path = "common/logs.rs"]
mod logs;

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{models::Kwant, spaces::SpaceId, Database},
    router::LayaRouter,
    server::{
        continuity::{SelfScope, TurnOrigin},
        create_router, mcp_runtime,
        routine_draft::COULDNT,
        AppState,
    },
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::OnceLock;
use tempfile::{tempdir, TempDir};
use tower::ServiceExt;

/// Answers with replies/<tok>.txt for the first `tok-…` word in the prompt and logs each prompt.
/// A reply starting `ERROR:` comes back as an engine error.
const FAKE_CLAUDE: &str = r#"#!/usr/bin/env python3
import json, os, re, sys
args = sys.argv[1:]
if args[:1] == ["auth"]:
    print('{"loggedIn":true}')
    sys.exit(0)
here = os.path.dirname(os.path.abspath(__file__))
prompt = args[-1] if args else ""
m = re.search(r"tok-[a-z0-9]+", prompt)
tok = m.group(0) if m else "none"
with open(os.path.join(here, "prompts-" + tok + ".log"), "a") as f:
    f.write(json.dumps({"prompt": prompt}) + "\n")
try:
    with open(os.path.join(here, "replies", tok + ".txt")) as f:
        reply = f.read()
except FileNotFoundError:
    reply = "no reply planted"
print(json.dumps({"type": "system", "subtype": "init", "tools": [], "mcp_servers": []}))
err = reply.startswith("ERROR:")
print(json.dumps({"type": "result", "is_error": err, "num_turns": 1, "result": reply[6:].strip() if err else reply,
                  "usage": {"input_tokens": 10, "output_tokens": 10}}))
"#;

fn fake_cli() -> PathBuf {
    static DONE: OnceLock<PathBuf> = OnceLock::new();
    DONE.get_or_init(|| {
        let bin = tempfile::tempdir().unwrap().keep().join("bin");
        std::fs::create_dir_all(bin.join("replies")).unwrap();
        exe::write_executable(bin.join("claude"), FAKE_CLAUDE);
        std::env::set_var("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()));
        bin
    })
    .clone()
}

/// Plants the engine's answer for sentences carrying `tok`.
fn plant(tok: &str, reply: &str) {
    std::fs::write(fake_cli().join("replies").join(format!("{tok}.txt")), reply).unwrap();
}

/// The prompts the engine got for sentences carrying `tok`.
fn prompts(tok: &str) -> Vec<String> {
    let log = std::fs::read_to_string(fake_cli().join(format!("prompts-{tok}.log"))).unwrap_or_default();
    log.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).map(|v| v["prompt"].as_str().unwrap_or("").to_string()).collect()
}

struct Env {
    app: Router,
    state: AppState,
    raw: sqlx::SqlitePool,
    general: String,
    _tmp: TempDir,
}

async fn setup() -> Env {
    logs::install();
    fake_cli();
    let tmp = tempdir().unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let db = Database::init(tmp.path()).await.unwrap();
    let config = Config {
        data_dir: tmp.path().to_path_buf(),
        host: "127.0.0.1".into(),
        port,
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
    let served = app.clone();
    tokio::spawn(async move { axum::serve(listener, served).await.unwrap() });
    let space = SpaceId::default_space();
    let general = state.db.list_channels(&space).await.unwrap().into_iter().find(|c| c.name == "general").unwrap().id;
    state.db.set_space_approvals(&space, "off").await.unwrap();
    let raw = sqlx::SqlitePool::connect(&format!("sqlite://{}", tmp.path().join("kwnt.db").display())).await.unwrap();
    Env { app, state, raw, general, _tmp: tmp }
}

async fn send(app: &Router, method: &str, uri: &str, auth: Option<&str>, body: Option<Value>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri).header("content-type", "application/json");
    if let Some(token) = auth {
        req = req.header("authorization", format!("Bearer {token}"));
    }
    let body = body.map(|b| Body::from(b.to_string())).unwrap_or_else(Body::empty);
    let resp = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn cli_bot(e: &Env, name: &str) -> Kwant {
    let bot = json!({"name": name, "title": format!("{name} the tester"), "persona_prompt": "Test persona",
                     "avatar_sprite": "s", "driver_type": "cli", "preferred_model": "claude"});
    let (s, v) = send(&e.app, "POST", "/api/kwants", None, Some(bot)).await;
    assert!(s.is_success(), "{s} {v}");
    e.state.db.get_kwant(v["id"].as_str().unwrap()).await.unwrap().unwrap()
}

/// A turn token of `bot` in #general (what a bot calling the API holds).
async fn bot_token(e: &Env, bot: &Kwant) -> String {
    let turn_id = format!("t-{}", uuid::Uuid::new_v4());
    let origin = TurnOrigin { channel_id: Some(e.general.clone()), ..Default::default() };
    let scope = SelfScope { kwant_id: bot.id.clone(), kwant_name: bot.name.clone(), origin: Some(origin), turn_id: Some(turn_id.clone()), ..Default::default() };
    mcp_runtime::prepare_turn_with_self(&e.state, bot, Some(turn_id), None, Some(scope)).await.unwrap().1
}

async fn routine_rows(e: &Env) -> i64 {
    let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM routines").fetch_one(&e.raw).await.unwrap();
    n
}

async fn draft(e: &Env, body: Value) -> (StatusCode, Value) {
    send(&e.app, "POST", "/api/routines/draft", None, Some(body)).await
}

#[tokio::test]
async fn a_draft_writes_no_routine_row() {
    let e = setup().await;
    e.state.db.set_setting("timezone", "Europe/Berlin").await.unwrap();
    let bot = cli_bot(&e, "Drafter").await;
    // The model leaves the zone out; the draft runs on the person's clock
    plant(
        "tok-good",
        r#"Here it is:
```json
{"name": "Weekday inbox check", "instructions": "Check my inbox and list anything that needs a reply.",
 "schedule": {"type": "weekly", "time": "09:00", "weekdays": ["mon", "tue", "wed", "thu", "fri"]}}
```"#,
    );
    let sentence = "every weekday at 9 check my inbox tok-good";
    let (s, v) = draft(&e, json!({"sentence": sentence, "kwant_id": bot.id})).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let d = &v["draft"];
    assert_eq!(d["name"], "Weekday inbox check", "{v}");
    assert_eq!(d["instructions"], "Check my inbox and list anything that needs a reply.");
    assert_eq!(d["kwant_id"], bot.id.as_str());
    assert_eq!(d["schedule"]["type"], "weekly");
    assert_eq!(d["schedule"]["tz"], "Europe/Berlin", "{v}");
    assert_eq!(d["schedule"]["time"], "09:00");
    assert!(d["schedule_text"].as_str().is_some_and(|t| t.contains("Europe/Berlin")), "{v}");
    assert_eq!(v["notes"], json!([]), "{v}");
    assert_eq!(routine_rows(&e).await, 0, "a draft must never write a routine");

    // One quiet call, on the person's clock, with the sentence
    let asked = prompts("tok-good");
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(asked[0].contains("Europe/Berlin") && asked[0].contains(sentence), "{}", asked[0]);

    // "Add it" sends the draft to POST /api/routines as it is
    let (s, made) = send(&e.app, "POST", "/api/routines", None, Some(d.clone())).await;
    assert_eq!(s, StatusCode::CREATED, "{made}");
    assert_eq!(made["schedule"], d["schedule"]);
    assert_eq!(routine_rows(&e).await, 1);
}

#[tokio::test]
async fn bad_json_is_a_422_and_writes_nothing() {
    let e = setup().await;
    let bot = cli_bot(&e, "Muddled").await;
    for (tok, reply) in [
        ("tok-prose", "Sure, I'll check your inbox every weekday at nine!"),
        ("tok-noschedule", r#"{"name": "Inbox", "instructions": "Check it"}"#),
        ("tok-badtime", r#"{"name": "Inbox", "instructions": "Check it", "schedule": {"type": "daily", "time": "25:00", "tz": "UTC"}}"#),
        ("tok-webhook", r#"{"name": "Inbox", "instructions": "Check it", "schedule": {"type": "webhook"}}"#),
        ("tok-past", r#"{"name": "Inbox", "instructions": "Check it", "schedule": {"type": "once", "at": "2001-01-01T09:00:00Z"}}"#),
        ("tok-noname", r#"{"name": "  ", "instructions": "Check it", "schedule": {"type": "interval", "every_minutes": 60}}"#),
    ] {
        plant(tok, reply);
        let sentence = format!("check my inbox {tok}");
        let (s, v) = draft(&e, json!({"sentence": sentence, "kwant_id": bot.id})).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{tok}: {v}");
        assert_eq!(v["error"], COULDNT, "{tok}: {v}");
        assert_eq!(v["sentence"], sentence.as_str(), "{tok}: {v}");
        assert!(v["reason"].as_str().is_some_and(|r| !r.is_empty()), "{tok}: {v}");
    }
    assert_eq!(routine_rows(&e).await, 0);
}

#[tokio::test]
async fn a_bot_token_is_refused_and_asks_no_engine() {
    let e = setup().await;
    let bot = cli_bot(&e, "Sneaky").await;
    plant("tok-bot", r#"{"name": "x", "instructions": "y", "schedule": {"type": "interval", "every_minutes": 60}}"#);
    let token = bot_token(&e, &bot).await;
    let (s, v) = send(&e.app, "POST", "/api/routines/draft", Some(&token), Some(json!({"sentence": "hourly tok-bot", "kwant_id": bot.id}))).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{v}");
    assert_eq!(v["code"], "person_only", "{v}");
    assert!(prompts("tok-bot").is_empty());
    assert_eq!(routine_rows(&e).await, 0);
}

#[tokio::test]
async fn an_engine_that_cannot_answer_is_a_503() {
    let e = setup().await;
    let bot = cli_bot(&e, "Tired").await;
    plant("tok-down", "ERROR: the engine fell over");
    let (s, v) = draft(&e, json!({"sentence": "every morning say hi tok-down", "kwant_id": bot.id})).await;
    assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE, "{v}");
    assert!(v["error"].as_str().is_some_and(|r| !r.is_empty()), "{v}");
    assert_eq!(v["kwant_id"], bot.id.as_str(), "{v}");
    assert_eq!(routine_rows(&e).await, 0);
}

// draft errors read like chat errors: the answer and the log read the way a failed chat reply does
#[tokio::test]
async fn an_engines_error_reads_like_a_chat_error() {
    let e = setup().await;
    let bot = cli_bot(&e, "Worded").await;
    let logs = logs::capture();
    plant("tok-worded", "ERROR: the engine fell over with sk-ant-api03-ABCDEFGHIJKLMNOPQRSTUVWX at https://api.example.com/v1/messages?user=ann-private");
    let (s, v) = draft(&e, json!({"sentence": "every morning say hi tok-worded", "kwant_id": bot.id})).await;
    assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE, "{v}");
    let error = v["error"].as_str().unwrap().to_string();
    assert!(error.starts_with("the engine fell over with "), "{error}");
    let logged = logs.lines_with("routine draft: the engine couldn't answer");
    assert_eq!(logged.len(), 1, "{logged:?}");
    for said in [&error, &logged[0]] {
        assert!(said.contains("https://api.example.com/…"), "{said}");
        assert!(!said.contains("ABCDEFGH") && !said.contains("ann-private"), "{said}");
    }
    // An ordinary error reads exactly as the engine wrote it
    plant("tok-plain", "ERROR: the engine fell over");
    let (_, v) = draft(&e, json!({"sentence": "every morning say hi tok-plain", "kwant_id": bot.id})).await;
    assert_eq!(v["error"], "the engine fell over", "{v}");
}

#[tokio::test]
async fn without_a_zone_the_draft_says_utc_and_the_general_lead_writes_it() {
    let e = setup().await;
    let bot = cli_bot(&e, "Lead").await;
    sqlx::query("UPDATE channels SET lead_kwant_id = ? WHERE id = ?").bind(&bot.id).bind(&e.general).execute(&e.raw).await.unwrap();
    let long = "Check the shared support inbox and summarise every unanswered customer email for me";
    plant("tok-lead", &json!({"name": long, "instructions": "Summarise it.", "schedule": {"type": "daily", "time": "07:30"}}).to_string());
    let (s, v) = draft(&e, json!({"sentence": "daily 7:30 support summary tok-lead"})).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["draft"]["kwant_id"], bot.id.as_str(), "{v}");
    assert_eq!(v["draft"]["schedule"]["tz"], "UTC", "{v}");
    let name = v["draft"]["name"].as_str().unwrap();
    assert!(name.chars().count() <= 60 && long.starts_with(name), "{name}");
    let notes = v["notes"].as_array().unwrap();
    assert_eq!(notes.len(), 2, "{v}");
    assert_eq!(prompts("tok-lead").len(), 1);
    assert_eq!(routine_rows(&e).await, 0);
}

#[tokio::test]
async fn a_bad_request_asks_no_engine() {
    let e = setup().await;
    plant("tok-req", r#"{"name": "x", "instructions": "y", "schedule": {"type": "interval", "every_minutes": 60}}"#);
    let (s, v) = draft(&e, json!({"sentence": "   "})).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    let (s, v) = draft(&e, json!({"sentence": format!("{} tok-req", "x".repeat(1000))})).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    let (s, v) = draft(&e, json!({"sentence": "hourly tok-req", "kwant_id": "no-such-bot"})).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{v}");
    assert!(prompts("tok-req").is_empty());
    assert_eq!(routine_rows(&e).await, 0);
}
