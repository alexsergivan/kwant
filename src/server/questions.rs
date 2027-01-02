//! One-tap questions (batch 2 / C). An agent calls `ask_user` mid-turn: the question is saved as
//! a card in its chat, the UI gets `question_updated` + `message_added` and a `question_asked`
//! notification, and the tool waits for the answer while the turn stays live (and stoppable).
//! Only that turn waits: the agent's other chats and threads run as usual, since each turn has
//! its own job and slot. If nobody answers in time the tool tells the agent to wrap up, and a
//! later answer starts a new turn in the same chat with it.

use super::continuity::{notify, Notification, SelfScope};
use super::routes::{scope_for, try_kwant_turn, AskedBy, TurnOpts};
use super::AppState;
use crate::db::models::{MessageExtra, NewMessage};
use crate::db::questions::{clean_question, Question, QuestionError, QuestionPlace, QuestionReason, MAX_ANSWER_CHARS, QUESTION_STATUSES};
use crate::db::standing_yes::Tap;
use crate::db::DbError;
use crate::drivers::events::RuntimeEvent;
use crate::router::delivery::says_no;
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tokio::sync::oneshot;

/// What a waiting `ask_user` call is woken with.
#[derive(Debug)]
pub enum Reply {
    Answer(String),
    Dismissed,
}

/// The `ask_user` calls waiting for an answer, by question id. Empty (no cost) when unused.
pub struct QuestionHub {
    waiters: Mutex<HashMap<String, oneshot::Sender<Reply>>>,
    wait_ms: AtomicU64,
    /// Threads with a question whose answer is on its way to its bot, and how many (see [`Answering`]).
    answering: Mutex<HashMap<String, usize>>,
}

impl Default for QuestionHub {
    fn default() -> Self {
        Self {
            waiters: Mutex::default(),
            // Shorter than the CLIs' tool timeout (approval timeout + 30 s), so the tool answers first
            wait_ms: AtomicU64::new((crate::mcp::APPROVAL_TIMEOUT_SECS - 10) * 1000),
            answering: Mutex::default(),
        }
    }
}

impl QuestionHub {
    /// How long `ask_user` waits before telling the agent to wrap up (tests shorten it).
    pub fn set_wait(&self, wait: Duration) {
        self.wait_ms.store(wait.as_millis() as u64, Ordering::Relaxed);
    }

    fn wait(&self) -> Duration {
        Duration::from_millis(self.wait_ms.load(Ordering::Relaxed))
    }

    fn register(&self, id: &str) -> oneshot::Receiver<Reply> {
        let (tx, rx) = oneshot::channel();
        self.waiters.lock().unwrap().insert(id.to_string(), tx);
        rx
    }

    fn take(&self, id: &str) -> Option<oneshot::Sender<Reply>> {
        self.waiters.lock().unwrap().remove(id)
    }

    /// Whether a live turn is waiting on this question.
    pub fn is_waiting(&self, id: &str) -> bool {
        self.waiters.lock().unwrap().contains_key(id)
    }

    fn answering(&self) -> std::sync::MutexGuard<'_, HashMap<String, usize>> {
        self.answering.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Holds `thread_id` as being answered (see [`Answering`]). Also for a step the person did there.
    pub(super) fn hold_answer(&self, thread_id: &str) -> Answering<'_> {
        *self.answering().entry(thread_id.to_string()).or_default() += 1;
        Answering { hub: self, thread_id: thread_id.to_string() }
    }

    /// Whether an answer to a question (or a Done or Skip on a step) asked in this thread is on its way
    /// to its bot: it may be closed already, but the turn with the answer hasn't begun.
    pub fn is_being_answered(&self, thread_id: &str) -> bool {
        self.answering().contains_key(thread_id)
    }
}

/// Holds a thread as being answered while it lives. Taken before the question closes and dropped once
/// the turn with the answer has its own job, or when that turn can't begin, whatever the reason. In
/// between, the answer is saved and a yes may let a held push go, which can take minutes: without
/// this, nothing of the hand-off would seem to run, and a task that waits for its result would start
/// with the old one (see [`super::delegation::follow_ups`]). Not a job of the thread: a Stop would
/// count it as stopped, and the turn would begin all the same.
pub(super) struct Answering<'a> {
    hub: &'a QuestionHub,
    thread_id: String,
}

impl Drop for Answering<'_> {
    fn drop(&mut self) {
        let mut held = self.hub.answering();
        if let Some(n) = held.get_mut(&self.thread_id) {
            *n -= 1;
            if *n == 0 {
                held.remove(&self.thread_id);
            }
        }
    }
}

/// Removes the waiter when the tool call ends any way (also when the CLI hangs up).
struct WaiterGuard<'a> {
    hub: &'a QuestionHub,
    id: String,
}

impl Drop for WaiterGuard<'_> {
    fn drop(&mut self) {
        self.hub.take(&self.id);
    }
}

fn card_meta(q: &Question) -> Value {
    json!({
        "kind": "ask_user",
        "question_id": q.id,
        "question": q.question,
        "choices": q.choice_list(),
        "status": q.status,
        "answer": q.answer,
        "why_you": q.why_you,
        "checked": q.checked,
        "closed_reason": q.closed_reason,
    })
}

fn place_message(q: &Question, role: &str, sender: &str, text: String) -> (NewMessage, MessageExtra) {
    (
        NewMessage {
            channel_id: q.channel_id.clone(),
            direct_kwant_id: q.direct_kwant_id.clone(),
            sender_role: role.into(),
            sender_id: sender.into(),
            text,
            reasoning_content: None,
            tool_calls: None,
            tokens_used: 0,
        },
        MessageExtra { thread_id: q.thread_id.clone(), meta: None },
    )
}

async fn save_message(state: &AppState, q: &Question, role: &str, sender: &str, text: String, meta: Value) -> Option<String> {
    let (msg, extra) = place_message(q, role, sender, text);
    let saved = state.db.insert_message_with(&msg, &MessageExtra { meta: Some(meta), ..extra }).await.ok()?;
    if let Some(t) = &q.thread_id {
        let _ = state.db.touch_thread(t).await;
    }
    let _ = state.event_sender.send(RuntimeEvent::MessageAdded { message: serde_json::to_value(&saved).unwrap_or(Value::Null) });
    Some(saved.id)
}

/// Sends `question_updated` and refreshes the question's card in the chat.
async fn changed(state: &AppState, q: &Question) {
    if let Some(mid) = &q.message_id {
        let mut meta = card_meta(q);
        // Keys kwnt added to the card (a keep-going card's marker) outlive its answer
        let old = state.db.get_message(mid).await.ok().flatten().and_then(|m| serde_json::from_str::<Value>(m.meta.as_deref()?).ok());
        if let (Some(Value::Object(old)), Some(new)) = (old, meta.as_object_mut()) {
            for (k, v) in old {
                new.entry(k).or_insert(v);
            }
        }
        let _ = state.db.set_message_meta(mid, &meta).await;
    }
    let _ = state.event_sender.send(RuntimeEvent::QuestionUpdated { question: serde_json::to_value(q).unwrap_or(Value::Null) });
}

/// Tells everyone of a question that was just saved with its card. The card isn't written again: the
/// question can be answered or closed as soon as it is saved, and this copy would put "open" over
/// that. Closed already: whoever closed it said so, and nothing here calls it open.
async fn announce(state: &AppState, q: &Question) {
    #[cfg(feature = "test-seams")]
    super::delegation::pause_point(&format!("asked:{}", q.context_id())).await;
    if matches!(state.db.get_question(&q.id).await, Ok(Some(now)) if now.status != "open") {
        return;
    }
    let _ = state.event_sender.send(RuntimeEvent::QuestionUpdated { question: serde_json::to_value(q).unwrap_or(Value::Null) });
}

/// Closes an open question and announces it; `None` if it wasn't open any more.
async fn close(state: &AppState, id: &str, status: &str, answer: Option<&str>) -> Option<Question> {
    let before = state.db.get_question(id).await.ok().flatten();
    close_via(state, id, before, status, answer, None, None, None).await.ok().flatten()
}

/// [`close`], noting where it was answered (`answered_via`, e.g. "telegram") and why kwant closed
/// it (`closed_reason`) before it's announced. `before` is the question as it was read while open:
/// once it is closed, what follows goes on from that when it can't be read again. An error means
/// the close wasn't saved. `tap`: the person tapped the bot's own yes to an update
/// ([`super::standing_yes::tap`]), saved in the same write.
#[allow(clippy::too_many_arguments)]
async fn close_via(
    state: &AppState,
    id: &str,
    before: Option<Question>,
    status: &str,
    answer: Option<&str>,
    via: Option<&str>,
    reason: Option<&str>,
    tap: Option<&Tap>,
) -> Result<Option<Question>, DbError> {
    let closed = match (tap, answer) {
        (Some(tap), Some(answer)) => state.db.close_question_tapped(id, answer, tap).await?,
        _ => state.db.close_question_because(id, status, answer, reason).await?,
    };
    if !closed {
        return Ok(None);
    }
    if let Some(via) = via {
        let _ = state.db.set_answered_via("questions", id, via).await;
    }
    // Nothing waits on the person for it any more, and its reminder (if not sent yet) never goes out
    let rows = state.db.close_waiting_for_question(id).await.unwrap_or_default();
    super::waiting::closed(state, &rows, super::waiting::REASON_ANSWERED);
    // Read again for what changed since `before`, like the card's message
    let q = match (state.db.get_question(id).await, before) {
        (Ok(Some(q)), _) => q,
        (Err(_), Some(q)) => Question {
            status: status.to_string(),
            answer: answer.map(str::to_string),
            answered_at: Some(chrono::Utc::now()),
            answered_via: via.map(str::to_string),
            closed_reason: reason.map(str::to_string),
            ..q
        },
        _ => return Ok(None),
    };
    changed(state, &q).await;
    if status == "answered" {
        super::decide::note_answer(state, &q).await;
    }
    Ok(Some(q))
}

/// Closes the questions bot `kwant_id` still has open in `thread_id`, with why, because its hand-off
/// there goes on or ends without the answer. One that a running turn waits on stays. Starts no turn.
pub(super) async fn close_left(state: &AppState, kwant_id: &str, thread_id: &str, why: &str) {
    for q in state.db.list_questions(Some("open"), Some(thread_id), None).await.unwrap_or_default() {
        if q.kwant_id == kwant_id && !state.questions.is_waiting(&q.id) {
            let _ = close_via(state, &q.id, Some(q.clone()), "cancelled", None, None, Some(why), None).await;
        }
    }
}

// Agent tool

/// When to ask: only for a step that can't be undone or reaches outside, or a choice with no
/// sensible default. Reversible choices are made, stated and carried on with.
pub const ASK_USER_DESCRIPTION: &str = "Ask the user one short question, only when you can't go on without their decision: \
    a step that can't be undone or reaches outside (sending, publishing, paying, deleting, contacting someone), or a choice \
    with no sensible default. For a reversible choice (wording, order, which of two fine options, a setting that can be \
    changed later) don't ask: pick the sensible option, state the assumption in your reply and continue. \
    Give 2 to 5 short choices; the user can also type their own answer. Your turn waits for the answer \
    (a few minutes at most) and the tool returns it. Don't ask what you can find out or decide yourself. \
    Say why only the user can answer (why_you) and what you already checked (checked).";

/// Why only the person can answer: the values `ask_user`'s `why_you` takes.
pub const WHY_YOU: [&str; 6] = ["irreversible", "outside", "money", "secret_or_signin", "taste_no_signal", "missing_after_research"];

/// Longest `checked` kept, in characters.
pub const MAX_CHECKED_CHARS: usize = 500;

/// Person decision notes after which "no signal on their taste" stops being a reason to ask.
pub const TASTE_NOTES: usize = 3;

/// The tool's answer to an `ask_user` call without a reason.
pub const DECIDE_YOURSELF: &str = "Not asked: decide it yourself. Pick the option you think is best, apply it, and say in \
    your reply what you chose, why, and that the user can change it. If only the user can answer (it can't be undone, \
    reaches outside, costs money, needs a secret or sign-in, or research found nothing), call ask_user again with why_you \
    and checked (what you already looked at).";

/// The tool's answer to "no signal on their taste" once there are notes on how the person decides.
pub const PREDICT_TASTE: &str = "Not asked: there are notes on how the user usually decides (see [How the person usually \
    decides]). Predict their pick from those, apply it, and say it was predicted from their earlier choices and how to \
    change it.";

pub fn tools() -> Vec<Value> {
    vec![json!({
        "name": "ask_user",
        "description": ASK_USER_DESCRIPTION,
        "inputSchema": {
            "type": "object",
            "properties": {
                "question": {"type": "string", "description": "The question (max 500 characters)"},
                "choices": {
                    "type": "array",
                    "items": {"type": "string"},
                    "minItems": 2,
                    "maxItems": 5,
                    "description": "2 to 5 short answers to pick from (max 80 characters each)",
                },
                "why_you": {
                    "type": "string",
                    "enum": WHY_YOU,
                    "description": "Why only the user can answer: irreversible, outside (contacts someone), money, \
                        secret_or_signin, taste_no_signal (a taste choice with nothing to go on), or missing_after_research",
                },
                "checked": {"type": "string", "description": "What you already checked or tried before asking (max 500 characters)"},
                "update": super::standing_yes::field(),
            },
            "required": ["question", "choices", "why_you", "checked"],
        },
    })]
}

pub async fn tool_ask(state: &AppState, scope: &SelfScope, args: &Value) -> (String, bool) {
    let (Some(origin), Some(cancel)) = (&scope.origin, &scope.cancel) else {
        return ("You can only ask the user from a chat.".into(), true);
    };
    let choices: Vec<String> = match args["choices"].as_array() {
        Some(list) => list.iter().map(|c| c.as_str().unwrap_or("").to_string()).collect(),
        None => Vec::new(),
    };
    let (question, choices) = match clean_question(args["question"].as_str().unwrap_or(""), &choices) {
        Ok(v) => v,
        Err(e) => return (e.to_string(), true),
    };
    let why_you = args["why_you"].as_str().map(str::trim).filter(|w| WHY_YOU.contains(w)).map(str::to_string);
    let checked: Option<String> =
        args["checked"].as_str().map(str::trim).filter(|c| !c.is_empty()).map(|c| c.chars().take(MAX_CHECKED_CHARS).collect());
    // With decide-first on, a question needs a reason only the person can answer it
    if super::decide::enabled(state).await {
        if why_you.is_none() || checked.is_none() {
            return (DECIDE_YOURSELF.into(), true);
        }
        if why_you.as_deref() == Some("taste_no_signal") {
            let space = state.db.space_of_kwant(&scope.kwant_id).await.ok().flatten();
            let notes = match &space {
                Some(s) => state.db.list_decision_notes(s, &["answered", "changed"], TASTE_NOTES as i64).await.unwrap_or_default().len(),
                None => 0,
            };
            if notes >= TASTE_NOTES {
                return (PREDICT_TASTE.into(), true);
            }
        }
    }
    let place = QuestionPlace {
        kwant_id: scope.kwant_id.clone(),
        channel_id: origin.channel_id.clone(),
        direct_kwant_id: origin.direct_kwant_id.clone(),
        thread_id: origin.thread_id.clone(),
        turn_id: scope.turn_id.clone(),
    };
    // The question, its card and the waiter appear together: the waiter is registered inside the
    // transaction, so neither a list poll nor a very fast answer can see one without the others.
    // The text keeps the choices readable in history and for older clients; the card uses meta
    let hub = &state.questions;
    let reason = QuestionReason { why_you: why_you.as_deref(), checked: checked.as_deref() };
    // yes-once-for-the-same-update: the person may have said yes to this one already
    let about = match super::standing_yes::before_asking(state, scope, &place, &question, &choices, reason, &args["update"]).await {
        super::standing_yes::Before::WentAhead(told) => return (told, false),
        super::standing_yes::Before::Card(about) => about,
    };
    let mut waiter = None;
    let created = state
        .db
        .create_question_on_update(&place, &question, &choices, reason, about.as_ref().map(|a| &a.row), |q| {
            waiter = Some((q.id.clone(), hub.register(&q.id)));
            let updates = about.as_ref().map_or("", |a| a.text.as_str());
            let text = format!("{}\n\nChoices: {}{updates}", q.question, choices.join(" · "));
            let (msg, extra) = place_message(q, "kwant", &scope.kwant_id, text);
            let meta = about.as_ref().map_or_else(|| card_meta(q), |a| a.onto(card_meta(q)));
            Some((msg, MessageExtra { meta: Some(meta), ..extra }))
        })
        .await;
    let (q, card) = match created {
        Ok(v) => v,
        Err(e) => {
            if let Some((id, _)) = waiter {
                hub.take(&id);
            }
            return match e {
                QuestionError::Db => ("Could not save the question.".into(), true),
                e => (e.to_string(), true),
            };
        }
    };
    let Some((_, mut rx)) = waiter else {
        return ("Could not save the question.".into(), true);
    };
    let _guard = WaiterGuard { hub, id: q.id.clone() };
    if let Some(card) = card {
        if let Some(t) = &q.thread_id {
            let _ = state.db.touch_thread(t).await;
        }
        let _ = state.event_sender.send(RuntimeEvent::MessageAdded { message: serde_json::to_value(&card).unwrap_or(Value::Null) });
    }
    announce(state, &q).await;
    let (title, body) = question_push(&scope.kwant_name, &q.question, &q.choice_list());
    notify(
        state,
        Notification {
            kind: "question_asked",
            kwant_id: scope.kwant_id.clone(),
            kwant_name: scope.kwant_name.clone(),
            channel_id: origin.channel_id.clone(),
            title,
            body,
            thread_id: q.thread_id.clone(),
            card_id: None,
        },
    )
    .await;
    tracing::info!(question_id = %q.id, kwant_id = %scope.kwant_id, "agent asked the user");

    let reply = tokio::select! {
        r = &mut rx => r.ok(),
        _ = cancel.cancelled() => {
            close(state, &q.id, "cancelled", None).await;
            return ("The user stopped this turn. End it now.".into(), true);
        }
        _ = tokio::time::sleep(hub.wait()) => {
            hub.take(&q.id);
            // An answer that arrived just as the wait ran out still counts
            rx.try_recv().ok()
        }
    };
    match reply {
        Some(Reply::Answer(a)) => (format!("The user answered: {a}"), false),
        Some(Reply::Dismissed) => (
            "The user dismissed the question without answering. Carry on with your best judgment, or stop if you can't.".into(),
            false,
        ),
        None => {
            // unanswered-question-not-ok: a routine's run isn't "ok" while its question waits. The
            // bot is told exactly what it was told before; only the turn's saved steps say so
            if let Some(turn) = scope.turn_id.as_deref().filter(|t| routine_turn(state, t)) {
                super::activity::question_unanswered(turn, &q.id, &q.question);
            }
            (
                "The user hasn't answered yet. Don't ask again: end your turn now with a short note on what you're waiting for. \
                When they answer, you'll get a new turn with their answer."
                    .into(),
                false,
            )
        }
    }
}

/// Whether turn `turn_id` is a routine's run (its source, noted before it started).
fn routine_turn(state: &AppState, turn_id: &str) -> bool {
    state
        .turns
        .board(|b| b.signals.get(turn_id).and_then(|s| s.source.as_ref()).is_some_and(|s| s.kind == "routine"))
}

// Routes

#[derive(Deserialize)]
pub struct ListQuery {
    pub status: Option<String>,
    pub context_id: Option<String>,
}

fn error(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(json!({ "error": message.into() }))).into_response()
}

/// `GET /api/questions?status=&context_id=&space=`: the space's questions, newest first (to show open cards after a reload).
pub async fn list(
    State(state): State<AppState>,
    super::spaces::Scope(space): super::spaces::Scope,
    Query(q): Query<ListQuery>,
) -> Response {
    let status = q.status.filter(|s| !s.is_empty());
    if let Some(s) = &status {
        if !QUESTION_STATUSES.contains(&s.as_str()) {
            return error(StatusCode::BAD_REQUEST, "unknown status");
        }
    }
    let context = q.context_id.as_deref().filter(|c| !c.is_empty());
    match state.db.list_questions(status.as_deref(), context, Some(&space)).await {
        Ok(list) => Json(list).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

async fn load(state: &AppState, id: &str) -> Result<Question, StatusCode> {
    match state.db.get_question(id).await {
        Ok(Some(q)) => Ok(q),
        Ok(None) => Err(StatusCode::NOT_FOUND),
        Err(_) => Err(StatusCode::INTERNAL_SERVER_ERROR),
    }
}

pub async fn get(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    match load(&state, &id).await {
        Ok(q) => Json(json!({"question": q, "waiting": state.questions.is_waiting(&q.id)})).into_response(),
        Err(r) => r.into_response(),
    }
}

#[derive(Deserialize, Default)]
pub struct AnswerPayload {
    /// Index into the question's choices.
    pub choice: Option<usize>,
    /// The user's own answer.
    pub text: Option<String>,
    /// With the choice that means yes, on a card that offers it: kwant needn't ask again before
    /// updating the same thing.
    #[serde(default)]
    pub always: bool,
}

/// `POST /api/questions/:id/answer {choice} | {text}`: the waiting turn gets it at once; if the
/// turn already ended, a new turn starts in the same chat with the answer. `{choice, always: true}`
/// also saves the person's standing yes to the same update ([`super::standing_yes`]), or neither.
pub async fn answer(State(state): State<AppState>, Path(id): Path<String>, headers: HeaderMap, Json(p): Json<AnswerPayload>) -> Response {
    // Not a 409: the app takes that for a question that is closed
    let not_saved = || error(StatusCode::SERVICE_UNAVAILABLE, NOT_SAVED);
    let q = match load(&state, &id).await {
        Ok(q) => q,
        Err(StatusCode::INTERNAL_SERVER_ERROR) => return not_saved(),
        Err(r) => return r.into_response(),
    };
    let text = match (p.choice, p.text.as_deref().map(str::trim)) {
        (Some(i), None) => match q.choice_list().get(i) {
            Some(c) => c.clone(),
            None => return error(StatusCode::BAD_REQUEST, "no such choice"),
        },
        (None, Some(t)) if !t.is_empty() => {
            if t.chars().count() > MAX_ANSWER_CHARS {
                return error(StatusCode::BAD_REQUEST, format!("the answer is longer than {MAX_ANSWER_CHARS} characters"));
            }
            t.to_string()
        }
        _ => return error(StatusCode::BAD_REQUEST, "give either a choice or a non-empty text"),
    };
    if q.status != "open" {
        return error(StatusCode::CONFLICT, format!("the question is already {}", q.status));
    }
    // prepush-yes: only the person's own answer can let a held push go, never a bot's token
    let person = super::mcp_suggest::refuse_agent_tokens(&state, &headers, "").await.is_ok();
    let tap = match super::standing_yes::tap(&state, &q, p.choice, p.always, person).await {
        Ok(tap) => tap,
        Err(refused) => return refused,
    };
    let (q, live) = match answer_tapped(&state, &id, &text, None, person, tap.as_ref()).await {
        Ok(Some(answered)) => answered,
        // Maybe still open: neither the answer nor the standing yes was saved
        Ok(None) if p.always => return super::standing_yes::no_longer(),
        Ok(None) => return error(StatusCode::CONFLICT, "the question was just closed"),
        Err(NotSaved) => return not_saved(),
    };
    let mut out = json!({"question": q, "resumed": if live { "turn" } else { "new_turn" }});
    if p.always {
        out["standing"] = json!(super::standing_yes::show_given(&state, &q).await);
    }
    Json(out).into_response()
}

/// The card's line when an answer wasn't taken.
const NOT_SAVED: &str = "kwant couldn't save it. Try again";

/// An answer kwant couldn't take: the question couldn't be read, or its answer couldn't be saved.
/// Nobody got it, and it says nothing about whether the question is still open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotSaved;

/// Answers an open question as if on its card: it closes, the answer is saved where it was
/// asked, and the turn waiting on it gets it (`true`), or a new turn continues with it (`false`;
/// in a delegation's thread that goes back to the lead). `None` when it wasn't open any more, or
/// the answer wasn't taken ([`try_answer_via`] tells the two apart).
pub async fn answer_with(state: &AppState, id: &str, text: &str) -> Option<(Question, bool)> {
    answer_via(state, id, text, None).await
}

/// [`answer_with`] from somewhere other than kwant (`via`: "telegram"): the question records
/// `answered_via` and the answer message carries `source`.
pub async fn answer_via(state: &AppState, id: &str, text: &str, via: Option<&str>) -> Option<(Question, bool)> {
    try_answer_via(state, id, text, via).await.ok().flatten()
}

/// [`answer_via`] for a caller that tells the person what became of their answer: `Ok(None)` when
/// the question wasn't open any more, [`NotSaved`] when the answer wasn't taken.
pub async fn try_answer_via(state: &AppState, id: &str, text: &str, via: Option<&str>) -> Result<Option<(Question, bool)>, NotSaved> {
    // Telegram answers come only from the paired person
    answer_from(state, id, text, via, via == Some("telegram")).await
}

/// [`answer_via`]; `person`: the person gave this answer themselves (their own session on the
/// card, or their paired Telegram), so a yes to a bot's question about a push kwant holds lets
/// that push go ([`super::dev::prepush::release_on_yes`]) before the bot hears the answer, and
/// the bot hears what it let go. The bot and the saved message get the answer whole; only the
/// question keeps no more than [`MAX_ANSWER_CHARS`] of it. Words on a review's card that pick
/// neither choice leave it open, and the bot that asked answers them: the question comes back
/// still "open" ([`super::stage_engine::keeps_open`]).
pub async fn answer_from(state: &AppState, id: &str, text: &str, via: Option<&str>, person: bool) -> Result<Option<(Question, bool)>, NotSaved> {
    answer_tapped(state, id, text, via, person, None).await
}

/// Whose name kwant's app sends with each message the person writes (`sender_id` in `App.tsx`). A tap on
/// a card comes without one, so this is how kwant knows that both are the same person's.
const APP_SENDER: &str = "PlayerHero";

/// The person's own answer on `q`'s card at `at` counts as their last message in its chat, and the bot
/// that asked goes on with it in the job that holds `key` ([`super::turns::TurnRegistry::note_tap`]).
/// Not in a thread: only its own bot answers there.
fn note_tap(state: &AppState, q: &Question, via: Option<&str>, at: std::time::Instant, key: &str) {
    let Some(chat) = q.channel_id.as_deref().filter(|_| q.thread_id.is_none()) else { return };
    // The paired Telegram writes as "user" (telegram/bridge.rs)
    let sender = if via.is_some() { "user" } else { APP_SENDER };
    state.turns.note_tap(chat, sender, via, at, key, &q.kwant_id);
}

/// [`answer_from`], with what the person's tap on the card is saved as ([`super::standing_yes::tap`]).
async fn answer_tapped(state: &AppState, id: &str, text: &str, via: Option<&str>, person: bool, tap: Option<&Tap>) -> Result<Option<(Question, bool)>, NotSaved> {
    let tapped_at = std::time::Instant::now();
    let whole = text.trim();
    let text: String = text.trim().chars().take(MAX_ANSWER_CHARS).collect();
    let not_saved = |e: DbError| {
        tracing::warn!(question = id, "an answer wasn't taken: {e}");
        NotSaved
    };
    // One that can't be read stays open: closed, its answer would reach nobody
    let Some(asked) = state.db.get_question(id).await.map_err(not_saved)? else { return Ok(None) };
    if asked.status == "open" && super::stage_engine::keeps_open(state, &asked, &text).await {
        return Ok(Some((keep_open(state, asked, whole, via).await, false)));
    }
    // Until this returns: by then `resume` has started the job of the turn with the answer, if it can
    let _answering = asked.thread_id.as_deref().map(|t| state.questions.hold_answer(t));
    // The same for the hand-offs that wait for it in the chat they came from
    let held = hold_in_chat(state, &asked).await;
    let Some(q) = close_via(state, id, Some(asked), "answered", Some(&text), via, None, tap).await.map_err(not_saved)? else { return Ok(None) };
    // Before the waiting turn has the answer: it can be over right after
    if let Some(turn) = q.turn_id.as_deref().filter(|_| person && state.questions.is_waiting(&q.id)) {
        note_tap(state, &q, via, tapped_at, turn);
    }
    // The same for a message kept in this chat: the answer decides nothing about it yet
    let _arriving = state.turns.arriving(&q.id);
    let mut meta = json!({"kind": "question_answer", "question_id": q.id});
    if let Some(via) = via {
        meta["source"] = json!(via);
    }
    // Saved with the answer: a push the yes lets go, and then the bot's other turns, can take long
    if starts_a_turn(state, &q).await {
        meta[crate::db::questions::TURN_DUE] = json!(true);
    }
    save_message(state, &q, "user", "user", whole.to_string(), meta).await;
    super::delegation::pause_point(&q.id).await;
    let told = with_release(state, &q, &text, whole, person).await;
    let live = match state.questions.take(&q.id) {
        Some(tx) => tx.send(Reply::Answer(told.clone())).is_ok(),
        None => false,
    };
    // A Dev mode brief's question has no turn behind it: the brief takes the answer instead; the
    // "Keep going?" card starts a keep-going turn (or ends the chain)
    if !live
        && !super::keep_going::on_card_answer(state, &q, &text).await
        && !super::dev::tickets::hooks::on_question(state, &q, Some(&text), "card").await
    {
        resume(state, &q, &told).await;
    }
    // The turn that starts with the answer has a job under the question's id
    if !live && person {
        note_tap(state, &q, via, tapped_at, &q.id);
    }
    super::delegation::follow_in_chat(state, held, &q.id, q.turn_id.as_deref());
    Ok(Some((q, live)))
}

/// Holds the hand-offs that wait for open question `q` in the chat they came from, before it is
/// answered (see [`super::delegation::follow_in_chat`]).
async fn hold_in_chat(state: &AppState, q: &Question) -> Option<super::delegation::HeldInChat> {
    if q.status != "open" {
        return None;
    }
    super::delegation::hold_in_chat(state, &q.kwant_id, &q.context_id(), q.created_at).await
}

/// The person wrote `whole` on the open card of `q` without picking a choice: it goes in the chat
/// as their message and the bot that asked answers it there, while the card waits on.
async fn keep_open(state: &AppState, q: Question, whole: &str, via: Option<&str>) -> Question {
    let mut meta = json!({ super::stage_engine::KEPT_KEY: q.id });
    if let Some(via) = via {
        meta["source"] = json!(via);
    }
    save_message(state, &q, "user", "user", whole.to_string(), meta).await;
    let prompt = format!(
        "[The user wrote this on your open question card, without picking an answer]\nQuestion: {}\nThey wrote: {whole}\n\n\
         Answer them here in a few lines. The card is still open and they choose on it, so don't start or hand on any work, \
         and end without a question of your own.",
        q.question
    );
    resume_with(state, &q, prompt, whole, None).await;
    q
}

/// The answer as the asking bot hears it: the person's `whole` text, plus the note on a held push
/// their yes let go (only when `person`). `text`, the answer as the question keeps it, is what
/// counts as a yes.
async fn with_release(state: &AppState, q: &Question, text: &str, whole: &str, person: bool) -> String {
    let note = if person { super::dev::prepush::release_on_yes(state, q, text).await } else { None };
    match note {
        Some(n) => format!("{whole}\n\n(kwant: {n})"),
        None => whole.to_string(),
    }
}

/// The person answered an open question by typing in the chat instead of on its card (their
/// message is already saved). The question closes with that text; a turn still waiting on it gets
/// the answer and `true` comes back, so no new turn is started. `false` when no turn is waiting
/// (the caller routes the message to the bot that asked) or the question was already closed.
pub async fn answer_by_message(state: &AppState, id: &str, text: &str) -> bool {
    answer_typed(state, id, text, false).await.0
}

/// [`answer_by_message`] for a message the person typed themselves (`person`; see
/// [`answer_from`]): also the note on a held push their yes let go, for the caller to add to
/// what the asking bot hears when no turn was waiting.
pub async fn answer_typed(state: &AppState, id: &str, text: &str, person: bool) -> (bool, Option<String>) {
    answer_sent(state, id, text, person, None).await
}

/// [`answer_typed`] for the message `sent`: the turn that waits for the answer has it from here on, so
/// the person's next message can follow it ([`super::turns::TurnRegistry::note_answer`]).
pub(super) async fn answer_sent(state: &AppState, id: &str, text: &str, person: bool, sent: Option<&super::turns::Sent>) -> (bool, Option<String>) {
    let whole = text.trim();
    let text: String = text.trim().chars().take(MAX_ANSWER_CHARS).collect();
    if typed_keeps_open(state, id, &text).await {
        return (false, None);
    }
    let held = match state.db.get_question(id).await {
        Ok(Some(asked)) => hold_in_chat(state, &asked).await,
        _ => None,
    };
    let Some(q) = close(state, id, "answered", Some(&text)).await else {
        return (false, None);
    };
    // Before the waiting turn has the answer: it can be over right after. Not in a thread, as for a tap
    if let (Some(sent), Some(turn)) = (sent, q.turn_id.as_deref().filter(|_| q.thread_id.is_none() && state.questions.is_waiting(&q.id))) {
        state.turns.note_answer(sent, turn, &q.kwant_id);
    }
    let told = with_release(state, &q, &text, whole, person).await;
    let note = (told != whole).then(|| told[whole.len()..].to_string());
    let live = match state.questions.take(id) {
        Some(tx) => tx.send(Reply::Answer(told)).is_ok(),
        None => false,
    };
    super::delegation::follow_in_chat(state, held, &q.id, q.turn_id.as_deref());
    (live, note)
}

/// The turn with the person's answer to `q` couldn't begin, and nothing tries it again: says so where
/// `q` was asked, and what the person can do. Every path that gives up on an answer calls this once.
/// `why` is for the log only. It doesn't say that nothing happened: a yes may have let a push go.
pub(super) async fn say_not_started(state: &AppState, q: &Question, why: &str) {
    tracing::warn!(question = %q.id, kwant = %q.kwant_id, why, "the turn with the person's answer couldn't begin");
    let _ = state.db.settle_answer(&q.id).await;
    let text = match state.db.asker_name(&q.kwant_id).await {
        Ok(Some(name)) if q.channel_id.is_some() => {
            let handle = crate::router::tags::mention_handle(&name);
            format!("{name} couldn't start on your answer. Please write it here again, starting with @{handle}.")
        }
        Ok(Some(name)) => format!("{name} couldn't start on your answer. Please write it here again."),
        // Its own chats went with it; in a channel, somebody else can take it
        Ok(None) if q.channel_id.is_some() => {
            "The bot that asked was removed, so nobody starts on your answer. If you still need this, ask another bot here, starting with its @name.".into()
        }
        Ok(None) => return,
        // Without an @name, a channel can give the answer to another bot
        Err(_) if q.channel_id.is_some() => {
            "The bot that asked couldn't start on your answer. Please write it here again, starting with that bot's @name.".into()
        }
        Err(_) => "The bot that asked couldn't start on your answer. Please write it here again.".into(),
    };
    save_message(state, q, "system", "kwnt", text, json!({"kind": "answer_not_started", "question_id": q.id})).await;
}

/// Whether the answer to `q`, just closed, starts a turn of its own ([`resume`]): no turn waits for it,
/// and neither a "Keep going?" card nor a Dev mode brief takes it.
async fn starts_a_turn(state: &AppState, q: &Question) -> bool {
    !state.questions.is_waiting(&q.id)
        && !super::keep_going::card_has(state, q, super::keep_going::CARD_KEY).await
        && matches!(state.db.ticket_question(&q.id).await, Ok(None))
}

/// [`TurnOpts::goes_ahead`] of the turn with the answer to `question_id`: it has its place and begins, so
/// from here on its `running_turns` row is what a restart goes by.
pub(super) fn begins(state: &AppState, question_id: &str) -> futures::future::BoxFuture<'static, bool> {
    let (db, id) = (state.db.clone(), question_id.to_string());
    Box::pin(async move {
        let _ = db.settle_answer(&id).await;
        true
    })
}

/// kwant stopped after an answer was saved and before its turn began: says so where the question was
/// asked, once per answer. Runs once at startup, before any new turn can start
/// ([`super::routes::interrupt_running_turns`]). It never starts the turn itself: a yes may already have
/// let a push go, and what the bot was to hear about that isn't saved.
pub(super) async fn say_never_begun(state: &AppState) {
    for id in state.db.answers_due().await.unwrap_or_default() {
        // One that can't be read or settled now is tried again at the next start
        let Ok(q) = state.db.get_question(&id).await else { continue };
        // Settled before it is said, so no second start says it again
        if !state.db.settle_answer(&id).await.unwrap_or(false) {
            continue;
        }
        if let Some(q) = q {
            say_not_started(state, &q, "kwant restarted before it began").await;
        }
    }
}

/// Whether what the person typed leaves the open card `id` waiting
/// ([`super::stage_engine::keeps_open`]): no turn waits on such a card, so the caller has the bot
/// that asked answer the message.
pub(super) async fn typed_keeps_open(state: &AppState, id: &str, text: &str) -> bool {
    match state.db.get_question(id).await {
        Ok(Some(q)) => q.status == "open" && super::stage_engine::keeps_open(state, &q, text).await,
        _ => false,
    }
}

/// A late answer: a new turn in the question's chat, queued like any other turn. In an ended
/// delegation's thread the result also goes back to the lead (see
/// [`super::delegation::resume_after_answer`]).
async fn resume(state: &AppState, q: &Question, answer: &str) {
    let prompt = late_prompt(q, answer, chrono::Utc::now());
    // A plain no starts no work, so it needs no more than Laya gives it
    let asked_by = (!says_no(answer)).then(|| AskedBy::new(q.message_id.as_deref(), q.turn_id.is_some()));
    resume_with(state, q, prompt, answer, asked_by).await;
}

/// From this many minutes on, a late answer's prompt says how old the question is.
const OLD_QUESTION_MINUTES: i64 = 30;

/// The prompt of the turn a late answer starts. The turn that asked may be hours back, and what it
/// had open may be gone since: the answer still counts, for exactly what was asked.
fn late_prompt(q: &Question, answer: &str, now: chrono::DateTime<chrono::Utc>) -> String {
    let mut prompt = format!(
        "[The user answered the question you asked earlier]\nQuestion: {}\nAnswer: {answer}\n\nContinue the task with this answer.",
        q.question
    );
    if (now - q.created_at).num_minutes() > OLD_QUESTION_MINUTES && !says_no(answer) {
        prompt.push_str(&format!(
            " You asked this {}, so pages, forms and files may have changed. Check where things stand first. If something was \
             lost, do it again as part of this task: the user's answer still counts, so don't ask them to repeat it. It covers \
             what you asked and nothing more: ask again if what they agreed to has changed (a new price, another account, a \
             different target).",
            super::human_steps::asked_ago(q.created_at, now)
        ));
    }
    prompt
}

/// [`resume`] with its own `prompt`; `answer` is what the person wrote. `asked_by`: the question the
/// turn goes on from, for [`TurnOpts::asked_by`].
async fn resume_with(state: &AppState, q: &Question, prompt: String, answer: &str, asked_by: Option<Box<AskedBy>>) {
    let kwant = match state.db.get_kwant(&q.kwant_id).await {
        Ok(Some(k)) => k,
        Ok(None) => return say_not_started(state, q, "the bot no longer exists").await,
        Err(e) => return say_not_started(state, q, &e.to_string()).await,
    };
    let delegation = match &q.thread_id {
        Some(t) => state.db.delegation_for_thread(t).await.ok().flatten(),
        None => None,
    };
    // The specialist of an ended delegation asked it: its new result goes back to the lead
    if let Some(d) = delegation.clone().filter(|d| d.specialist_kwant_id == q.kwant_id) {
        if super::delegation::resume_after_answer(state, d, &q.id, Some(q), prompt.clone(), asked_by.clone()).await {
            return;
        }
    }
    let depth = delegation.map(|d| d.depth).unwrap_or(0);
    // A card kwant made from a lead's prose question: the lead's chain goes on from the answer
    let in_chat = q.thread_id.is_none();
    let chain = in_chat && super::keep_going::card_has(state, q, super::keep_going::ASK_KEY).await;
    let job = state.turns.start_job([q.context_id(), q.id.clone()]);
    let scope = match scope_for(state, &kwant, q.channel_id.clone(), q.thread_id.clone(), &job, depth).await {
        Ok(s) => s,
        Err(why) => return say_not_started(state, q, &why).await,
    };
    let answer = answer.to_string();
    // A card kwant made for the lead has no turn: its own id says whose it is (`keep_going::ask_card`)
    let asked_in = q.turn_id.clone().unwrap_or_else(|| q.id.clone());
    let question = q.id.clone();
    tokio::spawn(async move {
        let _job = job;
        // The answer goes on as the turn that asked: a customer's or a guest's is answered to them
        let follow = super::outsider_turns::follow_up_of(&scope.state, scope.thread_id.as_deref(), Some(&asked_in)).await;
        let snap = super::keep_going::snapshot(&scope.state, &scope.context_id(&kwant), &kwant).await;
        // mention-pushes-say-what: a team lead's push waits for the hand-offs its @mentions start
        let gate = (in_chat && super::routes::is_team_channel_lead(&scope, &kwant).await).then(super::mention_push::Gate::new);
        let mut opts = TurnOpts::default();
        opts.mention_push = gate.as_ref().map(super::mention_push::Gate::slot);
        opts.asked_by = asked_by.filter(|_| follow.is_own());
        follow.apply(&mut opts);
        opts.persons_answer = follow.is_own();
        opts.answers_question = Some(question.as_str().into());
        let prompt = follow.prompt(&scope.state, &kwant, prompt).await;
        opts.goes_ahead = Some(begins(&scope.state, &question));
        let result = try_kwant_turn(&scope, &kwant, prompt, opts).await;
        // One that ended in the line (stopped, over the budget) has said so itself
        let _ = scope.state.db.settle_answer(&question).await;
        if follow.is_theirs() {
            return follow.deliver(&scope.state, &kwant, result).await;
        }
        let Ok(reply) = result else {
            return;
        };
        // Like any reply in a person's chat: an @mention hands on (a late answer used to end
        // there, so a lead's "@Writer, go ahead" after it did nothing)
        if in_chat {
            let handed = super::routes::run_handoffs_boxed(&scope, std::slice::from_ref(&kwant.id), &[(kwant.clone(), reply.clone())], &answer).await;
            if let Some(gate) = gate {
                gate.handed(handed);
            }
            super::asks::consolidate(&scope).await;
        }
        if chain {
            super::keep_going::after_lead_turn(&scope, &kwant, snap, reply).await;
        }
        // #1784: an approved card or an answer let a step end: the next one starts
        if in_chat {
            super::stage_engine::start_next(&scope, &kwant).await;
        }
    });
}

/// After a turn was stopped: its questions that are still open are cancelled, so a late answer
/// doesn't restart work the user stopped. One indexed query, only for stopped turns.
pub async fn cancel_for_turn(state: &AppState, turn_id: &str) {
    let open = state.db.list_questions(Some("open"), None, None).await.unwrap_or_default();
    for q in open.iter().filter(|q| q.turn_id.as_deref() == Some(turn_id)) {
        if let Some(tx) = state.questions.take(&q.id) {
            drop(tx);
        }
        close(state, &q.id, "cancelled", None).await;
    }
}

/// A channel was archived: its open questions are cancelled with that reason, so none waits on the
/// person and none reads as skipped after a restore. Returns their ids for [`stop_waiting`].
pub async fn cancel_in_channel(state: &AppState, channel_id: &str) -> Vec<String> {
    let open = state.db.list_questions(Some("open"), Some(channel_id), None).await.unwrap_or_default();
    for q in &open {
        let _ = close_via(state, &q.id, Some(q.clone()), "cancelled", None, None, Some(super::waiting::REASON_CHANNEL_ARCHIVED), None).await;
    }
    open.into_iter().map(|q| q.id).collect()
}

/// Ends the wait of any `ask_user` call still waiting on these closed questions.
pub fn stop_waiting(state: &AppState, ids: &[String]) {
    for id in ids {
        drop(state.questions.take(id));
    }
}

/// The bot a bearer token belongs to while its turn runs: its own tools' token or its MCP
/// session's (the same token, kept in both maps).
async fn turn_token_bot(state: &AppState, token: &str) -> Option<String> {
    if let Some(s) = state.self_tools.lock().await.get(token) {
        return Some(s.kwant_id.clone());
    }
    state.mcp_sessions.lock().await.get(token).map(|s| s.kwant_id.clone())
}

/// Why this caller may not dismiss `q`; `None` for the person (no bearer, or the API token) and
/// for the bot that asked it in a turn (a live turn token of that bot, this turn's or a later one's).
/// Any other bearer gets a 403: another bot's turn token, and one that is no live turn's and not the
/// API token (an ended turn's, a made-up one), so a bot can't dismiss a question it didn't ask (#653,
/// Rigel). A question without a turn is kwant's own ([`ask_without_waiter`]): it only carries the
/// bot's name, so it is the person's alone to dismiss. The app and the desktop app send no bearer;
/// Telegram cancels in-process, not through this route.
async fn cancel_refusal(state: &AppState, headers: &HeaderMap, q: &Question) -> Option<Response> {
    for token in super::mcp_suggest::presented_tokens(headers) {
        let allowed = match turn_token_bot(state, token).await {
            Some(bot) => bot == q.kwant_id && q.turn_id.is_some(),
            None => state.api_token.matches(token),
        };
        if !allowed {
            let msg = match q.turn_id {
                Some(_) => "only the person or the bot that asked can dismiss this question",
                None => "only the person can dismiss this question",
            };
            return Some((StatusCode::FORBIDDEN, Json(json!({ "error": msg, "code": "not_the_asker" }))).into_response());
        }
    }
    None
}

/// `POST /api/questions/:id/cancel`: the person, or the bot that asked, dismisses the question; a
/// waiting turn carries on without an answer. Another bot gets a 403, and so does every bot on a
/// question of kwant's own ([`cancel_refusal`]).
pub async fn cancel(State(state): State<AppState>, Path(id): Path<String>, headers: HeaderMap) -> Response {
    let q = match load(&state, &id).await {
        Ok(q) => q,
        Err(r) => return r.into_response(),
    };
    if let Some(refused) = cancel_refusal(&state, &headers, &q).await {
        return refused;
    }
    if q.status != "open" {
        return error(StatusCode::CONFLICT, format!("the question is already {}", q.status));
    }
    let Some(q) = close(&state, &id, "cancelled", None).await else {
        return error(StatusCode::CONFLICT, "the question was just closed");
    };
    if let Some(tx) = state.questions.take(&q.id) {
        let _ = tx.send(Reply::Dismissed);
    } else {
        // A Dev mode brief's question: dismissing it takes its default
        super::dev::tickets::hooks::on_question(&state, &q, None, "dismissed").await;
    }
    Json(q).into_response()
}

// Questions kwant asks with no turn waiting (a Dev mode brief's, J8)

/// Saves one open question with its card in `place`, with no turn waiting on it: an answer on the
/// card, in the chat or elsewhere is taken by whoever asked (see [`super::dev::tickets::hooks`]).
/// `place` has no `turn_id`: that is how [`cancel_refusal`] knows the question is kwant's own.
/// `None` when it couldn't be saved (too long, too many open).
pub async fn ask_without_waiter(state: &AppState, place: &QuestionPlace, kwant_name: &str, question: &str, choices: &[String], reason: QuestionReason<'_>) -> Option<Question> {
    let created = state
        .db
        .create_question_with_card(place, question, choices, reason, |q| {
            let text = match choices.is_empty() {
                true => q.question.clone(),
                false => format!("{}\n\nChoices: {}", q.question, choices.join(" · ")),
            };
            let (msg, extra) = place_message(q, "kwant", &place.kwant_id, text);
            Some((msg, MessageExtra { meta: Some(card_meta(q)), ..extra }))
        })
        .await;
    let (q, card) = match created {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!(error = %e, kwant_id = %place.kwant_id, "could not save a question");
            return None;
        }
    };
    if let Some(card) = card {
        if let Some(t) = &q.thread_id {
            let _ = state.db.touch_thread(t).await;
        }
        let _ = state.event_sender.send(RuntimeEvent::MessageAdded { message: serde_json::to_value(&card).unwrap_or(Value::Null) });
    }
    announce(state, &q).await;
    let (title, body) = question_push(kwant_name, &q.question, &q.choice_list());
    notify(
        state,
        Notification {
            kind: "question_asked",
            kwant_id: place.kwant_id.clone(),
            kwant_name: kwant_name.to_string(),
            channel_id: q.channel_id.clone(),
            title,
            body,
            thread_id: q.thread_id.clone(),
            card_id: None,
        },
    )
    .await;
    Some(q)
}

/// Closes an open question kwant asked without a waiter because what it asked about is gone (a
/// stage gate's change ended): its card shows it dismissed and a late answer is refused (409).
/// `None` if it wasn't open.
pub async fn cancel_without_waiter(state: &AppState, id: &str) -> Option<Question> {
    let q = close(state, id, "cancelled", None).await?;
    drop(state.questions.take(&q.id));
    Some(q)
}

/// The person answered, somewhere other than its card, a question whose card they dismissed (a
/// stage gate answered in the app after its chat card was closed): the question stays dismissed
/// and the bot that asked carries on with the answer in a new turn, as after a late answer.
/// `false` (nothing starts) when the question is unknown or wasn't dismissed.
pub async fn resume_dismissed(state: &AppState, id: &str, text: &str) -> bool {
    let Ok(Some(q)) = state.db.get_question(id).await else {
        return false;
    };
    if q.status != "cancelled" {
        return false;
    }
    let text: String = text.trim().chars().take(MAX_ANSWER_CHARS).collect();
    resume(state, &q, &text).await;
    true
}

/// Closes an open question kwant asked without a waiter, answered somewhere other than its card
/// (the chat, Go with the defaults, Jira): its card shows the answer. `None` if it wasn't open.
pub async fn close_answered(state: &AppState, id: &str, answer: &str) -> Option<Question> {
    let answer: String = answer.trim().chars().take(MAX_ANSWER_CHARS).collect();
    close(state, id, "answered", Some(&answer)).await
}

// The claude CLI's own question tool

/// The claude CLI's built-in question tool. Under `-p` nobody can answer it inside the turn, so
/// its questions are saved as open questions with cards: the person sees them, can answer later
/// (a new turn gets the answer) and they count as waiting on the person.
pub const NATIVE_ASK_TOOL: &str = "AskUserQuestion";

/// The questions in an `AskUserQuestion` call, `{"questions": [{"question", "options": [{"label"}]}]}`,
/// cleaned: each question clipped to the usual length, at most 5 distinct choices (it may have
/// fewer than 2, the person can always type an answer). Inputs too long to pass whole arrive as
/// a clipped JSON string; their question texts are still read, without choices.
pub fn native_questions(args: &Value) -> Vec<(String, Vec<String>)> {
    let clip = |s: &str, n: usize| -> String { s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(n).collect() };
    let parsed;
    let args = match args {
        Value::String(raw) => match serde_json::from_str::<Value>(raw) {
            Ok(v) => {
                parsed = v;
                &parsed
            }
            Err(_) => {
                return strings_after(raw, "\"question\"")
                    .iter()
                    .map(|q| clip(q, crate::db::questions::MAX_QUESTION_CHARS))
                    .filter(|q| !q.is_empty())
                    .map(|q| (q, Vec::new()))
                    .collect()
            }
        },
        v => v,
    };
    let mut out = Vec::new();
    for item in args["questions"].as_array().map(Vec::as_slice).unwrap_or_default() {
        let q = clip(item["question"].as_str().unwrap_or(""), crate::db::questions::MAX_QUESTION_CHARS);
        if q.is_empty() {
            continue;
        }
        let mut choices: Vec<String> = Vec::new();
        for o in item["options"].as_array().map(Vec::as_slice).unwrap_or_default() {
            let label = o["label"].as_str().or_else(|| o.as_str()).unwrap_or("");
            let c = clip(label, crate::db::questions::MAX_CHOICE_CHARS);
            if !c.is_empty() && !choices.iter().any(|x| x.eq_ignore_ascii_case(&c)) && choices.len() < crate::db::questions::MAX_CHOICES {
                choices.push(c);
            }
        }
        out.push((q, choices));
    }
    out
}

/// The JSON string values after each `key:` in clipped JSON text; a string cut off at the end is
/// skipped.
fn strings_after(raw: &str, key: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = raw;
    while let Some(i) = rest.find(key) {
        rest = &rest[i + key.len()..];
        let Some(open) = rest.trim_start().strip_prefix(':').map(str::trim_start).and_then(|r| r.strip_prefix('"')) else {
            continue;
        };
        let mut escaped = false;
        let end = open.char_indices().find(|&(_, c)| {
            let close = c == '"' && !escaped;
            escaped = c == '\\' && !escaped;
            close
        });
        if let Some((end, _)) = end {
            if let Ok(s) = serde_json::from_str::<String>(&format!("\"{}\"", &open[..end])) {
                out.push(s);
            }
        }
    }
    out
}

/// Saves the questions of a claude `AskUserQuestion` call as open questions with cards in the
/// turn's chat, and tells the person. Returns how many were saved.
pub async fn record_native(state: &AppState, place: &QuestionPlace, kwant_name: &str, args: &Value) -> usize {
    let mut saved = 0;
    for (question, choices) in native_questions(args) {
        let created = state
            .db
            .create_question_with_card(place, &question, &choices, QuestionReason::default(), |q| {
                let text = match choices.is_empty() {
                    true => q.question.clone(),
                    false => format!("{}\n\nChoices: {}", q.question, choices.join(" · ")),
                };
                let (msg, extra) = place_message(q, "kwant", &place.kwant_id, text);
                Some((msg, MessageExtra { meta: Some(card_meta(q)), ..extra }))
            })
            .await;
        let (q, card) = match created {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!(error = %e, kwant_id = %place.kwant_id, "could not save a claude AskUserQuestion");
                break;
            }
        };
        if let Some(card) = card {
            if let Some(t) = &q.thread_id {
                let _ = state.db.touch_thread(t).await;
            }
            let _ = state.event_sender.send(RuntimeEvent::MessageAdded { message: serde_json::to_value(&card).unwrap_or(Value::Null) });
        }
        announce(state, &q).await;
        let (title, body) = question_push(kwant_name, &q.question, &q.choice_list());
        notify(
            state,
            Notification {
                kind: "question_asked",
                kwant_id: place.kwant_id.clone(),
                kwant_name: kwant_name.to_string(),
                channel_id: q.channel_id.clone(),
                title,
                body,
                thread_id: q.thread_id.clone(),
                card_id: None,
            },
        )
        .await;
        tracing::info!(question_id = %q.id, kwant_id = %place.kwant_id, "saved a claude AskUserQuestion");
        saved += 1;
    }
    saved
}

/// How long a question may run in its push before it is clipped (pushes-say-what).
const PUSH_QUESTION_CHARS: usize = 100;
/// How long a question push's whole body (question and choices) may run.
pub const PUSH_BODY_CHARS: usize = 160;

/// The body of a question's push (pushes-say-what): the question clipped to
/// [`PUSH_QUESTION_CHARS`] and, when it has choices, " · " and the choices joined by " / ", the
/// whole clipped to [`PUSH_BODY_CHARS`], each at a word. The person can answer a one-tap question
/// from the lock screen's text instead of opening kwant to read it. It leaves kwant (push,
/// webhook, Telegram), so anything that looks like a key is masked.
pub fn push_body(question: &str, choices: &[String]) -> String {
    let masked = |t: &str| super::missions::autofix::redact(t);
    let question = clip_at_word(&masked(question), PUSH_QUESTION_CHARS);
    let choices: Vec<String> = choices
        .iter()
        .map(|c| c.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|c| !c.is_empty())
        .collect();
    let body = match choices.is_empty() {
        true => question,
        false => format!("{question} · {}", masked(&choices.join(" / "))),
    };
    clip_at_word(&body, PUSH_BODY_CHARS)
}

/// How long the question may run in a question push's title before it is clipped.
const PUSH_TITLE_QUESTION_CHARS: usize = 40;

/// A question push's body when there is nothing else to say: the title already has the question
/// and there are no choices. The waiting-on-you reminder uses the same words.
pub const OPEN_TO_ANSWER: &str = "Open the chat to answer.";

/// The title and body of a question's first push (question-push-choices-first): [`push_title`]
/// and [`choices_first_body`], except that a question the title already shows whole is not said
/// again (Mira's C1): the body is then the choices alone, or [`OPEN_TO_ANSWER`] when there are
/// none. When the title clips the question, the body carries all of it.
pub fn question_push(kwant_name: &str, question: &str, choices: &[String]) -> (String, String) {
    let title = push_title(kwant_name, question);
    let flat = clip_at_word(&super::missions::autofix::redact(question), usize::MAX);
    let whole_in_title = !flat.is_empty() && clip_at_word(&flat, PUSH_TITLE_QUESTION_CHARS) == flat;
    let body = match whole_in_title {
        true => choices_first_body("", choices),
        false => choices_first_body(question, choices),
    };
    match body.is_empty() {
        true => (title, OPEN_TO_ANSWER.into()),
        false => (title, body),
    }
}

/// The title of a question's push (question-push-choices-first): "{name} asks: {question}", the
/// question masked, on one line and clipped at a word to [`PUSH_TITLE_QUESTION_CHARS`], so a
/// collapsed notification row still says what is being asked. A blank question keeps
/// "{name} has a question". The title leaves kwant exactly like the body, so keys are masked here too.
pub fn push_title(kwant_name: &str, question: &str) -> String {
    let short = clip_at_word(&super::missions::autofix::redact(question), PUSH_TITLE_QUESTION_CHARS);
    match short.is_empty() {
        true => format!("{kwant_name} has a question"),
        false => format!("{kwant_name} asks: {short}"),
    }
}

/// The body of a question's push when it is first asked (question-push-choices-first): the
/// choices first, joined by " / ", then " · " and the question, so the part the person answers
/// from is what a collapsed notification shows. The question is clipped at a word to make room
/// and the choices stay whole when they fit in [`PUSH_BODY_CHARS`]; past that the whole line is
/// clipped at a word. Without choices it is [`push_body`]: the question alone. Masked like `push_body`.
pub fn choices_first_body(question: &str, choices: &[String]) -> String {
    let one_line = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ");
    let choices: Vec<String> = choices.iter().map(|c| one_line(c)).filter(|c| !c.is_empty()).collect();
    if choices.is_empty() {
        return push_body(question, &[]);
    }
    let choices = one_line(&super::missions::autofix::redact(&choices.join(" / ")));
    let question = one_line(&super::missions::autofix::redact(question));
    if question.is_empty() {
        return clip_at_word(&choices, PUSH_BODY_CHARS);
    }
    // What is left for the question after the choices and " · "; too little to say anything and
    // the whole line is clipped instead (the title still carries the question)
    let room = PUSH_BODY_CHARS.saturating_sub(choices.chars().count() + 3);
    match room >= PUSH_TITLE_QUESTION_CHARS / 2 {
        true => format!("{choices} · {}", clip_at_word(&question, room)),
        false => clip_at_word(&format!("{choices} · {question}"), PUSH_BODY_CHARS),
    }
}

/// `text` on one line, at most `max` chars: when it is longer it is cut at the last word that
/// fits (mid-word only for a word longer than half of `max`) and ends with "…".
pub fn clip_at_word(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        return flat;
    }
    let cut: String = flat.chars().take(max.saturating_sub(1)).collect();
    // The char after the cut: a space there means `cut` already ends on a whole word
    let at_word = flat.chars().nth(cut.chars().count()) == Some(' ');
    let kept = match (at_word, cut.rfind(' ')) {
        (true, _) => cut.as_str(),
        (false, Some(i)) if cut[..i].chars().count() >= max / 2 => &cut[..i],
        _ => cut.as_str(),
    };
    let kept = kept.trim_end_matches([' ', ',', ';', ':', '·', '/', '-']);
    format!("{kept}…")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_sends_each_message_under_the_name_a_tap_counts_for() {
        let app = include_str!("../../frontend/src/App.tsx");
        let names: Vec<&str> = app.split("sender_id: '").skip(1).filter_map(|rest| rest.split('\'').next()).collect();
        assert!(!names.is_empty() && names.iter().all(|n| *n == APP_SENDER), "{names:?}");
    }

    #[test]
    fn a_thread_is_being_answered_until_its_last_answer_is_through() {
        let hub = QuestionHub::default();
        let one = hub.hold_answer("thread-1");
        let two = hub.hold_answer("thread-1");
        assert!(hub.is_being_answered("thread-1") && !hub.is_being_answered("thread-2"));
        drop(one);
        assert!(hub.is_being_answered("thread-1"), "the other answer is still on its way");
        drop(two);
        assert!(!hub.is_being_answered("thread-1"));
        assert!(hub.answering().is_empty(), "nothing is left behind");
    }

    #[test]
    fn a_late_answers_prompt_says_how_old_the_question_is() {
        let now = chrono::Utc::now();
        let asked = |minutes: i64| Question {
            id: "q".into(),
            kwant_id: "k".into(),
            channel_id: None,
            direct_kwant_id: Some("k".into()),
            thread_id: None,
            turn_id: Some("t".into()),
            question: "Publish it?".into(),
            choices: "[]".into(),
            status: "answered".into(),
            answer: None,
            message_id: None,
            created_at: now - chrono::Duration::minutes(minutes),
            answered_at: None,
            why_you: None,
            checked: None,
            answered_via: None,
            closed_reason: None,
        };
        let fresh = "[The user answered the question you asked earlier]\nQuestion: Publish it?\nAnswer: Yes\n\nContinue the task with this answer.";
        for minutes in [0, 5, 30] {
            assert_eq!(late_prompt(&asked(minutes), "Yes", now), fresh, "{minutes}");
        }
        for (minutes, ago) in [(31, "31 minutes ago"), (22 * 60 + 36, "22 hours ago"), (3 * 1440, "3 days ago")] {
            let old = late_prompt(&asked(minutes), "Yes", now);
            assert!(old.starts_with(&format!("{fresh} You asked this {ago}, so pages, forms and files may have changed. ")), "{old}");
            assert!(old.contains("It covers what you asked and nothing more: ask again if"), "{old}");
        }
        assert!(!late_prompt(&asked(22 * 60), "No, leave it", now).contains("You asked this"), "a no starts no work");
    }

    #[test]
    fn a_question_push_carries_the_question_and_its_choices() {
        let ch = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        // With choices: one tap from the lock screen
        assert_eq!(
            push_body("How much can I spend on the hotel?", &ch(&["€20", "€30", "No limit"])),
            "How much can I spend on the hotel? · €20 / €30 / No limit"
        );
        // Without: the question alone, on one line
        assert_eq!(push_body("Which city\n  should I  start with?", &[]), "Which city should I start with?");
        // A long question is clipped at a word to 100 chars; the choices still follow
        let long = "Should I book the early train that leaves at six and gets in before the museum opens, or the later one that arrives at noon?";
        let body = push_body(long, &ch(&["Early", "Later"]));
        let (q, rest) = body.split_once(" · ").unwrap();
        assert!(q.chars().count() <= 100, "{q}");
        let kept = q.strip_suffix('…').unwrap();
        assert!(long.starts_with(kept) && long[kept.len()..].starts_with([' ', ',']), "cut mid-word: {q}");
        assert_eq!(rest, "Early / Later");
        // The whole body stays within 160, cut at a word
        let many: Vec<String> = (1..=5).map(|i| format!("Option number {i} with a long label")).collect();
        let body = push_body(long, &many);
        assert!(body.chars().count() <= PUSH_BODY_CHARS, "{body}");
        assert!(body.ends_with('…'), "{body}");
        assert!(body.contains(" · Option number 1 with a long label / "), "{body}");
        // A key in the question never reaches the phone
        let keyed = push_body("Use ghp_abcdefghijklmnop1234 for the repo?", &ch(&["Yes", "No"]));
        assert!(!keyed.contains("ghp_"), "{keyed}");
    }

    #[test]
    fn a_question_push_leads_with_the_choices() {
        let ch = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        // A short title that says what is asked, and the choices first
        assert_eq!(push_title("Researcher", "How much a night for the hotel?"), "Researcher asks: How much a night for the hotel?");
        assert_eq!(
            choices_first_body("How much a night for the hotel?", &ch(&["€20", "€30", "No limit"])),
            "€20 / €30 / No limit · How much a night for the hotel?"
        );
        // The title's question is clipped at a word to 40 chars, on one line
        let budget = "What's the venue budget per person, lunch\n included?";
        assert_eq!(push_title("Researcher", budget), "Researcher asks: What's the venue budget per person…");
        // A blank question keeps the old title; no choices keeps the question alone
        assert_eq!(push_title("Researcher", "  \n "), "Researcher has a question");
        assert_eq!(choices_first_body("Which city\n  should I  start with?", &[]), "Which city should I start with?");
        assert_eq!(choices_first_body(" ", &ch(&["Yes", " ", "No"])), "Yes / No");
        // A long question no longer hides the choices: they stay whole, the question is clipped
        let long = "Should I book the early train that leaves at six and gets in before the museum opens, \
                    or the later one that arrives at noon, or wait and see what the weather does on the day?";
        let choices = ch(&["The early train at six", "The later one at noon", "Wait for the weather"]);
        let body = choices_first_body(long, &choices);
        assert!(body.chars().count() <= PUSH_BODY_CHARS, "{body}");
        let (front, q) = body.split_once(" · ").unwrap();
        assert_eq!(front, "The early train at six / The later one at noon / Wait for the weather");
        let kept = q.strip_suffix('…').unwrap();
        let flat = long.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(flat.starts_with(kept) && flat[kept.len()..].starts_with([' ', ',']), "cut mid-word: {q}");
        // Choices too long for the body: the line is clipped at a word, still within 160
        let many: Vec<String> = (1..=8).map(|i| format!("Option number {i} with a long label")).collect();
        let body = choices_first_body(long, &many);
        assert!(body.chars().count() <= PUSH_BODY_CHARS && body.ends_with('…'), "{body}");
        assert!(body.starts_with("Option number 1 with a long label / "), "{body}");
        // A key reaches neither the title nor the body
        let keyed = "Use ghp_abcdefghijklmnop1234 for the repo?";
        assert!(!push_title("Researcher", keyed).contains("ghp_"), "{}", push_title("Researcher", keyed));
        let body = choices_first_body(keyed, &ch(&["Yes", "ghp_abcdefghijklmnop5678"]));
        assert!(!body.contains("ghp_"), "{body}");
    }

    #[test]
    fn a_question_the_title_shows_whole_is_not_said_again() {
        let ch = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        // Short question, with choices: the body is the choices alone
        assert_eq!(
            question_push("Researcher", "How much a night for the hotel?", &ch(&["€20", "€30", "No limit"])),
            ("Researcher asks: How much a night for the hotel?".to_string(), "€20 / €30 / No limit".to_string())
        );
        // Short question, no choices: nothing left to say but where to answer
        assert_eq!(
            question_push("Researcher", "Which city\n should I start with?", &[]),
            ("Researcher asks: Which city should I start with?".to_string(), OPEN_TO_ANSWER.to_string())
        );
        // The title clips a long question: the body carries all of it, choices first
        let long = "What's the venue budget per person, lunch included?";
        let (title, body) = question_push("Researcher", long, &ch(&["€40", "€60", "€80"]));
        assert_eq!(title, "Researcher asks: What's the venue budget per person…");
        assert_eq!(body, "€40 / €60 / €80 · What's the venue budget per person, lunch included?");
        let (_, body) = question_push("Researcher", long, &[]);
        assert_eq!(body, long);
        // A blank question: the old title, and the choices (or where to answer)
        assert_eq!(question_push("Researcher", " ", &ch(&["Yes", "No"])), ("Researcher has a question".to_string(), "Yes / No".to_string()));
        assert_eq!(question_push("Researcher", "", &[]).1, OPEN_TO_ANSWER);
    }

    #[test]
    fn clipping_keeps_whole_words() {
        assert_eq!(clip_at_word("short", 10), "short");
        assert_eq!(clip_at_word("one two three four", 10), "one two…");
        assert_eq!(clip_at_word("one two three", 8), "one two…");
        // A single long word is cut mid-word rather than dropped
        assert_eq!(clip_at_word("abcdefghijklmnop", 6), "abcde…");
        assert!(clip_at_word(&"é ".repeat(200), 50).chars().count() <= 50);
    }

    #[test]
    fn native_questions_are_read() {
        let args = json!({"questions": [
            {"question": "Which  plan?", "header": "Plan", "multiSelect": false,
             "options": [{"label": "Pro", "description": "x"}, {"label": "pro"}, {"label": "Max"}]},
            {"question": "  ", "options": []},
            {"question": "Anything to add?"},
        ]});
        assert_eq!(
            native_questions(&args),
            vec![("Which plan?".to_string(), vec!["Pro".to_string(), "Max".to_string()]), ("Anything to add?".to_string(), vec![])]
        );
        let long = format!("{{\"questions\":[{{\"question\":\"Ship \\\"it\\\" now?\",\"options\":[{{\"label\":\"{}", "y".repeat(3000));
        let clipped = Value::String(long.chars().take(2000).collect());
        assert_eq!(native_questions(&clipped), vec![("Ship \"it\" now?".to_string(), vec![])]);
        assert!(native_questions(&json!({"todos": []})).is_empty());
    }
}
