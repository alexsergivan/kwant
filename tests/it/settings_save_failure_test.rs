//! settings-save-says-when-it-failed: with a database that can't write (a full disk, a read-only
//! folder), `POST /api/settings` answered "saved" to a new key, address or limit and kept the old
//! one. Now it answers 500 and names what wasn't saved, and nothing runs on a value that wasn't.
//! A SQLite trigger that raises stands in for the full disk.

use crate::common::*;
use axum::http::StatusCode;
use kwnt::drivers::engines::{EngineId, DISABLED_SETTING};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

/// The trigger's own words, which only the log may show.
const REASON: &str = "secret sql text from settings";

/// The shared setup, with the engines that call a provider over the network turned off: saving a
/// key checks the engines.
async fn quiet_setup() -> Env {
    let env = setup().await;
    let off = json!([EngineId::AnthropicApi, EngineId::OpenaiApi, EngineId::XaiApi, EngineId::MistralApi].map(|e| e.as_str()));
    env.state.db.set_setting(DISABLED_SETTING, &off.to_string()).await.unwrap();
    env
}

/// From here on, writes to these settings fail, whether the row is new or not. No keys: every setting.
async fn block_writes(env: &Env, keys: &[&str]) {
    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", env.tmp.path().join("data/kwnt.db").display())).await.unwrap();
    let list = keys.iter().map(|k| format!("'{k}'")).collect::<Vec<_>>().join(", ");
    let when = if keys.is_empty() { String::new() } else { format!("WHEN NEW.key IN ({list})") };
    for op in ["INSERT", "UPDATE"] {
        let sql = format!("CREATE TRIGGER block_{op} BEFORE {op} ON settings {when} BEGIN SELECT RAISE(ABORT, '{REASON}'); END");
        sqlx::query(&sql).execute(&pool).await.unwrap();
    }
    pool.close().await;
}

async fn save(env: &Env, body: Value) -> (StatusCode, Value) {
    call(&env.app, "POST", "/api/settings", Some(body)).await
}

async fn saved(env: &Env, body: Value) {
    let (s, v) = save(env, body).await;
    assert_eq!((s, &v["status"]), (StatusCode::OK, &json!("saved")), "{v}");
}

async fn read_back(env: &Env) -> Value {
    call(&env.app, "GET", "/api/settings", None).await.1
}

/// Saving `body` is a 500 that names `what` and says what to do, and nothing else. The code is the one
/// every 500 under `/api/` gets (`server::error_shape`).
async fn not_saved(env: &Env, body: Value, what: &str) {
    let (s, v) = save(env, body.clone()).await;
    assert_eq!(s, StatusCode::INTERNAL_SERVER_ERROR, "{body} answered {v}");
    let error = format!("Could not save {what}. Check free disk space, then save again.");
    assert_eq!(v, json!({"error": error, "code": "server_error"}), "{body}");
}

#[tokio::test]
async fn a_daily_spending_stop_that_wasnt_saved_says_so() {
    let env = quiet_setup().await;
    saved(&env, json!({"daily_spend_stop_tokens": 5000})).await;
    block_writes(&env, &[]).await;

    // One is already in the table, the other was never set
    not_saved(&env, json!({"daily_spend_stop_tokens": 9000}), "the daily spending stop").await;
    not_saved(&env, json!({"daily_spend_stop_usd": 12.5}), "the daily spending stop").await;
    let v = read_back(&env).await;
    assert_eq!((&v["daily_spend_stop_tokens"], v["daily_spend_stop_usd"].as_f64()), (&json!(5000), Some(0.0)), "{v}");
}

/// The half of the stop that was saved counts at once: like any changed limit, it ends today's Continue.
#[tokio::test]
async fn half_a_spending_stop_that_was_saved_applies() {
    let env = quiet_setup().await;
    saved(&env, json!({"daily_spend_stop_tokens": 5000, "daily_spend_stop_usd": 5.0})).await;
    let (s, v) = call(&env.app, "POST", "/api/usage/today/continue", None).await;
    assert_eq!((s, &v["continued"]), (StatusCode::OK, &json!(true)), "{v}");
    block_writes(&env, &["daily_spend_stop_usd"]).await;

    not_saved(&env, json!({"daily_spend_stop_tokens": 9000, "daily_spend_stop_usd": 9.0}), "the daily spending stop").await;
    let (_, v) = call(&env.app, "GET", "/api/usage/today", None).await;
    assert_eq!((&v["stop_tokens"], v["stop_usd"].as_f64(), &v["continued"]), (&json!(9000), Some(5.0), &json!(false)), "{v}");
}

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Log {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn an_api_key_that_wasnt_saved_says_so_and_shows_nowhere() {
    let env = quiet_setup().await;
    env.state.db.set_setting("openai_api_key", "sk-the-old-one").await.unwrap();
    block_writes(&env, &[]).await;

    // This thread's log only; the test's runtime has no other thread
    let log = Log::default();
    let writer = log.clone();
    let sub = tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::new("debug,kwnt=trace"))
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let guard = tracing::subscriber::set_default(sub);
    for (field, what) in [
        ("anthropic_api_key", "the Anthropic API key"),
        ("xai_api_key", "the xAI Grok API key"),
        ("openai_api_key", "the OpenAI API key"),
        ("mistral_api_key", "the Mistral API key"),
    ] {
        // `not_saved` compares the whole answer, so neither the key nor the trigger's words are in it
        not_saved(&env, json!({field: "sk-Zq7-new-key-WxTail"}), what).await;
    }
    drop(guard);

    let log = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    assert!(log.contains(REASON), "the reason is logged: {log}");
    // Letters in each part: the log's own times and counts can't match by chance
    for part in ["Zq7", "new-key", "WxTail"] {
        assert!(!log.contains(part), "{part} of the key is in the log: {log}");
    }
    assert_eq!(env.state.db.get_setting("openai_api_key").await.unwrap().as_deref(), Some("sk-the-old-one"));
    assert_eq!(env.state.db.get_setting("anthropic_api_key").await.unwrap(), None);
}

/// A key saved before a later write failed is a saved key: the engines are checked with it.
#[tokio::test]
async fn a_key_saved_before_the_failure_is_still_checked() {
    let env = quiet_setup().await;
    block_writes(&env, &["ollama_url"]).await;
    // Needs nothing on the computer or the network, so a finished check always dates it
    let checked = || env.state.engines.report(EngineId::CustomApi).checked_at.is_some();
    assert!(!checked(), "nothing has checked the engines yet");

    not_saved(&env, json!({"xai_api_key": "xai-first", "ollama_url": "http://127.0.0.1:9/v1"}), "the Ollama address").await;
    assert_eq!(env.state.db.get_setting("xai_api_key").await.unwrap().as_deref(), Some("xai-first"));
    wait_for("the engines to be checked", || async { checked() }).await;
}

#[tokio::test]
async fn turn_limits_that_werent_saved_dont_run() {
    let env = quiet_setup().await;
    saved(&env, json!({"max_turns_per_agent": 2, "max_turns_global": 5})).await;
    block_writes(&env, &[]).await;

    not_saved(&env, json!({"max_turns_per_agent": 4, "max_turns_global": 9}), "the limit on replies at once per bot").await;
    assert_eq!(env.state.turns.limiter.limits(), (2, 5), "the old limits still run");
}

/// Per bot is saved, the total isn't: what runs is what the next start would read.
#[tokio::test]
async fn half_the_turn_limits_saved_runs_that_half() {
    let env = quiet_setup().await;
    saved(&env, json!({"max_turns_per_agent": 2, "max_turns_global": 5})).await;
    block_writes(&env, &["max_turns_global"]).await;

    not_saved(&env, json!({"max_turns_per_agent": 4, "max_turns_global": 9}), "the limit on replies at once in total").await;
    assert_eq!(env.state.turns.limiter.limits(), (4, 5));
    kwnt::server::routes::load_turn_limits(&env.state).await;
    assert_eq!(env.state.turns.limiter.limits(), (4, 5), "and after a restart");
}

#[tokio::test]
async fn an_ollama_address_and_a_reply_budget_that_werent_saved_say_so() {
    let env = quiet_setup().await;
    env.state.db.set_setting("ollama_url", "http://127.0.0.1:9/v1").await.unwrap();
    block_writes(&env, &[]).await;

    not_saved(&env, json!({"ollama_url": "http://127.0.0.1:10/v1"}), "the Ollama address").await;
    not_saved(&env, json!({"chain_token_budget": 70000}), "the limit on hand-offs per request").await;
    let v = read_back(&env).await;
    assert_eq!((&v["ollama_url"], &v["chain_token_budget"]), (&json!("http://127.0.0.1:9/v1"), &json!(0)), "{v}");
}

/// Guard: a database that can write saves all of them, and saving the same again changes nothing.
#[tokio::test]
async fn the_same_saves_work_when_the_database_can_write() {
    let env = quiet_setup().await;
    let all = json!({
        "anthropic_api_key": "sk-ant-one", "xai_api_key": "xai-two", "openai_api_key": "sk-three", "mistral_api_key": "mistral-four",
        "ollama_url": "http://127.0.0.1:9/v1", "max_turns_per_agent": 4, "max_turns_global": 9, "chain_token_budget": 70000,
        "daily_spend_stop_tokens": 9000, "daily_spend_stop_usd": 12.5,
    });
    for _ in 0..2 {
        saved(&env, all.clone()).await;
        for (key, value) in [("anthropic_api_key", "sk-ant-one"), ("xai_api_key", "xai-two"), ("openai_api_key", "sk-three"), ("mistral_api_key", "mistral-four")] {
            assert_eq!(env.state.db.get_setting(key).await.unwrap().as_deref(), Some(value), "{key}");
        }
        let v = read_back(&env).await;
        for key in ["ollama_url", "max_turns_per_agent", "max_turns_global", "chain_token_budget", "daily_spend_stop_tokens", "daily_spend_stop_usd"] {
            assert_eq!(v[key], all[key], "{key}");
        }
        assert_eq!(env.state.turns.limiter.limits(), (4, 9));
    }
}

/// Guard: a masked or empty key, or an empty address, is never written, so it can't fail either.
#[tokio::test]
async fn a_masked_key_still_changes_nothing() {
    let env = quiet_setup().await;
    let keys = ["anthropic_api_key", "xai_api_key", "openai_api_key", "mistral_api_key"];
    for key in keys {
        env.state.db.set_setting(key, "kept-key-1234").await.unwrap();
    }
    block_writes(&env, &[]).await;
    for typed in ["••••1234", ""] {
        saved(&env, json!({"anthropic_api_key": typed, "xai_api_key": typed, "openai_api_key": typed, "mistral_api_key": typed, "ollama_url": ""})).await;
    }
    for key in keys {
        assert_eq!(env.state.db.get_setting(key).await.unwrap().as_deref(), Some("kept-key-1234"), "{key}");
    }
}
