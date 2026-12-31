//! A DevTools endpoint for clicks by number: one page whose control 3 reads what the test says. The
//! word "newsletter" matches that control too.
//! Used by `it/click_by_number_test.rs`, `it/control_a_step_hits_test.rs` and `mission_autofix_test.rs`.
#![allow(dead_code)]

use axum::extract::{ws::Message as Frame, State, WebSocketUpgrade};
use axum::{routing::get, Json, Router};
use futures::StreamExt;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// What kwnt gets when it reads control 3 before clicking it.
#[derive(Clone, Copy)]
pub enum Reads {
    Label(&'static str),
    /// The page lists no such control.
    Nothing,
    /// The read is never answered.
    Silence,
}

/// What happens to the click itself.
#[derive(Clone, Copy, PartialEq)]
pub enum Click {
    Answered,
    /// The connection ends instead of answering it.
    Lost,
    /// Taken and never answered.
    Held,
}

/// How a page script ends that looks for "newsletter", or for words that end in it.
const BY_WORD: &str = "newsletter\")";

#[derive(Clone)]
pub struct NumberBrowser {
    targets: Arc<Mutex<Vec<Value>>>,
    reads: Reads,
    click: Click,
    /// Control 3 is a text field.
    field: bool,
    /// How often the mouse button went down on the page.
    presses: Arc<AtomicUsize>,
}

impl NumberBrowser {
    pub fn new(reads: Reads, click: Click) -> Self {
        Self { targets: Default::default(), reads, click, field: false, presses: Default::default() }
    }

    /// Its control 3 is a text field, not a button.
    pub fn with_a_field(self) -> Self {
        Self { field: true, ..self }
    }

    pub fn clicks(&self) -> usize {
        self.presses.load(Ordering::SeqCst)
    }

    /// The answer to one command; `None` when it never comes.
    fn answer(&self, cmd: &Value) -> Option<Value> {
        let script = cmd["params"]["expression"].as_str().unwrap_or_default();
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
            "Runtime.evaluate" if script.starts_with("(function refLabel(") => match self.reads {
                Reads::Label(label) => json!({"result": {"value": format!("{label} / {label}")}}),
                Reads::Nothing => json!({"result": {"value": null}}),
                Reads::Silence => return None,
            },
            // The payment check's look at control 3, by its number or by a word of it
            "Runtime.evaluate" if script.contains("card_fields") && (script.ends_with("(3)") || script.ends_with(BY_WORD)) => {
                let target = match self.reads {
                    Reads::Label(label) => {
                        json!({"label": label, "kind": if self.field { "field" } else { "button" }, "takes_text": self.field})
                    }
                    Reads::Nothing => Value::Null,
                    Reads::Silence => return None,
                };
                json!({"result": {"value": {"url": "https://example.com/", "target": target}}})
            }
            // A click by that word finds the control and says where it is
            "Runtime.evaluate" if script.ends_with(BY_WORD) => match self.reads {
                Reads::Nothing => json!({"result": {"value": {"match": null, "items": []}}}),
                _ => json!({"result": {"value": {"match": {"label": "control 3", "x": 10, "y": 10, "clicked": false}, "items": []}}}),
            },
            // The click's own check of the control
            "Runtime.evaluate" if script.ends_with("(3, false)") => {
                json!({"result": {"value": {"ok": true, "x": 10, "y": 10, "label": "control 3"}}})
            }
            "Runtime.evaluate" => json!({"result": {"value": ["https://example.com/", "Example", "A form", "0,0|", ""]}}),
            "Page.captureScreenshot" => json!({"data": "aGVsbG8="}),
            "Input.dispatchMouseEvent" if cmd["params"]["type"] == "mousePressed" => {
                self.presses.fetch_add(1, Ordering::SeqCst);
                if self.click == Click::Held {
                    return None;
                }
                json!({})
            }
            _ => json!({}),
        })
    }

    /// Serves it and returns its address.
    pub async fn serve(&self) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let app = Router::new()
            .route("/json/version", get(|| async { Json(json!({"webSocketDebuggerUrl": "ws://browser:9223/devtools/browser/root"})) }))
            .route("/json/list", get(|State(b): State<NumberBrowser>| async move {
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

async fn commands(State(browser): State<NumberBrowser>, ws: WebSocketUpgrade) -> axum::response::Response {
    ws.on_upgrade(move |mut socket| async move {
        while let Some(Ok(Frame::Text(text))) = socket.next().await {
            let cmd: Value = serde_json::from_str(&text).unwrap();
            let lost = browser.click == Click::Lost && cmd["params"]["type"] == "mousePressed";
            let result = browser.answer(&cmd);
            if lost {
                break;
            }
            let Some(result) = result else { continue };
            if socket.send(Frame::Text(json!({"id": cmd["id"], "result": result}).to_string())).await.is_err() {
                break;
            }
        }
    })
}
