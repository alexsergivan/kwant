//! waiting-message-keeps-its-place: a message sent while the bot still answers the one before waits
//! for that reply, which is saved after it. Its turn took the chat's newest line for the message it
//! answers, so that was the bot's own reply. It is found by its id now.
//! Every test holds the first reply back until the second message is saved, so the order is always
//! the same.

use crate::common::*;
use axum::http::StatusCode;
use kwnt::db::{
    models::{Message, MessageExtra, NewMessage},
    spaces::SpaceId,
};
use kwnt::server::continuity::{SelfScope, TurnOrigin};
use kwnt::server::{guide, rerouting};
use serde_json::{json, Value};

const REQUEST: &str = "### Current User Request:\n";

/// What the turn with prompt `turn` was asked, after the conversation and its notes.
fn request(turn: &str) -> &str {
    turn.rsplit(REQUEST).next().unwrap()
}

/// How often `text` stands in the conversation and the request of the turn with prompt `turn`.
fn times(turn: &str, text: &str) -> usize {
    turn.rsplit("### Conversation History:\n").next().unwrap().matches(text).count()
}

/// The one turn that was asked `text`.
fn turn_asked(text: &str) -> String {
    let mut turns = invocations_with(text);
    turns.retain(|t| request(t).contains(text));
    assert_eq!(turns.len(), 1, "turns asked {text:?}: {turns:?}");
    turns.remove(0)
}

/// Sends `body`, with bearer `token` when there is one; the saved message's id.
async fn send(env: &Env, body: Value, token: Option<&str>) -> String {
    let bearer = token.map(|t| format!("Bearer {t}"));
    let headers: Vec<(&str, &str)> = bearer.iter().map(|b| ("authorization", b.as_str())).collect();
    let (s, v) = call_with(&env.app, "POST", "/api/chat/send", Some(body), &headers).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v["user_message_id"].as_str().unwrap().to_string()
}

/// A chat body for `text` in `to` (`{"kwant_id": …}` or `{"thread_id": …}`), with `more` fields.
fn body(to: &Value, text: &str, more: Value) -> Value {
    let mut b = json!({"prompt": text, "sender_id": "user"});
    for part in [to, &more] {
        for (k, v) in part.as_object().into_iter().flatten() {
            b[k] = v.clone();
        }
    }
    b
}

/// A first message to `to` whose reply waits for [`Held::let_go`].
struct Held {
    first: String,
    text: String,
    reply: String,
    go: std::path::PathBuf,
}

async fn hold(env: &Env, to: &Value, tag: &str) -> Held {
    let go = env.tmp.path().join(format!("{tag}-go"));
    let text = format!("One moment, {tag} HOLDFILE:{} REPLYTAG:{tag}first", go.display());
    let first = send(env, body(to, &text, json!({})), None).await;
    wait_for("the first turn to start", || async { !invocations_with(&text).is_empty() }).await;
    Held { first, text, reply: format!("answer {tag}first"), go }
}

impl Held {
    /// The first reply comes, then the turn of `second`, sent meanwhile in `chat`, runs to its end.
    async fn let_go(&self, env: &Env, chat: &str, second: &str) {
        assert!(env.state.turns.on_its_way(&self.first), "the bot still answers the first message");
        std::fs::write(&self.go, "go").unwrap();
        wait_for("the second turn to end", || async { !env.state.turns.on_its_way(second) }).await;
        let said = messages(env, chat).await;
        let at = |what: &str, is: &dyn Fn(&Message) -> bool| said.iter().position(is).unwrap_or_else(|| panic!("no {what}: {said:?}"));
        let reply = at("first reply", &|m| m.sender_role == "kwant" && m.text == self.reply);
        assert!(at("second message", &|m| m.id == second) < reply, "the first reply is saved after it: {said:?}");
    }
}

/// The first exchange stands once above the request, in its order, and the request is just `text`.
fn reads_as_usual(turn: &str, first: &str, reply: &str, text: &str) {
    assert!(turn.contains(&format!("User: {first}\nAssistant: {reply}\n\n")), "{turn}");
    assert_eq!(request(turn), text);
    assert_eq!(times(turn, text), 1, "{turn}");
}

/// A line saved in `channel` or in the `direct` chat with a bot; no turn starts for it.
async fn line(env: &Env, channel: Option<&str>, direct: Option<&str>, role: &str, from: &str, text: &str) -> Message {
    let new = NewMessage {
        channel_id: channel.map(Into::into),
        direct_kwant_id: direct.map(Into::into),
        sender_role: role.into(),
        sender_id: from.into(),
        text: text.into(),
        reasoning_content: None,
        tool_calls: None,
        tokens_used: 0,
    };
    env.state.db.insert_message_with(&new, &MessageExtra { thread_id: None, meta: None }).await.unwrap()
}

/// Nothing changes for a message to a bot that isn't busy: the conversation above, then its words.
#[tokio::test]
async fn a_message_to_an_idle_bot_reads_as_before() {
    let env = setup().await;
    let to = json!({"kwant_id": env.a});
    let (one, two) = ("Who has the gate key, wmidle REPLYTAG:wmidleone", "And who has the boat key, wmidle REPLYTAG:wmidletwo");
    for text in [one, two] {
        let id = send(&env, body(&to, text, json!({})), None).await;
        wait_for("the turn to end", || async { !env.state.turns.on_its_way(&id) }).await;
    }
    reads_as_usual(&turn_asked(two), one, "answer wmidleone", two);
}

#[tokio::test]
async fn a_waiting_message_is_read_once_and_the_reply_before_it_stays() {
    let env = setup().await;
    let to = json!({"kwant_id": env.a});
    let held = hold(&env, &to, "wmonce").await;
    let text = "And who has the boat key, wmonce REPLYTAG:wmoncetwo";
    let second = send(&env, body(&to, text, json!({})), None).await;
    held.let_go(&env, &env.a, &second).await;
    reads_as_usual(&turn_asked(text), &held.text, &held.reply, text);
}

#[tokio::test]
async fn a_waiting_message_in_a_thread_is_read_once_too() {
    let env = setup().await;
    let thread = env.state.db.create_thread(&env.a, "Garden", "chat", None, "user").await.unwrap().id;
    let to = json!({"thread_id": thread});
    let held = hold(&env, &to, "wmthread").await;
    let text = "And who waters the roses, wmthread REPLYTAG:wmthreadtwo";
    let second = send(&env, body(&to, text, json!({})), None).await;
    held.let_go(&env, &thread, &second).await;
    reads_as_usual(&turn_asked(text), &held.text, &held.reply, text);
}

/// The bot's earlier message `quoted` stands above the words `text` that reply to it.
fn quotes(turn: &str, quoted: &str, text: &str) {
    let asked = request(turn);
    assert!(asked.starts_with("The person is replying to this earlier message from "), "{asked}");
    assert!(asked.contains(quoted) && asked.contains(&format!("\n\nTheir message:\n{text}")), "{asked}");
    assert_eq!(times(turn, text), 1, "{turn}");
}

#[tokio::test]
async fn a_waiting_reply_keeps_the_message_it_answers() {
    let env = setup().await;
    let to = json!({"kwant_id": env.a});
    send_direct(&env, &env.a, "What is the boat called, wmquote REPLYTAG:wmquotename", json!({})).await;
    let named = wait_reply(&env, &env.a, "answer wmquotename").await;
    let held = hold(&env, &to, "wmquote").await;
    let text = "Take this one, wmquote REPLYTAG:wmquotetwo";
    let second = send(&env, body(&to, text, json!({"reply_to_message_id": named.id})), None).await;
    held.let_go(&env, &env.a, &second).await;
    quotes(&turn_asked(text), "answer wmquotename", text);
}

/// More lines came in while it waited than a turn reads back.
#[tokio::test]
async fn a_waiting_reply_further_back_than_a_turn_reads_keeps_it_too() {
    let env = setup().await;
    let to = json!({"kwant_id": env.a});
    send_direct(&env, &env.a, "Where is the old pier, wmfar REPLYTAG:wmfarplace", json!({})).await;
    let named = wait_reply(&env, &env.a, "answer wmfarplace").await;
    let held = hold(&env, &to, "wmfar").await;
    let text = "Book this one, wmfar REPLYTAG:wmfartwo";
    let second = send(&env, body(&to, text, json!({"reply_to_message_id": named.id})), None).await;
    for n in 0..25 {
        line(&env, None, Some(&env.a), "kwant", "Scout", &format!("Update {n}")).await;
    }
    held.let_go(&env, &env.a, &second).await;
    quotes(&turn_asked(text), "answer wmfarplace", text);
}

#[tokio::test]
async fn a_waiting_message_to_pip_keeps_the_screen_it_was_sent_from() {
    let env = setup().await;
    let pip = guide::ensure(&env.state, &SpaceId::default_space()).await.expect("Pip is made");
    let to = json!({"kwant_id": pip.id});
    let held = hold(&env, &to, "wmpip").await;
    let text = "Who answers here, wmpip? REPLYTAG:wmpiptwo";
    let screen = json!({"id": "settings/app/bots", "path": ["Settings", "All spaces", "Bots"]});
    let second = send(&env, body(&to, text, json!({"guide_screen": screen})), None).await;
    held.let_go(&env, &pip.id, &second).await;
    let turn = turn_asked(text);
    assert!(request(&turn).contains(&format!("{text}\n\n[The person is looking at: Settings › All spaces › Bots (settings/app/bots)]")), "{turn}");
}

#[tokio::test]
async fn a_waiting_request_still_says_what_to_deliver() {
    let env = setup().await;
    let to = json!({"kwant_id": env.a});
    let held = hold(&env, &to, "wmshow").await;
    let text = "Show me a mockup image of the tea label, wmshow REPLYTAG:wmshowtwo";
    let second = send(&env, body(&to, text, json!({})), None).await;
    held.let_go(&env, &env.a, &second).await;
    // The reply has no picture, so kwant asks once more: that turn isn't the one looked at
    let turn = invocations_with(text).into_iter().find(|t| request(t) == text).expect("the turn that was asked it");
    assert!(turn.contains("[What to deliver] Something to see"), "{turn}");
}

#[tokio::test]
async fn a_waiting_api_message_reads_as_it_does_in_the_chat() {
    let env = setup().await;
    let origin = TurnOrigin { direct_kwant_id: Some(env.b.clone()), ..Default::default() };
    let scope = SelfScope { kwant_id: env.b.clone(), kwant_name: "K".into(), origin: Some(origin), ..Default::default() };
    env.state.self_tools.lock().await.insert("wmapi-token".into(), scope);
    let to = json!({"kwant_id": env.a});
    let held = hold(&env, &to, "wmapi").await;
    let text = "Book the hall for Friday, wmapi REPLYTAG:wmapitwo";
    let second = send(&env, body(&to, text, json!({})), Some("wmapi-token")).await;
    held.let_go(&env, &env.a, &second).await;
    let saved = env.state.db.get_message(&second).await.unwrap().unwrap();
    let turn = turn_asked(text);
    assert_eq!(request(&turn), kwnt::drivers::user_history_text(&saved));
    assert_eq!(times(&turn, text), 1, "{turn}");
}

/// A bot that hands a message back says so in the chat, so its line stands after the message when the
/// next bot starts on it.
#[tokio::test]
async fn a_handed_back_message_is_read_once_and_keeps_the_message_it_answers() {
    let env = setup().await;
    let new = json!({"name": "wm-desk", "lead_kwant_id": env.b, "member_kwants": [env.a, env.b]});
    let (s, channel) = call(&env.app, "POST", "/api/channels", Some(new)).await;
    assert!(s.is_success(), "{channel}");
    let channel = channel["id"].as_str().unwrap().to_string();
    let a = env.state.db.get_kwant(&env.a).await.unwrap().unwrap();
    let asked = line(&env, Some(&channel), None, "kwant", &a.name, "Ink or pencil for the wmback map?").await;
    let text = "The second one, wmback REPLYTAG:wmbacktwo";
    let message = line(&env, Some(&channel), None, "user", "user", text).await;
    env.state.db.set_reply_to(&message.id, &asked.id).await.unwrap();
    line(&env, Some(&channel), None, "kwant", &a.name, "Someone else will take it.").await;

    let origin = TurnOrigin { channel_id: Some(channel.clone()), message_id: Some(message.id.clone()), ..Default::default() };
    let scope = SelfScope { kwant_id: a.id, kwant_name: a.name, origin: Some(origin), ..Default::default() };
    let (said, refused) = rerouting::tool_call(&env.state, &scope, &json!({"reason": "Maps are not my area"})).await;
    assert!(!refused, "{said}");
    wait_reply(&env, &channel, "answer wmbacktwo").await;
    let turn = turn_asked(text);
    quotes(&turn, "Ink or pencil for the wmback map?", text);
    assert!(turn.contains("Someone else will take it."), "{turn}");
}
