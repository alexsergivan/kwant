//! message-stands-once-in-a-long-chat: once a long chat has a summary, a bot on an API account reads
//! the messages after it from the database again, and the one the turn answers was among them: the
//! model got it as history and once more as the prompt. It goes out once now, and still goes into
//! the summary when it is old enough to be folded.
//! Whole turns against a fake model server, in both request formats.

use crate::common::*;
use axum::{extract::State, http::Uri, response::IntoResponse, routing::get, Json, Router};
use kwnt::db::{
    api_context::ApiSummary,
    models::{Message, NewMessage},
};
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::time::Duration;

const ANTHROPIC: &str = "anthropic-messages";
const OPENAI: &str = "openai-chat";
const EARLIER: &str = "They picked the blue boat.";
/// A message with this in it is answered only after [`Chat::let_go`].
const HOLD: &str = "Hold this one";

/// The fake model server: every request it got, and whether it still holds [`HOLD`] back.
#[derive(Clone, Default)]
struct Model {
    seen: Arc<Mutex<Vec<Value>>>,
    let_go: Arc<AtomicBool>,
}

/// The (role, text) parts of a request's conversation, without its system prompt.
fn parts(body: &Value) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for m in body["messages"].as_array().unwrap().iter().filter(|m| m["role"] != "system") {
        let role = m["role"].as_str().unwrap();
        match &m["content"] {
            Value::Array(blocks) => out.extend(blocks.iter().filter_map(|b| b["text"].as_str()).map(|t| (role.to_string(), t.to_string()))),
            text => out.push((role.to_string(), text.as_str().unwrap_or_default().to_string())),
        }
    }
    out
}

/// The conversation of a request as one text.
fn conversation(body: &Value) -> String {
    parts(body).into_iter().map(|p| p.1).collect::<Vec<_>>().join("\n")
}

fn times(body: &Value, text: &str) -> usize {
    conversation(body).matches(text).count()
}

/// `texts` stand in the conversation in this order.
fn in_order(body: &Value, texts: &[&str]) {
    let all = conversation(body);
    let mut from = 0;
    for text in texts {
        from += all[from..].find(text).unwrap_or_else(|| panic!("no {text:?} from {from} on in {all}")) + text.len();
    }
}

fn asks_for_a_summary(body: &Value) -> bool {
    body.to_string().contains("You keep the running summary of a conversation")
}

async fn answer(State(model): State<Model>, uri: Uri, Json(body): Json<Value>) -> axum::response::Response {
    let n = {
        let mut seen = model.seen.lock().unwrap();
        seen.push(body.clone());
        seen.len()
    };
    let summary = asks_for_a_summary(&body);
    while !summary && conversation(&body).contains(HOLD) && !model.let_go.load(Ordering::SeqCst) {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let text = if summary { format!("Summary {n}.") } else { format!("Answer {n}.") };
    let anthropic = uri.path().ends_with("/v1/messages");
    if body["stream"] != true {
        return Json(if anthropic {
            json!({"content": [{"type": "text", "text": text}], "stop_reason": "end_turn", "usage": {"input_tokens": 5, "output_tokens": 3}})
        } else {
            json!({"choices": [{"message": {"role": "assistant", "content": text}, "finish_reason": "stop"}]})
        })
        .into_response();
    }
    let events = if anthropic {
        [
            json!({"type": "message_start", "message": {"usage": {"input_tokens": 5}}}),
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": text}}),
            json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}, "usage": {"output_tokens": 3}}),
            json!({"type": "message_stop"}),
        ]
        .iter()
        .map(|e| format!("event: {}\ndata: {e}\n\n", e["type"].as_str().unwrap()))
        .collect::<String>()
    } else {
        format!("data: {}\n\ndata: [DONE]\n\n", json!({"choices": [{"delta": {"content": text}}]}))
    };
    ([("content-type", "text/event-stream")], events).into_response()
}

/// The direct chat of a bot whose API account is the fake model server.
struct Chat {
    env: Env,
    model: Model,
    bot: String,
}

impl Chat {
    /// `format` is the account's request format.
    async fn new(format: &str) -> Chat {
        let model = Model::default();
        let app = Router::new()
            .route("/v1/models", get(|| async { Json(json!({"data": [{"id": "claude-opus-5-5"}]})) }))
            .fallback(answer)
            .with_state(model.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let env = setup().await;
        env.state.db.set_setting("agent_tools", "off").await.unwrap();
        let space = json!({"name": "Harbour", "icon": "⚓", "this_machine_enabled": false});
        let space = made(&env, "/api/spaces", space).await;
        let account = json!({"engine": "custom", "kind": "custom_api", "name": "Key", "protocol": format, "base_url": base,
            "api_key": "sk-test-0123456789", "model": "claude-opus-5-5"});
        made(&env, &format!("/api/profiles?space={space}"), account).await;
        let bot = json!({"name": "Quill", "title": "Harbour master", "persona_prompt": "p", "avatar_sprite": "s",
            "driver_type": "api", "preferred_model": "custom"});
        let bot = made(&env, &format!("/api/kwants?space={space}"), bot).await;
        Chat { env, model, bot }
    }

    /// Saves a line without starting a turn.
    async fn line(&self, role: &str, from: &str, text: &str) -> Message {
        let new = NewMessage {
            channel_id: None,
            direct_kwant_id: Some(self.bot.clone()),
            sender_role: role.into(),
            sender_id: from.into(),
            text: text.into(),
            reasoning_content: None,
            tool_calls: None,
            tokens_used: 0,
        };
        self.env.state.db.insert_message(&new).await.unwrap()
    }

    /// "Line 01." to "Line `n`.", the person's and the bot's in turn.
    async fn lines(&self, n: usize) -> Vec<Message> {
        let mut out = Vec::new();
        for i in 1..=n {
            let (role, from) = if i % 2 == 1 { ("user", "user") } else { ("kwant", "Quill") };
            out.push(self.line(role, from, &format!("Line {i:02}.")).await);
        }
        out
    }

    /// The summary [`EARLIER`] covers the chat up to and with `last`.
    async fn summarised_through(&self, last: &Message) {
        let summary = ApiSummary { summary: EARLIER.into(), through_id: last.id.clone() };
        self.env.state.db.save_api_summary(&self.bot, &self.bot, &summary).await.unwrap();
    }

    /// The newest message the saved summary covers.
    async fn covered(&self) -> String {
        self.env.state.db.api_summary(&self.bot, &self.bot).await.unwrap().expect("a saved summary").through_id
    }

    async fn all(&self) -> Vec<Message> {
        messages(&self.env, &self.bot).await
    }

    /// Sends the person's message; its id.
    async fn send(&self, text: &str) -> String {
        let sent = send_direct(&self.env, &self.bot, text, json!({})).await;
        sent["user_message_id"].as_str().unwrap().to_string()
    }

    async fn turn_ends(&self, id: &str) {
        wait_for("the turn to end", || async { !self.env.state.turns.on_its_way(id) }).await;
    }

    /// Sends `text`, waits for its turn, and gives what the model was asked for it.
    async fn ask(&self, text: &str) -> Value {
        let id = self.send(text).await;
        self.turn_ends(&id).await;
        self.asked(text)
    }

    /// The newest request for a reply that has `text` in it.
    fn asked(&self, text: &str) -> Value {
        let seen = self.model.seen.lock().unwrap();
        seen.iter().rev().find(|b| !asks_for_a_summary(b) && times(b, text) > 0).unwrap_or_else(|| panic!("nobody asked {text:?}: {seen:?}")).clone()
    }

    /// The requests for a summary so far.
    fn summaries(&self) -> Vec<Value> {
        self.model.seen.lock().unwrap().iter().filter(|b| asks_for_a_summary(b)).cloned().collect()
    }

    /// Sends [`HOLD`], and `second` while the bot still answers it; `more` lines of another bot come
    /// in behind them. Both turns run to their end.
    async fn while_busy(&self, second: &str, more: usize) -> Value {
        let first = self.send(&format!("{HOLD}.")).await;
        wait_for("the first turn to start", || async { self.model.seen.lock().unwrap().iter().any(|b| times(b, HOLD) > 0) }).await;
        let waiting = self.send(second).await;
        for i in 0..more {
            self.line("kwant", "Scout", &format!("Update {i:02}.")).await;
        }
        assert!(self.env.state.turns.on_its_way(&first), "the bot still answers the first message");
        self.model.let_go.store(true, Ordering::SeqCst);
        self.turn_ends(&first).await;
        self.turn_ends(&waiting).await;
        self.asked(second)
    }
}

/// What `POST uri` made; its id.
async fn made(env: &Env, uri: &str, body: Value) -> String {
    let (s, v) = call(&env.app, "POST", uri, Some(body)).await;
    assert!(s.is_success(), "{uri}: {s} {v}");
    v["id"].as_str().unwrap_or_default().to_string()
}

async fn an_idle_bot_reads_the_message_once(format: &str) {
    let chat = Chat::new(format).await;
    let lines = chat.lines(12).await;
    chat.summarised_through(&lines[3]).await;

    let one = chat.ask("Where is the boat key?").await;
    assert_eq!(times(&one, "Where is the boat key?"), 1, "{one}");
    assert!(one.to_string().contains(EARLIER), "{one}");
    assert_eq!(times(&one, "Line 04."), 0, "{one}");
    for i in 5..=12 {
        assert_eq!(times(&one, &format!("Line {i:02}.")), 1, "{one}");
    }

    // The next turn reads it in its place, and its own message once
    let two = chat.ask("And the gate key?").await;
    assert_eq!((times(&two, "Where is the boat key?"), times(&two, "And the gate key?")), (1, 1), "{two}");
    in_order(&two, &["Line 12.", "Where is the boat key?", "Answer ", "And the gate key?"]);
    assert!(chat.summaries().is_empty());
    assert_eq!(chat.covered().await, lines[3].id);
}

#[tokio::test]
async fn an_idle_bot_reads_the_message_once_anthropic() {
    an_idle_bot_reads_the_message_once(ANTHROPIC).await;
}

#[tokio::test]
async fn an_idle_bot_reads_the_message_once_openai() {
    an_idle_bot_reads_the_message_once(OPENAI).await;
}

async fn a_waiting_message_is_read_once(format: &str) {
    let chat = Chat::new(format).await;
    let lines = chat.lines(12).await;
    chat.summarised_through(&lines[3]).await;
    let turn = chat.while_busy("Second in line.", 0).await;
    assert_eq!((times(&turn, HOLD), times(&turn, "Second in line.")), (1, 1), "{turn}");
    in_order(&turn, &["Line 12.", HOLD, "Answer ", "Second in line."]);

    // Afterwards it stands where it was sent, before the reply it waited for
    let next = chat.ask("Third in line.").await;
    assert_eq!((times(&next, "Second in line."), times(&next, "Third in line.")), (1, 1), "{next}");
    in_order(&next, &[HOLD, "Second in line.", "Answer ", "Answer ", "Third in line."]);
}

#[tokio::test]
async fn a_waiting_message_is_read_once_anthropic() {
    a_waiting_message_is_read_once(ANTHROPIC).await;
}

#[tokio::test]
async fn a_waiting_message_is_read_once_openai() {
    a_waiting_message_is_read_once(OPENAI).await;
}

/// The message is the 21st: the oldest 13 are folded, and it is among the 8 that stay beside them.
async fn the_turn_that_writes_the_summary_reads_it_once(format: &str) {
    let chat = Chat::new(format).await;
    let lines = chat.lines(20).await;
    let one = chat.ask("Who has the map?").await;
    let summaries = chat.summaries();
    assert_eq!(summaries.len(), 1);
    assert_eq!((times(&summaries[0], "Line 13."), times(&summaries[0], "Line 14."), times(&summaries[0], "Who has the map?")), (1, 0, 0));
    assert_eq!(chat.covered().await, lines[12].id);
    assert_eq!((times(&one, "Line 13."), times(&one, "Line 14."), times(&one, "Line 20.")), (0, 1, 1), "{one}");
    assert_eq!(times(&one, "Who has the map?"), 1, "{one}");

    let two = chat.ask("And the compass?").await;
    assert_eq!((times(&two, "Who has the map?"), times(&two, "And the compass?")), (1, 1), "{two}");
    in_order(&two, &["Line 20.", "Who has the map?", "Answer ", "And the compass?"]);
    assert_eq!(chat.summaries().len(), 1, "no second summary");
    assert_eq!(chat.covered().await, lines[12].id);
}

#[tokio::test]
async fn the_turn_that_writes_the_summary_reads_it_once_anthropic() {
    the_turn_that_writes_the_summary_reads_it_once(ANTHROPIC).await;
}

#[tokio::test]
async fn the_turn_that_writes_the_summary_reads_it_once_openai() {
    the_turn_that_writes_the_summary_reads_it_once(OPENAI).await;
}

/// So much came in while it waited that its own turn folds it: it goes into the summary, or no
/// later turn would know of it.
async fn a_message_its_own_turn_folds_is_in_the_summary(format: &str) {
    let chat = Chat::new(format).await;
    chat.lines(12).await;
    let turn = chat.while_busy("Second in line.", 10).await;
    let summaries = chat.summaries();
    assert_eq!(summaries.len(), 1);
    assert_eq!(times(&summaries[0], "Second in line."), 1, "{}", summaries[0]);
    assert_eq!(times(&turn, "Second in line."), 1, "{turn}");
    // 25 messages were there: the summary covers the oldest 17, and the turn sends the other 8
    let all = chat.all().await;
    assert_eq!((all.len(), all[16].text.as_str()), (26, "Update 02."), "{all:?}");
    assert_eq!(chat.covered().await, all[16].id);
    assert_eq!((times(&turn, "Update 02."), times(&turn, "Update 03."), times(&turn, "Update 09.")), (0, 1, 1), "{turn}");
    in_order(&turn, &["Update 09.", "Answer ", "Second in line."]);
}

#[tokio::test]
async fn a_message_its_own_turn_folds_is_in_the_summary_anthropic() {
    a_message_its_own_turn_folds_is_in_the_summary(ANTHROPIC).await;
}

#[tokio::test]
async fn a_message_its_own_turn_folds_is_in_the_summary_openai() {
    a_message_its_own_turn_folds_is_in_the_summary(OPENAI).await;
}

#[tokio::test]
async fn the_same_words_said_before_stay_in_their_place() {
    for format in [ANTHROPIC, OPENAI] {
        let chat = Chat::new(format).await;
        let lines = chat.lines(8).await;
        chat.summarised_through(&lines[1]).await;
        chat.line("user", "user", "Go on, please.").await;
        chat.line("kwant", "Quill", "Done so far.").await;
        let turn = chat.ask("Go on, please.").await;
        assert_eq!(times(&turn, "Go on, please."), 2, "{format}: {turn}");
        in_order(&turn, &["Line 08.", "Go on, please.", "Done so far.", "Go on, please."]);
    }
}

/// A routine's request is saved in the chat it posts in, so it was read twice as well.
#[tokio::test]
async fn a_routines_request_is_read_once_and_the_persons_words_stay() {
    let chat = Chat::new(ANTHROPIC).await;
    let lines = chat.lines(9).await;
    chat.summarised_through(&lines[1]).await;
    let routine = json!({"kwant_id": chat.bot, "name": "Digest", "instructions": "Write the digest.",
        "schedule": {"type": "daily", "time": "09:00", "tz": "Europe/Kyiv"}});
    let id = made(&chat.env, "/api/routines", routine).await;
    let (s, run) = call(&chat.env.app, "POST", &format!("/api/routines/{id}/run"), None).await;
    assert!(s.is_success(), "{run}");
    wait_reply(&chat.env, &chat.bot, "Answer ").await;
    let turn = chat.asked("Write the digest.");
    assert_eq!((times(&turn, "Line 09."), times(&turn, "Write the digest.")), (1, 1), "{turn}");
}

/// Anthropic reuses what a turn sent up to its cache mark: the next turn begins with exactly that.
#[tokio::test]
async fn the_next_turn_begins_with_what_the_last_one_cached() {
    let chat = Chat::new(ANTHROPIC).await;
    let lines = chat.lines(12).await;
    chat.summarised_through(&lines[3]).await;
    let one = chat.ask("Where is the boat key?").await;
    let two = chat.ask("And the gate key?").await;
    assert_eq!(one["system"], two["system"]);
    let marked = |body: &Value| -> Vec<bool> {
        let messages = body["messages"].as_array().unwrap();
        messages.iter().flat_map(|m| m["content"].as_array().unwrap()).map(|b| !b["cache_control"].is_null()).collect()
    };
    let end = marked(&one).iter().rposition(|m| *m).expect("a cache mark");
    let (first, second) = (parts(&one), parts(&two));
    assert!(first[end].1.contains("Line 12.") || first[end].1.contains("Where is the boat key?"), "{one}");
    assert_eq!(first[..=end], second[..=end], "the cached part is the same");
}

#[tokio::test]
async fn a_chat_without_a_summary_reads_as_before() {
    for format in [ANTHROPIC, OPENAI] {
        let chat = Chat::new(format).await;
        chat.lines(4).await;
        let turn = chat.ask("Is the harbour open?").await;
        assert_eq!(times(&turn, "Is the harbour open?"), 1, "{format}: {turn}");
        in_order(&turn, &["Line 01.", "Line 02.", "Line 03.", "Line 04.", "Is the harbour open?"]);
        assert!(chat.summaries().is_empty());
    }
}
