//! step-waits-for-the-page: a click, Enter or Space is done once kwnt has read the page it lands on.
//! Until then the step isn't started, and it ends as one on a tab that doesn't answer in time. A page
//! that is just loading the next one is read once more, so the step goes on there.

use crate::common::*;
use crate::restart_browser_step_test::{call_tool, env_at, restart, running, start};
use axum::extract::{ws::Message as Frame, State, WebSocketUpgrade};
use axum::{routing::get, Json, Router};
use futures::StreamExt;
use kwnt::server::{busy_retry, routes};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub(crate) const TIMED_OUT: &str = "Operation timed out";

/// How the page answers when kwnt reads what a step would land on.
#[derive(Clone)]
pub(crate) enum Look {
    Answers(Value),
    /// Its own functions got in the way.
    Fails,
    /// Chrome's answer while the page is loading the next one.
    Moves,
    /// Not before kwnt stops waiting.
    Late,
    /// The page closed.
    Gone,
}

/// A DevTools endpoint with one page. It shows "Continue", which is also its control 3.
#[derive(Clone, Default)]
pub(crate) struct Browser {
    targets: Arc<Mutex<Vec<Value>>>,
    /// The answers to the next looks; the last one stays.
    looks: Arc<Mutex<VecDeque<Look>>>,
    /// How often kwnt looked.
    looked: Arc<AtomicUsize>,
    /// Clicks, keys and typed text that reached the page.
    steps: Arc<AtomicUsize>,
    /// All of them so far: the page reads differently after each, so kwnt doesn't take a few steps
    /// in a row for a loop.
    reached: Arc<AtomicUsize>,
    /// The page answers nothing, not even its address.
    pub(crate) hangs: Arc<AtomicBool>,
    /// How many more times the page has no world of kwnt's own when kwnt asks for one.
    pub(crate) no_world: Arc<AtomicUsize>,
    /// The worlds kwnt was given. Each has a number of its own, and only the newest is there.
    worlds: Arc<AtomicUsize>,
    /// kwnt's scripts about the page's controls: those in the newest world, and all others.
    in_world: Arc<AtomicUsize>,
    elsewhere: Arc<AtomicUsize>,
    /// How often kwnt asked the page's own script for the form it keeps on a control.
    forms: Arc<AtomicUsize>,
}

impl Browser {
    pub(crate) fn shows(&self, looks: impl IntoIterator<Item = Look>) {
        *self.looks.lock().unwrap() = looks.into_iter().collect();
    }

    pub(crate) fn steps(&self) -> usize {
        self.steps.swap(0, Ordering::SeqCst)
    }

    pub(crate) fn looked(&self) -> usize {
        self.looked.swap(0, Ordering::SeqCst)
    }

    /// Its pages are gone, as after the browser itself restarted.
    pub(crate) fn loses_its_pages(&self) {
        self.targets.lock().unwrap().clear();
    }

    /// How many scripts about the controls ran in kwnt's own world, and how many didn't.
    pub(crate) fn ran(&self) -> (usize, usize) {
        (self.in_world.swap(0, Ordering::SeqCst), self.elsewhere.swap(0, Ordering::SeqCst))
    }

    pub(crate) fn asked_for_a_form(&self) -> usize {
        self.forms.swap(0, Ordering::SeqCst)
    }

    fn look(&self) -> Look {
        self.looked.fetch_add(1, Ordering::SeqCst);
        let mut looks = self.looks.lock().unwrap();
        if looks.len() > 1 { looks.pop_front().unwrap() } else { looks.front().cloned().unwrap_or(Look::Fails) }
    }

    /// The reply to `cmd` without its id. `None` when none comes; an error ends the connection.
    fn reply(&self, cmd: &Value) -> Result<Option<Value>, ()> {
        let script = cmd["params"]["expression"].as_str().unwrap_or_default();
        if script.contains("Symbol.for('kwnt.re") {
            let newest = cmd["params"]["contextId"] == json!(100 + self.worlds.load(Ordering::SeqCst));
            if newest { &self.in_world } else { &self.elsewhere }.fetch_add(1, Ordering::SeqCst);
        }
        let result = match cmd["method"].as_str().unwrap_or_default() {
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
            "Page.createIsolatedWorld" => {
                let left = self.no_world.load(Ordering::SeqCst);
                if left > 0 {
                    self.no_world.store(left - 1, Ordering::SeqCst);
                    return Ok(Some(json!({"error": {"code": -32000, "message": "No frame for given id found"}})));
                }
                json!({"executionContextId": 101 + self.worlds.fetch_add(1, Ordering::SeqCst)})
            }
            "Page.captureScreenshot" => json!({"data": "aGVsbG8="}),
            "Runtime.evaluate" if self.hangs.load(Ordering::SeqCst) => return Ok(None),
            "Runtime.evaluate" if script.contains("card_fields") => match self.look() {
                Look::Answers(value) => json!({"result": {"value": value}}),
                Look::Fails => json!({"result": {"type": "object"}, "exceptionDetails": {"text": "Uncaught"}}),
                Look::Moves => return Ok(Some(json!({"error": {"code": -32000, "message": "Inspected target navigated or closed"}}))),
                Look::Late => return Ok(None),
                Look::Gone => {
                    self.targets.lock().unwrap().clear();
                    return Err(());
                }
            },
            "Runtime.evaluate" if script.ends_with("(\"Continue\")") => {
                json!({"result": {"value": {"match": {"label": "Continue", "x": 10, "y": 10, "clicked": false}, "items": []}}})
            }
            "Runtime.evaluate" if script.ends_with("(3, false)") => json!({"result": {"value": {"ok": true, "x": 10, "y": 10, "label": "Continue"}}}),
            "Runtime.evaluate" => {
                let text = format!("A form, step {}", self.reached.load(Ordering::SeqCst));
                json!({"result": {"value": ["https://example.com/", "Example", text, "0,0|", ""]}})
            }
            "Runtime.callFunctionOn" if cmd["params"]["functionDeclaration"].as_str().is_some_and(|f| f.contains("return this.form")) => {
                self.forms.fetch_add(1, Ordering::SeqCst);
                json!({"result": {"type": "undefined"}})
            }
            "Input.dispatchMouseEvent" if cmd["params"]["type"] == "mousePressed" => self.step(),
            "Input.dispatchKeyEvent" if cmd["params"]["type"] != "keyUp" => self.step(),
            "Input.insertText" => self.step(),
            _ => json!({}),
        };
        Ok(Some(json!({ "result": result })))
    }

    fn step(&self) -> Value {
        self.steps.fetch_add(1, Ordering::SeqCst);
        self.reached.fetch_add(1, Ordering::SeqCst);
        json!({})
    }

    pub(crate) async fn serve(&self) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let app = Router::new()
            .route("/json/version", get(|| async { Json(json!({"webSocketDebuggerUrl": "ws://browser:9223/devtools/browser/root"})) }))
            .route("/json/list", get(|State(b): State<Browser>| async move {
                let page = |t: &Value| {
                    let id = t["targetId"].as_str().unwrap();
                    json!({"type": "page", "id": id, "webSocketDebuggerUrl": format!("ws://browser:9223/devtools/page/{id}")})
                };
                Json(b.targets.lock().unwrap().iter().map(page).collect::<Vec<Value>>())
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

async fn commands(State(browser): State<Browser>, ws: WebSocketUpgrade) -> axum::response::Response {
    ws.on_upgrade(move |mut socket| async move {
        while let Some(Ok(Frame::Text(text))) = socket.next().await {
            let cmd: Value = serde_json::from_str(&text).unwrap();
            let Ok(reply) = browser.reply(&cmd) else { break };
            let Some(mut reply) = reply else { continue };
            reply["id"] = cmd["id"].clone();
            if socket.send(Frame::Text(reply.to_string())).await.is_err() {
                break;
            }
        }
    })
}

/// A page with one button in a form, as kwnt's look describes it.
fn page(card_fields: u32) -> Value {
    json!({
        "url": "https://example.com/",
        "target": {"label": "Continue", "kind": "button", "in_form": true, "form_card": card_fields > 0},
        "card_fields": card_fields,
        "frames": [],
    })
}

pub(crate) fn plain() -> Look {
    Look::Answers(page(0))
}

/// The same button, of the page's own making: a script may keep its form on it.
pub(crate) fn home_made() -> Look {
    let mut page = page(0);
    page["asks_form"] = json!(true);
    Look::Answers(page)
}

pub(crate) fn checkout() -> Look {
    Look::Answers(page(2))
}

/// A click by words, a click by number, Enter, and typing with a line break: by itself and by number.
pub(crate) fn steps() -> [Value; 5] {
    [
        json!({"action": "click", "text": "Continue"}),
        json!({"action": "click", "ref": 3}),
        json!({"action": "key", "key": "Enter"}),
        json!({"action": "type", "text": "\n"}),
        json!({"action": "type", "ref": 3, "text": "\n"}),
    ]
}

/// kwnt with a bot whose page is open in `browser`. A command waits 1 s for its answer, not 15, and
/// a card a third of a second for the person.
pub(crate) async fn open() -> (Browser, Env) {
    let browser = Browser::default();
    let url = browser.serve().await;
    kwnt::sandbox::quick_answers_at(&url, Duration::from_secs(1));
    let env = env_at(url).await;
    env.state.approval_wait_ms.store(300, Ordering::SeqCst);
    routes::open_page(&env.state, &env.a, Duration::from_secs(5)).await.expect("the page opens");
    (browser, env)
}

/// Nothing here may hang.
pub(crate) async fn soon<T>(what: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(40), what).await.expect("it ends")
}

/// kwnt's answer when claude asks about a step.
pub(crate) async fn asks(env: &Env, token: &str, args: &Value) -> Value {
    let ask = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "approve",
        "arguments": {"tool_name": "mcp__kwnt_tools__browser_act", "input": args, "tool_use_id": "tu_1"}}});
    let (status, v) = soon(call(&env.app, "POST", &format!("/api/mcp/permission/{token}"), Some(ask))).await;
    assert_eq!(status, 200, "{v}");
    serde_json::from_str(v["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
}

/// The bot's step as claude makes it: it asks for permission, then calls the tool. Returns the
/// answer's text and whether the step failed.
pub(crate) async fn step(env: &Env, token: &str, args: &Value) -> (String, bool) {
    let answer = asks(env, token, args).await;
    if answer["behavior"] == "allow" {
        return soon(call_tool(env.app.clone(), token.into(), "browser_act", args.clone())).await;
    }
    (answer["message"].as_str().unwrap().to_string(), true)
}

/// Every step on a page that looks like `looks` isn't started and ends as a timeout, through the
/// bot's own tool and through the browser API.
async fn none_is_done(browser: &Browser, env: &Env, turn: &str, looks: &[Look]) {
    let token = start(env, &running(env, turn)).await;
    for args in steps() {
        browser.shows(looks.to_vec());
        let (text, failed) = step(env, &token, &args).await;
        assert_eq!(browser.steps(), 0, "{turn}: {args} reached the page: {text}");
        assert!(failed && text.starts_with(TIMED_OUT), "{turn}: {args}: {text}");
        browser.shows(looks.to_vec());
        let (status, page) = soon(call(&env.app, "POST", &format!("/api/sandbox/{}/act", env.a), Some(args.clone()))).await;
        assert_eq!(browser.steps(), 0, "{turn}: {args} reached the page: {page}");
        assert_eq!((status.as_u16(), &page["error"]), (200, &json!(TIMED_OUT)), "{turn}: {args}: {page}");
    }
}

#[tokio::test]
async fn a_step_ends_as_a_timeout_when_the_page_answers_too_late() {
    let (browser, env) = open().await;
    none_is_done(&browser, &env, "page-late", &[Look::Late]).await;
}

#[tokio::test]
async fn a_step_ends_as_a_timeout_when_reading_the_page_fails() {
    let (browser, env) = open().await;
    none_is_done(&browser, &env, "page-fails", &[Look::Fails]).await;
    none_is_done(&browser, &env, "page-keeps-moving", &[Look::Moves]).await;
    none_is_done(&browser, &env, "page-moves-then-late", &[Look::Moves, Look::Late]).await;
}

#[tokio::test]
async fn a_step_ends_as_a_timeout_when_the_answer_is_of_another_kind() {
    let (browser, env) = open().await;
    let with = |part: &str, value: Value| {
        let mut page = page(2);
        page[part] = value;
        page
    };
    let odd = [json!(null), json!([]), json!({}), json!("Continue"), with("target", json!(7)), with("card_fields", json!("2")), with("frames", json!("none"))];
    for (i, answer) in odd.into_iter().enumerate() {
        none_is_done(&browser, &env, &format!("page-odd-{i}"), &[Look::Answers(answer)]).await;
    }
}

/// The page that came next is the one the step lands on.
#[tokio::test]
async fn a_step_on_a_page_that_just_came_asks_like_any_other_there() {
    let (browser, env) = open().await;
    let token = start(&env, &running(&env, "next-asks")).await;
    for args in steps() {
        browser.shows([Look::Moves, checkout()]);
        let (text, failed) = step(&env, &token, &args).await;
        assert_eq!(browser.steps(), 0, "{args}: {text}");
        assert!(failed && text.contains("No one has answered the approval card"), "{args}: {text}");
    }
}

/// It never started, so nothing may have gone out: a restart goes on with the reply. What an
/// earlier step left open stays open.
#[tokio::test]
async fn a_step_that_was_not_started_never_counts_as_sent() {
    let (browser, env) = open().await;
    let token = start(&env, &running(&env, "not-started")).await;
    browser.shows([Look::Fails]);
    let send = json!({"action": "click", "text": "Send"});
    let (text, _) = step(&env, &token, &send).await;
    assert_eq!((browser.steps(), text.starts_with(TIMED_OUT)), (0, true), "{text}");
    assert!(busy_retry::take("not-started").is_none(), "nothing to check or to run again");
    busy_retry::note("not-started", "browser_act", &send, true);
    let (text, _) = step(&env, &token, &steps()[2]).await;
    assert!(text.starts_with(TIMED_OUT), "{text}");
    let open = busy_retry::take("not-started").expect("the earlier step is still open");
    assert!(open.args.contains("Send"), "{open:?}");
    restart(&env).await.continues();
}

#[tokio::test]
async fn the_same_step_over_and_over_is_told_to_stop() {
    let (browser, env) = open().await;
    let token = start(&env, &running(&env, "over-and-over")).await;
    browser.shows([Look::Fails]);
    let mut said = Vec::new();
    for _ in 0..4 {
        said.push(step(&env, &token, &steps()[0]).await.0);
    }
    assert_eq!(browser.steps(), 0, "{said:?}");
    assert!(said[..3].iter().all(|text| text.starts_with(TIMED_OUT)), "{said:?}");
    assert!(!said[3].starts_with(TIMED_OUT) && said[3].contains("3 times"), "{said:?}");
}

// Guards, green before the change too

#[tokio::test]
async fn a_step_goes_on_when_the_page_was_just_loading_the_next_one() {
    let (browser, env) = open().await;
    let token = start(&env, &running(&env, "next-goes-on")).await;
    for args in steps() {
        browser.shows([Look::Moves, plain()]);
        let (text, failed) = step(&env, &token, &args).await;
        assert!(!failed && browser.steps() > 0, "{args}: {text}");
    }
}

#[tokio::test]
async fn a_step_on_a_page_that_answers_is_as_before() {
    let (browser, env) = open().await;
    let token = start(&env, &running(&env, "answers")).await;
    for args in steps() {
        browser.shows([plain()]);
        let (text, failed) = step(&env, &token, &args).await;
        assert!(!failed && browser.steps() > 0, "{args}: {text}");
        browser.shows([checkout()]);
        let (text, failed) = step(&env, &token, &args).await;
        assert!(failed && text.contains("No one has answered the approval card"), "{args}: {text}");
        let (_, page) = soon(call(&env.app, "POST", &format!("/api/sandbox/{}/act", env.a), Some(args.clone()))).await;
        assert!(page["error"].as_str().unwrap_or_default().starts_with("Not done: this looks like a payment"), "{args}: {page}");
        assert_eq!(browser.steps(), 0, "{args}");
    }
}

/// Scrolling, other keys and words typed where the cursor is press nothing.
#[tokio::test]
async fn a_step_that_presses_nothing_goes_on_without_the_page() {
    let (browser, env) = open().await;
    let token = start(&env, &running(&env, "presses-nothing")).await;
    browser.shows([Look::Fails]);
    for (args, reaches) in [(json!({"action": "key", "key": "Tab"}), true), (json!({"action": "type", "text": "Zoe"}), true), (json!({"action": "scroll"}), false)] {
        let (text, failed) = step(&env, &token, &args).await;
        assert_eq!((failed, browser.steps() > 0), (false, reaches), "{args}: {text}");
    }
}

/// The page closed, so the step opens an empty one, and the bot reads that.
#[tokio::test]
async fn a_step_on_a_closed_page_is_as_before() {
    let (browser, env) = open().await;
    let token = start(&env, &running(&env, "page-closed")).await;
    browser.shows([Look::Gone, plain()]);
    let (text, _) = step(&env, &token, &steps()[0]).await;
    assert!(!text.starts_with(TIMED_OUT) && text.contains("https://example.com/"), "{text}");
}
