//! Customer chats on Telegram (roadmap 10b) against the mock Bot API: a business's customers
//! write to a second bot, and the answering bot's replies go back to that customer's chat only.
//! Fake tokens only, never api.telegram.org. The person's own link is tested in telegram_test.rs,
//! unchanged; here it is checked only beside customer chats.

mod common;
#[path = "support/mock_telegram.rs"]
mod mock_telegram;

use axum::http::StatusCode;
use common::{call, call_tool_marker, call_with, invocations_with, setup, Env};
use kwnt::db::spaces::SpaceId;
use kwnt::drivers::CUSTOMER_NOTE;
use kwnt::server::telegram::customers::copy;
use mock_telegram::{Bot, MockTelegram, Person, PERSON};
use serde_json::{json, Value};
use std::time::Duration;

const BASE: &str = "/api/connections/telegram/customers";
const SPACE: &str = "spc_default";

const ANN: Person = Person { id: 5101, first_name: "Ann", username: "ann_customer" };
const BEN: Person = Person { id: 5102, first_name: "Ben", username: "ben_customer" };
const CAT: Person = Person { id: 5103, first_name: "Cat", username: "cat_customer" };

/// [`common::wait_for`] with 60 s, as in telegram_test.rs (busy runners).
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

async fn status(env: &Env) -> Value {
    let (s, v) = call(&env.app, "GET", BASE, None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v
}

/// A fresh mock bot saved as the customer bot, answered by bot A; kwant is polling it.
async fn customers_on(env: &Env, tg: &MockTelegram, n: u32) -> Bot {
    let bot = tg.bot(n);
    // The person's yes goes with the first save, as in telegram_test.rs
    let (s, v) = call(&env.app, "PUT", &format!("{BASE}/token"), Some(json!({"token": bot.token, "accept_risk": true}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (s, v) = call(&env.app, "PATCH", BASE, Some(json!({"kwant_id": env.a}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["state"], "on", "{v}");
    tg.wait_call(&bot, "getUpdates", |_| true).await;
    bot
}

/// Every sendMessage to anyone but `chat`.
fn sent_elsewhere(tg: &MockTelegram, bot: &Bot, chat: i64) -> Vec<String> {
    tg.sent(bot).iter().filter(|c| c.chat() != chat).map(|c| format!("{}: {}", c.chat(), c.text())).collect()
}

async fn chat_row(env: &Env, who: &Person) -> kwnt::db::telegram_customers::CustomerChat {
    env.state.db.customer_chat(SPACE, who.id).await.unwrap().expect("a customer chat row")
}

fn meta(m: &kwnt::db::models::Message) -> Value {
    serde_json::from_str(m.meta.as_deref().unwrap_or("{}")).unwrap_or(Value::Null)
}

// --- Settings -------------------------------------------------------------------------------

#[tokio::test]
async fn off_by_default_and_on_only_with_a_token_and_a_bot() {
    let env = setup().await;
    let tg = mock_telegram::shared();
    let v = status(&env).await;
    assert_eq!(v["state"], "off", "{v}");
    assert_eq!(v["limits"], json!({"max_chats": 200, "per_hour": 20}));
    assert!(v["default_kwant_id"].is_null(), "no pack applied, so no default bot: {v}");

    // A token alone: saved, not listening (no pack lead to answer)
    let bot = tg.bot(1);
    let (s, v) = call(&env.app, "PUT", &format!("{BASE}/token"), Some(json!({"token": bot.token, "accept_risk": true}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["state"], "no_bot", "{v}");
    assert_eq!(v["bot"], json!({"username": bot.username, "name": bot.name}));
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(tg.calls_of(&bot, "getUpdates").is_empty(), "nobody answers, so nothing is read");

    // A bot from another space or a made-up id is refused
    let (s, v) = call(&env.app, "PATCH", BASE, Some(json!({"kwant_id": "nope"}))).await;
    assert_eq!((s, v["error"]["code"].as_str()), (StatusCode::BAD_REQUEST, Some("no_such_bot")), "{v}");
    let (s, v) = call(&env.app, "PATCH", BASE, Some(json!({"kwant_id": 7}))).await;
    assert_eq!((s, v["error"]["code"].as_str()), (StatusCode::BAD_REQUEST, Some("bad_kwant_id")), "{v}");

    // Picking a bot turns it on; null turns it off again
    let (s, v) = call(&env.app, "PATCH", BASE, Some(json!({"kwant_id": env.a}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["state"], "on");
    assert_eq!(v["kwant"]["id"], env.a.as_str());
    tg.wait_call(&bot, "getUpdates", |_| true).await;
    wait_for("listening", || async { status(&env).await["status"] == "listening" }).await;
    let (_, v) = call(&env.app, "PATCH", BASE, Some(json!({"kwant_id": null}))).await;
    assert_eq!(v["state"], "no_bot", "{v}");
    assert!(kwnt::server::telegram::customers::runner(&env.state, SPACE).is_none());

    // Delete forgets the token
    let (s, v) = call(&env.app, "DELETE", BASE, None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["state"], "off");
    assert!(kwnt::server::telegram::customers::load_token(&env.state, SPACE).await.unwrap().is_none());
    // Its own vault owner: the person's link has no token
    assert!(kwnt::server::telegram::load_token(&env.state, SPACE).await.unwrap().is_none());
}

#[tokio::test]
async fn the_first_customer_bot_waits_for_the_persons_yes() {
    let env = setup().await;
    let tg = mock_telegram::shared();
    let uri = format!("{BASE}/token");
    let bot = tg.bot(901);
    let (s, v) = call(&env.app, "PUT", &uri, Some(json!({"token": bot.token}))).await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    assert!(v["error"].is_string(), "a plain sentence: {v}");
    assert_eq!((&v["needs_bitwarden"], &v["can_accept"]), (&json!(true), &json!(true)), "{v}");
    assert!(!v.to_string().contains(&bot.token), "{v}");
    assert!(tg.calls(&bot).is_empty(), "Telegram wasn't asked: {:?}", tg.calls(&bot));
    assert_eq!(status(&env).await["state"], "off");
    assert!(kwnt::server::telegram::customers::load_token(&env.state, SPACE).await.unwrap().is_none());

    let (s, v) = call(&env.app, "PUT", &uri, Some(json!({"token": bot.token, "accept_risk": true}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["state"], "no_bot", "{v}");
    // Once for the server: another bot, and the person's own, aren't asked again
    let (s, v) = call(&env.app, "PUT", &uri, Some(json!({"token": tg.bot(902).token}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (s, v) = call(&env.app, "PUT", "/api/connections/telegram/token", Some(json!({"token": tg.bot(903).token}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
}

#[tokio::test]
async fn only_the_person_sets_up_customer_chats() {
    let env = setup().await;
    let _tg = mock_telegram::shared();
    let auth = [("authorization", "Bearer not-the-person")];
    for (m, uri) in [
        ("GET", BASE.to_string()),
        ("PUT", format!("{BASE}/token")),
        ("PATCH", BASE.to_string()),
        ("DELETE", BASE.to_string()),
        ("POST", format!("{BASE}/chats/5101/reply")),
    ] {
        let body = match m {
            "PUT" => Some(json!({"token": mock_telegram::fake_token(2).1})),
            "POST" => Some(json!({"text": "hi"})),
            _ => Some(json!({})),
        };
        let (s, _) = call_with(&env.app, m, &uri, body, &auth).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{m} {uri}");
    }
    assert_ne!(common::call_remote(&env.app, "PUT", &format!("{BASE}/token")).await, StatusCode::OK);
    let (s, v) = call(&env.app, "PUT", &format!("{BASE}/token"), Some(json!({"token": "hello"}))).await;
    assert_eq!((s, v["error"]["code"].as_str()), (StatusCode::BAD_REQUEST, Some("token_shape")));
    let (_, unknown) = mock_telegram::fake_token(9_998);
    let (s, v) = call(&env.app, "PUT", &format!("{BASE}/token"), Some(json!({"token": unknown, "accept_risk": true}))).await;
    assert_eq!((s, v["error"]["code"].as_str()), (StatusCode::BAD_REQUEST, Some("token_rejected")), "{v}");
    assert!(!v.to_string().contains(&unknown));
}

// --- Inbound and outbound -------------------------------------------------------------------

#[tokio::test]
async fn each_customer_gets_their_own_thread_and_only_their_reply() {
    let env = setup().await;
    let tg = mock_telegram::shared();
    let bot = customers_on(&env, tg, 10).await;

    tg.text(&bot, &ANN, "When do you open? REPLYTAG:ann10");
    tg.text(&bot, &BEN, "Do you ship to Spain? REPLYTAG:ben10");
    let to_ann = tg.wait_send(&bot, |c| c.text().contains("answer ann10")).await;
    let to_ben = tg.wait_send(&bot, |c| c.text().contains("answer ben10")).await;
    assert_eq!(to_ann.chat(), ANN.id);
    assert_eq!(to_ben.chat(), BEN.id);
    assert!(tg.sent(&bot).iter().all(|c| c.buttons().is_empty()), "plain text, no buttons");
    assert!(tg.sent(&bot).iter().all(|c| c.body.get("parse_mode").is_none()), "plain text");

    // Two threads with bot A, named after the customers
    let (ann, ben) = (chat_row(&env, &ANN).await, chat_row(&env, &BEN).await);
    assert_ne!(ann.thread_id, ben.thread_id);
    for (row, name) in [(&ann, "Ann"), (&ben, "Ben")] {
        let t = env.state.db.get_thread(&row.thread_id).await.unwrap().unwrap();
        assert_eq!((t.title.as_str(), t.kwant_id.as_str(), t.created_by.as_str()), (name, env.a.as_str(), "telegram-customer"));
        assert_eq!(row.kwant_id, env.a);
    }
    let msgs = env.state.db.list_messages(&ann.thread_id, 100).await.unwrap();
    let hers = msgs.iter().find(|m| m.sender_role == "user").expect("Ann's message");
    assert_eq!(hers.sender_id, format!("telegram-customer:{}", ANN.id));
    assert_eq!(meta(hers)["source"], "telegram-customer");
    assert_eq!(meta(hers)["from_customer"], "Ann");
    assert!(msgs.iter().any(|m| m.sender_role == "kwant" && m.text.contains("answer ann10")), "the reply is in the thread too");
    assert!(!msgs.iter().any(|m| m.text.contains("ben10")), "nothing of Ben's in Ann's thread");

    // The bot read Ann's words as a customer's, with the note
    let prompt = invocations_with("ann10").pop().expect("Ann's turn");
    assert!(prompt.contains(CUSTOMER_NOTE), "{prompt}");
    assert!(prompt.contains("outside person"), "{prompt}");

    // Ann again: the same thread
    tg.text(&bot, &ANN, "And on Sunday? REPLYTAG:ann10b");
    let again = tg.wait_send(&bot, |c| c.text().contains("answer ann10b")).await;
    assert_eq!(again.chat(), ANN.id);
    assert_eq!(chat_row(&env, &ANN).await.thread_id, ann.thread_id);
    assert_eq!(env.state.db.customer_chat_count(SPACE).await.unwrap(), 2);
    let v = status(&env).await;
    assert_eq!(v["counts"]["chats"], 2, "{v}");
    assert_eq!(v["counts"]["active"], 2, "{v}");
}

/// lead-hears-who-wasnt-sent: the bot that answers customers also leads a team. "B is on it" in a
/// customer's chat hands nothing on, as before, and starts no second turn there.
#[tokio::test]
async fn a_customers_chat_gets_no_turn_about_who_wasnt_sent() {
    let env = setup().await;
    env.state.db.set_setting("keep_going_turns", "2").await.unwrap();
    let tg = mock_telegram::shared();
    let bot = customers_on(&env, tg, 91).await;
    let team = json!({"name": "unsent-desk", "lead_kwant_id": env.a, "member_kwants": [env.a, env.b]});
    let (s, v) = call(&env.app, "POST", "/api/teams", Some(team)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let b = env.state.db.get_kwant(&env.b).await.unwrap().unwrap().name;
    let reply = common::reply_once_marker(&format!("It is on its way UNSENT70. @{b} please send the parcel."));
    tg.text(&bot, &ANN, &format!("Where is my parcel? {reply}"));
    tg.wait_send(&bot, |c| c.text().contains("UNSENT70")).await;
    let thread = chat_row(&env, &ANN).await.thread_id;
    wait_for("the customer's chat to be quiet", || async { !env.state.turns.has_job(&thread) }).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let msgs = env.state.db.list_messages(&thread, 100).await.unwrap();
    assert_eq!(msgs.iter().filter(|m| m.sender_role == "kwant").count(), 1, "one answer: {msgs:?}");
    assert_eq!(tg.sent(&bot).iter().filter(|c| c.chat() == ANN.id).count(), 1);
    assert!(invocations_with("[kwnt: Not sent to ").is_empty());
}

#[tokio::test]
async fn groups_channels_bots_and_forwards_are_ignored() {
    let env = setup().await;
    let tg = mock_telegram::shared();
    let bot = customers_on(&env, tg, 20).await;

    let mut group = tg.message(&bot, &ANN, "hi REPLYTAG:g20");
    group["chat"] = json!({"id": -100500, "type": "group", "title": "A group"});
    tg.inject(&bot, json!({"message": group}));
    let mut supergroup = tg.message(&bot, &ANN, "hi REPLYTAG:g20");
    supergroup["chat"] = json!({"id": -100501, "type": "supergroup", "title": "A supergroup"});
    tg.inject(&bot, json!({"message": supergroup}));
    tg.inject(&bot, json!({"channel_post": {"message_id": 1, "chat": {"id": -100502, "type": "channel"}, "date": 1, "text": "post"}}));
    let mut from_bot = tg.message(&bot, &ANN, "hi REPLYTAG:g20");
    from_bot["from"]["is_bot"] = json!(true);
    tg.inject(&bot, json!({"message": from_bot}));
    let mut fwd = tg.message(&bot, &ANN, "hi REPLYTAG:g20");
    fwd["forward_origin"] = json!({"type": "user", "date": 1, "sender_user": {"id": 1, "is_bot": false, "first_name": "X"}});
    tg.inject(&bot, json!({"message": fwd}));
    let mut old_fwd = tg.message(&bot, &ANN, "hi REPLYTAG:g20");
    old_fwd["forward_from"] = json!({"id": 1, "is_bot": false, "first_name": "X"});
    tg.inject(&bot, json!({"message": old_fwd}));
    let mut as_channel = tg.message(&bot, &ANN, "hi REPLYTAG:g20");
    as_channel["sender_chat"] = json!({"id": -100503, "type": "channel"});
    tg.inject(&bot, json!({"message": as_channel}));
    let edited = tg.message(&bot, &ANN, "hi REPLYTAG:g20");
    let last = tg.inject(&bot, json!({"edited_message": edited}));
    tg.wait_handled(&bot, last).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(tg.sent(&bot).is_empty(), "no reply to any of them: {:?}", tg.sent(&bot));
    assert_eq!(env.state.db.customer_chat_count(SPACE).await.unwrap(), 0, "no thread for any of them");
    assert!(invocations_with("g20").is_empty(), "no bot read any of them");

    // Not text: the fixed line, no thread and no turn
    let mut photo = tg.message(&bot, &BEN, "");
    photo.as_object_mut().unwrap().remove("text");
    photo["photo"] = json!([{"file_id": "x", "width": 1, "height": 1}]);
    tg.inject(&bot, json!({"message": photo}));
    let told = tg.wait_send(&bot, |c| c.text() == "I can read text messages only for now.").await;
    assert_eq!(told.chat(), BEN.id);
}

#[tokio::test]
async fn the_persons_paired_chat_still_works_beside_customer_chats() {
    let env = setup().await;
    let tg = mock_telegram::shared();
    // The person's own link, paired as in telegram_test.rs
    let mine = tg.bot(30);
    let (s, v) = call(&env.app, "PUT", "/api/connections/telegram/token", Some(json!({"token": mine.token, "accept_risk": true}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    tg.wait_call(&mine, "getUpdates", |_| true).await;
    let (_, v) = call(&env.app, "POST", "/api/connections/telegram/pair", None).await;
    let code = v["link"].as_str().unwrap().split("start=").nth(1).unwrap().to_string();
    tg.text(&mine, &PERSON, &format!("/start {code}"));
    tg.wait_send(&mine, |c| c.text().contains("Paired with kwant")).await;

    // The person's own bot can't be the customer bot
    let (s, v) = call(&env.app, "PUT", &format!("{BASE}/token"), Some(json!({"token": mine.token}))).await;
    assert_eq!((s, v["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("same_bot")), "{v}");
    assert!(kwnt::server::telegram::customers::load_token(&env.state, SPACE).await.unwrap().is_none());

    let shop = customers_on(&env, tg, 31).await;
    tg.text(&shop, &ANN, "Is the blue one in stock? REPLYTAG:ann30");
    let to_ann = tg.wait_send(&shop, |c| c.text().contains("answer ann30")).await;
    assert_eq!(to_ann.chat(), ANN.id);

    // The person's chat still works, and never gets the customer's words or the reply
    let name = env.state.db.get_kwant(&env.a).await.unwrap().unwrap().name.split_whitespace().next().unwrap().to_string();
    tg.text(&mine, &PERSON, &format!("@{name} hello from the train REPLYTAG:me30"));
    let back = tg.wait_send(&mine, |c| c.text().contains("answer me30")).await;
    assert_eq!(back.chat(), PERSON.id);
    assert!(tg.sent(&mine).iter().all(|c| !c.text().contains("ann30") && !c.text().contains("blue one")), "{:?}", tg.sent(&mine));
    assert!(sent_elsewhere(tg, &shop, ANN.id).is_empty(), "{:?}", sent_elsewhere(tg, &shop, ANN.id));
    let (_, v) = call(&env.app, "GET", "/api/connections/telegram", None).await;
    assert_eq!(v["state"], "paired", "{v}");
}

// --- Authority ------------------------------------------------------------------------------

#[tokio::test]
async fn a_tool_call_waits_for_the_person_even_with_approvals_off() {
    let env = setup().await;
    let tg = mock_telegram::shared();
    env.state.db.set_space_approvals(&SpaceId::default_space(), "off").await.unwrap();
    let bot = customers_on(&env, tg, 40).await;
    let marker = call_tool_marker("memory_search", json!({"query": "opening hours"}));
    // ASKFIRST: the fake CLI asks kwnt's permission prompt before the call, as claude does
    tg.text(&bot, &ANN, &format!("Please look this up {marker} ASKFIRST REPLYTAG:tool40"));

    // A read-only tool that runs unasked with approvals off still gets a card
    wait_for("the card", || {
        let db = env.state.db.clone();
        let a = env.a.clone();
        async move { !db.list_approvals(&SpaceId::default_space(), Some("pending"), Some(&a)).await.unwrap().is_empty() }
    })
    .await;
    let pending = env.state.db.list_approvals(&SpaceId::default_space(), Some("pending"), Some(&env.a)).await.unwrap();
    let card = pending.first().unwrap();
    assert!(card.tool_name.contains("memory_search"), "{}", card.tool_name);
    let details: Value = serde_json::from_str(&card.parameters).unwrap_or(Value::Null);
    assert_eq!(details["customer_chat"], true, "{details}");
    assert!(tg.sent(&bot).is_empty(), "nothing goes to the customer while the person decides: {:?}", tg.sent(&bot));
    assert!(env.state.db.list_approvals(&SpaceId::default_space(), Some("auto_allowed"), Some(&env.a)).await.unwrap().is_empty());

    // The person says no; the bot's reply goes out, without the card
    let mut s = StatusCode::CONFLICT;
    for _ in 0..100 {
        s = call(&env.app, "POST", &format!("/api/approvals/{}/resolve", card.id), Some(json!({"decision": "deny"}))).await.0;
        if s != StatusCode::CONFLICT {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(s, StatusCode::OK);
    let reply = tg.wait_send(&bot, |c| c.text().contains("answer tool40")).await;
    assert_eq!(reply.chat(), ANN.id);
    assert!(reply.text().contains("TOOLDENIED") && !reply.text().contains("TOOL["), "the tool never ran: {}", reply.text());
    for c in tg.sent(&bot) {
        assert!(c.buttons().is_empty() && !c.text().contains(&card.id), "never an approval: {}", c.text());
    }
}

/// late-approval-reaches-outsider: a customer turn's card nobody answered expires, and the
/// person presses Retry. The retried turn answers as the customer's, and its reply goes to the
/// customer on Telegram (not only into the bot's thread), as a normal customer turn's does.
#[tokio::test]
async fn a_retried_expired_call_on_a_customer_turn_reaches_the_customer() {
    let env = setup().await;
    let tg = mock_telegram::shared();
    env.state.approval_wait_ms.store(300, std::sync::atomic::Ordering::Relaxed);
    let bot = customers_on(&env, tg, 44).await;
    let marker = call_tool_marker("memory_search", json!({"query": "late opening hours"}));
    tg.text(&bot, &ANN, &format!("Please look this up {marker} ASKFIRST REPLYTAG:late44"));
    // Nobody answers in time: the turn's reply goes out; the card waits, then expires
    tg.wait_send(&bot, |c| c.chat() == ANN.id && c.text().contains("answer late44")).await;
    wait_for("the waiting card", || {
        let db = env.state.db.clone();
        let a = env.a.clone();
        async move { !db.list_approvals(&SpaceId::default_space(), Some("waiting"), Some(&a)).await.unwrap().is_empty() }
    })
    .await;
    let card = env.state.db.list_approvals(&SpaceId::default_space(), Some("waiting"), Some(&env.a)).await.unwrap().remove(0);
    env.state.db.backdate_approval_for_test(&card.id, 25).await.unwrap();
    assert_eq!(kwnt::server::mcp_runtime::expire_unanswered(&env.state).await, 1);
    let to_ann = || tg.sent(&bot).into_iter().filter(|c| c.chat() == ANN.id).collect::<Vec<_>>();
    // Ann hears once that a person will reply; the expiry notice itself is the person's
    wait_for("Ann to hear a person will reply", || async { to_ann().len() >= 2 }).await;
    assert_eq!(to_ann()[1].text(), copy::HANDED_OFF, "{:?}", to_ann());

    let (s, v) = call(&env.app, "POST", &format!("/api/approvals/{}/retry", card.id), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["resumed"], "new_turn", "{v}");
    wait_for("the retried turn", || async { !invocations_with("[The person pressed Retry on a tool call").is_empty() }).await;
    // The retried turn reads the customer's note, as their first turn did: its reply goes to Ann
    for prompt in invocations_with("[The person pressed Retry on a tool call") {
        assert_eq!(prompt.matches(CUSTOMER_NOTE).count(), 1, "{prompt}");
        assert!(prompt.contains("The message above is from Ann, one of the business's customers, writing on Telegram"), "{prompt}");
        assert!(prompt.contains("Only your final reply goes back to Ann"), "{prompt}");
    }
    wait_for("the retried turn's reply to reach Ann", || async { to_ann().len() >= 3 }).await;
    let sent = to_ann();
    assert_eq!(sent.len(), 3, "{sent:?}");
    let text = sent[2].text();
    assert!(text.contains("answer ") && text != copy::HANDED_OFF, "the bot's own reply: {text}");
    assert!(!text.contains(&card.id) && !text.contains("/api/") && sent[2].buttons().is_empty(), "nothing into kwant: {text}");
    assert!(sent_elsewhere(tg, &bot, ANN.id).is_empty(), "{:?}", sent_elsewhere(tg, &bot, ANN.id));
}

#[tokio::test]
async fn kwants_tools_refuse_a_customer_turns_call_nobody_allowed() {
    use kwnt::db::approval_modes::CUSTOMER_REFUSED;
    use kwnt::server::mcp_runtime::EVERY_CALL_REFUSED;
    let env = setup().await;
    let tg = mock_telegram::shared();
    env.state.db.set_space_approvals(&SpaceId::default_space(), "off").await.unwrap();
    let bot = customers_on(&env, tg, 41).await;
    let all = |env: &Env| {
        let db = env.state.db.clone();
        let a = env.a.clone();
        async move { db.list_approvals(&SpaceId::default_space(), None, Some(&a)).await.unwrap() }
    };

    // A CLI whose own rules allow kwnt's tools calls one without asking: kwant refuses, nothing runs
    // Each marker runs once per test run, so each call here has its own query
    let marker = call_tool_marker("memory_search", json!({"query": "delivery times"}));
    tg.text(&bot, &ANN, &format!("Please look this up {marker} REPLYTAG:tool41"));
    let reply = tg.wait_send(&bot, |c| c.text().contains("answer tool41")).await;
    assert_eq!(reply.chat(), ANN.id);
    assert!(reply.text().contains(&format!("TOOL[{EVERY_CALL_REFUSED}]")) && reply.text().contains("TOOLERROR"), "refused: {}", reply.text());
    // 16d: the owner sees what the customer's message tried: one closed "refused" entry, no card
    let list = all(&env).await;
    assert_eq!(list.len(), 1, "one trace for one refused call: {list:?}");
    let refused = &list[0];
    assert_eq!(refused.status, CUSTOMER_REFUSED);
    assert!(refused.tool_name.contains("memory_search"), "{}", refused.tool_name);
    let details: Value = serde_json::from_str(&refused.parameters).unwrap();
    assert_eq!(details["customer_chat"], true, "{details}");
    assert_eq!(details["refused"], "nobody_allowed", "{details}");
    assert_eq!(details["tool"], "memory_search", "{details}");
    assert_eq!(details["arguments"]["query"], "delivery times", "{details}");
    for open in ["pending", "waiting"] {
        assert!(env.state.db.list_approvals(&SpaceId::default_space(), Some(open), Some(&env.a)).await.unwrap().is_empty(), "no {open} card");
    }
    assert!(!env.state.db.turn_has_waiting_approval(&refused.turn_id).await.unwrap());
    // The list route shows it, arguments masked as on a card
    let (s, v) = call(&env.app, "GET", &format!("/api/approvals?status={CUSTOMER_REFUSED}&kwant_id={}", env.a), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let rows = v.as_array().unwrap();
    assert_eq!(rows.len(), 1, "{v}");
    assert_eq!(rows[0]["status"], CUSTOMER_REFUSED);
    assert_eq!(rows[0]["details"]["customer_chat"], true, "{v}");
    // 22a: ... linked to Ann's customer thread, where it happened
    let ann_thread = chat_row(&env, &ANN).await.thread_id;
    assert_eq!(rows[0]["link"], json!({"thread_id": ann_thread, "channel_id": null, "direct_kwant_id": null}), "{v}");
    // Nothing to answer: Allow on it never runs or resumes anything
    let (s, v) = call(&env.app, "POST", &format!("/api/approvals/{}/resolve", refused.id), Some(json!({"decision": "allow_once"}))).await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    assert_eq!(env.state.db.get_approval(&refused.id).await.unwrap().unwrap().status, CUSTOMER_REFUSED, "it stays closed");
    // The customer was sent nothing besides the bot's reply
    assert_eq!(tg.sent(&bot).iter().filter(|c| c.chat() == ANN.id).count(), 1, "{:?}", tg.sent(&bot));

    // Asked first and allowed: one card, and the allowed call runs once
    let marker = call_tool_marker("memory_search", json!({"query": "return policy"}));
    tg.text(&bot, &BEN, &format!("Please look this up {marker} ASKFIRST REPLYTAG:tool42"));
    wait_for("the card", || {
        let db = env.state.db.clone();
        let a = env.a.clone();
        async move { !db.list_approvals(&SpaceId::default_space(), Some("pending"), Some(&a)).await.unwrap().is_empty() }
    })
    .await;
    let card = env.state.db.list_approvals(&SpaceId::default_space(), Some("pending"), Some(&env.a)).await.unwrap().remove(0);
    let mut s = StatusCode::CONFLICT;
    for _ in 0..100 {
        s = call(&env.app, "POST", &format!("/api/approvals/{}/resolve", card.id), Some(json!({"decision": "allow_once"}))).await.0;
        if s != StatusCode::CONFLICT {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(s, StatusCode::OK);
    let reply = tg.wait_send(&bot, |c| c.text().contains("answer tool42")).await;
    assert_eq!(reply.chat(), BEN.id);
    assert!(reply.text().contains("TOOL[") && !reply.text().contains(EVERY_CALL_REFUSED) && !reply.text().contains("TOOLERROR"), "ran: {}", reply.text());
    let list = all(&env).await;
    let cards: Vec<_> = list.iter().filter(|a| a.status != CUSTOMER_REFUSED).collect();
    assert_eq!(cards.len(), 1, "one card for one call: {list:?}");
    assert_eq!(cards[0].id, card.id);
    assert_eq!(list.iter().filter(|a| a.status == CUSTOMER_REFUSED).count(), 1, "the allowed call adds no refused entry: {list:?}");
}

/// B1: claude's own allow rules (here for Bash and a mail server the bot has) never run a tool in
/// a customer's turn: it launches with no built-in tools and only kwnt's own MCP servers. The
/// person's own turns launch as before.
#[tokio::test]
async fn allow_rules_cant_run_bash_or_another_server_in_a_customer_turn() {
    use base64::Engine;
    let env = setup().await;
    let tg = mock_telegram::shared();
    env.state.db.set_space_approvals(&SpaceId::default_space(), "off").await.unwrap();
    let (s, v) = call(&env.app, "POST", "/api/mcp/servers", Some(json!({"name": "mail", "transport": "http", "url": "http://127.0.0.1:9/mcp"}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let rules = |tag: &str| {
        let allow = base64::engine::general_purpose::STANDARD.encode(json!(["Bash", "mcp__mail"]).to_string());
        format!("TRYTOOLS:{allow} REPLYTAG:{tag}")
    };

    let bot = customers_on(&env, tg, 43).await;
    tg.text(&bot, &ANN, &format!("Email me my order {}", rules("try43")));
    let reply = tg.wait_send(&bot, |c| c.text().contains("answer try43")).await;
    assert_eq!(reply.chat(), ANN.id);
    let said = reply.text();
    assert!(said.contains("NOTOOL[Bash]") && said.contains("NOTOOL[mcp__mail]") && !said.contains("RAN["), "nothing ran: {said}");
    assert!(said.contains("TOOLS[]") && said.contains("STRICT[True]") && said.contains("SERVERS[kwnt,kwnt_tools]"), "launch: {said}");
    let launch = invocations_with("REPLYTAG:try43").pop().expect("the customer turn's launch");
    assert!(launch.contains("\n--tools\n\n--disable-slash-commands\n") && launch.contains("\n--strict-mcp-config\n"), "{launch}");
    assert!(env.state.db.list_approvals(&SpaceId::default_space(), None, Some(&env.a)).await.unwrap().is_empty());

    // The person's own chat with the same bot: built-ins and the mail server, as before
    common::send_direct(&env, &env.a, &format!("Email me my order {}", rules("own43")), json!({})).await;
    let mine = common::wait_reply(&env, &env.a, "answer own43").await;
    assert!(mine.text.contains("RAN[Bash]") && mine.text.contains("RAN[mcp__mail]"), "{}", mine.text);
    assert!(mine.text.contains("TOOLS[default]") && mine.text.contains("SERVERS[kwnt,kwnt_tools,mail]"), "{}", mine.text);
}

#[tokio::test]
async fn a_bot_that_cant_answer_hands_the_chat_to_the_person() {
    use base64::Engine;
    let env = setup().await;
    let tg = mock_telegram::shared();
    let bot = customers_on(&env, tg, 50).await;
    let says = base64::engine::general_purpose::STANDARD.encode("[[person]] Asks for a refund on order 1234");
    tg.text(&bot, &ANN, &format!("I want my money back REPLYTEXT:{says}"));
    let told = tg.wait_send(&bot, |c| c.text() == copy::HANDED_OFF).await;
    assert_eq!(told.chat(), ANN.id);
    assert!(tg.sent(&bot).iter().all(|c| !c.text().contains("[[person]]") && !c.text().contains("refund")), "the reason is for the person");

    // A Needs-you item that opens the thread
    let thread = chat_row(&env, &ANN).await.thread_id;
    let (_, v) = call(&env.app, "GET", "/api/waiting", None).await;
    let item = v["items"].as_array().unwrap().iter().find(|i| i["kind"] == "customer_chat").cloned().expect("a customer item");
    assert_eq!(item["thread_id"], thread.as_str());
    assert_eq!(item["customer_chat_id"], ANN.id);
    assert_eq!(item["text"], "Asks for a refund on order 1234");
    assert_eq!(status(&env).await["counts"]["waiting_on_person"], 1);

    // The person answers; it goes to Ann, is kept in the thread, and the item goes
    let (s, v) = call(&env.app, "POST", &format!("{BASE}/chats/{}/reply", ANN.id), Some(json!({"text": "Refunded, sorry about that."}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let mine = tg.wait_send(&bot, |c| c.text() == "Refunded, sorry about that.").await;
    assert_eq!(mine.chat(), ANN.id);
    let msgs = env.state.db.list_messages(&thread, 100).await.unwrap();
    assert!(msgs.iter().any(|m| m.sender_id == "user" && m.text == "Refunded, sorry about that."));
    let (_, v) = call(&env.app, "GET", "/api/waiting", None).await;
    assert!(v["items"].as_array().unwrap().iter().all(|i| i["kind"] != "customer_chat"), "{v}");
    let (s, _) = call(&env.app, "POST", &format!("{BASE}/chats/999/reply"), Some(json!({"text": "x"}))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // Lines into kwant never reach a customer; a reply of nothing else hands off
    let link = base64::engine::general_purpose::STANDARD.encode("Sure.\nOpen http://127.0.0.1:7777/api/threads/1 to see it");
    tg.text(&bot, &BEN, &format!("Where is my order? REPLYTEXT:{link}"));
    let sure = tg.wait_send(&bot, |c| c.chat() == BEN.id).await;
    assert_eq!(sure.text(), "Sure.");
}

// --- Limits ---------------------------------------------------------------------------------

#[tokio::test]
async fn one_turn_at_a_time_per_chat_and_the_rest_wait_together() {
    let env = setup().await;
    let tg = mock_telegram::shared();
    let bot = customers_on(&env, tg, 60).await;
    tg.text(&bot, &ANN, "first SLEEPONCE:q60:2000 REPLYTAG:q60a");
    // Let the first turn start, then two more while it runs
    wait_for("the first turn", || async { !invocations_with("q60a").is_empty() }).await;
    tg.text(&bot, &ANN, "second REPLYTAG:q60b");
    let last = tg.text(&bot, &ANN, "third REPLYTAG:q60c");
    tg.wait_handled(&bot, last).await;
    tg.wait_send(&bot, |c| c.text().contains("answer q60a")).await;
    tg.wait_send(&bot, |c| c.text().contains("answer q60c")).await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    // Two turns, not three: the second and third went in one
    let turns = invocations_with("q60").len();
    assert_eq!(turns, 2, "turns: {turns}");
    assert!(tg.sent(&bot).iter().all(|c| !c.text().contains("answer q60b")));
    let thread = chat_row(&env, &ANN).await.thread_id;
    let mine: Vec<_> = env.state.db.list_messages(&thread, 100).await.unwrap().into_iter().filter(|m| m.sender_role == "user").collect();
    assert_eq!(mine.len(), 3, "every message is kept in the thread");
}

#[tokio::test]
async fn twenty_an_hour_per_chat_then_one_slow_down() {
    let env = setup().await;
    let tg = mock_telegram::shared();
    let bot = customers_on(&env, tg, 70).await;
    for i in 0..22 {
        tg.text(&bot, &ANN, &format!("message {i} REPLYTAG:r70"));
    }
    tg.wait_send(&bot, |c| c.text() == copy::SLOW_DOWN).await;
    tg.wait_send(&bot, |c| c.text().contains("answer r70")).await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let slow = tg.sent(&bot).iter().filter(|c| c.text() == copy::SLOW_DOWN).count();
    assert_eq!(slow, 1, "told once an hour");
    let thread = chat_row(&env, &ANN).await.thread_id;
    let kept = env.state.db.list_messages(&thread, 100).await.unwrap().into_iter().filter(|m| m.sender_role == "user").count();
    assert_eq!(kept, 20, "the 21st and 22nd never reached the bot");
    let v = status(&env).await;
    assert_eq!(v["counts"]["limited"], 2, "{v}");
    // Another customer isn't limited by Ann
    tg.text(&bot, &BEN, "hello REPLYTAG:r70ben");
    assert_eq!(tg.wait_send(&bot, |c| c.text().contains("answer r70ben")).await.chat(), BEN.id);
}

#[tokio::test]
async fn at_most_two_hundred_chats_per_space() {
    let env = setup().await;
    let tg = mock_telegram::shared();
    let bot = customers_on(&env, tg, 80).await;
    for i in 0..200 {
        env.state.db.customer_save_chat(SPACE, 900_000 + i, &format!("thread-{i}"), &env.a, "Someone").await.unwrap();
    }
    let last = tg.text(&bot, &CAT, "hello REPLYTAG:cap80");
    tg.wait_handled(&bot, last).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(tg.sent(&bot).is_empty(), "{:?}", tg.sent(&bot));
    assert!(env.state.db.customer_chat(SPACE, CAT.id).await.unwrap().is_none());
    let v = status(&env).await;
    assert_eq!(v["counts"]["refused_new"], 1, "{v}");
    assert_eq!(v["counts"]["chats"], 200, "{v}");
}

#[tokio::test]
async fn stop_ends_a_chat_and_start_opens_it_again() {
    let env = setup().await;
    let tg = mock_telegram::shared();
    let bot = customers_on(&env, tg, 90).await;
    tg.text(&bot, &ANN, "hi REPLYTAG:s90");
    tg.wait_send(&bot, |c| c.text().contains("answer s90")).await;
    tg.text(&bot, &ANN, "/stop");
    tg.wait_send(&bot, |c| c.text() == copy::STOPPED).await;
    assert!(chat_row(&env, &ANN).await.stopped_at.is_some());
    let before = tg.sent(&bot).len();
    let last = tg.text(&bot, &ANN, "still there? REPLYTAG:s90b");
    tg.wait_handled(&bot, last).await;
    tokio::time::sleep(Duration::from_millis(1000)).await;
    assert_eq!(tg.sent(&bot).len(), before, "a stopped chat gets nothing");
    assert!(invocations_with("s90b").is_empty(), "and no bot reads it");
    assert_eq!(status(&env).await["counts"]["stopped"], 1);
    let (s, _) = call(&env.app, "POST", &format!("{BASE}/chats/{}/reply", ANN.id), Some(json!({"text": "x"}))).await;
    assert_eq!(s, StatusCode::CONFLICT, "the person can't write to a stopped chat either");

    tg.text(&bot, &ANN, "/start");
    tg.wait_send(&bot, |c| c.text() == copy::STARTED_AGAIN).await;
    tg.text(&bot, &ANN, "back again REPLYTAG:s90c");
    assert_eq!(tg.wait_send(&bot, |c| c.text().contains("answer s90c")).await.chat(), ANN.id);
}

// --- The token ------------------------------------------------------------------------------

#[tokio::test]
async fn the_token_never_reaches_events_the_database_files_or_a_bot() {
    let env = setup().await;
    let tg = mock_telegram::shared();
    let mut events = env.state.event_sender.subscribe();
    let bot = customers_on(&env, tg, 100).await;
    tg.text(&bot, &ANN, "hello REPLYTAG:t100");
    tg.wait_send(&bot, |c| c.text().contains("answer t100")).await;
    let secret = bot.token.split_once(':').unwrap().1.to_string();

    assert!(!status(&env).await.to_string().contains(&secret));
    let (_, list) = call(&env.app, "GET", "/api/connections", None).await;
    assert!(!list.to_string().contains(&secret));
    let mut seen = Vec::new();
    while let Ok(e) = events.try_recv() {
        seen.push(serde_json::to_string(&e).unwrap_or_default());
    }
    assert!(!seen.is_empty());
    assert!(seen.iter().all(|e| !e.contains(&secret)), "an event has the token");
    // Every file kwant wrote (the database, its WAL, logs, turn folders)
    fn scan(dir: &std::path::Path, secret: &str) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = entry.path();
            if p.is_dir() {
                scan(&p, secret);
            } else if let Ok(bytes) = std::fs::read(&p) {
                assert!(!bytes.windows(secret.len()).any(|w| w == secret.as_bytes()), "token in {}", p.display());
            }
        }
    }
    scan(&env.state.config.data_dir, &secret);
    // Every bot invocation in this test binary (all arguments, prompts included)
    assert!(invocations_with(&secret).is_empty(), "a bot saw the token");
    // In the vault, under its own owner
    let saved = kwnt::server::telegram::customers::load_token(&env.state, SPACE).await.unwrap().unwrap();
    assert_eq!(saved.as_str(), bot.token);
}

#[tokio::test]
async fn a_revoked_token_stops_listening_and_says_so() {
    let env = setup().await;
    let tg = mock_telegram::shared();
    let bot = customers_on(&env, tg, 110).await;
    tg.revoke(&bot);
    wait_for("rejected", || async { status(&env).await["state"] == "rejected" }).await;
    assert!(kwnt::server::telegram::customers::runner(&env.state, SPACE).is_none());
    assert_eq!(status(&env).await["error"], "token_rejected");
}

// --- A reply kwant doesn't run again by itself ----------------------------------------------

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

/// The record a restart finds of the turn bot A runs now.
async fn record_now(env: &Env) -> kwnt::db::continuity::RunningTurn {
    let (id, _) = turn_now(env).await;
    for _ in 0..200 {
        if let Some(r) = env.state.db.running_turn(&id).await.unwrap() {
            return r;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the turn was never recorded");
}

async fn all_turns_over(env: &Env) {
    wait_for("every turn to end", || async { env.state.turns.active_turns().is_empty() }).await;
}

/// kwant restarts with only `record` in progress: its turn was cut off.
async fn restarts_with(env: &Env, record: &kwnt::db::continuity::RunningTurn) {
    all_turns_over(env).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let _ = env.state.db.take_running_turns().await;
    env.state.db.add_running_turn(record).await.unwrap();
    assert_eq!(kwnt::server::routes::interrupt_running_turns(&env.state).await, 1);
}

/// Ten minutes on, every turn that waited to run again has had its chance: how many did, how
/// often the model saw `tag`, how many of bot A's calls went through without the person, and how
/// many turns still wait in `thread`.
async fn ten_minutes_on(env: &Env, thread: &str, tag: &str) -> (usize, usize, usize, usize) {
    let before = invocations_with(tag).len();
    let ran = kwnt::server::parked::run_due(&env.state, chrono::Utc::now() + chrono::Duration::minutes(10)).await;
    if ran > 0 {
        for _ in 0..200 {
            if invocations_with(tag).len() > before && env.state.turns.active_turns().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
    let auto = env.state.db.list_approvals(&SpaceId::default_space(), Some("auto_allowed"), Some(&env.a)).await.unwrap().len();
    let waiting = env.state.db.list_parked().await.unwrap().iter().filter(|p| p.thread_id.as_deref() == Some(thread) && p.status == "pending").count();
    (ran, invocations_with(tag).len(), auto, waiting)
}

/// The call bot A's turn waits with, once the person allows it: its tool's name.
async fn allow_the_waiting_call(env: &Env) -> String {
    wait_for("the card", || async { !env.state.db.list_approvals(&SpaceId::default_space(), Some("pending"), Some(&env.a)).await.unwrap().is_empty() }).await;
    let card = env.state.db.list_approvals(&SpaceId::default_space(), Some("pending"), Some(&env.a)).await.unwrap().remove(0);
    let mut s = StatusCode::CONFLICT;
    for _ in 0..100 {
        s = call(&env.app, "POST", &format!("/api/approvals/{}/resolve", card.id), Some(json!({"decision": "allow_once"}))).await.0;
        if s != StatusCode::CONFLICT {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(s, StatusCode::OK);
    card.tool_name
}

/// A row an older kwant left in `thread`, due now.
async fn older_row(env: &Env, thread: &str, prompt: &str, reason: &'static str) {
    let row = kwnt::db::parked::NewParkedTurn {
        kwant_id: env.a.clone(),
        channel_id: None,
        direct_kwant_id: None,
        thread_id: Some(thread.to_string()),
        delegation_id: None,
        depth: 0,
        prompt: prompt.to_string(),
        retry_at: chrono::Utc::now(),
        reason,
    };
    assert!(env.state.db.park_turn(&row).await.unwrap().is_some());
}

#[tokio::test]
async fn a_customers_message_a_usage_limit_stopped_goes_to_the_person_once() {
    let env = setup().await;
    let tg = mock_telegram::shared();
    env.state.db.set_space_approvals(&SpaceId::default_space(), "off").await.unwrap();
    let bot = customers_on(&env, tg, 120).await;
    let marker = call_tool_marker("memory_search", json!({"query": "opening hours 120"}));
    tg.text(&bot, &ANN, &format!("Please look this up {marker} ASKFIRST QUOTAONCE:lim120 REPLYTAG:lim120"));
    tg.wait_send(&bot, |c| c.chat() == ANN.id && c.text() == copy::HANDED_OFF).await;
    let row = chat_row(&env, &ANN).await;
    assert!(row.handoff_at.is_some(), "the person has it in Needs you");

    // The limit resets (after 2 s)
    all_turns_over(&env).await;
    tokio::time::sleep(Duration::from_millis(3500)).await;
    assert_eq!(ten_minutes_on(&env, &row.thread_id, "REPLYTAG:lim120").await, (0, 1, 0, 0), "it isn't run again by itself");
    let said: Vec<String> = tg.sent(&bot).iter().map(|c| c.text().to_string()).collect();
    assert_eq!(said, [copy::HANDED_OFF], "told once");

    // The customer's next message is answered as ever. The limit came before the bot made its
    // call, so with the first message in the chat it makes the call now, and that waits for the
    // person as every call in a customer's turn does
    tg.text(&bot, &ANN, "Are you open on Sunday? REPLYTAG:lim120b");
    let tool = allow_the_waiting_call(&env).await;
    assert!(tool.contains("memory_search"), "{tool}");
    let reply = tg.wait_send(&bot, |c| c.text().contains("answer lim120b")).await;
    assert_eq!(reply.chat(), ANN.id);
    assert!(reply.text().contains("TOOL["), "the allowed call ran: {}", reply.text());
}

#[tokio::test]
async fn a_customers_reply_that_ended_on_a_busy_browser_stands_as_it_is() {
    let env = setup().await;
    let tg = mock_telegram::shared();
    let bot = customers_on(&env, tg, 130).await;
    tg.text(&bot, &ANN, "Is it in stock? SLEEPONCE:busy130:4000 REPLYTAG:busy130");
    let (turn, thread) = turn_now(&env).await;
    kwnt::server::busy_retry::note(&turn, "browser_act", &json!({"action": "scroll"}), true);
    tg.wait_send(&bot, |c| c.text().contains("answer busy130")).await;
    all_turns_over(&env).await;
    assert_eq!(ten_minutes_on(&env, &thread, "REPLYTAG:busy130").await, (0, 1, 0, 0), "it isn't run again by itself");
}

#[tokio::test]
async fn a_customers_message_a_restart_cut_off_goes_to_the_person() {
    let env = setup().await;
    let tg = mock_telegram::shared();
    let bot = customers_on(&env, tg, 140).await;
    tg.text(&bot, &ANN, "When do you open? SLEEPONCE:cut140:3000 REPLYTAG:cut140");
    let record = record_now(&env).await;
    let thread = record.thread_id.clone().unwrap();
    tg.wait_send(&bot, |c| c.text().contains("answer cut140")).await;

    restarts_with(&env, &record).await;
    assert_eq!(ten_minutes_on(&env, &thread, "REPLYTAG:cut140").await, (0, 1, 0, 0), "it isn't run again by itself");
    tg.wait_send(&bot, |c| c.chat() == ANN.id && c.text() == copy::HANDED_OFF).await;
    assert!(chat_row(&env, &ANN).await.handoff_at.is_some(), "the person has it in Needs you");
}

/// At startup the restart's leftovers are settled before customer chats run: the person has the
/// chat at once, and the customer hears as soon as the chats are on.
#[tokio::test]
async fn a_customer_cut_off_by_a_restart_hears_once_customer_chats_run_again() {
    let env = setup().await;
    let tg = mock_telegram::shared();
    let bot = customers_on(&env, tg, 150).await;
    tg.text(&bot, &ANN, "When do you open? SLEEPONCE:cut150:3000 REPLYTAG:cut150");
    let record = record_now(&env).await;
    tg.wait_send(&bot, |c| c.text().contains("answer cut150")).await;
    all_turns_over(&env).await;
    let (s, v) = call(&env.app, "PATCH", BASE, Some(json!({"kwant_id": null}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");

    restarts_with(&env, &record).await;
    assert!(chat_row(&env, &ANN).await.handoff_at.is_some(), "the person has it in Needs you");
    assert!(tg.sent(&bot).iter().all(|c| c.text() != copy::HANDED_OFF));
    let (s, v) = call(&env.app, "PATCH", BASE, Some(json!({"kwant_id": env.a}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    tg.wait_send(&bot, |c| c.chat() == ANN.id && c.text() == copy::HANDED_OFF).await;
}

/// What an older kwant left behind: a turn waiting after a usage limit, one waiting after a
/// restart, and a restart's record that still has its message.
#[tokio::test]
async fn a_customers_turn_an_older_kwant_left_waiting_is_over() {
    let env = setup().await;
    let tg = mock_telegram::shared();
    let bot = customers_on(&env, tg, 160).await;
    tg.text(&bot, &ANN, "Hello SLEEPONCE:old160:3000 REPLYTAG:old160");
    let mut record = record_now(&env).await;
    let thread = record.thread_id.clone().unwrap();
    tg.wait_send(&bot, |c| c.text().contains("answer old160")).await;
    all_turns_over(&env).await;
    let handed_off = || tg.sent(&bot).iter().filter(|c| c.text() == copy::HANDED_OFF).count();

    // After a limit the customer was already told, so nothing more is said
    older_row(&env, &thread, &format!("Prices? REPLYTAG:row160\n\n{CUSTOMER_NOTE}"), "usage_limit").await;
    assert_eq!(ten_minutes_on(&env, &thread, "REPLYTAG:row160").await, (0, 0, 0, 0), "it isn't run again by itself");
    assert_eq!(handed_off(), 0);

    // After a restart they weren't
    older_row(&env, &thread, &format!("Prices? REPLYTAG:row161\n\n{CUSTOMER_NOTE}"), "restart").await;
    assert_eq!(ten_minutes_on(&env, &thread, "REPLYTAG:row161").await, (0, 0, 0, 0), "it isn't run again by itself");
    wait_for("the first hand-off", || async { handed_off() == 1 }).await;

    record.prompt = Some(format!("Prices? REPLYTAG:row162\n\n{CUSTOMER_NOTE}"));
    restarts_with(&env, &record).await;
    assert_eq!(ten_minutes_on(&env, &thread, "REPLYTAG:row162").await, (0, 0, 0, 0), "it isn't run again by itself");
    wait_for("the second hand-off", || async { handed_off() == 2 }).await;
}
