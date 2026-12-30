//! Quiet chats and stopped hand-offs. "While you were away" runs only in the owner's own chats, and
//! a chat it skips doesn't use up the day's runs. When the owner stops everything a bot handed to
//! teammates for a customer's or a guest's message, the one who wrote still hears once that a
//! person will reply, and the owner has the chat; the bot isn't resumed.
//!
//! Every model call goes to the fake claude (tests/common), Telegram to the mock Bot API.

mod common;
#[path = "support/mock_telegram.rs"]
mod mock_telegram;

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use common::{call, call_tool_marker, invocations_with, send_direct, setup_with, Env};
use kwnt::db::models::Approval;
use kwnt::db::spaces::SpaceId;
use kwnt::pocket::{self, guest, listener};
use kwnt::server::telegram::customers::copy;
use mock_telegram::{Bot, MockTelegram, Person};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;
use tower::ServiceExt;

const CUSTOMERS: &str = "/api/connections/telegram/customers";
const ANN: Person = Person { id: 5101, first_name: "Ann", username: "ann_customer" };

// ---- a chat with somebody outside (as in follow_up_options_test.rs) -----------------------------

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// A customer on Telegram.
    Customer,
    /// A guest at a front desk.
    Guest,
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
async fn a_guest(env: &Env) -> Who {
    env.state.db.set_setting(pocket::SETTING, "on").await.unwrap();
    ok(env, "POST", "/api/settings", json!({"pocket_public_url": "https://pocket.example.net"})).await;
    listener::reconcile(&env.state).await;
    let page = guest::router(env.state.clone());
    let spec = json!({"title": "Sea-view flat", "place": "Piran", "host_name": "Emma", "guide": "Check-out: 10 AM", "answer_bot": env.a});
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
        Kind::Guest => a_guest(&env).await,
    };
    let mut chat = Chat { env, who, thread: String::new() };
    chat.writes(&format!("Hello SLEEPONCE:hello{n}:1500 REPLYTAG:hello{n}")).await;
    chat.thread = turn_now(&chat.env).await.1;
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

    /// Ann hears nothing after the `n` messages she already has.
    async fn hears_no_more(&self, n: usize) -> Vec<String> {
        self.hears(n).await;
        tokio::time::sleep(Duration::from_secs(3)).await;
        self.hears(n).await
    }

    /// Whether the chat waits for the owner.
    async fn owner_has_it(&self) -> bool {
        match &self.who {
            Who::Customer(_) => {
                let row = self.env.state.db.customer_chat(SpaceId::default_space().as_str(), ANN.id).await.unwrap();
                row.expect("Ann's chat").handoff_at.is_some()
            }
            Who::Guest { page, code, key } => {
                let cookie = guest::guest_cookie(code);
                let (_, v) = page_call(page, "GET", &format!("/api/pocket/{code}/state"), None, Some((&cookie, key))).await;
                v["view"]["waiting_for_host"] == true
            }
        }
    }

    /// The owner writes in this chat's thread and bot A answers `answer owner{n}`; work it handed
    /// over may still run.
    async fn owner_writes(&self, n: u32, text: &str) {
        let body = json!({"thread_id": self.thread, "prompt": format!("{text} REPLYTAG:owner{n}"), "sender_id": "user"});
        ok(&self.env, "POST", "/api/chat/send", body).await;
        common::wait_reply(&self.env, &self.thread, &format!("answer owner{n}")).await;
        self.lead_is_idle().await;
    }

    /// Bot A has no turn, and nothing runs in this chat.
    async fn lead_is_idle(&self) {
        let turns = &self.env.state.turns;
        wait_for("bot A's turns to end", || async {
            !turns.has_job(&self.thread) && turns.active_turns().iter().all(|t| t.kwant_id != self.env.a)
        })
        .await;
    }

    /// Bot A's replies in this chat. A teammate's own ending may say "Stopped work on …" here, in the
    /// teammate's name: that isn't bot A's.
    async fn replies(&self) -> usize {
        let name = self.env.state.db.get_kwant(&self.env.a).await.unwrap().expect("bot A").name;
        let all = common::messages(&self.env, &self.thread).await;
        let n = all.iter().filter(|m| m.sender_role == "kwant" && m.sender_id == name).count();
        assert!(n > 0, "bot A has answered here: {all:?}");
        n
    }

    /// Ann's message makes bot A hand `task` to `to`, once the owner allows it: Ann hears bot A's
    /// reply, `answer lead{n}`. Returns the hand-off's id.
    async fn hands_over(&self, to: &str, n: u32, task: &str) -> String {
        let (env, before, had) = (&self.env, self.heard().await.len(), hand_offs(&self.env).await);
        self.writes_with_a_card(&format!("Please ask your colleague {} REPLYTAG:lead{n}", hands_over(to, n, task))).await;
        wait_for("the hand-off", || async { hand_offs(env).await.len() > had.len() }).await;
        let heard = self.hears(before + 1).await;
        assert!(heard[before].contains(&format!("answer lead{n}")), "{heard:?}");
        self.lead_is_idle().await;
        let new: Vec<String> = hand_offs(env).await.into_iter().filter(|d| !had.contains(d)).collect();
        assert_eq!(new.len(), 1, "one hand-off");
        new[0].clone()
    }

    /// Ann writes something that makes bot A call one tool, and the owner allows the call.
    async fn writes_with_a_card(&self, text: &str) {
        card_waits(&self.env, 60_000);
        self.writes(&format!("{text} ASKFIRST")).await;
        let card = the_card(&self.env, &self.env.a).await;
        card_waits(&self.env, 300);
        allow(&self.env, &card).await;
    }

    /// After every hand-off was stopped: Ann, who had heard `before` messages, hears once that a
    /// person will reply, the owner has the chat, and bot A, which had `replies` replies there,
    /// isn't resumed.
    async fn a_person_will_reply(&self, before: usize, replies: usize) {
        let heard = self.hears_no_more(before + 1).await;
        assert_eq!(heard[before], self.no_answer(), "{heard:?}");
        assert!(self.owner_has_it().await, "the owner has the chat");
        assert_eq!(self.replies().await, replies, "bot A isn't resumed");
    }
}

fn card_waits(env: &Env, ms: u64) {
    env.state.approval_wait_ms.store(ms, Ordering::Relaxed);
}

/// `bot`'s one open card.
async fn the_card(env: &Env, bot: &str) -> Approval {
    let open = || async { env.state.db.list_approvals(&SpaceId::default_space(), Some("pending"), Some(bot)).await.unwrap() };
    wait_for("the card", || async { !open().await.is_empty() }).await;
    let mut all = open().await;
    assert_eq!(all.len(), 1, "{all:?}");
    all.remove(0)
}

async fn allow(env: &Env, card: &Approval) {
    for _ in 0..200 {
        let (s, v) = call(&env.app, "POST", &format!("/api/approvals/{}/resolve", card.id), Some(json!({"decision": "allow_once"}))).await;
        if s != StatusCode::CONFLICT {
            assert_eq!(s, StatusCode::OK, "{v}");
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the card never took an answer");
}

/// Words that make the bot hand `task` to `to`; `n` names it.
fn hands_over(to: &str, n: u32, task: &str) -> String {
    call_tool_marker("delegate", json!({"to": to, "title": format!("Job {n}"), "task": task}))
}

/// Everything bot A handed over so far.
async fn hand_offs(env: &Env) -> Vec<String> {
    env.state.db.list_delegations(Some(&env.a), None, 10).await.unwrap().into_iter().map(|d| d.id).collect()
}

/// Work that takes longer than the test: it ends when it is stopped.
fn long_work(n: u32) -> String {
    format!("Look this up SLEEPONCE:mate{n}:90000 REPLYTAG:mate{n}")
}

/// The owner stops one hand-off.
async fn stop(env: &Env, id: &str) {
    ok(env, "POST", &format!("/api/delegations/{id}/cancel"), json!({})).await;
    assert_eq!(env.state.db.get_delegation(id).await.unwrap().unwrap().status, "cancelled");
}

async fn a_third_bot(env: &Env) -> String {
    let third = json!({"name": "Third", "title": "Helper", "persona_prompt": "", "soul": "", "avatar_sprite": "s", "driver_type": "cli", "preferred_model": "claude"});
    ok(env, "POST", "/api/kwants", third).await["id"].as_str().unwrap().to_string()
}

// ---- "While you were away" ----------------------------------------------------------------------

/// Makes everything in `chat` three hours older.
async fn goes_quiet(env: &Env, chat: &str) {
    wait_for("the chat's work to end", || async { !env.state.turns.has_job(chat) && env.state.turns.active_turns().is_empty() }).await;
    let path = env.state.config.data_dir.join("kwnt.db");
    let pool = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect(&format!("sqlite://{}", path.display())).await.unwrap();
    for m in common::messages(env, chat).await {
        let at = m.created_at.unwrap() - chrono::Duration::hours(3);
        sqlx::query("UPDATE messages SET created_at = datetime(?) WHERE id = ?").bind(at).bind(&m.id).execute(&pool).await.unwrap();
    }
    pool.close().await;
}

/// The chats a look for quiet chats starts a run in.
async fn runs_start_in(env: &Env) -> Vec<String> {
    let v = ok(env, "POST", "/api/work-ahead/run", json!({})).await;
    assert_eq!(v["enabled"], true, "{v}");
    v["started"].as_array().unwrap().iter().map(|s| s["context_id"].as_str().unwrap().to_string()).collect()
}

/// Runs counted for the space today.
async fn runs_today(env: &Env) -> i64 {
    let day = kwnt::server::work_ahead::day_of(chrono::Utc::now());
    env.state.db.work_ahead_runs_on(&SpaceId::default_space(), &day).await.unwrap().0
}

/// The owner wrote in Ann's chat and in their own; both are quiet, Ann's is the newer one, and
/// the day has one run: it goes to the owner's own chat.
async fn a_quiet_chat_with_ann(kind: Kind, n: u32) {
    let chat = start(kind, n).await;
    let env = &chat.env;
    chat.owner_writes(n, "A note from me").await;
    goes_quiet(env, &chat.thread).await;
    let before = chat.heard().await.len();
    assert!(runs_start_in(env).await.is_empty(), "no run in Ann's chat");
    assert_eq!(runs_today(env).await, 0, "the day's runs are all left");
    assert!(env.state.db.last_work_ahead_run(&chat.thread).await.unwrap().is_none());

    ok(env, "POST", "/api/settings", json!({"work_ahead_daily_cap": 1})).await;
    send_direct(env, &env.a, &format!("Plan the week REPLYTAG:own{n}"), json!({})).await;
    common::wait_reply(env, &env.a, &format!("answer own{n}")).await;
    goes_quiet(env, &env.a).await;
    chat.owner_writes(n + 1000, "Another note").await;
    goes_quiet(env, &chat.thread).await;
    assert_eq!(runs_start_in(env).await, std::slice::from_ref(&env.a), "the day's one run is for the owner's own chat");
    all_turns_over(env).await;
    chat.hears(before).await;
}

#[tokio::test]
async fn a_quiet_customers_chat_gets_no_run_and_uses_none_up() {
    a_quiet_chat_with_ann(Kind::Customer, 1).await;
}

#[tokio::test]
async fn a_quiet_guests_chat_gets_no_run_and_uses_none_up() {
    a_quiet_chat_with_ann(Kind::Guest, 2).await;
}

#[tokio::test]
async fn the_owners_own_quiet_thread_gets_its_run_as_before() {
    let env = setup_with(|_| {}).await;
    let thread = env.state.db.create_thread(&env.a, "Mine", "chat", None, "user").await.unwrap().id;
    ok(&env, "POST", "/api/chat/send", json!({"thread_id": thread, "prompt": "Plan the week REPLYTAG:own3", "sender_id": "user"})).await;
    common::wait_reply(&env, &thread, "answer own3").await;
    goes_quiet(&env, &thread).await;
    assert_eq!(runs_start_in(&env).await, [thread]);
    assert_eq!(runs_today(&env).await, 1);
    all_turns_over(&env).await;
}

// ---- everything a bot handed over was stopped ---------------------------------------------------

async fn the_whole_hand_off_is_stopped(kind: Kind, n: u32) {
    let chat = start(kind, n).await;
    let id = chat.hands_over(&chat.env.b, n, &long_work(n)).await;
    let (before, replies) = (chat.heard().await.len(), chat.replies().await);
    stop(&chat.env, &id).await;
    chat.a_person_will_reply(before, replies).await;
}

#[tokio::test]
async fn a_stopped_hand_off_still_gets_the_customer_an_answer() {
    the_whole_hand_off_is_stopped(Kind::Customer, 4).await;
}

#[tokio::test]
async fn a_stopped_hand_off_still_gets_the_guest_an_answer() {
    the_whole_hand_off_is_stopped(Kind::Guest, 5).await;
}

#[tokio::test]
async fn two_hand_offs_stopped_together_tell_the_customer_once() {
    let chat = start(Kind::Customer, 6).await;
    let third = a_third_bot(&chat.env).await;
    let first = chat.hands_over(&chat.env.b, 6, &long_work(6)).await;
    let second = chat.hands_over(&third, 60, &long_work(60)).await;
    let (before, replies) = (chat.heard().await.len(), chat.replies().await);
    tokio::join!(stop(&chat.env, &first), stop(&chat.env, &second));
    chat.a_person_will_reply(before, replies).await;
}

/// Bot A is answering Ann's next message when the owner stops the hand-off: that reply comes
/// first, then the line.
#[tokio::test]
async fn a_hand_off_stopped_during_a_reply_tells_the_customer_after_it() {
    let chat = start(Kind::Customer, 7).await;
    let id = chat.hands_over(&chat.env.b, 7, &long_work(7)).await;
    let before = chat.heard().await.len();
    chat.writes("And one more thing SLEEPONCE:next7:4000 REPLYTAG:next7").await;
    turn_now(&chat.env).await;
    stop(&chat.env, &id).await;
    let heard = chat.hears_no_more(before + 2).await;
    assert!(heard[before].contains("answer next7"), "{heard:?}");
    assert_eq!(heard[before + 1], chat.no_answer(), "{heard:?}");
}

// ---- as before ----------------------------------------------------------------------------------

#[tokio::test]
async fn one_of_two_hand_offs_stopped_goes_on_as_before() {
    let chat = start(Kind::Customer, 8).await;
    let env = &chat.env;
    let third = a_third_bot(env).await;
    let first = chat.hands_over(&env.b, 8, &long_work(8)).await;
    chat.hands_over(&third, 80, "Look this up SLEEPONCE:mate80:8000 REPLYTAG:mate80").await;
    let before = chat.heard().await.len();
    stop(env, &first).await;
    wait_for("the lead's next turn", || async { invocations_with("“Job 80”").iter().any(|p| p.contains("All 2 tasks you delegated have ended")) }).await;
    let heard = chat.hears_no_more(before + 1).await;
    assert!(heard[before].contains("answer ") && heard[before] != chat.no_answer(), "bot A's own answer: {heard:?}");
}

#[tokio::test]
async fn the_owners_own_hand_off_stopped_in_a_customers_chat_stays_theirs() {
    let chat = start(Kind::Customer, 9).await;
    let env = &chat.env;
    chat.owner_writes(9, &format!("Ask your colleague {} ASKFIRST", hands_over(&env.b, 9, &long_work(9)))).await;
    let (before, replies) = (chat.heard().await.len(), chat.replies().await);
    let all = hand_offs(env).await;
    assert_eq!(all.len(), 1, "one hand-off");
    stop(env, &all[0]).await;
    chat.hears_no_more(before).await;
    assert!(!chat.owner_has_it().await);
    assert_eq!(chat.replies().await, replies, "bot A isn't resumed");
}

#[tokio::test]
async fn a_hand_off_stopped_after_the_owner_replied_says_nothing_more() {
    let chat = start(Kind::Customer, 10).await;
    let id = chat.hands_over(&chat.env.b, 10, &long_work(10)).await;
    let before = chat.heard().await.len();
    ok(&chat.env, "POST", &format!("{CUSTOMERS}/chats/{}/reply", ANN.id), json!({"text": "Friday works, see you then."})).await;
    let heard = chat.hears(before + 1).await;
    assert_eq!(heard[before], "Friday works, see you then.");
    stop(&chat.env, &id).await;
    chat.hears_no_more(before + 1).await;
    assert!(!chat.owner_has_it().await);
}

/// The owner stops the reply bot A is writing, then the hand-off: Ann is told once.
#[tokio::test]
async fn a_hand_off_stopped_after_the_reply_was_tells_the_customer_once() {
    let chat = start(Kind::Customer, 11).await;
    let id = chat.hands_over(&chat.env.b, 11, &long_work(11)).await;
    let before = chat.heard().await.len();
    chat.writes("And one more thing SLEEPONCE:next11:60000 REPLYTAG:next11").await;
    turn_now(&chat.env).await;
    ok(&chat.env, "POST", &format!("/api/threads/{}/cancel", chat.thread), json!({})).await;
    let heard = chat.hears(before + 1).await;
    assert_eq!(heard[before], chat.no_answer(), "{heard:?}");
    if chat.env.state.db.get_delegation(&id).await.unwrap().unwrap().is_open() {
        stop(&chat.env, &id).await;
    }
    chat.hears_no_more(before + 1).await;
}

/// Ann asks bot A to leave it, and bot A stops its own hand-off: its reply is her answer.
#[tokio::test]
async fn a_hand_off_the_bot_stops_itself_is_answered_by_its_reply() {
    let chat = start(Kind::Customer, 12).await;
    let id = chat.hands_over(&chat.env.b, 12, &long_work(12)).await;
    let before = chat.heard().await.len();
    chat.writes_with_a_card(&format!("Never mind {} REPLYTAG:left12", call_tool_marker("delegation_cancel", json!({"id": id})))).await;
    let heard = chat.hears_no_more(before + 1).await;
    assert!(heard[before].contains("answer left12"), "{heard:?}");
    assert_eq!(chat.env.state.db.get_delegation(&id).await.unwrap().unwrap().status, "cancelled");
}
