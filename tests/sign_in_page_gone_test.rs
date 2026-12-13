//! signin-page-gone-closes-ask (Oleks, Dec 9: "when I logged in in browser it still shows that I
//! have to log in"): the person signs in in the browser panel and never presses Done. When the
//! person hands the browser back in the live view, or the panel opens the page, an open sign-in
//! step whose page is on its site and shows no sign-in form any more closes by itself
//! (`resolved_auto`, "The sign-in page is gone in Ben's browser"), its bot carries on, and the same
//! site's other sign-ins in that browser close as after a Done. A page that still shows the form,
//! or another site, leaves the step open. A fake claude CLI on PATH drives the browser through the
//! shell API (curl) to end its turn on the sign-in form, as in `sign_in_wall_test`. Its own test
//! binary: it changes PATH. Skipped when no Chrome or Chromium is installed.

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
use futures::{SinkExt, StreamExt};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{
        human_steps::{HumanStep, HumanStepPlace},
        Database,
    },
    router::LayaRouter,
    sandbox::computer,
    server::{create_router, AppState},
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_tungstenite::{connect_async, tungstenite::{client::IntoClientRequest, Message as WsMessage}};
use tower::ServiceExt;

/// Records its arguments to `$KWNT_TEST_BEHAVE/<bot>.prompt`; with `<bot>.curl` holding a page
/// address, opens it through the browser API from the system prompt, then ends its turn without
/// asking anyone anything.
const FAKE_CLAUDE: &str = r#"#!/bin/sh
case "$1" in
  auth) echo '{"loggedIn":true}'; exit 0 ;;
esac
me=$(printf '%s\n' "$@" | sed -n 's/.*You are \([A-Za-z0-9]*\), .*/\1/p' | head -n 1)
dir="$KWNT_TEST_BEHAVE"
printf '%s\n' "$@" > "$dir/$me.prompt"
if [ -f "$dir/$me.curl" ]; then
  api=$(printf '%s\n' "$@" | sed -n 's/^Browser API: \(http[^ ]*\).*/\1/p' | head -n 1)
  url=$(cat "$dir/$me.curl")
  curl -sS -o /dev/null -w '%{http_code}' -X POST "$api/navigate" -H 'Content-Type: application/json' -d "{\"url\":\"$url\"}" > "$dir/$me.status"
fi
echo '{"type":"result","is_error":false,"num_turns":1,"result":"The page wants a login, so I stopped there."}'
"#;

const LOGIN_PAGE: &str = r#"<!doctype html><html><head><title>Log in</title></head><body>
<form><label>Email <input type="email" name="email"></label>
<label>Password <input type="password" name="password"></label><button>Log in</button></form>
</body></html>"#;

const DASHBOARD: &str = r#"<!doctype html><html><head><title>Your podcasts</title></head><body>
<h1>Your podcasts</h1><p>Episode 9 is ready to publish.</p></body></html>"#;

/// An email-first sign-in (Amazon's, say): an email field and Continue, no password field yet.
const EMAIL_PAGE: &str = r#"<!doctype html><html><head><title>Sign in</title></head><body>
<form><label>Email <input type="email" name="email"></label><button>Continue</button></form>
<p><a href="/account">Log in</a></p><button type="button">Continue with Google</button>
</body></html>"#;

const PLAIN_PAGE: &str = r#"<!doctype html><html><head><title>Prices</title></head><body><h1>Prices</h1></body></html>"#;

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

/// A site with a sign-in: `/account` shows the sign-in form until the `signed=1` cookie is set,
/// then the dashboard; `/signin` sets the cookie and goes back to `/account`, as a real sign-in
/// does. `/plain` has no form; `/email` is an email-first sign-in with no password field.
async fn serve_pages() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut buf = [0u8; 8192];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = request.split_whitespace().nth(1).unwrap_or("/").to_string();
                let signed_in = request.lines().any(|l| l.to_ascii_lowercase().starts_with("cookie:") && l.contains("signed=1"));
                let reply = match path.as_str() {
                    "/signin" => "HTTP/1.1 302 Found\r\nset-cookie: signed=1; Path=/\r\nlocation: /account\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".to_string(),
                    "/account" | "/plain" | "/email" => {
                        let body = match path.as_str() {
                            "/plain" => PLAIN_PAGE,
                            "/email" => EMAIL_PAGE,
                            _ if signed_in => DASHBOARD,
                            _ => LOGIN_PAGE,
                        };
                        format!("HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())
                    }
                    _ => "HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".to_string(),
                };
                let _ = stream.write_all(reply.as_bytes()).await;
            });
        }
    });
    format!("http://127.0.0.1:{port}")
}

struct Env {
    app: Router,
    state: AppState,
    port: u16,
    site: String,
    _chrome: ChromeGuard,
    _tmp: tempfile::TempDir,
}

/// kwnt on a real port (the shell API is curled, the live view is a websocket), with a windowless
/// Chrome as the VM browser and kwnt's own agent tools off (the bot only has curl).
async fn setup() -> Option<Env> {
    behave_dir();
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return None;
    }
    let tmp = tempfile::tempdir().unwrap();
    let profile = tmp.path().join("chrome");
    let (endpoint, _) = computer::ensure_local_chrome(&profile, true).await.expect("Chrome starts");
    let chrome = ChromeGuard(profile);
    std::env::set_var("KWNT_COMPUTER_MODE", "vm");
    let data = tmp.path().join("data");
    let db = Database::init(&data).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let config = Config {
        data_dir: data.clone(),
        port,
        laya_url: "http://127.0.0.1:9".into(),
        browser_cdp_url: Some(endpoint),
        ..Config::default()
    };
    let state = AppState::new(config.clone(), db, ToolRunner::new(data.join("workspace")), PermissionBroker::new(), LayaRouter::new(config.laya_url.clone()));
    let app = create_router(state.clone());
    let served = app.clone();
    tokio::spawn(async move { axum::serve(listener, served).await.unwrap() });
    let env = Env { app, state, port, site: serve_pages().await, _chrome: chrome, _tmp: tmp };
    let (s, v) = call(&env.app, "POST", "/api/settings", Some(json!({"agent_tools": false}))).await;
    assert!(s.is_success(), "{s} {v}");
    Some(env)
}

async fn call(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let req = Request::builder().method(method).uri(uri).header("content-type", "application/json");
    let resp = app.clone().oneshot(req.body(body.map(|v| Body::from(v.to_string())).unwrap_or_else(Body::empty)).unwrap()).await.unwrap();
    let s = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (s, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn add_bot(env: &Env, name: &str) -> String {
    let (s, v) = call(&env.app, "POST", "/api/kwants", Some(json!({"name": name, "title": "Researcher", "persona_prompt": "", "soul": "", "avatar_sprite": "default", "driver_type": "cli", "preferred_model": "claude"}))).await;
    assert!(s.is_success(), "{s} {v}");
    v["id"].as_str().or(v["kwant"]["id"].as_str()).unwrap().to_string()
}

/// Waits until no turn runs (for a while).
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

async fn get_step(env: &Env, id: &str) -> HumanStep {
    env.state.db.get_human_step(id).await.unwrap().unwrap()
}

/// Waits up to 15 s for the step to leave `open`.
async fn closed(env: &Env, id: &str) -> HumanStep {
    for _ in 0..150 {
        let s = get_step(env, id).await;
        if s.status != "open" {
            return s;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    get_step(env, id).await
}

/// The bot's turn ends on the site's sign-in form: kwnt asks the person to sign in on that turn's
/// own job page. Returns the step and its page.
async fn asked_to_sign_in(env: &Env, bot_name: &str) -> (String, HumanStep, String) {
    let bot = add_bot(env, bot_name).await;
    std::fs::write(behave_dir().join(format!("{bot_name}.curl")), format!("{}/account", env.site)).unwrap();
    let (s, v) = call(&env.app, "POST", "/api/chat/send", Some(json!({"kwant_id": bot, "prompt": "publish episode 9", "sender_id": "user"}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    settle(env).await;
    assert_eq!(read(bot_name, "status"), "200", "the bot opened the page");
    let open: Vec<HumanStep> = env.state.db.list_human_steps(Some("open"), None, None).await.unwrap().into_iter().filter(|s| s.kwant_id == bot).collect();
    assert_eq!(open.len(), 1, "{open:?}");
    let page = kwnt::server::browser_pages::job_page_key(&bot, &bot, &bot).unwrap();
    assert_eq!(open[0].page_key.as_deref(), Some(page.as_str()));
    assert_eq!(open[0].kind, "sign_in");
    std::fs::remove_file(behave_dir().join(format!("{bot_name}.prompt"))).unwrap();
    (bot, open[0].clone(), page)
}

type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// Opens the browser panel's live view on `page`.
async fn open_view(env: &Env, bot: &str, page: &str) -> Ws {
    let mut request = format!("ws://127.0.0.1:{}/api/sandbox/{bot}/stream?page={}", env.port, urlencode(page)).into_client_request().unwrap();
    request.headers_mut().insert("Origin", format!("http://127.0.0.1:{}", env.port).parse().unwrap());
    let (mut ws, _) = connect_async(request).await.unwrap();
    assert!(next_message(&mut ws, "frame", |_| true).await.is_some(), "the page is shown");
    ws
}

fn urlencode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

async fn next_message(ws: &mut Ws, kind: &str, matches: impl Fn(&Value) -> bool) -> Option<Value> {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let message = ws.next().await?.ok()?;
            let WsMessage::Text(text) = message else { continue };
            let value: Value = serde_json::from_str(&text).unwrap_or_default();
            assert_ne!(value["type"], "error", "the live view reported an error: {value}");
            if value["type"] == "ping" { ws.send(WsMessage::Text(json!({"action": "pong"}).to_string())).await.ok()?; }
            if value["type"] == "frame" { ws.send(WsMessage::Text(json!({"action": "frame_ack", "id": value["id"]}).to_string())).await.ok()?; }
            if value["type"] == kind && matches(&value) { return Some(value); }
        }
    }).await.ok().flatten()
}

async fn act(ws: &mut Ws, action: Value) {
    ws.send(WsMessage::Text(action.to_string())).await.unwrap();
}

/// The person takes the browser, goes to `url` in it, and the page arrives at `lands`.
async fn person_goes_to(ws: &mut Ws, url: &str, lands: &str) {
    act(ws, json!({"action": "take_control"})).await;
    assert!(next_message(ws, "control", |c| c["active"] == true).await.is_some());
    act(ws, json!({"action": "navigate", "url": url, "id": 1})).await;
    let at = |l: &Value| l["url"].as_str().is_some_and(|u| u == lands);
    assert!(next_message(ws, "location", at).await.is_some(), "the page went to {lands}");
}

async fn hand_back(ws: &mut Ws) {
    act(ws, json!({"action": "release_control"})).await;
    assert!(next_message(ws, "control", |c| c["active"] == false).await.is_some(), "handed back");
}

/// The chat line kwnt left for a step it closed: its text and meta.
async fn closed_line(env: &Env, chat: &str, step: &str) -> Option<(String, Value)> {
    env.state.db.list_messages(chat, 100).await.unwrap().into_iter().find_map(|m| {
        let meta: Value = serde_json::from_str(m.meta.as_deref()?).ok()?;
        (m.sender_role == "system" && meta["kind"] == "human_step_reply" && meta["human_step_id"] == step).then_some((m.text, meta))
    })
}

/// Waits up to 10 s for [`closed_line`]. kwnt saves the step's new status first and writes the
/// line after it (`close_with`, then `say_closed`, off the live view's path), so a test that saw the
/// status change can read the chat before the line is there.
async fn waits_for_closed_line(env: &Env, chat: &str, step: &str) -> Option<(String, Value)> {
    for _ in 0..100 {
        if let Some(line) = closed_line(env, chat, step).await {
            return Some(line);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    closed_line(env, chat, step).await
}

async fn waits_for_prompt(bot: &str, contains: &str) -> String {
    for _ in 0..300 {
        let prompt = read(bot, "prompt");
        if prompt.contains(contains) {
            return prompt;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    read(bot, "prompt")
}

/// Oleks's case: Ben's turn ended on the sign-in form, the person signs in in the browser panel and
/// hands the browser back without pressing Done. The ask closes by itself with why, Ben carries on,
/// and Cleo's ask for the same site in the same browser closes too (part 1's siblings).
#[tokio::test]
async fn signing_in_and_handing_back_closes_the_ask_and_its_same_site_siblings() {
    let Some(env) = setup().await else { return };
    let (bot, step, page) = asked_to_sign_in(&env, "Ben").await;
    // Cleo asked for the same site in Ben's browser (a team's shared browser), in her own chat
    let cleo = add_bot(&env, "Cleo").await;
    let place = HumanStepPlace {
        kwant_id: cleo.clone(),
        direct_kwant_id: Some(cleo.clone()),
        turn_id: Some("cleo-ended-turn".into()),
        sandbox_target: Some(bot.clone()),
        ..Default::default()
    };
    let other_login = format!("{}/account?from=cleo", env.site);
    let (sibling, created, _) = env.state.db.create_human_step_with_card(&place, "sign_in", "Cleo needs you to sign in", Some(&other_login), None, "bot", |_| None).await.unwrap();
    assert!(created);

    let mut ws = open_view(&env, &bot, &page).await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(get_step(&env, &step.id).await.status, "open", "the panel opened on the form: still open");
    person_goes_to(&mut ws, &format!("{}/signin", env.site), &format!("{}/account", env.site)).await;
    hand_back(&mut ws).await;

    let s = closed(&env, &step.id).await;
    assert_eq!(s.status, "resolved_auto", "{s:?}");
    assert_eq!(s.closed_reason.as_deref(), Some("The sign-in page is gone in Ben's browser"));
    // the line comes after the status, and the card is updated before the line: wait for the line
    let (text, meta) = waits_for_closed_line(&env, &bot, &step.id).await.expect("a line in Ben's chat says why");
    assert_eq!(text, "The sign-in page is gone in Ben's browser");
    assert_eq!((meta["status"].as_str(), meta["closed_reason"].as_str()), (Some("resolved_auto"), Some(text.as_str())));
    // the card says it too
    let card = env.state.db.get_message(s.message_id.as_deref().unwrap()).await.unwrap().unwrap();
    let card_meta: Value = serde_json::from_str(card.meta.as_deref().unwrap()).unwrap();
    assert_eq!(card_meta["status"], "resolved_auto");

    // Ben carries on, told why
    let prompt = waits_for_prompt("Ben", "[The sign-in page is gone from your browser").await;
    assert!(prompt.contains("Why: The sign-in page is gone in Ben's browser"), "{prompt}");
    assert!(prompt.contains("If it still asks you to sign in, ask again"), "{prompt}");

    // Cleo's ask for the same site closed as after a Done, and Cleo carries on too
    let sib = closed(&env, &sibling.id).await;
    assert_eq!(sib.status, "done", "{sib:?}");
    assert_eq!(sib.closed_reason.as_deref(), Some("You signed in for Ben"));
    let cleo_prompt = waits_for_prompt("Cleo", "[The person signed in to this site in your browser for another step").await;
    assert!(cleo_prompt.contains("Why: You signed in for Ben"), "{cleo_prompt}");

    ws.close(None).await.unwrap();
    settle(&env).await;
    // Ben's new turn opened the dashboard (signed in): nothing new is asked
    let open = env.state.db.list_human_steps(Some("open"), None, None).await.unwrap();
    assert!(open.is_empty(), "{open:?}");
}

/// Handing back on a page that still shows the form, or on another site, leaves the ask open and
/// starts no turn.
#[tokio::test]
async fn handing_back_on_the_form_or_another_site_keeps_the_ask_open() {
    let Some(env) = setup().await else { return };
    let (bot, step, page) = asked_to_sign_in(&env, "Dora").await;
    let mut ws = open_view(&env, &bot, &page).await;

    // still on the sign-in form
    act(&mut ws, json!({"action": "take_control"})).await;
    assert!(next_message(&mut ws, "control", |c| c["active"] == true).await.is_some());
    hand_back(&mut ws).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(get_step(&env, &step.id).await.status, "open", "the form is still there");

    // on another site without a form (Chrome sends any *.localhost name to this machine)
    let elsewhere = format!("{}/plain", env.site.replace("127.0.0.1", "elsewhere.localhost"));
    person_goes_to(&mut ws, &elsewhere, &elsewhere).await;
    hand_back(&mut ws).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    let s = get_step(&env, &step.id).await;
    assert_eq!((s.status.as_str(), s.closed_reason.as_deref()), ("open", None), "another site says nothing about this one");
    assert!(closed_line(&env, &bot, &step.id).await.is_none());
    assert!(read("Dora", "prompt").is_empty(), "no turn started: {}", read("Dora", "prompt"));
    ws.close(None).await.unwrap();
}

/// The person signed in on the page earlier and closed the panel without pressing Done or handing
/// back. Opening the panel on that page again closes the ask by itself.
#[tokio::test]
async fn opening_the_panel_on_a_signed_in_page_closes_its_ask() {
    let Some(env) = setup().await else { return };
    let (bot, step, page) = asked_to_sign_in(&env, "Eve").await;
    let ctrl = env.state.browser_controllers.lock().await.get(&page).cloned().expect("the job page's browser");
    ctrl.navigate_unlocked(&format!("{}/signin", env.site)).await.unwrap();
    assert_eq!(get_step(&env, &step.id).await.status, "open", "nothing looked at the page yet");

    let mut ws = open_view(&env, &bot, &page).await;
    let s = closed(&env, &step.id).await;
    assert_eq!(s.status, "resolved_auto", "{s:?}");
    assert_eq!(s.closed_reason.as_deref(), Some("The sign-in page is gone in Eve's browser"));
    let prompt = waits_for_prompt("Eve", "[The sign-in page is gone from your browser").await;
    assert!(prompt.contains("Why: The sign-in page is gone in Eve's browser"), "{prompt}");
    ws.close(None).await.unwrap();
    settle(&env).await;
}

/// Rigel's QA of #2007: a bot asked the person to sign in on an email-first page, which shows no
/// password field. Opening the panel and handing back there must not close the ask before the
/// person signs in. Once kwnt has seen the sign-in form on its page, signing in and handing back
/// closes it as for kwnt's own asks.
#[tokio::test]
async fn a_bots_ask_on_a_page_with_no_password_field_waits_until_its_form_was_seen() {
    let Some(env) = setup().await else { return };
    let bot = add_bot(&env, "Finn").await;
    let email = format!("{}/email", env.site);
    std::fs::write(behave_dir().join("Finn.curl"), &email).unwrap();
    let (s, v) = call(&env.app, "POST", "/api/chat/send", Some(json!({"kwant_id": bot, "prompt": "upload the book", "sender_id": "user"}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    settle(&env).await;
    assert_eq!(read("Finn", "status"), "200", "the bot opened the page");
    let page = kwnt::server::browser_pages::job_page_key(&bot, &bot, &bot).unwrap();
    assert!(env.state.db.list_human_steps(Some("open"), None, None).await.unwrap().is_empty(), "no password field: kwnt asked nothing");
    std::fs::remove_file(behave_dir().join("Finn.prompt")).unwrap();
    // the bot's own ask (request_human_step), on its job page
    let place = HumanStepPlace {
        kwant_id: bot.clone(),
        direct_kwant_id: Some(bot.clone()),
        turn_id: Some("finn-ended-turn".into()),
        sandbox_target: Some(bot.clone()),
        page_key: Some(page.clone()),
        ..Default::default()
    };
    let (step, created, _) = env.state.db.create_human_step_with_card(&place, "sign_in", "Finn needs you to sign in", Some(&email), None, "bot", |_| None).await.unwrap();
    assert!(created);
    assert_eq!(step.source, "bot");

    // the panel opens on the email page, the person takes the browser and hands it back there
    let mut ws = open_view(&env, &bot, &page).await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(get_step(&env, &step.id).await.status, "open", "opening the panel on an email-first page closes nothing");
    act(&mut ws, json!({"action": "take_control"})).await;
    assert!(next_message(&mut ws, "control", |c| c["active"] == true).await.is_some());
    hand_back(&mut ws).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    let s = get_step(&env, &step.id).await;
    assert_eq!((s.status.as_str(), s.closed_reason.as_deref()), ("open", None), "handing back on it closes nothing");
    assert!(closed_line(&env, &bot, &step.id).await.is_none());
    assert!(read("Finn", "prompt").is_empty(), "no turn started: {}", read("Finn", "prompt"));

    // the password form comes up and the person hands back on it: still open, the form was seen
    person_goes_to(&mut ws, &format!("{}/account", env.site), &format!("{}/account", env.site)).await;
    hand_back(&mut ws).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(get_step(&env, &step.id).await.status, "open", "the form is there");

    // the person signs in and hands back: the ask closes by itself and Finn carries on
    person_goes_to(&mut ws, &format!("{}/signin", env.site), &format!("{}/account", env.site)).await;
    hand_back(&mut ws).await;
    let s = closed(&env, &step.id).await;
    assert_eq!(s.status, "resolved_auto", "{s:?}");
    assert_eq!(s.closed_reason.as_deref(), Some("The sign-in page is gone in Finn's browser"));
    let prompt = waits_for_prompt("Finn", "[The sign-in page is gone from your browser").await;
    assert!(prompt.contains("Why: The sign-in page is gone in Finn's browser"), "{prompt}");
    ws.close(None).await.unwrap();
    settle(&env).await;
}
