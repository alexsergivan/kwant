//! Follow-up work keeps the options of the chat it came from. A turn that starts later in a
//! customer's or a guest's chat (a late answer, a finished browser step, a connection that works
//! again) and the work a bot hands to a teammate from there go on as that chat's own turns do:
//! they ask with a card, and the bot's reply reaches the person who wrote. The owner's own
//! follow-ups stay as they are.
//!
//! Every model call goes to the fake claude (tests/common), Telegram to the mock Bot API, and
//! connections to servers on 127.0.0.1.

mod common;
#[path = "support/mock_telegram.rs"]
mod mock_telegram;

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    response::{IntoResponse, Response},
    routing::post,
    Json, Router,
};
use base64::Engine;
use common::{call, call_tool_marker, call_with, invocations_with, send_direct, setup_with, Env};
use kwnt::db::human_steps::HumanStepPlace;
use kwnt::db::mcp_suggestions::NewMcpSuggestion;
use kwnt::db::models::{Approval, MessageExtra, NewApproval, NewMessage};
use kwnt::db::questions::{Question, QuestionPlace, QuestionReason};
use kwnt::db::spaces::SpaceId;
use kwnt::drivers::CUSTOMER_NOTE;
use kwnt::mcp::oauth_mock;
use kwnt::pocket::{self, guest, listener};
use kwnt::server::continuity::{SelfScope, TurnOrigin};
use kwnt::server::telegram::customers::copy;
use kwnt::server::{mcp_runtime, mcp_suggest, santa_desk, wall_tools};
use mock_telegram::{Bot, MockTelegram, Person};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;
use tower::ServiceExt;

const CUSTOMERS: &str = "/api/connections/telegram/customers";
const ANN: Person = Person { id: 5101, first_name: "Ann", username: "ann_customer" };

const ANSWERED: &str = "[The user answered the question you asked earlier]";
const STEP_DONE: &str = "[The person did the browser step you asked for earlier]";
const SIBLING_DONE: &str = "[The person signed in to this site in your browser for another step";
const CAPTCHA_OVER: &str = "[Nobody solved the CAPTCHA in time";
const COVERED: &str = "[Your browser stopped at ";
const SIGNED_IN: &str = " again: the person signed in.]";
const CONNECTED: &str = "[Clock is connected.]";
const ALLOWED: &str = "[The person allowed a tool call you asked for earlier]";
const TASK_DONE: &str = "finished the task you delegated";

// ---- a chat with somebody outside ---------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// A customer on Telegram.
    Customer,
    /// A guest at a front desk.
    Guest,
    /// A guest at a desk that makes Secret Santas.
    Maker,
}

enum Who {
    Customer(Bot),
    Guest { page: Router, code: String, key: String },
}

/// A chat bot A answers: its first turn is over, approvals are off for the space, and a card
/// waits 300 ms before its turn goes on without it.
struct Chat {
    env: Env,
    who: Who,
    thread: String,
    /// The first turn: a customer's or a guest's own.
    turn: String,
}

/// [`common::wait_for`] with 60 s, as in telegram_customers_test.rs (busy runners).
async fn wait_for<F, Fut>(what: &str, mut check: F)
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    for _ in 0..600 {
        if check().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("timed out waiting for {what}");
}

/// The turn bot A runs now: its id and thread.
async fn turn_now(env: &Env) -> (String, String) {
    for _ in 0..1200 {
        if let Some(t) = env.state.turns.active_turns().into_iter().find(|t| t.kwant_id == env.a && t.state == "running") {
            return (t.turn_id, t.thread_id.expect("it runs in a thread"));
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("bot A never started a turn");
}

async fn all_turns_over(env: &Env) {
    wait_for("every turn to end", || async { env.state.turns.active_turns().is_empty() }).await;
}

async fn ok(env: &Env, method: &str, uri: &str, body: Value) -> Value {
    let (s, v) = call(&env.app, method, uri, Some(body)).await;
    assert!(s.is_success(), "{method} {uri}: {s} {v}");
    v
}

/// A request to the guests' page, each from its own address.
async fn page_call(page: &Router, method: &str, uri: &str, body: Option<Value>, cookie: Option<(&str, &str)>) -> (axum::http::HeaderMap, Value) {
    static NEXT_IP: AtomicU32 = AtomicU32::new(1);
    let ip = NEXT_IP.fetch_add(1, Ordering::SeqCst);
    let mut req = Request::builder()
        .method(method)
        .uri(uri)
        .header("host", "pocket.example.net")
        .header("content-type", "application/json")
        .header("x-forwarded-for", format!("198.51.{}.{}", (ip >> 8) & 255, ip & 255));
    if let Some((k, v)) = cookie {
        req = req.header("cookie", format!("{k}={v}"));
    }
    let resp = page.clone().oneshot(req.body(body.map(|b| Body::from(b.to_string())).unwrap_or_else(Body::empty)).unwrap()).await.unwrap();
    let (status, headers) = (resp.status(), resp.headers().clone());
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    assert!(status.is_success(), "{method} {uri}: {status} {}", String::from_utf8_lossy(&bytes));
    (headers, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

/// Ann as a customer of bot A.
async fn a_customer(env: &Env, tg: &MockTelegram, n: u32) -> Who {
    let bot = tg.bot(n);
    ok(env, "PUT", &format!("{CUSTOMERS}/token"), json!({"token": bot.token, "accept_risk": true})).await;
    let v = ok(env, "PATCH", CUSTOMERS, json!({"kwant_id": env.a})).await;
    assert_eq!(v["state"], "on", "{v}");
    tg.wait_call(&bot, "getUpdates", |_| true).await;
    Who::Customer(bot)
}

/// Ann as a guest at a front desk bot A answers.
async fn a_guest(env: &Env, extra: Value) -> Who {
    env.state.db.set_setting(pocket::SETTING, "on").await.unwrap();
    ok(env, "POST", "/api/settings", json!({"pocket_public_url": "https://pocket.example.net"})).await;
    listener::reconcile(&env.state).await;
    let page = guest::router(env.state.clone());
    let mut spec = json!({"title": "Sea-view flat", "place": "Piran", "host_name": "Emma", "guide": "Check-out: 10 AM", "answer_bot": env.a});
    for (k, v) in extra.as_object().unwrap() {
        spec[k] = v.clone();
    }
    let v = ok(env, "POST", "/api/pockets", json!({"kit": "desk", "spec": spec})).await;
    let code = v["pocket"]["code"].as_str().unwrap().to_string();
    let (headers, _) = page_call(&page, "POST", &format!("/api/pocket/{code}/join"), Some(json!({"name": "Ann", "pin": "4821"})), None).await;
    let cookie = guest::guest_cookie(&code);
    let key = headers
        .get_all("set-cookie")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find_map(|c| c.split(';').next()?.split_once('=').filter(|(k, _)| *k == cookie).map(|(_, v)| v.to_string()))
        .expect("the guest cookie");
    Who::Guest { page, code, key }
}

/// A chat whose first message bot A has answered. `n`: the test's own number.
async fn start(kind: Kind, n: u32) -> Chat {
    let env = setup_with(|s| s.config.pocket_port = Some(0)).await;
    env.state.db.set_space_approvals(&SpaceId::default_space(), "off").await.unwrap();
    card_waits(&env, 300);
    let who = match kind {
        Kind::Customer => a_customer(&env, mock_telegram::shared(), n).await,
        Kind::Guest => a_guest(&env, json!({})).await,
        Kind::Maker => a_guest(&env, json!({"make": "santa"})).await,
    };
    let mut chat = Chat { env, who, thread: String::new(), turn: String::new() };
    chat.writes(&format!("Hello SLEEPONCE:hello{n}:1500 REPLYTAG:hello{n}")).await;
    (chat.turn, chat.thread) = turn_now(&chat.env).await;
    let answer = format!("answer hello{n}");
    wait_for("the first reply", || async { chat.heard().await.iter().any(|t| t.contains(&answer)) }).await;
    all_turns_over(&chat.env).await;
    chat
}

impl Chat {
    /// Ann writes.
    async fn writes(&self, text: &str) {
        match &self.who {
            Who::Customer(bot) => {
                mock_telegram::shared().text(bot, &ANN, text);
            }
            Who::Guest { page, code, key } => {
                let cookie = guest::guest_cookie(code);
                let body = json!({"name": "say", "body": {"text": text}});
                page_call(page, "POST", &format!("/api/pocket/{code}/action"), Some(body), Some((&cookie, key))).await;
            }
        }
    }

    /// Everything Ann has been sent: each message's text, or a note's name on the guests' page.
    async fn heard(&self) -> Vec<String> {
        match &self.who {
            Who::Customer(bot) => mock_telegram::shared().sent(bot).iter().filter(|c| c.chat() == ANN.id).map(|c| c.text().to_string()).collect(),
            Who::Guest { page, code, key } => {
                let cookie = guest::guest_cookie(code);
                let (_, v) = page_call(page, "GET", &format!("/api/pocket/{code}/state"), None, Some((&cookie, key))).await;
                let all = v["view"]["messages"].as_array().cloned().unwrap_or_default();
                all.iter().filter(|m| m["from"] != "guest").map(|m| m["note"].as_str().or(m["text"].as_str()).unwrap_or("").to_string()).collect()
            }
        }
    }

    /// Ann hears exactly `n` messages in all; returns them.
    async fn hears(&self, n: usize) -> Vec<String> {
        for _ in 0..300 {
            if self.heard().await.len() >= n {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
        let heard = self.heard().await;
        assert_eq!(heard.len(), n, "what Ann heard: {heard:?}");
        heard
    }

    /// What Ann reads when the bot can't answer.
    fn no_answer(&self) -> &'static str {
        match self.who {
            Who::Customer(_) => copy::HANDED_OFF,
            Who::Guest { .. } => pocket::desk::HOST_AWAY,
        }
    }

    /// A question bot A asked in `turn` of this chat, still open though the turn is over.
    async fn question(&self, turn: &str) -> String {
        let place = QuestionPlace {
            kwant_id: self.env.a.clone(),
            channel_id: None,
            direct_kwant_id: None,
            thread_id: Some(self.thread.clone()),
            turn_id: Some(turn.to_string()),
        };
        self.env.state.db.create_question(&place, "Which day suits you?", &[]).await.unwrap().id
    }

    /// A browser step bot A asked for in `turn` of this chat, still open though the turn is over.
    async fn step(&self, turn: &str, kind: &str, reason: &str, url: Option<&str>) -> String {
        let place = HumanStepPlace {
            kwant_id: self.env.a.clone(),
            thread_id: Some(self.thread.clone()),
            turn_id: Some(turn.to_string()),
            sandbox_target: Some(self.env.a.clone()),
            ..Default::default()
        };
        self.env.state.db.create_human_step_with_card(&place, kind, reason, url, None, "bot", |_| None).await.unwrap().0.id
    }

    /// A line of bot A's in this chat.
    async fn bot_says(&self, text: &str, meta: Option<Value>) {
        says(&self.env, &self.env.a, &self.thread, text, meta).await;
    }

    /// The turn's own scope, as its tools get it.
    fn scope(&self) -> SelfScope {
        SelfScope {
            kwant_id: self.env.a.clone(),
            kwant_name: "A".into(),
            origin: Some(TurnOrigin { thread_id: Some(self.thread.clone()), ..Default::default() }),
            cancel: Some(Default::default()),
            turn_id: Some(self.turn.clone()),
            sandbox_target: Some(self.env.a.clone()),
            ..Default::default()
        }
    }

    /// The owner writes in this chat's thread: the id of their own turn, once it is over.
    async fn owner_writes(&self, n: u32, text: &str) -> String {
        let body = json!({"thread_id": self.thread, "prompt": format!("{text} SLEEPONCE:owner{n}:1500 REPLYTAG:owner{n}"), "sender_id": "user"});
        ok(&self.env, "POST", "/api/chat/send", body).await;
        let (turn, thread) = turn_now(&self.env).await;
        assert_eq!(thread, self.thread);
        common::wait_reply(&self.env, &self.thread, &format!("answer owner{n}")).await;
        all_turns_over(&self.env).await;
        turn
    }

    /// The follow-up that started with `start` went on as Ann's turn: its call waits on a card,
    /// the bot reads whose chat it is once, and Ann, who had heard `before` messages, gets its
    /// reply once.
    async fn goes_on(&self, start: &str, tag: &str, before: usize) {
        wait_for("the follow-up turn", || async { !prompts(start, tag).is_empty() }).await;
        all_turns_over(&self.env).await;
        asked_first(&self.env, &self.env.a, &self.thread, tag).await;
        let heard = self.hears(before + 1).await;
        assert!(heard[before].contains(&format!("answer {tag}")), "{heard:?}");
        let prompts = prompts(start, tag);
        assert_eq!(prompts.len(), 1, "one follow-up turn");
        assert_eq!(prompts[0].matches(CUSTOMER_NOTE).count(), 1, "{}", prompts[0]);
    }

    /// The follow-up that started with `start` went on as the owner's own: no card, and nothing
    /// for Ann.
    async fn goes_on_as_the_owners(&self, start: &str, tag: &str, before: usize) {
        wait_for("the follow-up turn", || async { !prompts(start, tag).is_empty() }).await;
        ran_at_once(&self.env, &self.thread, tag).await;
        self.hears(before).await;
    }
}

// ---- what the tests read ------------------------------------------------------------------------

fn card_waits(env: &Env, ms: u64) {
    env.state.approval_wait_ms.store(ms, Ordering::Relaxed);
}

/// Words that make the bot look something up, then reply "answer `tag`".
fn asks(tag: &str) -> String {
    format!("{} ASKFIRST REPLYTAG:{tag}", call_tool_marker("memory_search", json!({"query": tag})))
}

/// The prompts of the turns that started with `start` and carry `tag`.
fn prompts(start: &str, tag: &str) -> Vec<String> {
    invocations_with(start).into_iter().filter(|p| p.contains(&format!("REPLYTAG:{tag}"))).collect()
}

async fn says(env: &Env, bot: &str, thread: &str, text: &str, meta: Option<Value>) {
    let message = NewMessage {
        channel_id: None,
        direct_kwant_id: None,
        sender_role: "kwant".into(),
        sender_id: bot.to_string(),
        text: text.to_string(),
        reasoning_content: None,
        tool_calls: None,
        tokens_used: 0,
    };
    env.state.db.insert_message_with(&message, &MessageExtra { thread_id: Some(thread.to_string()), meta }).await.unwrap();
}

async fn cards(env: &Env, bot: &str, status: &str) -> Vec<Approval> {
    env.state.db.list_approvals(&SpaceId::default_space(), Some(status), Some(bot)).await.unwrap()
}

/// Every bot reply in a chat.
async fn replies(env: &Env, chat: &str) -> Vec<String> {
    common::messages(env, chat).await.into_iter().filter(|m| m.sender_role == "kwant").map(|m| m.text).collect()
}

/// `bot` answered `tag` in `thread`, and the call it made for it waits on a card instead of
/// having run.
async fn asked_first(env: &Env, bot: &str, thread: &str, tag: &str) {
    let reply = common::wait_reply(env, thread, &format!("answer {tag}")).await.text;
    assert!(reply.contains("TOOLDENIED[") && !reply.contains("TOOL["), "it asks first, as the chat it came from does: {reply}");
    let waiting = cards(env, bot, "waiting").await;
    assert_eq!(waiting.iter().filter(|c| c.parameters.contains(&format!("\"{tag}\""))).count(), 1, "its card waits: {waiting:?}");
}

/// The bot answered `tag` in `chat` with its call done, and no bot has a card open.
async fn ran_at_once(env: &Env, chat: &str, tag: &str) {
    let reply = common::wait_reply(env, chat, &format!("answer {tag}")).await.text;
    assert!(reply.contains("TOOL[") && !reply.contains("TOOLDENIED["), "no card, as before: {reply}");
    all_turns_over(env).await;
    no_cards(env).await;
}

async fn no_cards(env: &Env) {
    for bot in [&env.a, &env.b] {
        for status in ["pending", "waiting"] {
            let open = cards(env, bot, status).await;
            assert!(open.is_empty(), "no card, as before: {open:?}");
        }
    }
}

async fn resolve(env: &Env, card: &Approval, decision: &str) -> Value {
    for _ in 0..200 {
        let (s, v) = call(&env.app, "POST", &format!("/api/approvals/{}/resolve", card.id), Some(json!({"decision": decision}))).await;
        if s != StatusCode::CONFLICT {
            assert_eq!(s, StatusCode::OK, "{v}");
            return v;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the card never took an answer");
}

/// `bot`'s one open card.
async fn the_card(env: &Env, bot: &str, status: &str) -> Approval {
    wait_for("the card", || async { !cards(env, bot, status).await.is_empty() }).await;
    let mut all = cards(env, bot, status).await;
    assert_eq!(all.len(), 1, "{all:?}");
    all.remove(0)
}

// ---- a question answered late -------------------------------------------------------------------

async fn late_answer(kind: Kind, n: u32) {
    let chat = start(kind, n).await;
    let (tag, before) = (format!("answered{n}"), chat.heard().await.len());
    let q = chat.question(&chat.turn).await;
    let v = ok(&chat.env, "POST", &format!("/api/questions/{q}/answer"), json!({"text": format!("Friday {}", asks(&tag))})).await;
    assert_eq!(v["resumed"], "new_turn", "{v}");
    chat.goes_on(ANSWERED, &tag, before).await;
}

#[tokio::test]
async fn a_late_answer_reaches_the_customer_once() {
    late_answer(Kind::Customer, 1).await;
}

#[tokio::test]
async fn a_late_answer_reaches_the_guest_once() {
    late_answer(Kind::Guest, 2).await;
}

/// The follow-up turn fails: Ann hears once that a person will reply.
async fn failed_follow_up(kind: Kind, n: u32) {
    let chat = start(kind, n).await;
    let before = chat.heard().await.len();
    let q = chat.question(&chat.turn).await;
    ok(&chat.env, "POST", &format!("/api/questions/{q}/answer"), json!({"text": format!("Friday FAILTURN REPLYTAG:failed{n}")})).await;
    wait_for("the follow-up turn", || async { !prompts(ANSWERED, &format!("failed{n}")).is_empty() }).await;
    let heard = chat.hears(before + 1).await;
    assert_eq!(heard[before], chat.no_answer(), "{heard:?}");
}

#[tokio::test]
async fn a_follow_up_that_fails_tells_the_customer_once() {
    failed_follow_up(Kind::Customer, 3).await;
}

#[tokio::test]
async fn a_follow_up_that_fails_tells_the_guest_once() {
    failed_follow_up(Kind::Guest, 4).await;
}

// ---- browser steps and connections --------------------------------------------------------------

async fn step_done(kind: Kind, n: u32) {
    let chat = start(kind, n).await;
    let (tag, before) = (format!("step{n}"), chat.heard().await.len());
    let id = chat.step(&chat.turn, "other", &format!("Accept the form {}", asks(&tag)), None).await;
    let v = ok(&chat.env, "POST", &format!("/api/human-steps/{id}/done"), json!({})).await;
    assert_eq!(v["resumed"], "new_turn", "{v}");
    chat.goes_on(STEP_DONE, &tag, before).await;
}

#[tokio::test]
async fn a_step_done_later_reaches_the_customer_once() {
    step_done(Kind::Customer, 5).await;
}

#[tokio::test]
async fn a_step_done_later_reaches_the_guest_once() {
    step_done(Kind::Guest, 6).await;
}

/// The owner signs in for a step of their own chat: the customer's step for the same site closes
/// with it and goes on.
#[tokio::test]
async fn a_sign_in_done_for_another_step_reaches_the_customer_once() {
    let chat = start(Kind::Customer, 7).await;
    let (tag, before) = ("sibling7", chat.heard().await.len());
    let site = Some("https://shop.example.com/login");
    chat.step(&chat.turn, "sign_in", &format!("Sign in to the shop {}", asks(tag)), site).await;
    let own = HumanStepPlace {
        kwant_id: chat.env.a.clone(),
        direct_kwant_id: Some(chat.env.a.clone()),
        turn_id: Some("an-earlier-turn".into()),
        sandbox_target: Some(chat.env.a.clone()),
        ..Default::default()
    };
    let own = chat.env.state.db.create_human_step_with_card(&own, "sign_in", "Sign in to the shop", site, None, "bot", |_| None).await.unwrap().0.id;
    let v = ok(&chat.env, "POST", &format!("/api/human-steps/{own}/done"), json!({})).await;
    assert_eq!(v["closed_siblings"].as_array().map(Vec::len), Some(1), "{v}");
    chat.goes_on(SIBLING_DONE, tag, before).await;
}

#[tokio::test]
async fn a_captcha_nobody_solved_goes_on_in_the_customers_chat() {
    let chat = start(Kind::Customer, 8).await;
    let (tag, before) = ("captcha8", chat.heard().await.len());
    let state = &chat.env.state;
    state.human_steps.set_captcha_timing(Duration::from_millis(1500), Duration::from_millis(100));
    state.human_steps.set_wait(Duration::from_millis(300));
    let bot = state.db.get_kwant(&chat.env.a).await.unwrap().unwrap();
    let (_, token) = mcp_runtime::prepare_turn_with_self(state, &bot, Some(chat.turn.clone()), None, Some(chat.scope())).await.unwrap();
    let args = json!({"kind": "captcha", "reason": format!("Solve the check {}", asks(tag))});
    let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "request_human_step", "arguments": args}});
    let auth = format!("Bearer {token}");
    let (s, v) = call_with(&chat.env.app, "POST", "/api/mcp/self", Some(body), &[("authorization", &auth)]).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_ne!(v["result"]["isError"], true, "{v}");
    // The turn that asked ends before the time is up
    mcp_runtime::finish_turn(state, &token).await;
    chat.goes_on(CAPTCHA_OVER, tag, before).await;
}

async fn serve(app: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    base
}

/// A streamable-HTTP MCP server with one `echo` tool and no sign-in.
async fn open_mcp() -> String {
    async fn mcp(Json(msg): Json<Value>) -> Response {
        let result = match msg["method"].as_str().unwrap_or("") {
            "initialize" => json!({"protocolVersion": "2025-06-18", "capabilities": {"tools": {}},
                                   "serverInfo": {"name": "fake-echo", "version": "1.0.0"}}),
            "tools/list" => json!({"tools": [{"name": "echo", "description": "Echoes text",
                                   "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}}}]}),
            "tools/call" => json!({"content": [{"type": "text", "text": "echo"}]}),
            _ => return StatusCode::ACCEPTED.into_response(),
        };
        Json(json!({"jsonrpc": "2.0", "id": msg["id"], "result": result})).into_response()
    }
    format!("{}/mcp", serve(Router::new().route("/mcp", post(mcp))).await)
}

/// The mock OAuth provider with its MCP server; returns the server's URL.
async fn signin_mcp() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(oauth_mock::serve(listener, oauth_mock::MockOptions::default()));
    format!("{base}/mcp")
}

async fn http_server(env: &Env, name: &str, url: &str) -> String {
    ok(env, "POST", "/api/mcp/servers", json!({"name": name, "transport": "http", "url": url})).await["id"].as_str().unwrap().to_string()
}

/// The person signs in to server `id`: start, the mock's Allow, then kwnt's callback.
async fn sign_in(env: &Env, id: &str) {
    let host = format!("127.0.0.1:{}", env.state.config.port);
    let body = json!({"origin": format!("http://{host}")});
    let (s, started) = call_with(&env.app, "POST", &format!("/api/mcp/servers/{id}/oauth/start"), Some(body), &[("host", &host)]).await;
    assert_eq!(s, StatusCode::OK, "{started}");
    let http = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build().unwrap();
    let resp = http.get(started["authorize_url"].as_str().unwrap()).send().await.unwrap();
    let back = url::Url::parse(resp.headers()["x-mock-redirect"].to_str().unwrap()).unwrap();
    let back = format!("{}?{}", back.path(), back.query().unwrap());
    let (s, _) = call_with(&env.app, "GET", &back, None, &[("host", &host)]).await;
    assert_eq!(s, StatusCode::OK);
}

#[tokio::test]
async fn a_sign_in_page_the_tools_cover_goes_on_in_the_customers_chat() {
    let chat = start(Kind::Customer, 9).await;
    let (tag, before) = ("covered9", chat.heard().await.len());
    let id = http_server(&chat.env, "shop", &open_mcp().await).await;
    let server = chat.env.state.db.get_mcp_server(&id).await.unwrap().unwrap();
    chat.bot_says(&asks(tag), None).await;
    let scope = chat.scope();
    let said = wall_tools::on_covered_wall(&chat.env.state, &scope, "https://shop.example.com/login", "example.com", "shop.example.com", &[server]).await;
    assert!(said.is_some_and(|p| p.starts_with(COVERED)), "a follow-up turn starts");
    chat.goes_on(COVERED, tag, before).await;
}

#[tokio::test]
async fn a_connection_signed_in_again_goes_on_in_the_customers_chat() {
    let chat = start(Kind::Customer, 10).await;
    let (tag, before) = ("again10", chat.heard().await.len());
    let id = http_server(&chat.env, "notesy", &signin_mcp().await).await;
    let line = json!({
        "kind": "tool_failure", "kwant_id": chat.env.a, "turn_id": chat.turn, "connection": "Notesy", "key": format!("mcp:{id}"),
        "server_id": id, "cause": "sign_in", "needs_you": true, "resolved_at": null,
    });
    chat.bot_says(&asks(tag), Some(line)).await;
    sign_in(&chat.env, &id).await;
    chat.goes_on(SIGNED_IN, tag, before).await;
}

#[tokio::test]
async fn a_suggested_connection_goes_on_in_the_customers_chat() {
    let chat = start(Kind::Customer, 11).await;
    let (tag, before) = ("clock11", chat.heard().await.len());
    chat.bot_says(&asks(tag), None).await;
    let new = NewMcpSuggestion {
        space_id: SpaceId::default_space().as_str().to_string(),
        kwant_id: chat.env.a.clone(),
        turn_id: Some(chat.turn.clone()),
        thread_id: Some(chat.thread.clone()),
        registry_name: "io.example/clock".into(),
        registry_version: "1.0.0".into(),
        title: "Clock".into(),
        description: "The time anywhere".into(),
        reason: "To tell the time".into(),
        plan: "{}".into(),
        ..Default::default()
    };
    let db = &chat.env.state.db;
    let suggestion = db.create_mcp_suggestion_with_card(&new, |_| None).await.unwrap().0;
    assert!(db.claim_mcp_suggestion(&suggestion.id).await.unwrap());
    db.mark_mcp_suggestion_installed(&suggestion.id, "clock-server").await.unwrap();
    assert_eq!(mcp_suggest::carry_on_connected(&chat.env.state, "clock-server").await.len(), 1);
    chat.goes_on(CONNECTED, tag, before).await;
}

// ---- a card answered No, or never ---------------------------------------------------------------

/// Ann asks for something that needs the owner: she hears the bot's reply, and its card waits.
async fn a_waiting_card(chat: &Chat, tag: &str) -> Approval {
    let before = chat.heard().await.len();
    chat.writes(&format!("Please look this up {}", asks(tag))).await;
    let heard = chat.hears(before + 1).await;
    assert!(heard[before].contains(&format!("answer {tag}")), "{heard:?}");
    all_turns_over(&chat.env).await;
    let quoted = format!("\"{tag}\"");
    cards(&chat.env, &chat.env.a, "waiting").await.into_iter().find(|c| c.parameters.contains(&quoted)).expect("the waiting card")
}

async fn late_no(kind: Kind, n: u32) {
    let chat = start(kind, n).await;
    let card = a_waiting_card(&chat, &format!("no{n}")).await;
    let before = chat.heard().await.len();
    resolve(&chat.env, &card, "deny").await;
    let heard = chat.hears(before + 1).await;
    assert_eq!(heard[before], chat.no_answer(), "{heard:?}");
}

#[tokio::test]
async fn a_late_no_tells_the_customer_once() {
    late_no(Kind::Customer, 12).await;
}

#[tokio::test]
async fn a_late_no_tells_the_guest_once() {
    late_no(Kind::Guest, 13).await;
}

async fn expired(kind: Kind, n: u32) {
    let chat = start(kind, n).await;
    let card = a_waiting_card(&chat, &format!("expired{n}")).await;
    let before = chat.heard().await.len();
    chat.env.state.db.backdate_approval_for_test(&card.id, 25).await.unwrap();
    assert_eq!(mcp_runtime::expire_unanswered(&chat.env.state).await, 1);
    let heard = chat.hears(before + 1).await;
    assert_eq!(heard[before], chat.no_answer(), "{heard:?}");
}

#[tokio::test]
async fn a_card_nobody_answered_tells_the_customer_once() {
    expired(Kind::Customer, 14).await;
}

#[tokio::test]
async fn a_card_nobody_answered_tells_the_guest_once() {
    expired(Kind::Guest, 15).await;
}

#[tokio::test]
async fn two_cards_nobody_answered_tell_the_customer_once() {
    let chat = start(Kind::Customer, 16).await;
    let cards = [a_waiting_card(&chat, "first16").await, a_waiting_card(&chat, "second16").await];
    let before = chat.heard().await.len();
    for card in &cards {
        chat.env.state.db.backdate_approval_for_test(&card.id, 25).await.unwrap();
    }
    assert_eq!(mcp_runtime::expire_unanswered(&chat.env.state).await, 2);
    let heard = chat.hears(before + 1).await;
    assert_eq!(heard[before], copy::HANDED_OFF, "{heard:?}");
}

/// A Santa desk has no host who replies, so its guest gets the desk's own line. Its turns raise no
/// card themselves; this one is saved as an earlier turn's.
#[tokio::test]
async fn a_card_nobody_answered_gives_a_santa_desks_guest_the_desks_line() {
    let chat = start(Kind::Maker, 17).await;
    let before = chat.heard().await.len();
    let db = &chat.env.state.db;
    let card = NewApproval {
        turn_id: chat.turn.clone(),
        kwant_id: chat.env.a.clone(),
        tool_name: "memory_search".into(),
        parameters: json!({"query": "santa17"}),
    };
    let card = db.save_approval(&card).await.unwrap();
    assert!(db.park_approval(&card.id, &json!({"thread_id": chat.thread, "purpose": santa_desk::MAKER_PURPOSE})).await.unwrap());
    db.backdate_approval_for_test(&card.id, 25).await.unwrap();
    assert_eq!(mcp_runtime::expire_unanswered(&chat.env.state).await, 1);
    let heard = chat.hears(before + 1).await;
    assert_eq!(heard[before], santa_desk::NO_ANSWER, "{heard:?}");
}

// ---- work handed to a teammate ------------------------------------------------------------------

/// Words that make the bot hand `task` to `to`; `n` names it.
fn hands_over(to: &str, n: u32, task: &str) -> String {
    call_tool_marker("delegate", json!({"to": to, "title": format!("Job {n}"), "task": task}))
}

/// [`hands_over`] in the owner's own words. A teammate's prompt ends with the first 2000 characters
/// of what the owner asked, never what Ann did, and the fake claude goes by the last marker it
/// reads: the markers come after that, so the teammate reads only those of its own task.
fn owner_hands_over(to: &str, n: u32, task: &str) -> String {
    format!("Ask your colleague. {}{}", "There is no hurry. ".repeat(120), hands_over(to, n, task))
}

/// Ann's message makes bot A hand `task` to bot B, once the owner allows it. Returns B's thread
/// and how many messages Ann had heard before. `then_wait`: how long later cards wait.
async fn ann_hands_over(chat: &Chat, n: u32, task: &str, then_wait: u64) -> (String, usize) {
    let (env, before) = (&chat.env, chat.heard().await.len());
    card_waits(env, 60_000);
    chat.writes(&format!("Please ask your colleague {} ASKFIRST REPLYTAG:lead{n}", hands_over(&env.b, n, task))).await;
    let card = the_card(env, &env.a, "pending").await;
    card_waits(env, then_wait);
    resolve(env, &card, "allow_once").await;
    (handed_over(env, &env.a).await, before)
}

/// The thread of the one task `lead` handed over.
async fn handed_over(env: &Env, lead: &str) -> String {
    wait_for("the hand-off", || async { !env.state.db.list_delegations(Some(lead), None, 10).await.unwrap().is_empty() }).await;
    let all = env.state.db.list_delegations(Some(lead), None, 10).await.unwrap();
    assert_eq!(all.len(), 1, "one hand-off");
    all[0].thread_id.clone()
}

/// Bot A's turn after the teammate's work is over, and with it every turn.
async fn lead_goes_on(env: &Env, n: u32) {
    let done = format!("{TASK_DONE} (“Job {n}”)");
    wait_for("the lead's next turn", || async { !invocations_with(&done).is_empty() }).await;
    all_turns_over(env).await;
}

/// Ann heard bot A's reply to her message and its reply after the teammate's work, never the
/// teammate's own words (`theirs`).
async fn ann_heard_only_the_lead(chat: &Chat, before: usize, last: &str, theirs: &str) {
    let heard = chat.hears(before + 2).await;
    assert!(heard[before + 1].contains(&format!("answer {last}")), "{heard:?}");
    assert!(heard.iter().all(|t| !t.contains(theirs)), "the teammate's words stay inside: {heard:?}");
}

async fn teammate_asks(kind: Kind, n: u32) {
    let chat = start(kind, n).await;
    let tag = format!("mate{n}");
    let (thread, before) = ann_hands_over(&chat, n, &format!("Look this up {}", asks(&tag)), 300).await;
    asked_first(&chat.env, &chat.env.b, &thread, &tag).await;
    lead_goes_on(&chat.env, n).await;
    ann_heard_only_the_lead(&chat, before, &format!("lead{n}"), &format!("answer {tag}")).await;
}

#[tokio::test]
async fn a_teammates_work_for_a_customer_asks_first() {
    teammate_asks(Kind::Customer, 18).await;
}

#[tokio::test]
async fn a_teammates_work_for_a_guest_asks_first() {
    teammate_asks(Kind::Guest, 19).await;
}

/// A task whose whole result is `text`.
fn result_is(text: &str) -> String {
    format!("REPLYTEXT:{}", base64::engine::general_purpose::STANDARD.encode(text))
}

async fn lead_asks(kind: Kind, n: u32) {
    let chat = start(kind, n).await;
    let tag = format!("after{n}");
    let task = result_is(&format!("What the colleague found. {}", asks(&tag)));
    let (_, before) = ann_hands_over(&chat, n, &task, 300).await;
    lead_goes_on(&chat.env, n).await;
    asked_first(&chat.env, &chat.env.a, &chat.thread, &tag).await;
    ann_heard_only_the_lead(&chat, before, &tag, "What the colleague found.").await;
}

#[tokio::test]
async fn the_reply_after_a_teammates_work_reaches_the_customer_once() {
    lead_asks(Kind::Customer, 20).await;
}

#[tokio::test]
async fn the_reply_after_a_teammates_work_reaches_the_guest_once() {
    lead_asks(Kind::Guest, 21).await;
}

/// The teammate hands part of the work on: the next bot asks first as well.
#[tokio::test]
async fn work_a_teammate_hands_on_for_a_customer_asks_first() {
    let chat = start(Kind::Customer, 22).await;
    let env = &chat.env;
    let third = json!({"name": "Third", "title": "Helper", "persona_prompt": "", "soul": "", "avatar_sprite": "s", "driver_type": "cli", "preferred_model": "claude"});
    let third = ok(env, "POST", "/api/kwants", third).await["id"].as_str().unwrap().to_string();
    let task = format!("Ask the third one {} ASKFIRST REPLYTAG:middle22", hands_over(&third, 220, &format!("Look this up {}", asks("third22"))));
    ann_hands_over(&chat, 22, &task, 60_000).await;
    // The hand-off itself may need the owner's OK first
    let handed_on = || async { !env.state.db.list_delegations(Some(&env.b), None, 10).await.unwrap().is_empty() };
    wait_for("the second hand-off or its card", || async { handed_on().await || !cards(env, &env.b, "pending").await.is_empty() }).await;
    card_waits(env, 300);
    if let Some(card) = cards(env, &env.b, "pending").await.first() {
        resolve(env, card, "allow_once").await;
    }
    let thread = handed_over(env, &env.b).await;
    asked_first(env, &third, &thread, "third22").await;
    all_turns_over(env).await;
    let heard = chat.heard().await;
    assert!(heard.iter().all(|t| !t.contains("answer third22") && !t.contains("answer middle22")), "{heard:?}");
}

/// The owner allows the teammate's call after its turn ended: the rest of that work still asks.
#[tokio::test]
async fn a_teammates_work_goes_on_asking_after_a_late_allow() {
    let chat = start(Kind::Customer, 23).await;
    let env = &chat.env;
    let (thread, before) = ann_hands_over(&chat, 23, &format!("Look this up {}", asks("mate23")), 300).await;
    asked_first(env, &env.b, &thread, "mate23").await;
    lead_goes_on(env, 23).await;
    chat.hears(before + 2).await;
    says(env, &env.b, &thread, &asks("more23"), None).await;
    let card = the_card(env, &env.b, "waiting").await;
    resolve(env, &card, "allow_once").await;
    wait_for("the teammate's next turn", || async { !prompts(ALLOWED, "more23").is_empty() }).await;
    asked_first(env, &env.b, &thread, "more23").await;
    all_turns_over(env).await;
    let heard = chat.heard().await;
    assert!(heard.iter().all(|t| !t.contains("answer mate23") && !t.contains("answer more23")), "{heard:?}");
}

/// Bot A's kept-going turns in this chat, and kwant's open cards about them.
async fn kept_going(env: &Env, chat: &str) -> (usize, Vec<String>) {
    let turns = common::messages(env, chat).await.iter().filter(|m| m.meta.as_deref().is_some_and(|v| v.contains("\"keep_going\""))).count();
    let open = env.state.db.list_questions(Some("open"), Some(chat), None).await.unwrap();
    (turns, open.into_iter().map(|q| q.id).collect())
}

/// A task from a customer's chat that no turn is known to have handed over: after the lead's
/// reply about it, nothing more starts by itself there.
#[tokio::test]
async fn a_task_from_a_customers_chat_is_not_kept_going_by_itself() {
    let chat = start(Kind::Customer, 32).await;
    let (env, before) = (&chat.env, chat.heard().await.len());
    env.state.db.set_setting("keep_going_turns", "1").await.unwrap();
    let task = json!({"lead_kwant_id": env.a, "specialist_kwant_id": env.b, "thread_id": chat.thread, "title": "Job 32", "task": "Look this up REPLYTAG:mate32"});
    ok(env, "POST", "/api/delegations", task).await;
    lead_goes_on(env, 32).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    all_turns_over(env).await;
    assert_eq!(kept_going(env, &chat.thread).await, (0, vec![]));
    chat.hears(before).await;
}

/// A "Keep going?" card in a customer's chat with no record of whose work it was about.
#[tokio::test]
async fn an_older_keep_going_card_in_a_customers_chat_asks_first() {
    let chat = start(Kind::Customer, 33).await;
    let (env, before) = (&chat.env, chat.heard().await.len());
    let place = QuestionPlace { kwant_id: env.a.clone(), channel_id: None, direct_kwant_id: None, thread_id: Some(chat.thread.clone()), turn_id: None };
    let card = |q: &Question| {
        let message = NewMessage {
            channel_id: None,
            direct_kwant_id: None,
            sender_role: "kwant".into(),
            sender_id: q.kwant_id.clone(),
            text: q.question.clone(),
            reasoning_content: None,
            tool_calls: None,
            tokens_used: 0,
        };
        Some((message, MessageExtra { thread_id: q.thread_id.clone(), meta: Some(json!({"keep_going_card": true})) }))
    };
    let (q, _) = env.state.db.create_question_with_card(&place, "Keep going?", &[], QuestionReason::default(), card).await.unwrap();
    ok(env, "POST", &format!("/api/questions/{}/answer", q.id), json!({"text": format!("Keep going {}", asks("again33"))})).await;
    asked_first(env, &env.a, &chat.thread, "again33").await;
    all_turns_over(env).await;
    chat.hears(before).await;
}

// ---- the owner's own work stays as it is --------------------------------------------------------

#[tokio::test]
async fn the_owners_late_answer_in_their_own_chat_runs_as_before() {
    let chat = start(Kind::Customer, 24).await;
    let (env, before) = (&chat.env, chat.heard().await.len());
    let place = QuestionPlace {
        kwant_id: env.a.clone(),
        channel_id: None,
        direct_kwant_id: Some(env.a.clone()),
        thread_id: None,
        turn_id: Some("an-earlier-turn".into()),
    };
    let q = env.state.db.create_question(&place, "Which day?", &[]).await.unwrap().id;
    ok(env, "POST", &format!("/api/questions/{q}/answer"), json!({"text": format!("Friday {}", asks("own24"))})).await;
    ran_at_once(env, &env.a, "own24").await;
    chat.hears(before).await;
}

async fn owners_answer_in_their_chat(kind: Kind, n: u32) {
    let chat = start(kind, n).await;
    let (tag, before) = (format!("own{n}"), chat.heard().await.len());
    let turn = chat.owner_writes(n, "A note from me").await;
    let q = chat.question(&turn).await;
    ok(&chat.env, "POST", &format!("/api/questions/{q}/answer"), json!({"text": format!("Friday {}", asks(&tag))})).await;
    chat.goes_on_as_the_owners(ANSWERED, &tag, before).await;
}

#[tokio::test]
async fn the_owners_late_answer_in_a_customers_chat_stays_theirs() {
    owners_answer_in_their_chat(Kind::Customer, 25).await;
}

#[tokio::test]
async fn the_owners_late_answer_in_a_guests_chat_stays_theirs() {
    owners_answer_in_their_chat(Kind::Guest, 26).await;
}

/// answer-survives-a-restart: kwant restarts while the turn with the owner's answer waits in line. The
/// thread, which only the owner reads, says so once, and Ann hears nothing of it.
async fn owners_answer_swallowed(kind: Kind, n: u32) {
    let chat = start(kind, n).await;
    let (env, before) = (&chat.env, chat.heard().await.len());
    let q = chat.question(&chat.turn).await;
    env.state.turns.limiter.set_limits(1, 6);
    let _taken = env.state.turns.limiter.try_acquire(&env.a).ok().expect("bot A's only place");
    ok(env, "POST", &format!("/api/questions/{q}/answer"), json!({"text": "Friday"})).await;
    wait_for("the turn to wait in line", || async { env.state.turns.active_turns().iter().any(|t| t.state == "queued") }).await;
    for _ in 0..2 {
        assert_eq!(kwnt::server::routes::interrupt_running_turns(&env.state).await, 0);
    }
    let said = common::messages(env, &chat.thread).await;
    let said = said.iter().filter(|m| m.sender_role == "system" && m.text.contains("couldn't start on your answer")).count();
    assert_eq!(said, 1, "the owner is told once");
    chat.hears(before).await;
}

#[tokio::test]
async fn an_answer_a_restart_swallowed_is_not_told_to_the_customer() {
    owners_answer_swallowed(Kind::Customer, 35).await;
}

#[tokio::test]
async fn an_answer_a_restart_swallowed_is_not_told_to_the_guest() {
    owners_answer_swallowed(Kind::Guest, 36).await;
}

#[tokio::test]
async fn the_owners_step_in_a_customers_chat_stays_theirs() {
    let chat = start(Kind::Customer, 27).await;
    let before = chat.heard().await.len();
    let turn = chat.owner_writes(27, "A note from me").await;
    let id = chat.step(&turn, "other", &format!("Accept the form {}", asks("own27")), None).await;
    ok(&chat.env, "POST", &format!("/api/human-steps/{id}/done"), json!({})).await;
    chat.goes_on_as_the_owners(STEP_DONE, "own27", before).await;
}

#[tokio::test]
async fn the_owners_late_no_in_a_customers_chat_stays_theirs() {
    let chat = start(Kind::Customer, 28).await;
    let before = chat.heard().await.len();
    chat.env.state.db.set_space_approvals(&SpaceId::default_space(), "ask").await.unwrap();
    // A shell command asks in the owner's own turns too
    let command = call_tool_marker("bash", json!({"command": "touch NOTE28", "description": "make a file"}));
    chat.owner_writes(28, &format!("Save this {command} ASKFIRST ASKAS:Bash")).await;
    let card = the_card(&chat.env, &chat.env.a, "waiting").await;
    resolve(&chat.env, &card, "deny").await;
    chat.hears(before).await;
}

#[tokio::test]
async fn the_owners_own_hand_off_runs_as_before() {
    let chat = start(Kind::Customer, 29).await;
    let (env, before) = (&chat.env, chat.heard().await.len());
    let task = format!("Look this up {}", asks("mate29"));
    send_direct(env, &env.a, &format!("{} ASKFIRST REPLYTAG:lead29", owner_hands_over(&env.b, 29, &task)), json!({})).await;
    let thread = handed_over(env, &env.a).await;
    ran_at_once(env, &thread, "mate29").await;
    lead_goes_on(env, 29).await;
    no_cards(env).await;
    chat.hears(before).await;
}

#[tokio::test]
async fn the_owners_next_turn_after_their_hand_off_runs_as_before() {
    let chat = start(Kind::Customer, 30).await;
    let (env, before) = (&chat.env, chat.heard().await.len());
    let task = result_is(&format!("What the colleague found. {}", asks("after30")));
    send_direct(env, &env.a, &format!("Ask your colleague {} ASKFIRST REPLYTAG:lead30", hands_over(&env.b, 30, &task)), json!({})).await;
    lead_goes_on(env, 30).await;
    ran_at_once(env, &env.a, "after30").await;
    chat.hears(before).await;
}

#[tokio::test]
async fn the_owners_hand_off_in_a_customers_chat_stays_theirs() {
    let chat = start(Kind::Customer, 31).await;
    let (env, before) = (&chat.env, chat.heard().await.len());
    let task = format!("Look this up {}", asks("mate31"));
    chat.owner_writes(31, &format!("{} ASKFIRST", owner_hands_over(&env.b, 31, &task))).await;
    let thread = handed_over(env, &env.a).await;
    ran_at_once(env, &thread, "mate31").await;
    lead_goes_on(env, 31).await;
    no_cards(env).await;
    assert!(replies(env, &chat.thread).await.iter().any(|t| t.contains("answer owner31")));
    chat.hears(before).await;
}

/// The owner's own work in a customer's chat stops halfway: it is kept going, and "Keep going?"
/// answered, as before.
#[tokio::test]
async fn the_owners_keep_going_card_in_a_customers_chat_stays_theirs() {
    let chat = start(Kind::Customer, 34).await;
    let (env, before) = (&chat.env, chat.heard().await.len());
    env.state.db.set_setting("keep_going_turns", "1").await.unwrap();
    chat.owner_writes(34, &format!("Ask your colleague {} ASKFIRST", hands_over(&env.b, 34, "Look this up REPLYTAG:mate34"))).await;
    lead_goes_on(env, 34).await;
    wait_for("the card", || async { !kept_going(env, &chat.thread).await.1.is_empty() }).await;
    let (turns, open) = kept_going(env, &chat.thread).await;
    assert_eq!((turns, open.len()), (1, 1));
    ok(env, "POST", &format!("/api/questions/{}/answer", open[0]), json!({"text": format!("Keep going {}", asks("again34"))})).await;
    ran_at_once(env, &chat.thread, "again34").await;
    chat.hears(before).await;
}

// ---- the owner answers Ann themselves -----------------------------------------------------------

const NO_REFUND: &str = "We can't refund this one, but here is a voucher.";

impl Chat {
    /// The owner answers Ann themselves; returns how many messages she has heard by then.
    async fn owner_replies(&self) -> usize {
        let before = self.heard().await.len();
        match &self.who {
            Who::Customer(_) => ok(&self.env, "POST", &format!("{CUSTOMERS}/chats/{}/reply", ANN.id), json!({"text": NO_REFUND})).await,
            Who::Guest { code, .. } => {
                let messages = common::messages(&self.env, &self.thread).await;
                let meta = |m: &kwnt::db::models::Message| serde_json::from_str::<Value>(m.meta.as_deref()?).ok()?["guest_id"].as_str().map(str::to_string);
                let guest = messages.iter().find_map(meta).expect("Ann's message");
                let body = json!({"name": "reply", "body": {"guest": guest, "text": NO_REFUND}});
                ok(&self.env, "POST", &format!("/api/pockets/{code}/action"), body).await
            }
        };
        assert_eq!(self.hears(before + 1).await[before], NO_REFUND);
        before + 1
    }

    /// The thread's lines that say a reply wasn't sent.
    async fn not_sent(&self) -> Vec<String> {
        let messages = common::messages(&self.env, &self.thread).await;
        messages.into_iter().filter(|m| m.sender_role == "system" && m.meta.as_deref().is_some_and(|m| m.contains("reply_not_sent"))).map(|m| m.text).collect()
    }

    /// The bot's reply stays in the thread, with one line under it, and Ann hears nothing after
    /// the `before` messages she has.
    async fn keeps_the_reply(&self, before: usize) {
        wait_for("the line under the reply", || async { !self.not_sent().await.is_empty() }).await;
        self.hears(before).await;
        let last = common::messages(&self.env, &self.thread).await.into_iter().rev().find(|m| m.sender_role == "kwant").unwrap();
        // A saved reply carries the bot's name
        let bot = &last.sender_id;
        assert_eq!(self.not_sent().await, [format!("This reply from {bot} wasn't sent to Ann, because you had already answered.")]);
        assert!(last.text.contains("answer "), "the reply is in the thread: {}", last.text);
    }

    /// The owner allows `card` after its turn ended, and the bot goes on.
    async fn allows(&self, card: &Approval, tag: &str) {
        let v = resolve(&self.env, card, "allow_once").await;
        assert_eq!(v["resumed"], "new_turn", "{v}");
        let quoted = format!("\"{tag}\"");
        wait_for("the turn after Allow", || async { invocations_with(ALLOWED).iter().any(|p| p.contains(&quoted)) }).await;
    }
}

async fn replied_then_allowed(kind: Kind, n: u32) {
    let chat = start(kind, n).await;
    let tag = format!("refund{n}");
    let card = a_waiting_card(&chat, &tag).await;
    let before = chat.owner_replies().await;
    chat.allows(&card, &tag).await;
    chat.keeps_the_reply(before).await;
}

#[tokio::test]
async fn a_late_allow_after_the_owners_reply_doesnt_reach_the_customer() {
    replied_then_allowed(Kind::Customer, 41).await;
}

#[tokio::test]
async fn a_late_allow_after_the_owners_reply_doesnt_reach_the_guest() {
    replied_then_allowed(Kind::Guest, 42).await;
}

/// The bot only said that a person will reply: Allow is the owner's answer, so Ann hears it.
async fn handed_over_then_allowed(kind: Kind, n: u32) {
    let chat = start(kind, n).await;
    let tag = format!("refund{n}");
    let card = a_waiting_card(&chat, &tag).await;
    let before = chat.heard().await.len();
    // Once: the turn after Allow reads this message again in the history
    let wants = common::reply_once_marker("[[person]] Wants a person");
    chat.writes(&format!("Is a person there? {wants}")).await;
    chat.hears(before + 1).await;
    all_turns_over(&chat.env).await;
    chat.allows(&card, &tag).await;
    let heard = chat.hears(before + 2).await;
    assert!(heard[before + 1].contains("answer "), "{heard:?}");
    assert!(chat.not_sent().await.is_empty());
}

#[tokio::test]
async fn a_late_allow_in_a_chat_handed_over_reaches_the_customer() {
    handed_over_then_allowed(Kind::Customer, 43).await;
}

#[tokio::test]
async fn a_late_allow_in_a_chat_handed_over_reaches_the_guest() {
    handed_over_then_allowed(Kind::Guest, 44).await;
}

/// Ann writes again after the owner's reply: the card of that message is answered to her.
async fn a_new_message_then_allowed(kind: Kind, n: u32) {
    let chat = start(kind, n).await;
    a_waiting_card(&chat, &format!("refund{n}")).await;
    chat.owner_replies().await;
    let tag = format!("bill{n}");
    let card = a_waiting_card(&chat, &tag).await;
    let before = chat.heard().await.len();
    chat.allows(&card, &tag).await;
    let heard = chat.hears(before + 1).await;
    assert!(heard[before].contains("answer "), "{heard:?}");
    assert!(chat.not_sent().await.is_empty());
}

#[tokio::test]
async fn a_late_allow_for_a_newer_message_reaches_the_customer() {
    a_new_message_then_allowed(Kind::Customer, 45).await;
}

#[tokio::test]
async fn a_late_allow_for_a_newer_message_reaches_the_guest() {
    a_new_message_then_allowed(Kind::Guest, 46).await;
}

/// The owner answers while the bot still works on Ann's message.
async fn replied_meanwhile(kind: Kind, n: u32) {
    let chat = start(kind, n).await;
    chat.writes(&format!("Refund? SLEEPONCE:busy{n}:4000 REPLYTAG:busy{n}")).await;
    turn_now(&chat.env).await;
    let before = chat.owner_replies().await;
    common::wait_reply(&chat.env, &chat.thread, &format!("answer busy{n}")).await;
    chat.keeps_the_reply(before).await;
}

#[tokio::test]
async fn the_owners_reply_while_the_bot_works_is_all_the_customer_hears() {
    replied_meanwhile(Kind::Customer, 47).await;
}

#[tokio::test]
async fn the_owners_reply_while_the_bot_works_is_all_the_guest_hears() {
    replied_meanwhile(Kind::Guest, 48).await;
}

/// A late turn fails: Ann isn't told that a person will reply after one has, nor a second time.
async fn fails_late(kind: Kind, n: u32, replied: bool) {
    let chat = start(kind, n).await;
    let before = if replied {
        chat.owner_replies().await
    } else {
        let before = chat.heard().await.len();
        chat.writes(&format!("Is a person there? {}", result_is("[[person]] Wants a person"))).await;
        chat.hears(before + 1).await.len()
    };
    all_turns_over(&chat.env).await;
    let q = chat.question(&chat.turn).await;
    ok(&chat.env, "POST", &format!("/api/questions/{q}/answer"), json!({"text": format!("Friday FAILTURN REPLYTAG:failed{n}")})).await;
    wait_for("the follow-up turn", || async { !prompts(ANSWERED, &format!("failed{n}")).is_empty() }).await;
    all_turns_over(&chat.env).await;
    chat.hears(before).await;
    assert!(chat.not_sent().await.is_empty(), "nothing was written that could be sent");
}

#[tokio::test]
async fn a_late_failure_after_the_owners_reply_says_nothing_to_the_customer() {
    fails_late(Kind::Customer, 49, true).await;
}

#[tokio::test]
async fn a_late_failure_after_the_owners_reply_says_nothing_to_the_guest() {
    fails_late(Kind::Guest, 50, true).await;
}

#[tokio::test]
async fn a_late_failure_in_a_chat_handed_over_doesnt_tell_the_customer_again() {
    fails_late(Kind::Customer, 51, false).await;
}

#[tokio::test]
async fn a_late_failure_in_a_chat_handed_over_doesnt_tell_the_guest_again() {
    fails_late(Kind::Guest, 52, false).await;
}

/// kwant restarts while the bot works on Ann's message, after the owner answered her. `again`: she
/// wrote once more, and the restart lost it. Returns the chat and how many messages she had by then.
async fn replied_then_restarted(kind: Kind, n: u32, again: bool) -> (Chat, usize) {
    let chat = start(kind, n).await;
    let env = &chat.env;
    chat.writes(&format!("Refund? SLEEPONCE:cut{n}:4000 REPLYTAG:cut{n}")).await;
    let (turn, _) = turn_now(env).await;
    wait_for("the turn's record", || async { env.state.db.running_turn(&turn).await.unwrap().is_some() }).await;
    let record = env.state.db.running_turn(&turn).await.unwrap().unwrap();
    chat.owner_replies().await;
    all_turns_over(env).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    if again {
        // All that is left of a message that waited for the bot
        env.state.db.customer_note_inbound(SpaceId::default_space().as_str(), ANN.id).await.unwrap();
    }
    let before = chat.heard().await.len();
    let _ = env.state.db.take_running_turns().await;
    env.state.db.add_running_turn(&record).await.unwrap();
    assert_eq!(kwnt::server::routes::interrupt_running_turns(&env.state).await, 1);
    (chat, before)
}

#[tokio::test]
async fn a_restart_after_the_owners_reply_says_nothing_to_the_customer() {
    let (chat, before) = replied_then_restarted(Kind::Customer, 53, false).await;
    chat.hears(before).await;
}

#[tokio::test]
async fn a_restart_after_the_owners_reply_says_nothing_to_the_guest() {
    let (chat, before) = replied_then_restarted(Kind::Guest, 54, false).await;
    chat.hears(before).await;
}

/// Nobody has read what Ann wrote after the owner's reply: she hears that a person will.
#[tokio::test]
async fn a_restart_that_lost_the_customers_next_message_still_tells_them() {
    let (chat, before) = replied_then_restarted(Kind::Customer, 55, true).await;
    assert_eq!(chat.hears(before + 1).await[before], copy::HANDED_OFF);
}
