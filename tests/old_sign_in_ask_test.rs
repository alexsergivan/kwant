//! old-sign-in-ask-lets-go: a bot asked for a sign-in, the person typed in the chat instead of
//! pressing Done, and the bot's browser page stayed held for days. When the bot that asked uses its
//! browser again and the ask is at least 30 minutes old, no turn waits on it and the person isn't on
//! the page, the ask closes with why, the call runs, and the bot is told to ask again if the site
//! still wants it. No new turn starts. Anything else still refuses the call, and the refusal names
//! the step's kind, site and time. Asked again, the person gets a new card but no second push.
//!
//! A card asked for one job may be answered when the bot is stuck on a newer one: the turn its Done
//! starts carries on with the newest job the card blocked.
//!
//! What kwnt does ahead while the person is away changes neither: the card stays, and so does the job.
//!
//! A bot reaches its browser two ways, its own tools and the browser address in its prompt (curl);
//! both are here. The parts that open a page run a windowless Chrome and are skipped when none is
//! installed. A fake claude CLI on PATH counts its runs, so a turn kwnt started would show. Its own
//! test binary: it changes PATH.

#[path = "support/skip.rs"]
mod skip;

#[path = "common/exe.rs"]
mod exe;
#[path = "support/chrome_guard.rs"]
mod chrome_guard;

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use chrome_guard::ChromeGuard;
use chrono::{Duration as Ago, Utc};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{
        continuity::RunningTurn,
        human_steps::{HumanStep, HumanStepPlace},
        spaces::SpaceId,
        Database,
    },
    drivers::events::RuntimeEvent,
    router::LayaRouter,
    sandbox::{computer, BrowserController},
    server::{
        browser_pages::job_page_key,
        continuity::{SelfScope, TurnOrigin},
        create_router, mcp_runtime,
        routes::HELD_FOR_PERSON,
        work_ahead,
        AppState,
    },
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::future::Future;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tower::ServiceExt;

/// Adds a line to `$KWNT_TEST_BEHAVE/<bot>.runs` and keeps its arguments (`.prompt`); with
/// `<bot>.curl` holding a page address, opens it through the browser address in its prompt and
/// keeps the answer (`.status`, `.body`). While `<bot>.hold` is there, it works on (2 minutes at most).
const FAKE_CLAUDE: &str = r#"#!/bin/sh
case "$1" in
  auth) echo '{"loggedIn":true}'; exit 0 ;;
esac
me=$(printf '%s\n' "$@" | sed -n 's/.*You are \([A-Za-z0-9]*\), .*/\1/p' | head -n 1)
dir="$KWNT_TEST_BEHAVE"
echo run >> "$dir/$me.runs"
printf '%s\n' "$@" > "$dir/$me.prompt"
if [ -f "$dir/$me.curl" ]; then
  api=$(printf '%s\n' "$@" | sed -n 's/^Browser API: \(http[^ ]*\).*/\1/p' | head -n 1)
  url=$(cat "$dir/$me.curl")
  curl -sS -o "$dir/$me.body" -w '%{http_code}' -X POST "$api/navigate" -H 'Content-Type: application/json' -d "{\"url\":\"$url\"}" > "$dir/$me.status"
fi
i=0
while [ -f "$dir/$me.hold" ] && [ $i -lt 1200 ]; do sleep 0.1; i=$((i+1)); done
echo '{"type":"result","is_error":false,"num_turns":1,"result":"That is all for now."}'
"#;

const LOGIN_PAGE: &str = r#"<!doctype html><html><head><title>Log in</title></head><body>
<form><label>Email <input type="email" name="email"></label>
<label>Password <input type="password" name="password"></label><button>Log in</button></form>
</body></html>"#;

const PLAIN_PAGE: &str = r#"<!doctype html><html><head><title>Prices</title></head><body><h1>Prices</h1></body></html>"#;

/// What the bot wrote when it asked, and the rest of the address: neither may be in a refusal.
const ASK_WORDS: &str = "Zebra needs you to sign in";
const ASK_URL: &str = "https://www.example.com/quiet-path/login";

fn behave_dir() -> &'static PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let root = tempfile::tempdir().unwrap().keep();
        let (bin, behave) = (root.join("bin"), root.join("behave"));
        for d in [&bin, &behave] {
            std::fs::create_dir_all(d).unwrap();
        }
        exe::write_executable(bin.join("claude"), FAKE_CLAUDE);
        std::env::set_var("KWNT_TEST_BEHAVE", &behave);
        std::env::set_var("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()));
        behave
    })
}

fn read(bot: &str, what: &str) -> String {
    std::fs::read_to_string(behave_dir().join(format!("{bot}.{what}"))).unwrap_or_default()
}

/// How many turns of `bot` its CLI ran.
fn runs(bot: &str) -> usize {
    read(bot, "runs").lines().count()
}

/// `/account` is a sign-in form, anything else a page without one.
async fn serve_pages() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut buf = [0u8; 8192];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]).to_string();
                let body = if request.split_whitespace().nth(1) == Some("/account") { LOGIN_PAGE } else { PLAIN_PAGE };
                let reply = format!("HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
                let _ = stream.write_all(reply.as_bytes()).await;
            });
        }
    });
    format!("http://127.0.0.1:{port}")
}

struct Env {
    app: Router,
    state: AppState,
    site: String,
    data: PathBuf,
    _chrome: Option<ChromeGuard>,
    _tmp: tempfile::TempDir,
}

/// kwnt on a real port, with a windowless Chrome as its bots' browser when `chrome`. `None` when
/// Chrome is wanted and not installed.
async fn setup(chrome: bool) -> Option<Env> {
    behave_dir();
    if chrome && computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return None;
    }
    std::env::set_var("KWNT_COMPUTER_MODE", "vm");
    let tmp = tempfile::tempdir().unwrap();
    let (endpoint, guard) = if chrome {
        let profile = tmp.path().join("chrome");
        let (endpoint, _) = computer::ensure_local_chrome(&profile, true).await.expect("Chrome starts");
        (endpoint, Some(ChromeGuard(profile)))
    } else {
        ("http://127.0.0.1:9".to_string(), None)
    };
    let data = tmp.path().join("data");
    let db = Database::init(&data).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let config = Config {
        data_dir: data.clone(),
        port: listener.local_addr().unwrap().port(),
        laya_url: "http://127.0.0.1:9".into(),
        browser_cdp_url: Some(endpoint),
        ..Config::default()
    };
    let state = AppState::new(config.clone(), db, ToolRunner::new(data.join("workspace")), PermissionBroker::new(), LayaRouter::new(config.laya_url.clone()));
    let app = create_router(state.clone());
    let served = app.clone();
    tokio::spawn(async move { axum::serve(listener, served).await.unwrap() });
    Some(Env { app, state, site: serve_pages().await, data, _chrome: guard, _tmp: tmp })
}

async fn request(env: &Env, method: &str, uri: &str, body: Value) -> (StatusCode, Value) {
    let req = Request::builder().method(method).uri(uri).header("content-type", "application/json").body(Body::from(body.to_string())).unwrap();
    let resp = env.app.clone().oneshot(req).await.unwrap();
    let s = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (s, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn add_bot(env: &Env, name: &str) -> String {
    let (s, v) = request(env, "POST", "/api/kwants", json!({"name": name, "title": "Researcher", "persona_prompt": "", "soul": "", "avatar_sprite": "default", "driver_type": "cli", "preferred_model": "claude"})).await;
    assert!(s.is_success(), "{s} {v}");
    v["id"].as_str().or(v["kwant"]["id"].as_str()).unwrap().to_string()
}

/// Waits until no turn has run for a second.
async fn settle(env: &Env) {
    let mut quiet = 0;
    for _ in 0..600 {
        quiet = if env.state.turns.active_turns().is_empty() { quiet + 1 } else { 0 };
        if quiet >= 10 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the turn never ended");
}

/// The person writes to `bot` in its own chat, and its turn ends.
async fn person_writes(env: &Env, bot: &str, text: &str) {
    let (s, v) = request(env, "POST", "/api/chat/send", json!({"kwant_id": bot, "prompt": text, "sender_id": "user"})).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    settle(env).await;
}

fn direct(bot: &str) -> TurnOrigin {
    TurnOrigin { direct_kwant_id: Some(bot.into()), ..Default::default() }
}

/// A turn of `bot` in the chat `origin`, on its own browser: its token for kwnt's tools.
async fn turn(env: &Env, bot: &str, turn_id: &str, origin: TurnOrigin) -> String {
    let bot = env.state.db.get_kwant(bot).await.unwrap().unwrap();
    let scope = SelfScope {
        kwant_id: bot.id.clone(),
        kwant_name: bot.name.clone(),
        origin: Some(origin),
        cancel: Some(tokio_util::sync::CancellationToken::new()),
        turn_id: Some(turn_id.into()),
        sandbox_target: Some(bot.id.clone()),
        ..Default::default()
    };
    mcp_runtime::prepare_turn_with_self(&env.state, &bot, Some(turn_id.into()), None, Some(scope)).await.unwrap().1
}

/// Calls one of kwnt's tools as the CLI would: all the answer's text, and whether it is an error.
async fn tool(app: &Router, token: &str, name: &str, args: Value) -> (String, bool) {
    let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args}});
    let req = Request::builder()
        .method("POST")
        .uri("/api/mcp/self")
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::from(body.to_string()))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    let v: Value = serde_json::from_slice(&to_bytes(resp.into_body(), usize::MAX).await.unwrap()).unwrap();
    let texts: Vec<&str> = v["result"]["content"].as_array().into_iter().flatten().filter_map(|b| b["text"].as_str()).collect();
    (texts.join("\n"), v["result"]["isError"].as_bool().unwrap_or(false))
}

/// A step `bot` asked for on `page` of its own browser, in its own chat, by a turn that is over.
async fn asked(env: &Env, bot: &str, page: &str, kind: &str) -> HumanStep {
    asked_at(env, bot, page, kind, ASK_URL).await
}

async fn asked_at(env: &Env, bot: &str, page: &str, kind: &str, url: &str) -> HumanStep {
    let place = HumanStepPlace {
        kwant_id: bot.into(),
        direct_kwant_id: Some(bot.into()),
        // a turn has one open step at most, so every ask here has its own
        turn_id: Some(format!("ended-{bot}-{kind}-{url}")),
        sandbox_target: Some(kwnt::server::browser_pages::page_team(page).into()),
        page_key: Some(page.into()),
        ..Default::default()
    };
    let (step, created, _) = env.state.db.create_human_step_with_card(&place, kind, ASK_WORDS, Some(url), None, "bot", |_| None).await.unwrap();
    assert!(created);
    step
}

async fn database(env: &Env) -> sqlx::SqlitePool {
    sqlx::SqlitePool::connect(&format!("sqlite://{}", env.data.join("kwnt.db").display())).await.unwrap()
}

/// Moves the ask `ago` into the past.
async fn make_old(env: &Env, step: &str, ago: Ago) {
    let pool = database(env).await;
    let done = sqlx::query("UPDATE human_steps SET created_at = ? WHERE id = ?").bind(Utc::now() - ago).bind(step).execute(&pool).await.unwrap();
    assert_eq!(done.rows_affected(), 1);
    pool.close().await;
}

/// Bots without kwnt's tools use the browser address in their prompt.
async fn no_agent_tools(env: &Env) {
    let (s, v) = request(env, "POST", "/api/settings", json!({"agent_tools": false})).await;
    assert!(s.is_success(), "{s} {v}");
}

/// The person answers the card (`done` or `decline`), and the turn that starts ends.
async fn answers(env: &Env, step: &str, how: &str) -> Value {
    let (s, v) = request(env, "POST", &format!("/api/human-steps/{step}/{how}"), json!({})).await;
    assert_eq!((s, v["resumed"].as_str()), (StatusCode::OK, Some("new_turn")), "{v}");
    settle(env).await;
    v
}

/// `name` uses its browser in `turn`, and the call is refused.
async fn is_refused_in(name: &str, turn: impl Future<Output = ()>) {
    let page = behave_dir().join(format!("{name}.curl"));
    std::fs::write(&page, "https://example.org/").unwrap();
    // an earlier turn's answer doesn't count
    let _ = std::fs::remove_file(behave_dir().join(format!("{name}.status")));
    turn.await;
    assert_eq!(read(name, "status"), "409", "the card holds the page: {}", read(name, "body"));
    std::fs::remove_file(page).unwrap();
}

/// The person asks `bot` for `job`, and its browser call is refused.
async fn asks_for_a_blocked_job(env: &Env, bot: &str, name: &str, job: &str) {
    is_refused_in(name, person_writes(env, bot, job)).await;
}

/// kwnt lets `bot` work ahead in its own chat while the person is away, from start to end.
async fn works_ahead(env: &Env, bot: &str) {
    let lead = env.state.db.get_kwant(bot).await.unwrap().unwrap();
    let space = SpaceId::new(&lead.space_id);
    let row = env.state.db.start_work_ahead_run(&space, bot, bot, "2026-12-24").await.unwrap();
    let chat = work_ahead::Candidate { context_id: bot.into(), channel_id: None, thread_id: None, lead, space, quiet_hours: 3 };
    Box::pin(work_ahead::run(&env.state, chat, row)).await;
}

/// The token for kwnt's tools of the turn `bot` is in, once its CLI has started for the `run`th time.
async fn token_in_run(env: &Env, bot: &str, name: &str, run: usize) -> String {
    for _ in 0..300 {
        if runs(name) == run {
            let live: Vec<String> = env.state.turns.active_turns().into_iter().map(|t| t.turn_id).collect();
            let of_turn = |s: &SelfScope| s.kwant_id == bot && s.turn_id.as_ref().is_some_and(|id| live.contains(id));
            let found = env.state.self_tools.lock().await.iter().find(|(_, s)| of_turn(s)).map(|(token, _)| token.clone());
            if let Some(token) = found {
                return token;
            }
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("{name}'s turn never started");
}

/// What the last turn of `bot` was told to carry on with, from there to the end of its prompt.
fn told_to_carry_on_with(bot: &str) -> String {
    let prompt = read(bot, "prompt");
    let (news, job) = prompt.split_once("The job to carry on with, as it was asked:\n").unwrap_or_else(|| panic!("names no newer job: {prompt}"));
    assert!(news.contains(ASK_WORDS), "the card's own words come first: {news}");
    job.to_string()
}

async fn get_step(env: &Env, id: &str) -> HumanStep {
    env.state.db.get_human_step(id).await.unwrap().unwrap()
}

async fn open_steps(env: &Env, bot: &str) -> Vec<HumanStep> {
    env.state.db.list_human_steps(Some("open"), None, None).await.unwrap().into_iter().filter(|s| s.kwant_id == bot).collect()
}

/// kwnt's lines in `chat` for the closed step.
async fn closed_lines(env: &Env, chat: &str, step: &str) -> Vec<String> {
    let of_step = |m: &kwnt::db::models::Message| {
        let meta: Value = m.meta.as_deref().and_then(|t| serde_json::from_str(t).ok()).unwrap_or_default();
        m.sender_role == "system" && meta["kind"] == "human_step_reply" && meta["human_step_id"] == step && meta["status"] == "resolved_auto"
    };
    env.state.db.list_messages(chat, 100).await.unwrap().into_iter().filter(of_step).map(|m| m.text).collect()
}

type Events = tokio::sync::broadcast::Receiver<RuntimeEvent>;

/// The browser-step cards shown and pushes sent since the last look.
fn cards_and_pushes(events: &mut Events) -> (usize, usize) {
    use tokio::sync::broadcast::error::TryRecvError;
    let (mut cards, mut pushes) = (0, 0);
    loop {
        match events.try_recv() {
            Ok(e) => match e.unscoped() {
                RuntimeEvent::HumanStepUpdated { step } if step["status"] == "open" => cards += 1,
                RuntimeEvent::Notify { kind, .. } if kind == "human_step" => pushes += 1,
                _ => {}
            },
            Err(TryRecvError::Lagged(n)) => panic!("{n} events were missed"),
            Err(_) => return (cards, pushes),
        }
    }
}

async fn controller(env: &Env, page: &str) -> BrowserController {
    env.state.browser_controllers.lock().await.get(page).cloned().unwrap_or_else(|| panic!("no browser on {page}"))
}

/// The refusal says what the step is, where and when, and nothing the bot wrote.
fn names_the_step(text: &str, what: &str) {
    assert!(text.contains(what), "{text}");
    assert!(text.contains("Done or Skip"), "{text}");
    for private in ["quiet-path", "Zebra", "login", "https:"] {
        assert!(!text.contains(private), "says {private:?}: {text}");
    }
}

/// The report: a bot asks for a sign-in in a channel, its wait ends, and the person types instead of
/// pressing Done. The bot works in a thread meanwhile. Days later its turn in the channel opens a
/// page: it runs, the ask closes with why, and no turn is started for it.
#[tokio::test]
async fn a_bot_gets_its_browser_back_from_an_old_sign_in_ask() {
    let Some(env) = setup(true).await else { return };
    let bot = add_bot(&env, "Ben").await;
    let (s, v) = request(&env, "POST", "/api/channels", json!({"name": "desk", "member_kwants": [bot]})).await;
    assert!(s.is_success(), "{s} {v}");
    let channel = v["id"].as_str().or(v["channel"]["id"].as_str()).unwrap().to_string();
    let page = job_page_key(&bot, &bot, &channel).unwrap();
    let in_channel = || TurnOrigin { channel_id: Some(channel.clone()), ..Default::default() };
    env.state.human_steps.set_wait(Duration::from_millis(200));

    let first = turn(&env, &bot, "turn-1", in_channel()).await;
    let (text, failed) = tool(&env.app, &first, "browser_open", json!({"url": format!("{}/account", env.site)})).await;
    assert!(!failed, "{text}");
    let (text, failed) = tool(&env.app, &first, "request_human_step", json!({"kind": "sign_in", "reason": "Please sign in", "url": format!("{}/account", env.site)})).await;
    assert!(!failed && text.contains("hasn't done the step yet"), "{text}");
    let step = open_steps(&env, &bot).await.remove(0);
    assert_eq!(step.page(), Some(page.as_str()));

    person_writes(&env, &bot, "I'm signed in, go on").await;
    let before = runs("Ben");
    let thread = env.state.db.create_thread(&bot, "Prices", "chat", None, "user").await.unwrap().id;
    let other = turn(&env, &bot, "turn-2", TurnOrigin { thread_id: Some(thread), ..Default::default() }).await;
    let (text, failed) = tool(&env.app, &other, "browser_open", json!({"url": format!("{}/plain", env.site)})).await;
    assert!(!failed, "{text}");
    make_old(&env, &step.id, Ago::days(3)).await;
    // the person's own route never closes an ask
    let (s, v) = request(&env, "POST", &format!("/api/sandbox/{}/navigate", page.replace('#', "%23")), json!({"url": format!("{}/plain", env.site)})).await;
    assert_eq!((s, v["error"].as_str()), (StatusCode::CONFLICT, Some(HELD_FOR_PERSON)));
    assert_eq!(get_step(&env, &step.id).await.status, "open", "another page and the person's route leave it");

    let later = turn(&env, &bot, "turn-3", in_channel()).await;
    let (text, failed) = tool(&env.app, &later, "browser_open", json!({"url": format!("{}/plain", env.site)})).await;
    assert!(!failed, "{text}");
    assert!(text.contains("Prices"), "the page opened: {text}");
    assert!(text.contains("nobody pressed Done on your earlier sign-in ask (for 127.0.0.1, asked 3 days ago)"), "{text}");
    assert!(text.contains("may already be done: look at the page first") && text.contains("ask again with request_human_step"), "{text}");
    let s = get_step(&env, &step.id).await;
    assert_eq!((s.status.as_str(), s.closed_reason.as_deref()), ("resolved_auto", Some("Nobody pressed Done on the sign-in, and Ben is using its browser again")));
    assert_eq!(closed_lines(&env, &channel, &step.id).await, ["Nobody pressed Done on the sign-in, and Ben is using its browser again"], "one line in its chat");
    let card = env.state.db.get_message(s.message_id.as_deref().unwrap()).await.unwrap().unwrap();
    assert!(card.meta.unwrap().contains("\"status\":\"resolved_auto\""), "the card is closed too");

    // told once
    let (text, failed) = tool(&env.app, &later, "browser_page", json!({"full": true})).await;
    assert!(!failed && !text.contains("asked 3 days ago"), "{text}");
    settle(&env).await;
    assert_eq!(runs("Ben"), before, "no turn was started for the closed ask");
}

/// The site still wants the sign-in: the bot asks again in the same turn and a new card appears,
/// without a second push.
#[tokio::test]
async fn the_bot_can_ask_again_in_the_turn_that_closed_its_old_ask() {
    let Some(env) = setup(true).await else { return };
    let bot = add_bot(&env, "Cleo").await;
    let page = job_page_key(&bot, &bot, &bot).unwrap();
    let account = format!("{}/account", env.site);
    env.state.human_steps.set_wait(Duration::from_millis(200));
    let mut events = env.state.event_sender.subscribe();
    let first = turn(&env, &bot, "turn-1", direct(&bot)).await;
    tool(&env.app, &first, "browser_open", json!({"url": account})).await;
    tool(&env.app, &first, "request_human_step", json!({"kind": "sign_in", "reason": "Please sign in", "url": account})).await;
    let old = open_steps(&env, &bot).await.remove(0);
    assert_eq!(cards_and_pushes(&mut events), (1, 1));
    make_old(&env, &old.id, Ago::minutes(31)).await;

    // a picture of the page counts as using the browser
    let later = turn(&env, &bot, "turn-2", direct(&bot)).await;
    let (text, failed) = tool(&env.app, &later, "browser_screenshot", json!({})).await;
    assert!(!failed && text.contains("Screenshot of"), "{text}");
    assert!(text.contains("asked 31 minutes ago"), "{text}");
    assert_eq!(get_step(&env, &old.id).await.status, "resolved_auto");

    let (text, failed) = tool(&env.app, &later, "request_human_step", json!({"kind": "sign_in", "reason": "Please sign in", "url": account})).await;
    assert!(!failed && text.contains("hasn't done the step yet"), "{text}");
    let open = open_steps(&env, &bot).await;
    assert_eq!(open.len(), 1, "{open:?}");
    assert_ne!(open[0].id, old.id, "a new ask");
    assert_eq!(open[0].page(), Some(page.as_str()));
    let cards = env.state.db.list_messages(&bot, 100).await.unwrap().iter().filter(|m| m.text.starts_with("Sign in needed")).count();
    assert_eq!(cards, 2, "with its own card");
    assert_eq!(cards_and_pushes(&mut events), (1, 0), "the person's phone was already told about this site");
    assert!(controller(&env, &page).await.is_held_for_person(), "and the page is the person's again");
}

/// A Done ends it: the next ask for the same site pushes as always.
#[tokio::test]
async fn an_ask_after_a_done_pushes_again() {
    let env = setup(false).await.unwrap();
    let bot = add_bot(&env, "Mo").await;
    env.state.human_steps.set_wait(Duration::from_millis(200));
    let mut events = env.state.event_sender.subscribe();
    for n in 1..=2 {
        let token = turn(&env, &bot, &format!("turn-{n}"), direct(&bot)).await;
        let (text, failed) = tool(&env.app, &token, "request_human_step", json!({"kind": "sign_in", "reason": ASK_WORDS, "url": ASK_URL})).await;
        assert!(!failed && text.contains("hasn't done the step yet"), "{text}");
        assert_eq!(cards_and_pushes(&mut events), (1, 1), "ask {n}");
        let step = open_steps(&env, &bot).await.remove(0);
        answers(&env, &step.id, "done").await;
        let prompt = read("Mo", "prompt");
        assert!(prompt.contains(&format!("Step: {ASK_WORDS}")) && !prompt.contains("Which task:"), "it blocked no newer job: {prompt}");
    }
}

/// The report: a card was opened for one job, and a newer job is blocked by it days later. Done
/// starts one turn, and it carries on with the newer job.
#[tokio::test]
async fn done_on_an_old_card_carries_on_with_the_newer_job_it_blocked() {
    let env = setup(false).await.unwrap();
    no_agent_tools(&env).await;
    let bot = add_bot(&env, "Nia").await;
    person_writes(&env, &bot, "publish part one").await;
    let card = asked(&env, &bot, &job_page_key(&bot, &bot, &bot).unwrap(), "sign_in").await;

    asks_for_a_blocked_job(&env, &bot, "Nia", "publish part two").await;
    assert_eq!(get_step(&env, &card.id).await.status, "open");
    answers(&env, &card.id, "done").await;
    assert_eq!(runs("Nia"), 3, "one turn for each message and one for Done");
    assert!(told_to_carry_on_with("Nia").starts_with("publish part two"), "{}", read("Nia", "prompt"));
}

/// Two jobs were blocked: the newest one wins. Declining the card carries on with it as well.
#[tokio::test]
async fn the_newest_of_two_blocked_jobs_wins() {
    let env = setup(false).await.unwrap();
    no_agent_tools(&env).await;
    let bot = add_bot(&env, "Ola").await;
    let card = asked(&env, &bot, &job_page_key(&bot, &bot, &bot).unwrap(), "sign_in").await;
    asks_for_a_blocked_job(&env, &bot, "Ola", "publish part two").await;
    asks_for_a_blocked_job(&env, &bot, "Ola", "publish part three").await;
    answers(&env, &card.id, "decline").await;
    assert_eq!(runs("Ola"), 3);
    assert!(told_to_carry_on_with("Ola").starts_with("publish part three"), "{}", read("Ola", "prompt"));
}

/// The person is away, their job waits on a sign-in card, and hours later kwnt works ahead in the
/// chat. That turn doesn't get the browser, the card is still there when they come back, and Done
/// carries on with their job.
#[tokio::test]
async fn a_work_ahead_turn_leaves_the_persons_sign_in_card_open() {
    let env = setup(false).await.unwrap();
    let bot = add_bot(&env, "Rae").await;
    let card = asked(&env, &bot, &job_page_key(&bot, &bot, &bot).unwrap(), "sign_in").await;
    no_agent_tools(&env).await;
    asks_for_a_blocked_job(&env, &bot, "Rae", "publish part two").await;
    make_old(&env, &card.id, Ago::hours(3)).await;

    let (s, v) = request(&env, "POST", "/api/settings", json!({"agent_tools": true})).await;
    assert!(s.is_success(), "{s} {v}");
    let hold = behave_dir().join("Rae.hold");
    std::fs::write(&hold, "").unwrap();
    let opens_a_page = async {
        let token = token_in_run(&env, &bot, "Rae", 2).await;
        let answer = tool(&env.app, &token, "browser_open", json!({"url": "https://example.org/"})).await;
        std::fs::remove_file(&hold).unwrap();
        answer
    };
    let ((), (text, failed)) = tokio::join!(works_ahead(&env, &bot), opens_a_page);
    assert!(read("Rae", "prompt").contains("[Work ahead]"), "the call came from the work-ahead turn");
    assert!(failed, "{text}");
    names_the_step(&text, "a sign-in for example.com, asked 3 hours ago");
    assert_eq!(get_step(&env, &card.id).await.status, "open");
    assert!(closed_lines(&env, &bot, &card.id).await.is_empty());

    answers(&env, &card.id, "done").await;
    assert_eq!(runs("Rae"), 3, "the message, the work-ahead turn and Done");
    assert!(told_to_carry_on_with("Rae").starts_with("publish part two"), "{}", read("Rae", "prompt"));
}

/// A card of another kind refuses the work-ahead turn as well. The card still remembers the job the
/// person asked for, not what kwnt tried by itself.
#[tokio::test]
async fn a_refused_work_ahead_turn_keeps_the_job_the_card_remembers() {
    let env = setup(false).await.unwrap();
    no_agent_tools(&env).await;
    let bot = add_bot(&env, "Sia").await;
    let card = asked(&env, &bot, &job_page_key(&bot, &bot, &bot).unwrap(), "other").await;
    asks_for_a_blocked_job(&env, &bot, "Sia", "publish part two").await;
    is_refused_in("Sia", works_ahead(&env, &bot)).await;
    assert!(read("Sia", "prompt").contains("[Work ahead]"), "the call came from the work-ahead turn");
    assert_eq!(get_step(&env, &card.id).await.status, "open");

    answers(&env, &card.id, "done").await;
    assert_eq!(runs("Sia"), 3, "the message, the work-ahead turn and Done");
    assert!(told_to_carry_on_with("Sia").starts_with("publish part two"), "{}", read("Sia", "prompt"));
}

/// Two cards for one site hold the page. One Done closes both, and the job they both blocked is
/// started once.
#[tokio::test]
async fn one_done_on_two_cards_starts_the_blocked_job_once() {
    let env = setup(false).await.unwrap();
    no_agent_tools(&env).await;
    let bot = add_bot(&env, "Pia").await;
    let page = job_page_key(&bot, &bot, &bot).unwrap();
    let card = asked(&env, &bot, &page, "sign_in").await;
    let other = asked_at(&env, &bot, &page, "sign_in", "https://login.example.com/").await;
    asks_for_a_blocked_job(&env, &bot, "Pia", "publish part two").await;
    let v = answers(&env, &card.id, "done").await;
    assert_eq!(v["closed_siblings"], json!([other.id]));
    assert_eq!(runs("Pia"), 2, "one for the message, one for Done");
    assert!(told_to_carry_on_with("Pia").starts_with("publish part two"), "{}", read("Pia", "prompt"));
}

/// A newer turn asks for the same sign-in, gets the old card back and gives up waiting: its job is
/// blocked by the card too.
#[tokio::test]
async fn a_newer_turn_that_asks_for_the_same_sign_in_is_blocked_by_the_old_card() {
    let env = setup(false).await.unwrap();
    let bot = add_bot(&env, "Quin").await;
    env.state.human_steps.set_wait(Duration::from_millis(200));
    for (request, want) in [(Some("publish part two"), "publish part two"), (None, "")] {
        let card = asked(&env, &bot, &job_page_key(&bot, &bot, &bot).unwrap(), "sign_in").await;
        let turn_id = format!("newer-{}", request.is_some());
        let row = RunningTurn { turn_id: turn_id.clone(), kwant_id: bot.clone(), direct_kwant_id: Some(bot.clone()), started_at: Utc::now(), prompt: request.map(String::from), ..Default::default() };
        env.state.db.add_running_turn(&row).await.unwrap();
        let token = turn(&env, &bot, &turn_id, direct(&bot)).await;
        let (text, failed) = tool(&env.app, &token, "request_human_step", json!({"kind": "sign_in", "reason": "Please sign in", "url": ASK_URL})).await;
        assert!(!failed && text.contains("hasn't done the step yet"), "{text}");
        assert_eq!(open_steps(&env, &bot).await.len(), 1, "no second card");
        env.state.db.remove_running_turn(&turn_id).await.unwrap();
        answers(&env, &card.id, "done").await;
        if request.is_some() {
            assert!(told_to_carry_on_with("Quin").starts_with(want), "{}", read("Quin", "prompt"));
        } else {
            let prompt = read("Quin", "prompt");
            assert!(prompt.contains("The newer job is the newest request in this chat."), "{prompt}");
        }
    }
}

/// The browser address in the bot's prompt does the same, in real turns: one turn per message. The
/// job the ask blocked before is the one the bot is in, so closing it starts no turn.
#[tokio::test]
async fn the_bots_own_browser_address_closes_its_old_ask_too() {
    let Some(env) = setup(true).await else { return };
    no_agent_tools(&env).await;
    let bot = add_bot(&env, "Dora").await;
    std::fs::write(behave_dir().join("Dora.curl"), format!("{}/plain", env.site)).unwrap();
    let step = asked(&env, &bot, &job_page_key(&bot, &bot, &bot).unwrap(), "sign_in").await;
    person_writes(&env, &bot, "publish it").await;
    assert_eq!(read("Dora", "status"), "409", "a new ask holds the page");
    names_the_step(&read("Dora", "body"), "a sign-in for example.com, asked ");

    make_old(&env, &step.id, Ago::hours(2)).await;
    person_writes(&env, &bot, "and again").await;
    assert_eq!(read("Dora", "status"), "200", "{}", read("Dora", "body"));
    let body: Value = serde_json::from_str(&read("Dora", "body")).unwrap();
    assert_eq!(body["title"], "Prices");
    assert!(body["notice"].as_str().unwrap_or_default().contains("for example.com, asked 2 hours ago"), "{body}");
    assert_eq!(get_step(&env, &step.id).await.closed_reason.as_deref(), Some("Nobody pressed Done on the sign-in, and Dora is using its browser again"));
    assert_eq!(closed_lines(&env, &bot, &step.id).await.len(), 1);
    settle(&env).await;
    assert_eq!(runs("Dora"), 2, "one turn for each message, none for the closed ask");
}

/// kwnt asks about a sign-in page it finds once in 12 hours. An ask it let go doesn't count: the
/// next turn that ends on the form shows a new card, without a second push.
#[tokio::test]
async fn a_turn_that_ends_on_the_form_again_asks_again() {
    let Some(env) = setup(true).await else { return };
    no_agent_tools(&env).await;
    let bot = add_bot(&env, "Eve").await;
    std::fs::write(behave_dir().join("Eve.curl"), format!("{}/account", env.site)).unwrap();
    let mut events = env.state.event_sender.subscribe();
    person_writes(&env, &bot, "publish it").await;
    let old = open_steps(&env, &bot).await.pop().expect("kwnt asked for the sign-in");
    assert_eq!(old.source, "auto");
    assert_eq!(cards_and_pushes(&mut events), (1, 1));
    make_old(&env, &old.id, Ago::hours(1)).await;
    // typing closes an ask kwnt raised itself; as the bot's own it stays, like it does for a turn
    // the person didn't start
    let pool = database(&env).await;
    sqlx::query("UPDATE human_steps SET source = 'bot' WHERE id = ?").bind(&old.id).execute(&pool).await.unwrap();
    pool.close().await;

    person_writes(&env, &bot, "try again").await;
    assert_eq!(read("Eve", "status"), "200", "{}", read("Eve", "body"));
    assert_eq!(get_step(&env, &old.id).await.status, "resolved_auto");
    let open = open_steps(&env, &bot).await;
    assert_eq!(open.len(), 1, "one new ask: {open:?}");
    assert_ne!(open[0].id, old.id);
    assert_eq!(cards_and_pushes(&mut events), (1, 0), "a card, no second push");
}

/// The person is on the page: watching it, or in control of it. Once they leave, the call runs.
#[tokio::test]
async fn an_old_ask_stays_while_the_person_is_on_the_page() {
    let Some(env) = setup(true).await else { return };
    let bot = add_bot(&env, "Finn").await;
    let page = job_page_key(&bot, &bot, &bot).unwrap();
    let token = turn(&env, &bot, "turn-1", direct(&bot)).await;
    let open = || tool(&env.app, &token, "browser_open", json!({"url": format!("{}/plain", env.site)}));
    let (text, failed) = open().await;
    assert!(!failed, "{text}");
    let step = asked(&env, &bot, &page, "sign_in").await;
    make_old(&env, &step.id, Ago::days(3)).await;
    let ctrl = controller(&env, &page).await;

    let watching = ctrl.watch();
    let (text, failed) = open().await;
    assert!(failed);
    names_the_step(&text, "a sign-in for example.com, asked 3 days ago");
    drop(watching);

    let control = ctrl.take_control().await.expect("the person takes the browser");
    let (text, failed) = open().await;
    assert!(failed);
    names_the_step(&text, "a sign-in for example.com, asked 3 days ago");
    assert_eq!(get_step(&env, &step.id).await.status, "open");
    drop(control);

    let (text, failed) = open().await;
    assert!(!failed, "the person left: {text}");
    assert_eq!(get_step(&env, &step.id).await.status, "resolved_auto");
}

/// An ask a turn waits on is never let go, however old, and neither is one asked 5 minutes ago.
#[tokio::test]
async fn a_waited_on_or_recent_ask_keeps_the_browser() {
    let env = setup(false).await.unwrap();
    let bot = add_bot(&env, "Gus").await;
    let token = turn(&env, &bot, "turn-1", direct(&bot)).await;
    let open = || tool(&env.app, &token, "browser_open", json!({"url": "https://example.org/"}));
    let waiting = {
        let (app, token) = (env.app.clone(), token.clone());
        tokio::spawn(async move { tool(&app, &token, "request_human_step", json!({"kind": "sign_in", "reason": ASK_WORDS, "url": ASK_URL})).await })
    };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    let step = loop {
        if let Some(s) = open_steps(&env, &bot).await.pop().filter(|s| env.state.human_steps.is_waiting(&s.id)) {
            break s;
        }
        assert!(tokio::time::Instant::now() < deadline, "the turn never waited");
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    make_old(&env, &step.id, Ago::days(3)).await;
    let (text, failed) = open().await;
    assert!(failed);
    names_the_step(&text, "a sign-in for example.com, asked 3 days ago");
    assert_eq!(get_step(&env, &step.id).await.status, "open");
    let (s, v) = request(&env, "POST", &format!("/api/human-steps/{}/decline", step.id), json!({})).await;
    assert_eq!((s, v["resumed"].as_str()), (StatusCode::OK, Some("turn")), "its turn was still waiting: {v}");
    waiting.await.unwrap();

    let step = asked(&env, &bot, &job_page_key(&bot, &bot, &bot).unwrap(), "sign_in").await;
    make_old(&env, &step.id, Ago::minutes(5)).await;
    let (text, failed) = open().await;
    assert!(failed);
    names_the_step(&text, "a sign-in for example.com, asked 5 minutes ago");
    // the bot's own browser address says the same
    let (s, v) = request(&env, "POST", &format!("/api/sandbox/{bot}/bot/{bot}/chat/{bot}/act"), json!({"action": "click", "text": "Go"})).await;
    assert_eq!((s, v["error"].as_str()), (StatusCode::CONFLICT, Some(text.as_str())));
    assert_eq!(get_step(&env, &step.id).await.status, "open");
}

/// Only a sign-in is ever let go: a human check, a code or anything else keeps the browser, and
/// keeps an old sign-in on the same page open with it.
#[tokio::test]
async fn any_other_open_step_keeps_the_browser_and_the_sign_in_beside_it() {
    let env = setup(false).await.unwrap();
    for (name, kind, what) in [("Hal", "captcha", "a human check for example.com"), ("Ivy", "two_factor", "a sign-in code for example.com"), ("Jo", "other", "a step only they can do for example.com")] {
        let bot = add_bot(&env, name).await;
        let page = job_page_key(&bot, &bot, &bot).unwrap();
        let token = turn(&env, &bot, &format!("turn-{name}"), direct(&bot)).await;
        let step = asked(&env, &bot, &page, kind).await;
        make_old(&env, &step.id, Ago::days(3)).await;
        let (text, failed) = tool(&env.app, &token, "browser_open", json!({"url": "https://example.org/"})).await;
        assert!(failed, "{kind}");
        names_the_step(&text, &format!("{what}, asked 3 days ago"));

        let sign_in = asked(&env, &bot, &page, "sign_in").await;
        make_old(&env, &sign_in.id, Ago::days(2)).await;
        let (text, failed) = tool(&env.app, &token, "browser_page", json!({})).await;
        assert!(failed, "{kind} and a sign-in");
        names_the_step(&text, &format!("{what}, asked 3 days ago"));
        names_the_step(&text, "a sign-in for example.com, asked 2 days ago");
        for s in [&step, &sign_in] {
            assert_eq!(get_step(&env, &s.id).await.status, "open", "{kind}: all or nothing");
        }
    }
}

/// Bots of a team can share its page. One bot never closes what another asked for there.
#[tokio::test]
async fn another_bots_old_ask_keeps_the_shared_page() {
    let env = setup(false).await.unwrap();
    let (kai, lou) = (add_bot(&env, "Kai").await, add_bot(&env, "Lou").await);
    let step = asked(&env, &lou, &kai, "sign_in").await;
    make_old(&env, &step.id, Ago::days(3)).await;
    let (s, v) = request(&env, "POST", &format!("/api/sandbox/{kai}/bot/{kai}/navigate"), json!({"url": "https://example.org/"})).await;
    assert_eq!(s, StatusCode::CONFLICT);
    let text = v["error"].as_str().unwrap();
    names_the_step(text, "a sign-in for example.com, asked 3 days ago");
    assert!(text.contains("finish your turn without the browser") && !text.contains("you get a new turn"), "Kai isn't the one started again: {text}");
    assert_eq!(get_step(&env, &step.id).await.status, "open");
}
