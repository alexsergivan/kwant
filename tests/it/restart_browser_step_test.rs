//! kwnt restarts while a reply in a person's own chat is in the
//! middle of a browser step. When the browser hadn't answered a step that may reach outside (or
//! answered "busy"), the reply isn't continued and the person is asked once; after any other step it
//! continues by itself, once, as before.

use crate::common::*;
use axum::extract::{ws::Message as Frame, Path, State, WebSocketUpgrade};
use axum::{routing::get, Json, Router};
use futures::StreamExt;
use kwnt::db::continuity::RunningTurn;
use kwnt::db::{waiting::STOPPED, Database};
use kwnt::sandbox::{computer::ComputerMode, service::BrowserService};
use kwnt::server::continuity::SelfScope;
use kwnt::server::{mcp_runtime, parked, routes, step_pass};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;
use tokio::sync::{
    mpsc::{unbounded_channel, UnboundedSender},
    Notify,
};

/// Where kwnt's site rules get the browser's events, and the page they watch.
type Guard = (UnboundedSender<Value>, Value);

/// A DevTools endpoint with one page that shows one button, "Send".
#[derive(Clone, Default)]
pub(crate) struct FakeBrowser {
    targets: Arc<Mutex<Vec<Value>>>,
    /// Its address, once it is served.
    pub(crate) url: Arc<Mutex<String>>,
    /// Overloaded: takes connections, answers nothing.
    pub(crate) busy: Arc<AtomicBool>,
    /// Takes the click on "Send" and never answers it.
    pub(crate) holds_the_click: Arc<AtomicBool>,
    pub(crate) clicked: Arc<AtomicBool>,
    /// The step it takes and never answers: its connection ends instead.
    pub(crate) drops: Arc<Mutex<Option<Dropped>>>,
    /// "Send" is no longer on the page.
    pub(crate) no_button: Arc<AtomicBool>,
    /// Refuses to open a page.
    pub(crate) no_page: Arc<AtomicBool>,
    /// Takes an address to open and never answers it.
    pub(crate) holds_the_address: Arc<AtomicBool>,
    /// An address to open has reached it.
    pub(crate) addressed: Arc<AtomicBool>,
    /// The page goes away as the next step reads it, before the step acts.
    pub(crate) page_vanishes: Arc<AtomicBool>,
    /// The page has no text.
    pub(crate) empty_page: Arc<AtomicBool>,
    /// What has focus, as the payment check describes it. Unset: that can't be read.
    pub(crate) focus: Arc<Mutex<Option<Value>>>,
    /// Where any address it opens redirects to; kwnt's site rules refuse that one.
    pub(crate) redirects_to: Arc<Mutex<Option<String>>>,
    /// The connection kwnt's site rules listen on and the page they watch, once they do.
    guard: Arc<Mutex<Option<Guard>>>,
    refused: Arc<Notify>,
}

/// Which step's connection ends, and whether with a goodbye (a Close frame) or without one.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Dropped {
    Send,
    SendWithClose,
    Scroll,
    /// The text going into a field.
    Insert,
    /// A key press.
    Key,
    /// Reading the page's text.
    Read,
}

fn is_send(cmd: &Value) -> bool {
    let sends = |e: &str| e.ends_with("(\"Send\")") && !e.contains("card_fields");
    cmd["method"] == "Runtime.evaluate" && cmd["params"]["expression"].as_str().is_some_and(sends)
}

/// The payment check's look at "Send".
fn reads_send(cmd: &Value) -> bool {
    cmd["params"]["expression"].as_str().is_some_and(|e| e.contains("card_fields") && e.ends_with("(\"Send\")"))
}

/// The payment check's look at what has focus.
fn reads_focus(cmd: &Value) -> bool {
    cmd["params"]["expression"].as_str().is_some_and(|e| e.contains("card_fields") && e.ends_with("(null)"))
}

impl FakeBrowser {
    async fn hang_while_busy(&self) {
        if self.busy.load(Ordering::SeqCst) {
            tokio::time::sleep(Duration::from_secs(60)).await;
        }
    }

    /// The answer to one command; `None` when it never comes.
    fn answer(&self, cmd: &Value) -> Option<Value> {
        self.addressed.fetch_or(cmd["method"] == "Page.navigate", Ordering::SeqCst);
        if self.busy.load(Ordering::SeqCst) {
            return None;
        }
        Some(match cmd["method"].as_str().unwrap_or_default() {
            "Target.createBrowserContext" => json!({"browserContextId": "context-1"}),
            "Target.createTarget" => {
                let mut targets = self.targets.lock().unwrap();
                let id = format!("page-{}", targets.len() + 1);
                targets.push(json!({"targetId": id, "type": "page", "browserContextId": cmd["params"]["browserContextId"]}));
                json!({"targetId": id})
            }
            "Target.getTargets" => json!({"targetInfos": *self.targets.lock().unwrap()}),
            "Browser.getVersion" => json!({"product": "HeadlessChrome/156"}),
            "Page.getFrameTree" => json!({"frameTree": {"frame": {"id": "frame-1"}}}),
            "Page.createIsolatedWorld" => json!({"executionContextId": 7}),
            "Runtime.evaluate" if is_send(cmd) && self.no_button.load(Ordering::SeqCst) => {
                json!({"result": {"value": {"match": null, "items": [{"label": "Back"}]}}})
            }
            "Runtime.evaluate" if is_send(cmd) => {
                self.clicked.store(true, Ordering::SeqCst);
                if self.holds_the_click.load(Ordering::SeqCst) {
                    return None;
                }
                json!({"result": {"value": {"match": {"label": "Send", "clicked": true}, "items": [{"label": "Send"}]}}})
            }
            "Runtime.evaluate" if reads_send(cmd) => {
                let button = json!({"label": "Send", "kind": "button"});
                json!({"result": {"value": {"url": "https://example.com/", "target": button, "card_fields": 0, "frames": []}}})
            }
            "Runtime.evaluate" if reads_focus(cmd) && self.focus.lock().unwrap().is_some() => {
                json!({"result": {"value": {"url": "https://example.com/", "target": *self.focus.lock().unwrap()}}})
            }
            "Runtime.evaluate" => {
                let text = if self.empty_page.load(Ordering::SeqCst) { "" } else { "A form" };
                json!({"result": {"value": ["https://example.com/", "Example", text, "0,0|", ""]}})
            }
            "Page.navigate" if self.holds_the_address.load(Ordering::SeqCst) => return None,
            "Target.attachToTarget" => json!({"sessionId": "guard"}),
            "Page.captureScreenshot" => json!({"data": "aGVsbG8="}),
            _ => json!({}),
        })
    }

    /// How the connection ends when `cmd` is the step it drops.
    fn dropped(&self, cmd: &Value) -> Option<Dropped> {
        let drops = (*self.drops.lock().unwrap())?;
        if drops == Dropped::Scroll {
            return (cmd["params"]["type"] == "mouseWheel").then_some(drops);
        }
        if drops == Dropped::Insert {
            return (cmd["method"] == "Input.insertText").then_some(drops);
        }
        if drops == Dropped::Key {
            let pressed = cmd["method"] == "Input.dispatchKeyEvent";
            self.clicked.fetch_or(pressed, Ordering::SeqCst);
            return pressed.then_some(drops);
        }
        if drops == Dropped::Read {
            return cmd["params"]["expression"].as_str().is_some_and(|e| e.contains("innerText")).then_some(drops);
        }
        if !is_send(cmd) {
            return None;
        }
        self.clicked.store(true, Ordering::SeqCst);
        Some(drops)
    }

    /// Takes the page away when `cmd` is the read a step makes before it acts.
    fn vanishes(&self, cmd: &Value) -> bool {
        let reads = cmd["params"]["expression"].as_str().is_some_and(|e| e.contains("// The rendered text"));
        let gone = reads && self.page_vanishes.swap(false, Ordering::SeqCst);
        if gone {
            self.targets.lock().unwrap().clear();
        }
        gone
    }

    /// The page kwnt opens redirects: its site rules hear of the new address and refuse it, and
    /// Chrome says so, as the real one does.
    async fn redirect(&self) -> Option<Value> {
        let to = self.redirects_to.lock().unwrap().clone()?;
        let (guard, page) = self.guard.lock().unwrap().clone().expect("the site rules listen");
        let paused = json!({"requestId": "request-1", "frameId": page, "request": {"url": to}});
        guard.send(json!({"method": "Fetch.requestPaused", "sessionId": "guard", "params": paused})).unwrap();
        self.refused.notified().await;
        Some(json!({"errorText": "net::ERR_BLOCKED_BY_CLIENT"}))
    }

    /// Serves it and returns its address.
    async fn serve(&self) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        self.url.lock().unwrap().clone_from(&url);
        let app = Router::new()
            .route("/json/version", get(|State(b): State<FakeBrowser>| async move {
                b.hang_while_busy().await;
                Json(json!({"webSocketDebuggerUrl": "ws://browser:9223/devtools/browser/root"}))
            }))
            .route("/json/list", get(|State(b): State<FakeBrowser>| async move {
                b.hang_while_busy().await;
                let pages: Vec<Value> = b.targets.lock().unwrap().iter().map(|t| {
                    let id = t["targetId"].as_str().unwrap();
                    json!({"type": "page", "id": id, "webSocketDebuggerUrl": format!("ws://browser:9223/devtools/page/{id}")})
                }).collect();
                Json(pages)
            }))
            .route("/devtools/browser/:id", get(commands))
            .route("/devtools/page/:id", get(commands))
            .with_state(self.clone());
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        url
    }
}

async fn commands(State(browser): State<FakeBrowser>, Path(_id): Path<String>, ws: WebSocketUpgrade) -> axum::response::Response {
    ws.on_upgrade(move |mut socket| async move {
        let (events, mut to_send) = unbounded_channel::<Value>();
        loop {
            let text = tokio::select! {
                Some(event) = to_send.recv() => {
                    let _ = socket.send(Frame::Text(event.to_string())).await;
                    continue;
                }
                next = socket.next() => match next {
                    Some(Ok(Frame::Text(text))) => text,
                    _ => break,
                },
            };
            let cmd: Value = serde_json::from_str(&text).unwrap();
            match cmd["method"].as_str() {
                Some("Target.attachToTarget") => *browser.guard.lock().unwrap() = Some((events.clone(), cmd["params"]["targetId"].clone())),
                Some("Fetch.failRequest") => browser.refused.notify_one(),
                _ => {}
            }
            if let Some(how) = browser.dropped(&cmd) {
                if how == Dropped::SendWithClose {
                    let _ = socket.send(Frame::Close(None)).await;
                }
                break;
            }
            if browser.vanishes(&cmd) {
                break;
            }
            if browser.no_page.load(Ordering::SeqCst) && cmd["method"] == "Target.createTarget" {
                let refused = json!({"id": cmd["id"], "error": {"code": -32000, "message": "Failed to open a new tab"}});
                let _ = socket.send(Frame::Text(refused.to_string())).await;
                continue;
            }
            let redirected = if cmd["method"] == "Page.navigate" { browser.redirect().await } else { None };
            let Some(result) = redirected.or_else(|| browser.answer(&cmd)) else { continue };
            if socket.send(Frame::Text(json!({"id": cmd["id"], "result": result}).to_string())).await.is_err() {
                break;
            }
        }
    })
}

const PROMPT: &str = "fill in the form";

/// A reply to bot A's person that is running now, as kwnt records it when it starts.
pub(crate) fn running(env: &Env, turn_id: &str) -> RunningTurn {
    RunningTurn {
        turn_id: turn_id.into(),
        kwant_id: env.a.clone(),
        kwant_name: "Clio".into(),
        direct_kwant_id: Some(env.a.clone()),
        started_at: chrono::Utc::now(),
        asks: Some(true),
        prompt: Some(PROMPT.into()),
        resumed: Some(false),
        ..Default::default()
    }
}

/// kwnt with its bots' browser at `browser`.
pub(crate) async fn env_with(browser: &FakeBrowser) -> Env {
    env_at(browser.serve().await).await
}

/// kwnt with its bots' browser served at `url`.
pub(crate) async fn env_at(url: String) -> Env {
    let env = setup_with(|state| {
        state.browser_service = Arc::new(BrowserService::new(state.config.data_dir.clone(), Some(url)));
        state.job_pages.set_retry_window(Duration::from_millis(1));
    })
    .await;
    // The isolated browser on every platform, never this computer's own
    env.state.browser_service.set_mode(ComputerMode::Vm).await;
    env
}

/// The turn each token is for ([`token_is_for`]).
static TURNS: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(Default::default);

/// Records `turn` as running and returns the token its tools are called with.
pub(crate) async fn start(env: &Env, turn: &RunningTurn) -> String {
    env.state.db.add_running_turn(turn).await.unwrap();
    let bot = env.state.db.get_kwant(&env.a).await.unwrap().unwrap();
    let scope = SelfScope {
        kwant_id: env.a.clone(),
        kwant_name: turn.kwant_name.clone(),
        turn_id: Some(turn.turn_id.clone()),
        sandbox_target: Some(env.a.clone()),
        ..Default::default()
    };
    let token = mcp_runtime::prepare_turn_with_self(&env.state, &bot, Some(turn.turn_id.clone()), None, Some(scope)).await.unwrap().1;
    token_is_for(&token, &turn.turn_id);
    token
}

/// [`browser_tool`] needs the turn a token is for, as kwnt allows a step for its turn.
pub(crate) fn token_is_for(token: &str, turn_id: &str) {
    TURNS.lock().unwrap().insert(token.to_string(), turn_id.to_string());
}

/// The bot's `browser_act` call, as its engine makes it once kwnt allowed it: the answer's text and whether it failed.
pub(crate) async fn act(app: Router, token: String, args: Value) -> (String, bool) {
    browser_tool(app, token, "browser_act", args).await
}

/// [`act`] for any of the bot's browser tools.
pub(crate) async fn browser_tool(app: Router, token: String, name: &str, args: Value) -> (String, bool) {
    if name == "browser_act" {
        let turn = TURNS.lock().unwrap().get(&token).cloned().expect("`token_is_for` knows the turn");
        step_pass::give(&turn, &args);
    }
    call_tool(app, token, name, args).await
}

/// The call alone, as the server gets it.
pub(crate) async fn call_tool(app: Router, token: String, name: &str, args: Value) -> (String, bool) {
    let call = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args}});
    let (status, v) = call_with(&app, "POST", "/api/mcp/self", Some(call), &[("authorization", &format!("Bearer {token}"))]).await;
    assert_eq!(status, 200, "{v}");
    (v["result"]["content"][0]["text"].as_str().unwrap_or_default().to_string(), v["result"]["isError"] == true)
}

pub(crate) fn send() -> Value {
    json!({"action": "click", "text": "Send"})
}

/// What a restart left: the chat's one note with its meta, the parked prompts and the open asks.
pub(crate) struct After {
    text: String,
    meta: Value,
    parked: Vec<String>,
    asks: Vec<String>,
}

pub(crate) async fn restart(env: &Env) -> After {
    assert_eq!(routes::interrupt_running_turns(&env.state).await, 1);
    let notes: Vec<_> = messages(env, &env.a).await.into_iter().filter(|m| m.sender_role == "system").collect();
    assert_eq!(notes.len(), 1, "{notes:#?}");
    let items = env.state.db.list_waiting(None).await.unwrap();
    After {
        text: notes[0].text.clone(),
        meta: serde_json::from_str(notes[0].meta.as_deref().unwrap()).unwrap(),
        parked: env.state.db.list_parked().await.unwrap().into_iter().map(|p| p.prompt).collect(),
        asks: items.into_iter().filter(|i| i.kind.as_deref() == Some(STOPPED)).map(|i| i.question).collect(),
    }
}

impl After {
    /// Not continued; one ask, to check the step first; no Retry on the note.
    pub(crate) async fn asks_to_check(&self, env: &Env) {
        assert!(self.parked.is_empty(), "not continued: {:?}", self.parked);
        assert_eq!(parked::run_due(&env.state, chrono::Utc::now() + chrono::Duration::days(1)).await, 0);
        assert_eq!(self.meta["kind"], "turn_interrupted");
        assert_eq!(self.meta["outward_step"], "browser_act", "the chat hides Retry on it");
        assert!(self.text.contains("Check whether it went out") && !self.text.contains("Send your message again"), "{}", self.text);
        assert_eq!(self.asks, std::slice::from_ref(&self.text), "one ask, the same words");
    }

    /// Continued by itself, once; nobody is asked.
    pub(crate) fn continues(&self) {
        assert_eq!(self.meta["kind"], "turn_resumed_after_restart", "{}", self.text);
        assert_eq!(self.parked.len(), 1, "{:?}", self.parked);
        assert!(self.parked[0].ends_with(PROMPT), "{}", self.parked[0]);
        assert!(self.asks.is_empty(), "{:?}", self.asks);
    }

    /// Today's plain notice, which offers Retry.
    fn says_interrupted(&self) {
        assert!(self.parked.is_empty(), "{:?}", self.parked);
        assert_eq!(self.meta["kind"], "turn_interrupted");
        assert_eq!(self.meta["outward_step"], Value::Null);
        assert!(self.text.ends_with("Send your message again to retry."), "{}", self.text);
    }
}

#[tokio::test]
async fn a_step_that_met_a_busy_browser_is_asked_about_after_a_restart() {
    let browser = FakeBrowser::default();
    browser.busy.store(true, Ordering::SeqCst);
    let env = env_with(&browser).await;
    let token = start(&env, &running(&env, "restart-step-busy")).await;
    let (text, failed) = act(env.app.clone(), token, send()).await;
    assert!(failed, "{text}");
    restart(&env).await.asks_to_check(&env).await;
}

#[tokio::test]
async fn a_step_the_browser_had_not_answered_is_asked_about_after_a_restart() {
    let browser = FakeBrowser::default();
    browser.holds_the_click.store(true, Ordering::SeqCst);
    let env = env_with(&browser).await;
    let token = start(&env, &running(&env, "restart-step-open")).await;
    let step = tokio::spawn(act(env.app.clone(), token, send()));
    wait_for("the click to reach the browser", || async { browser.clicked.load(Ordering::SeqCst) }).await;
    assert!(!step.is_finished(), "the step is still open");
    restart(&env).await.asks_to_check(&env).await;
    step.abort();
}

#[tokio::test]
async fn a_step_the_browser_answered_lets_the_reply_continue() {
    let browser = FakeBrowser::default();
    let env = env_with(&browser).await;
    let token = start(&env, &running(&env, "restart-step-answered")).await;
    let (text, failed) = act(env.app.clone(), token, send()).await;
    assert!(!failed && browser.clicked.load(Ordering::SeqCst), "{text}");
    restart(&env).await.continues();
}

/// The browser was busy at "Send" and answered the next step: as while kwnt runs, only the last
/// browser step counts.
#[tokio::test]
async fn a_later_step_the_browser_answered_lets_the_reply_continue() {
    let browser = FakeBrowser::default();
    browser.busy.store(true, Ordering::SeqCst);
    let env = env_with(&browser).await;
    let token = start(&env, &running(&env, "restart-step-later")).await;
    let (text, failed) = act(env.app.clone(), token.clone(), send()).await;
    assert!(failed, "{text}");
    browser.busy.store(false, Ordering::SeqCst);
    let (text, failed) = act(env.app.clone(), token, json!({"action": "scroll"})).await;
    assert!(!failed, "{text}");
    restart(&env).await.continues();
}

#[tokio::test]
async fn a_step_that_stays_on_the_page_lets_the_reply_continue() {
    let browser = FakeBrowser::default();
    browser.busy.store(true, Ordering::SeqCst);
    let env = env_with(&browser).await;
    let token = start(&env, &running(&env, "restart-step-scroll")).await;
    let (text, failed) = act(env.app.clone(), token, json!({"action": "scroll"})).await;
    assert!(failed, "{text}");
    restart(&env).await.continues();
}

/// A turn nobody watches (a hand-off, a routine run) isn't this rule's: its caller hears about it.
#[tokio::test]
async fn a_turn_nobody_watches_reads_as_before_after_a_restart() {
    let browser = FakeBrowser::default();
    browser.busy.store(true, Ordering::SeqCst);
    let env = env_with(&browser).await;
    let token = start(&env, &RunningTurn { asks: Some(false), ..running(&env, "restart-step-unwatched") }).await;
    let (text, failed) = act(env.app.clone(), token, send()).await;
    assert!(failed, "{text}");
    let after = restart(&env).await;
    after.says_interrupted();
    assert!(after.asks.is_empty(), "{:?}", after.asks);
}

/// A reply that already continued once isn't continued again, and the person is asked once.
#[tokio::test]
async fn a_continued_reply_is_not_continued_twice() {
    let browser = FakeBrowser::default();
    let env = env_with(&browser).await;
    let token = start(&env, &RunningTurn { resumed: Some(true), ..running(&env, "restart-step-resumed") }).await;
    let (text, failed) = act(env.app.clone(), token, send()).await;
    assert!(!failed, "{text}");
    let after = restart(&env).await;
    after.says_interrupted();
    assert_eq!(after.asks.len(), 1, "{:?}", after.asks);
}

/// A database written by 0.12.38, with a reply that was running when that kwnt stopped.
#[tokio::test]
async fn a_database_from_an_older_kwnt_opens_and_its_reply_continues() {
    let env = setup().await;
    let file = env.state.config.data_dir.join("kwnt.db");
    let raw = sqlx::SqlitePool::connect(&format!("sqlite://{}", file.display())).await.unwrap();
    for sql in [
        "DROP TABLE running_turns",
        "CREATE TABLE running_turns (turn_id TEXT PRIMARY KEY, kwant_id TEXT NOT NULL, kwant_name TEXT NOT NULL, \
         channel_id TEXT, direct_kwant_id TEXT, thread_id TEXT, started_at DATETIME NOT NULL, asks INTEGER, prompt TEXT, \
         steps TEXT, resumed INTEGER)",
    ] {
        sqlx::query(sql).execute(&raw).await.unwrap();
    }
    sqlx::query(
        "INSERT INTO running_turns (turn_id, kwant_id, kwant_name, direct_kwant_id, started_at, asks, prompt, resumed) \
         VALUES ('restart-step-old', ?1, 'Clio', ?1, ?2, 1, ?3, 0)",
    )
    .bind(&env.a)
    .bind(chrono::Utc::now())
    .bind(PROMPT)
    .execute(&raw)
    .await
    .unwrap();
    raw.close().await;

    let db = Database::init(&env.state.config.data_dir).await.unwrap();
    let kept = db.running_turn("restart-step-old").await.unwrap().expect("the old reply is still recorded");
    assert_eq!(kept.prompt.as_deref(), Some(PROMPT));
    db.add_running_turn(&running(&env, "restart-step-new")).await.unwrap();
    db.remove_running_turn("restart-step-new").await.unwrap();
    restart(&env).await.continues();
}
