//! settings-save-says-when-it-failed: with a database that can't write (a full disk, a read-only
//! folder), `POST /api/settings` answered "saved" to a new key, address or limit and kept the old
//! one. Now it answers 500 and names what wasn't saved, and nothing runs on a value that wasn't.
//! other-settings-say-when-not-saved: the same for every other setting of that call.
//! notification-settings-say-when-not-saved: and for the notification settings, which are saved
//! together or not at all. A bot that could save only some of its changes says which.
//! A SQLite trigger that raises stands in for the full disk.

use crate::common::*;
use axum::http::StatusCode;
use kwnt::db::spaces::SpaceId;
use kwnt::drivers::engines::{EngineId, DISABLED_SETTING};
use kwnt::server::continuity::{SelfScope, TurnOrigin, NOTIFY_KNOWN_SETTING};
use kwnt::server::mcp_runtime;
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

/// Runs one statement on the test's database, past kwant.
async fn run_sql(env: &Env, sql: &str) {
    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", env.tmp.path().join("data/kwnt.db").display())).await.unwrap();
    sqlx::query(sql).execute(&pool).await.unwrap();
    pool.close().await;
}

/// From here on, writes to these settings fail, whether the row is new or not. No keys: every setting.
async fn block_writes(env: &Env, keys: &[&str]) {
    let list = keys.iter().map(|k| format!("'{k}'")).collect::<Vec<_>>().join(", ");
    let when = if keys.is_empty() { String::new() } else { format!("WHEN NEW.key IN ({list})") };
    for op in ["INSERT", "UPDATE"] {
        let sql = format!("CREATE TRIGGER block_{op} BEFORE {op} ON settings {when} BEGIN SELECT RAISE(ABORT, '{REASON}'); END");
        run_sql(env, &sql).await;
    }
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

/// What this thread logs until the guard is dropped; a test's runtime has no other thread.
fn capture_log() -> (Log, tracing::subscriber::DefaultGuard) {
    let log = Log::default();
    let writer = log.clone();
    let sub = tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::new("debug,kwnt=trace"))
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    (log, tracing::subscriber::set_default(sub))
}

impl Log {
    fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }
}

#[tokio::test]
async fn an_api_key_that_wasnt_saved_says_so_and_shows_nowhere() {
    let env = quiet_setup().await;
    env.state.db.set_setting("openai_api_key", "sk-the-old-one").await.unwrap();
    block_writes(&env, &[]).await;

    let (log, guard) = capture_log();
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

    let log = log.text();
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

/// Each of these, saved on its own while nothing can be written, is a 500 that names it, and the old value stays.
async fn none_is_saved(env: &Env, settings: &[(&str, Value, &str)]) {
    let before = read_back(env).await;
    block_writes(env, &[]).await;
    for (key, value, what) in settings {
        assert_ne!(&before[*key], value, "{key} has to change, or the old value proves nothing");
        not_saved(env, json!({ *key: value }), what).await;
    }
    let after = read_back(env).await;
    for (key, ..) in settings {
        assert_eq!(after[*key], before[*key], "{key}");
    }
}

#[tokio::test]
async fn a_token_limit_that_wasnt_saved_says_so() {
    let env = quiet_setup().await;
    // One is already in the table, the other was never set
    saved(&env, json!({"mission_default_budget_tokens": 900_000})).await;
    none_is_saved(
        &env,
        &[
            ("mission_default_budget_tokens", json!(50_000), "the token limit for new missions"),
            ("mission_default_task_budget_tokens", json!(20_000), "the token limit for new tasks"),
        ],
    )
    .await;
}

#[tokio::test]
async fn agent_tools_that_werent_switched_off_say_so() {
    let env = quiet_setup().await;
    none_is_saved(&env, &[("agent_tools", json!(false), "the “Bots can use their own tools” switch")]).await;
}

/// The limits on work that bots start without being asked.
#[tokio::test]
async fn a_limit_on_what_bots_do_alone_that_wasnt_saved_says_so() {
    let env = quiet_setup().await;
    none_is_saved(
        &env,
        &[
            ("work_ahead_daily_cap", json!(1), "the daily limit on working ahead"),
            ("idea_jar_daily_cap", json!(0), "how often free bots peek in the idea jar"),
            ("recovery_budget_pct", json!(0), "how much AutoFix retries may spend"),
            ("auditor_daily_cap", json!(1), "the daily limit on audits"),
            ("verifier_daily_cap", json!(1), "the daily limit for the checker"),
            ("skill_foundry_daily_drafts", json!(1), "the daily limit on Skill Foundry drafts"),
            ("skill_foundry_replays", json!(0), "how many replays each Skill Foundry draft gets"),
            ("skill_foundry_replay_tokens", json!(5000), "the token limit for each Skill Foundry replay"),
            ("automation_discovery_daily_cap", json!(0), "the daily limit on suggested routines"),
        ],
    )
    .await;
}

#[tokio::test]
async fn every_other_setting_that_wasnt_saved_says_so() {
    let env = quiet_setup().await;
    none_is_saved(
        &env,
        &[
            ("captcha_timeout_minutes", json!(3), "how long a bot waits for you to solve a CAPTCHA"),
            ("delegation_follow_up_minutes", json!(7), "when to check on delegated work"),
            ("decide_first", json!(false), "the “Bots decide reversible choices themselves” switch"),
            ("work_ahead", json!(false), "the “Bots work ahead while I’m away” switch"),
            ("mission_board", json!(false), "the “Show the Mission board” switch"),
            ("mission_lease_minutes", json!(45), "how long a quiet bot can hold a task"),
            ("watchdog", json!(false), "the watchdog setting"),
            ("checkpoint_max_mb", json!(10), "the size limit for each checkpoint"),
            ("checkpoint_keep", json!(1), "how many checkpoints each task keeps"),
            ("checkpoints", json!(false), "the automatic checkpoints setting"),
            ("lessons", json!("off"), "the “Learn from earlier work” switch"),
            ("memory_tidy", json!("off"), "the “Bots tidy their memory at night” switch"),
            ("autofix", json!("off"), "how AutoFix retries failed tasks"),
            ("flight_school", json!(false), "the “Flight School” switch"),
            ("flight_school_new_bot_tier", json!("observe"), "the Flight School tier for new bots"),
            ("auditor_model", json!("bot"), "the audit model"),
            ("auditor", json!("off"), "the “Challenge important work with an audit” switch"),
            ("verifier", json!("off"), "the checker setting"),
            ("skill_foundry_model", json!("fast"), "the Skill Foundry model"),
            ("skill_foundry", json!("off"), "the Skill Foundry setting"),
            ("automation_discovery", json!("off"), "the “Suggest routines from repeated tasks” switch"),
            ("truth_ledger", json!("off"), "the Truth Ledger setting"),
            ("fact_dispute_scan", json!(false), "the Truth Ledger setting for notes that disagree"),
            ("timezone", json!("Europe/Berlin"), "your time zone"),
            ("location", json!("Ljubljana"), "your city"),
        ],
    )
    .await;
}

/// The settings before the failure stay saved, so a switch comes after its limit: turned on together with a
/// limit that can't be saved, it stays off instead of running under the old one.
#[tokio::test]
async fn a_switch_isnt_turned_on_without_its_limit() {
    let env = quiet_setup().await;
    let pairs = [
        ("work_ahead", json!(false), json!(true), "work_ahead_daily_cap", json!(1), "the daily limit on working ahead"),
        ("mission_board", json!(false), json!(true), "mission_default_budget_tokens", json!(50_000), "the token limit for new missions"),
        ("checkpoints", json!(false), json!(true), "checkpoint_max_mb", json!(10), "the size limit for each checkpoint"),
        ("autofix", json!("off"), json!("on"), "recovery_budget_pct", json!(0), "how much AutoFix retries may spend"),
        ("auditor", json!("off"), json!("on"), "auditor_daily_cap", json!(1), "the daily limit on audits"),
        ("verifier", json!("off"), json!("on"), "verifier_daily_cap", json!(1), "the daily limit for the checker"),
        ("skill_foundry", json!("off"), json!("on"), "skill_foundry_daily_drafts", json!(1), "the daily limit on Skill Foundry drafts"),
        ("automation_discovery", json!("off"), json!("on"), "automation_discovery_daily_cap", json!(0), "the daily limit on suggested routines"),
    ];
    for (switch, off, ..) in &pairs {
        saved(&env, json!({ *switch: off })).await;
    }
    block_writes(&env, &pairs.each_ref().map(|p| p.3)).await;

    for (switch, _, on, limit, value, what) in &pairs {
        not_saved(&env, json!({ *switch: on, *limit: value }), what).await;
    }
    let v = read_back(&env).await;
    for (switch, off, ..) in &pairs {
        assert_eq!(&v[*switch], off, "{switch}");
    }
}

/// The app sends the browser's zone on its own, so a failure isn't the person's to fix: the log has it.
#[tokio::test]
async fn a_time_zone_guess_that_wasnt_saved_is_only_logged() {
    let env = quiet_setup().await;
    block_writes(&env, &[]).await;
    let (log, guard) = capture_log();
    saved(&env, json!({"timezone_default": "Europe/Berlin"})).await;
    drop(guard);
    let log = log.text();
    assert!(log.contains("time zone") && log.contains(REASON), "the reason is logged: {log}");
    assert_eq!(read_back(&env).await["timezone"], json!(""));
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
    // Everything else the same call saves
    let rest = json!({
        "mission_default_budget_tokens": 50_000, "mission_default_task_budget_tokens": 20_000, "agent_tools": false,
        "work_ahead_daily_cap": 1, "idea_jar_daily_cap": 0, "recovery_budget_pct": 0, "auditor_daily_cap": 1, "verifier_daily_cap": 1,
        "skill_foundry_daily_drafts": 1, "skill_foundry_replays": 0, "skill_foundry_replay_tokens": 5000, "automation_discovery_daily_cap": 0,
        "captcha_timeout_minutes": 3, "delegation_follow_up_minutes": 7, "decide_first": false, "work_ahead": false, "mission_board": false,
        "mission_lease_minutes": 45, "watchdog": false, "checkpoint_max_mb": 10, "checkpoint_keep": 1, "checkpoints": false, "lessons": "off",
        "memory_tidy": "off", "autofix": "off", "flight_school": false, "flight_school_new_bot_tier": "observe", "auditor_model": "bot",
        "auditor": "off", "verifier": "off", "skill_foundry_model": "fast", "skill_foundry": "off", "automation_discovery": "off",
        "truth_ledger": "off", "fact_dispute_scan": false, "timezone": "Europe/Berlin", "location": "Ljubljana",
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
        saved(&env, rest.clone()).await;
        let v = read_back(&env).await;
        for (key, value) in rest.as_object().unwrap() {
            assert_eq!(&v[key], value, "{key}");
        }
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

const NOTIFY_KEYS: [&str; 3] = ["notify_webhook_url", "notify_on", NOTIFY_KNOWN_SETTING];
const OLD_WEBHOOK: &str = "https://ntfy.sh/Old-topic";

/// A webhook and a list from before `notify_known` existed, so kinds that came later (`goal_alert`) are on.
async fn with_old_notify_settings() -> Env {
    let env = quiet_setup().await;
    env.state.db.set_setting("notify_webhook_url", OLD_WEBHOOK).await.unwrap();
    env.state.db.set_setting("notify_on", r#"["turn_finished"]"#).await.unwrap();
    env
}

async fn stored(env: &Env, keys: &[&str]) -> Vec<Option<String>> {
    let mut out = Vec::new();
    for key in keys {
        out.push(env.state.db.get_setting(key).await.unwrap());
    }
    out
}

/// The webhook address is a secret: it's in neither the answer nor the log.
#[tokio::test]
async fn notification_settings_that_werent_saved_say_so() {
    for blocked in NOTIFY_KEYS {
        let env = with_old_notify_settings().await;
        block_writes(&env, &[blocked]).await;
        let (log, guard) = capture_log();
        // `not_saved` compares the whole answer
        let body = json!({"notify_webhook_url": "https://ntfy.sh/Zq7-new-topic-WxTail", "notify_on": ["approval_needed"]});
        not_saved(&env, body, "your notification settings").await;
        drop(guard);

        let log = log.text();
        assert!(log.contains(REASON) && log.contains(blocked), "{blocked}: the reason is logged: {log}");
        for part in ["Zq7", "new-topic", "WxTail", "Old-topic"] {
            assert!(!log.contains(part), "{blocked}: {part} of the address is in the log: {log}");
        }
    }
}

/// A list without the kinds it was chosen from would turn a kind the person switched off back on.
#[tokio::test]
async fn notification_settings_are_saved_together_or_not_at_all() {
    for blocked in NOTIFY_KEYS {
        let env = with_old_notify_settings().await;
        let before = (stored(&env, &NOTIFY_KEYS).await, read_back(&env).await["notify_on"].clone());
        assert!(before.1.as_array().unwrap().contains(&json!("goal_alert")), "{}", before.1);
        block_writes(&env, &[blocked]).await;

        let (s, v) = save(&env, json!({"notify_webhook_url": "https://ntfy.sh/new", "notify_on": ["approval_needed"]})).await;
        assert!(!s.is_success(), "{blocked}: {v}");
        assert_eq!((stored(&env, &NOTIFY_KEYS).await, read_back(&env).await["notify_on"].clone()), before, "{blocked}");
    }
}

/// Guard: what the person typed wrong stays a 400 in the old words, and nothing of that save is kept.
#[tokio::test]
async fn wrong_notification_settings_are_still_refused() {
    let env = with_old_notify_settings().await;
    let before = stored(&env, &NOTIFY_KEYS).await;
    for (body, error) in [
        (json!({"notify_webhook_url": "https://ntfy.sh/new", "notify_on": ["nonsense"]}), "unknown notify_on kind 'nonsense'"),
        (json!({"notify_webhook_url": "http://ntfy.sh/new", "notify_on": ["approval_needed"]}), "notify_webhook_url must be an https:// URL"),
        (json!({"notify_webhook_url": "nonsense", "notify_on": ["approval_needed"]}), "notify_webhook_url is not a valid URL"),
    ] {
        let (s, v) = save(&env, body).await;
        assert_eq!((s, &v["error"]), (StatusCode::BAD_REQUEST, &json!(error)), "{v}");
        assert_eq!(stored(&env, &NOTIFY_KEYS).await, before, "{error}");
    }
}

/// Guard: a database that can write saves them, a masked address keeps the stored one, "" removes
/// it, and a save without any of them writes none.
#[tokio::test]
async fn notification_settings_save_when_the_database_can_write() {
    let env = with_old_notify_settings().await;
    saved(&env, json!({"notify_webhook_url": "https://ntfy.sh/new", "notify_on": ["approval_needed"]})).await;
    assert_eq!(stored(&env, &NOTIFY_KEYS[..1]).await, [Some("https://ntfy.sh/new".to_string())]);
    let on = read_back(&env).await["notify_on"].clone();
    let on = on.as_array().unwrap();
    assert!(on.contains(&json!("approval_needed")) && !on.contains(&json!("turn_finished")), "{on:?}");
    assert!(!on.contains(&json!("goal_alert")), "switched off with this save: {on:?}");

    saved(&env, json!({"notify_webhook_url": "••••••••"})).await;
    assert_eq!(stored(&env, &NOTIFY_KEYS[..1]).await, [Some("https://ntfy.sh/new".to_string())]);
    saved(&env, json!({"notify_webhook_url": ""})).await;
    assert_eq!(stored(&env, &NOTIFY_KEYS[..1]).await, [Some(String::new())]);

    block_writes(&env, &NOTIFY_KEYS).await;
    saved(&env, json!({"location": "Ljubljana", "notify_webhook_url": "••••••••"})).await;
}

/// The token of a bot's turn in #general.
async fn bot_turn(env: &Env) -> String {
    let space = SpaceId::default_space();
    let bot = env.state.db.list_kwants(&space).await.unwrap().remove(0);
    let general = env.state.db.list_channels(&space).await.unwrap().into_iter().find(|c| c.name == "general").unwrap();
    let scope = SelfScope {
        kwant_id: bot.id.clone(),
        kwant_name: bot.name.clone(),
        origin: Some(TurnOrigin { channel_id: Some(general.id), ..Default::default() }),
        turn_id: Some("t-settings".into()),
        ..Default::default()
    };
    mcp_runtime::prepare_turn_with_self(&env.state, &bot, Some("t-settings".into()), None, Some(scope)).await.unwrap().1
}

/// What the bot's own tool answers, and whether it says it failed.
async fn bot_tool(env: &Env, turn: &str, name: &str, args: Value) -> (String, bool) {
    let rpc = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args}});
    let bearer = format!("Bearer {turn}");
    let (s, v) = call_with(&env.app, "POST", "/api/mcp/self", Some(rpc), &[("authorization", bearer.as_str())]).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let text = v["result"]["content"][0]["text"].as_str().unwrap_or_else(|| panic!("no text: {v}"));
    (text.to_string(), v["result"]["isError"] == json!(true))
}

async fn bot_changes(env: &Env, settings: Value) -> (String, bool) {
    let turn = bot_turn(env).await;
    bot_tool(env, &turn, "settings_update", json!({ "settings": settings })).await
}

async fn cards(env: &Env) -> Vec<Value> {
    let (s, v) = call(&env.app, "GET", "/api/bot-actions", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v.as_array().unwrap().clone()
}

/// The person's own request, with the app's token.
async fn person(env: &Env, uri: &str) -> Value {
    let bearer = format!("Bearer {}", env.state.api_token.reveal());
    let (s, v) = call_with(&env.app, "POST", uri, None, &[("authorization", bearer.as_str())]).await;
    assert_eq!(s, StatusCode::OK, "{uri}: {v}");
    v
}

const CITY_NOT_SAVED: &str = "Could not save your city. Check free disk space, then save again.";

#[tokio::test]
async fn a_bot_that_saved_only_some_settings_says_which_with_undo() {
    let env = quiet_setup().await;
    block_writes(&env, &["location"]).await;

    let (text, failed) = bot_changes(&env, json!({"timezone": "Europe/Berlin", "location": "Berlin"})).await;
    let kept = r#"Saved timezone = "Europe/Berlin" (for every space). The person sees a card with Undo. Tell them in one sentence what will happen."#;
    assert_eq!((text, failed), (format!("{kept} Not everything was saved: {CITY_NOT_SAVED}"), true));
    assert_eq!(read_back(&env).await["timezone"], json!("Europe/Berlin"));

    let cards = cards(&env).await;
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert_eq!(cards[0]["summary"], json!(r#"changed settings: timezone = "Europe/Berlin""#), "only what was kept");
    person(&env, &format!("/api/bot-actions/{}/undo", cards[0]["id"].as_str().unwrap())).await;
    assert_eq!(read_back(&env).await["timezone"], json!(""), "Undo puts the old one back");
}

/// On a disk that is really full the card can't be stored either: every part of the answer still holds.
#[tokio::test]
async fn a_bot_says_what_it_saved_when_the_card_cant_be_stored() {
    let env = quiet_setup().await;
    block_writes(&env, &["location"]).await;
    run_sql(&env, "CREATE TRIGGER no_card BEFORE INSERT ON bot_actions BEGIN SELECT RAISE(ABORT, 'no card'); END").await;

    let (text, failed) = bot_changes(&env, json!({"timezone": "Europe/Berlin", "location": "Berlin"})).await;
    let kept = r#"Saved timezone = "Europe/Berlin" (for every space). The change was made but could not be logged."#;
    assert_eq!((text, failed), (format!("{kept} Not everything was saved: {CITY_NOT_SAVED}"), true));
    assert_eq!(read_back(&env).await["timezone"], json!("Europe/Berlin"));
    assert!(cards(&env).await.is_empty());
}

/// The notification choices are one setting to a bot, so half of them can't be left behind.
#[tokio::test]
async fn a_bots_notification_change_that_wasnt_saved_changed_nothing() {
    let env = with_old_notify_settings().await;
    let before = read_back(&env).await["notify_on"].clone();
    block_writes(&env, &[NOTIFY_KNOWN_SETTING]).await;

    let answer = bot_changes(&env, json!({"notify_on": ["approval_needed"]})).await;
    let error = "Nothing was changed: Could not save your notification settings. Check free disk space, then save again.";
    assert_eq!(answer, (error.to_string(), true));
    assert_eq!(read_back(&env).await["notify_on"], before);
    assert!(cards(&env).await.is_empty());
}

/// A time zone that can't be read again shows as "not set": that must not pass for "nothing was changed".
#[tokio::test]
async fn a_bot_that_cant_check_what_was_saved_says_so() {
    let env = quiet_setup().await;
    block_writes(&env, &["location"]).await;
    // Not text, so reading it is an error
    let garble = "CREATE TRIGGER garble AFTER INSERT ON settings WHEN NEW.key = 'timezone' BEGIN UPDATE settings SET value = x'ff' WHERE key = 'timezone'; END";
    run_sql(&env, garble).await;

    let turn = bot_turn(&env).await;
    let settings = json!({"settings": {"timezone": "Europe/Berlin", "location": "Berlin"}});
    let answer = bot_tool(&env, &turn, "settings_update", settings).await;
    assert!(env.state.db.get_setting("timezone").await.is_err(), "the time zone can't be read");
    assert_eq!(answer, (format!("It could not be checked whether any of this was saved: {CITY_NOT_SAVED}"), true));
    assert!(cards(&env).await.is_empty());
    let (text, failed) = bot_tool(&env, &turn, "settings_get", json!({})).await;
    assert!(failed && !text.contains("timezone"), "no default in place of the real value: {text}");
}

/// The step's result carries what wasn't saved. It counts as done, and Undo all puts back what was kept.
#[tokio::test]
async fn a_plans_step_that_saved_only_some_settings_says_so() {
    let env = quiet_setup().await;
    // Only the space's guide may propose a plan
    let space = SpaceId::default_space();
    let bot = env.state.db.list_kwants(&space).await.unwrap().remove(0);
    env.state.db.set_setting(&format!("guide:{}", space.as_str()), &bot.id).await.unwrap();
    let turn = bot_turn(&env).await;
    let steps = json!([{"tool": "settings_update", "args": {"settings": {"timezone": "Europe/Berlin", "location": "Berlin"}}}]);
    let (text, failed) = bot_tool(&env, &turn, "plan_propose", json!({"summary": "We moved to Berlin", "steps": steps})).await;
    assert!(!failed, "{text}");
    let id = text.split("plan [").nth(1).and_then(|s| s.split(']').next()).unwrap_or_else(|| panic!("no plan id: {text}"));
    block_writes(&env, &["location"]).await;

    let v = person(&env, &format!("/api/bot-plans/{id}/apply")).await;
    let step = &v["results"][0];
    let reason = step["reason"].as_str().unwrap_or_else(|| panic!("no reason: {v}"));
    assert!(reason.starts_with(r#"Saved timezone = "Europe/Berlin""#), "the result says what was saved: {reason}");
    assert!(reason.ends_with(&format!("Not everything was saved: {CITY_NOT_SAVED}")), "and what wasn't: {reason}");
    assert_eq!(step["status"], json!("applied"), "{v}");
    assert_eq!(read_back(&env).await["timezone"], json!("Europe/Berlin"));

    let v = person(&env, &format!("/api/bot-plans/{id}/undo")).await;
    assert_eq!(v["results"][0]["status"], json!("undone"), "{v}");
    assert_eq!(read_back(&env).await["timezone"], json!(""), "Undo all puts the old one back");
}

/// Guard: when none of it was saved, the answer is the old one and there is no card.
#[tokio::test]
async fn a_bot_that_saved_nothing_still_says_nothing_was_changed() {
    let env = quiet_setup().await;
    block_writes(&env, &["timezone", "location"]).await;
    let answer = bot_changes(&env, json!({"timezone": "Europe/Berlin", "location": "Berlin"})).await;
    let error = "Nothing was changed: Could not save your time zone. Check free disk space, then save again.";
    assert_eq!(answer, (error.to_string(), true));
    assert!(cards(&env).await.is_empty());
}

/// Guard: a database that can write gives the old answer and one card for all of it.
#[tokio::test]
async fn a_bots_change_that_was_saved_answers_as_before() {
    let env = quiet_setup().await;
    let (text, failed) = bot_changes(&env, json!({"timezone": "Europe/Berlin", "location": "Berlin"})).await;
    assert!(!failed && text.starts_with("Saved ") && !text.contains("Not everything"), "{text}");
    let all = cards(&env).await;
    assert_eq!(all.len(), 1, "{all:?}");
    let summary = all[0]["summary"].as_str().unwrap();
    assert!(summary.contains(r#"timezone = "Europe/Berlin""#) && summary.contains(r#"location = "Berlin""#), "{summary}");

    let again = bot_changes(&env, json!({"location": "Berlin"})).await;
    assert_eq!(again, ("Those settings already had those values.".to_string(), false));
    assert_eq!(cards(&env).await.len(), 1);
}
