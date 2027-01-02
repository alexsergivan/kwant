//! Follow-ups on what a bot waits for from the person. When a turn ends waiting (an open question
//! card, or a reply whose last line asks the person something), one reminder is scheduled
//! `waiting_follow_up_hours` later (default 24, 0 = none). The question closing cancels it, and so does
//! the person writing in that chat, except for a card that is still open after their message: its
//! reminder then counts from that message. The scheduler sends it once: a short note in the same chat and a
//! notification. A reminder isn't a turn and is never scheduled again, so it can't loop. What a bot
//! asks in a later reply replaces what the person was already reminded of, if it is a different
//! question; the same question again changes nothing, and a `Blocked: …` line only gives way to
//! another one. A bot that asked both in a reply and with a card in one chat sends one reminder,
//! the card's.
//! `GET /api/waiting` (person-only) lists everything waiting on the person.

use super::continuity::{notify, Notification};
use super::routes::TurnScope;
use super::AppState;
use crate::db::models::{Kwant, Message, MessageExtra, NewMessage};
use crate::db::waiting::{NewWaitingItem, WaitingItem, BLOCKED_PREFIX};
use crate::db::DbError;
use crate::drivers::events::RuntimeEvent;
use axum::{
    body::Bytes,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use chrono::{DateTime, Duration, Utc};
use serde_json::{json, Value};
use std::collections::HashSet;

pub const HOURS_SETTING: &str = "waiting_follow_up_hours";
pub const DEFAULT_HOURS: i64 = 24;
pub const MAX_HOURS: i64 = 30 * 24;

/// A plain item (no question card, no kind) opened from a reply's `Blocked: …` line (33f).
pub fn is_blocked_reply(w: &WaitingItem) -> bool {
    w.question_id.is_none() && w.kind.is_none() && w.question.starts_with(BLOCKED_PREFIX)
}

/// Longest question quoted in a reminder.
const REMINDER_QUOTE_CHARS: usize = 200;

/// Hours before a reminder; 0 = no reminders.
pub async fn follow_up_hours(state: &AppState) -> i64 {
    state
        .db
        .get_setting(HOURS_SETTING)
        .await
        .ok()
        .flatten()
        .and_then(|v| v.trim().parse::<i64>().ok())
        .map(|h| h.clamp(0, MAX_HOURS))
        .unwrap_or(DEFAULT_HOURS)
}

fn last_line(text: &str) -> &str {
    text.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or("")
}

/// A turn ended with `reply` (not stopped, not failed). Records what its bot now waits for:
/// the questions it asked in this turn that are still open, else (in a person's chat, not a
/// delegation) a reply that ends by asking the person something, or with a `Blocked: …` line
/// (33f), without handing on to a teammate.
pub(super) async fn turn_ended(scope: &TurnScope, kwant: &Kwant, turn_id: &str, reply: &str) {
    let state = &scope.state;
    let archived = super::channel_archive::is_archived(state, scope.channel_id.as_deref()).await;
    // A reply finished here: what stopped in this chat before has moved on (0.9.5), but not what
    // this reply itself asks the person to check
    let own_ask = state.turns.take_ask(&scope.job_id, &kwant.id).filter(|_| !archived);
    super::stopped::recovered(state, &super::stopped::Place::of_turn(scope, &kwant.id), own_ask.as_deref()).await;
    // Nobody is asked anything in an archived channel, nor to check a step the archive just missed
    if archived {
        if super::channel_archive::read_archived(state, scope.channel_id.as_deref()).await == Some(true) {
            let rows = state.db.close_waiting_in_chat(scope.channel_id.as_deref(), None, None).await.unwrap_or_default();
            closed(state, &rows, REASON_CHANNEL_ARCHIVED);
        }
        return;
    }
    let hours = follow_up_hours(state).await;
    let due_at = (hours > 0).then(|| Utc::now() + Duration::hours(hours));
    let open = state.db.list_questions(Some("open"), None, None).await.unwrap_or_default();
    let asked: Vec<_> = open.into_iter().filter(|q| q.turn_id.as_deref() == Some(turn_id)).collect();
    if !asked.is_empty() {
        for q in asked {
            let item = NewWaitingItem {
                kwant_id: q.kwant_id.clone(),
                channel_id: q.channel_id.clone(),
                direct_kwant_id: q.direct_kwant_id.clone(),
                thread_id: q.thread_id.clone(),
                question_id: Some(q.id.clone()),
                message_id: q.message_id.clone(),
                question: q.question.clone(),
                due_at,
            };
            if let Ok(Some(w)) = state.db.add_waiting(&item).await {
                opened(state, &w);
            }
        }
        state.scheduler_wake.notify_one();
        return;
    }
    // One ask per reply: the step to check says more than the reply's own last line
    if scope.delegation_depth > 0 || own_ask.is_some() {
        return;
    }
    // 33f: a reply that ends `Blocked: …` waits on the person too, as a lead's becomes a card
    // (keep_going's card replaces this plain item, so a lead's Blocked is still one item)
    let Some(question) = crate::router::sticky::person_question(reply)
        .or_else(|| super::keep_going::blocked_line(reply).map(|b| format!("{BLOCKED_PREFIX}{b}")))
    else {
        return;
    };
    let names: Vec<&str> = scope.teammates.iter().filter(|k| k.id != kwant.id).map(|k| k.name.as_str()).collect();
    if !crate::router::handoff_targets(last_line(reply), &names).is_empty() {
        return;
    }
    let item = NewWaitingItem {
        kwant_id: kwant.id.clone(),
        channel_id: scope.channel_id.clone(),
        direct_kwant_id: scope.kwant_id.clone(),
        thread_id: scope.thread_id.clone(),
        question_id: None,
        message_id: None,
        question: question.chars().take(crate::db::questions::MAX_QUESTION_CHARS).collect(),
        due_at,
    };
    if let Ok(Some((w, replaced))) = state.db.add_ask(&item).await {
        closed(state, &replaced, REASON_REPLACED);
        opened(state, &w);
        state.scheduler_wake.notify_one();
    }
}

/// The person wrote in a chat: nothing there waits on them any more but the cards that are still open,
/// whose reminder now counts from this message (an answer they typed closes its card later in the
/// send). A message a bot sent there (`from_person` false) leaves every card, and what asks the person
/// to check a step first.
pub async fn person_wrote(
    state: &AppState,
    channel_id: Option<&str>,
    direct_kwant_id: Option<&str>,
    thread_id: Option<&str>,
    from_person: bool,
) {
    let rows = if from_person {
        let hours = follow_up_hours(state).await;
        let due_at = (hours > 0).then(|| Utc::now() + Duration::hours(hours));
        state.db.close_waiting_after_persons_message(channel_id, direct_kwant_id, thread_id, due_at).await
    } else {
        state.db.close_waiting_after_bot_message(channel_id, direct_kwant_id, thread_id).await
    }
    .unwrap_or_default();
    closed_by_writing(state, &rows, from_person).await;
}

/// What follows once a message in their chat closed `rows`.
async fn closed_by_writing(state: &AppState, rows: &[WaitingItem], from_person: bool) {
    // The item keeps no time of its own: the Framework watchdog reads when they dealt with a check
    for w in rows.iter().filter(|w| from_person && w.kind.as_deref() == Some(crate::db::waiting::STOPPED)) {
        if let Err(e) = state.db.close_attention("waiting", &w.id, Some(&w.kwant_id), crate::db::away::CLOSED_PERSON_WROTE).await {
            tracing::warn!(waiting_id = %w.id, "couldn't keep when the person answered a stopped item: {e}");
        }
    }
    closed(state, rows, REASON_PERSON_WROTE);
}

/// Saves the message of a send to `/api/chat/send`. One that names the item it retries
/// (`waiting_id`) is saved together with closing that item, or not at all: [`ITEM_CLOSED`] when
/// something else closed it first. The chat's other items close in [`person_wrote`], as for any
/// message.
pub(super) async fn save_message(
    state: &AppState,
    payload: &super::routes::SendChatPayload,
    msg: &NewMessage,
    extra: &MessageExtra,
) -> Result<Message, StatusCode> {
    let id = payload.message_id.as_deref();
    // The first send failed, or a restart cut it off, after its message was saved: that message
    // gets its turn now
    if let (Some(id), Some(_)) = (id, &payload.client_message_id) {
        if let Some(saved) = state.db.get_message(id).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)? {
            return Ok(saved);
        }
    }
    let failed = |e: DbError| match e {
        // Archived after the send's own check: the insert refused it
        DbError::Conflict(_) => StatusCode::CONFLICT,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    let Some(item) = payload.waiting_id.as_deref() else {
        return state.db.insert_message_as(id, msg, extra).await.map_err(failed);
    };
    let (saved, item) = state.db.insert_message_closing(item, id, msg, extra).await.map_err(failed)?.ok_or(ITEM_CLOSED)?;
    closed_by_writing(state, &[item], true).await;
    Ok(saved)
}

/// How a send says that the item it retries was closed before its message was saved;
/// [`super::routes::send_chat`] answers it with [`already_handled`].
pub(super) const ITEM_CLOSED: StatusCode = StatusCode::GONE;

/// The app's own sentence for it (`runAsk` in App.tsx).
const ALREADY_HANDLED: &str = "This is already handled, so your message wasn’t sent again.";
const NOT_THIS_CHAT: &str = "That item isn’t in this chat, so nothing was sent.";

/// 409 `already_handled`: the item was closed, so nothing was saved or started.
pub(super) fn already_handled() -> Response {
    (StatusCode::CONFLICT, Json(json!({ "error": ALREADY_HANDLED, "code": "already_handled" }))).into_response()
}

/// Whether a send that names the item it retries may go on; `Some` is the refusal. An item of
/// another chat, or one kwant doesn't have, is the caller's mistake and not "already handled"
/// (nobody handled it), so 400. The last word on a closed one is [`save_message`]'s: this answers
/// before any routing.
pub(super) async fn check_item(state: &AppState, payload: &super::routes::SendChatPayload) -> Option<Response> {
    let id = payload.waiting_id.as_deref()?;
    let (channel, bot, thread) = (payload.channel_id.as_deref(), payload.kwant_id.as_deref(), payload.thread_id.as_deref());
    match state.db.get_waiting(id).await {
        // One with a `client_message_id` may be the same send again, which has its own answer
        Ok(Some(w)) if w.is_in_chat(channel, bot, thread) => {
            (w.status == "closed" && payload.client_message_id.is_none()).then(already_handled)
        }
        Ok(_) => {
            let body = json!({ "error": NOT_THIS_CHAT, "code": "wrong_item" });
            Some((StatusCode::BAD_REQUEST, Json(body)).into_response())
        }
        Err(e) => {
            tracing::warn!(waiting_id = id, "a retry asks first: can't read its item: {e}");
            Some(ask_first(CHECK_UNKNOWN))
        }
    }
}

/// Said instead of the question when kwant can't read whether one is open.
const CHECK_UNKNOWN: &str = "Look back in this chat for a step that may already have gone out. kwant couldn't check that itself just now.";

/// What the person's Retry gets while a question in that chat asks them to check a step first: 409
/// `check_first` with the newest such question. The app asks, and sends again without `retry`.
pub(super) async fn check_before_retry(state: &AppState, payload: &super::routes::SendChatPayload) -> Option<Response> {
    let (channel, bot, thread) = (payload.channel_id.as_deref(), payload.kwant_id.as_deref(), payload.thread_id.as_deref());
    let question = match state.db.check_question_in_chat(channel, bot, thread).await {
        Ok(question) => question?,
        Err(e) => {
            tracing::warn!("a retry asks first: can't read the open questions: {e}");
            CHECK_UNKNOWN.to_string()
        }
    };
    Some(ask_first(&question))
}

/// 409 `check_first`: the app shows the person `question` and sends again only if they say so.
pub(super) fn ask_first(question: &str) -> Response {
    let body = json!({ "error": format!("Check this first: {question}"), "code": "check_first", "question": question });
    (StatusCode::CONFLICT, Json(body)).into_response()
}

// ---- prepush-wait-closes-with-card (Dec 18 live watch) ----

/// A pre-push card of bot `kwant_id` on `branch` was settled: the person pressed Push anyway or
/// "Run the checks again" on it, or a later card of that branch came back clear. What that bot
/// still waits on the person for about it ends: its open questions, and its plain items (a
/// reply that asked, a `Blocked: …` line), that name the branch and the pre-push card
/// ([`waits_on_prepush_card`]), asked before now. Keyed on the bot and the branch, never on the
/// card: the bot often asked about an older card of the branch than the one the person settled.
/// A question closes as dismissed (its card says so; a turn still waiting on it is let go) and
/// every item says so live (`waiting_updated`, reason `answered`). Returns how many closed.
pub async fn prepush_card_settled(state: &AppState, kwant_id: &str, branch: &str) -> usize {
    let now = Utc::now();
    let mut n = 0;
    for q in state.db.open_questions_of(kwant_id, now).await.unwrap_or_default() {
        if waits_on_prepush_card(&q.question, branch) && super::questions::cancel_without_waiter(state, &q.id).await.is_some() {
            n += 1;
        }
    }
    for w in state.db.open_plain_waiting_of(kwant_id, now).await.unwrap_or_default() {
        if !waits_on_prepush_card(&w.question, branch) {
            continue;
        }
        if let Ok(Some(row)) = state.db.close_waiting_item(&w.id).await {
            closed(state, std::slice::from_ref(&row), REASON_ANSWERED);
            n += 1;
        }
    }
    if n > 0 {
        tracing::info!(kwant_id, branch, closed = n, "a settled pre-push card closed what its bot waited on the person for");
    }
    n
}

/// Whether `text` (a bot's question or `Blocked: …` line) waits on the person over the pre-push
/// card of `branch`: it says "pre-push" (or "prepush", any case) and names exactly that branch,
/// with or without backticks, alone or as `origin/<branch>` or `refs/heads/<branch>`. A longer
/// branch that starts the same (`<branch>-2`, `<branch>/x`) is another branch.
pub fn waits_on_prepush_card(text: &str, branch: &str) -> bool {
    let lower = text.to_lowercase();
    (lower.contains("pre-push") || lower.contains("prepush")) && names_branch(text, branch)
}

/// Whether `text` names exactly `branch` (see [`waits_on_prepush_card`]).
pub fn names_branch(text: &str, branch: &str) -> bool {
    let branch = branch.trim();
    if branch.is_empty() {
        return false;
    }
    let in_name = |c: char| c.is_alphanumeric() || matches!(c, '/' | '-' | '_' | '.');
    text.match_indices(branch).any(|(i, _)| {
        let head = &text[..i];
        let head = head.strip_suffix("refs/heads/").or_else(|| head.strip_suffix("origin/")).unwrap_or(head);
        let starts = head.chars().next_back().is_none_or(|c| !in_name(c));
        let mut tail = text[i + branch.len()..].chars();
        let ends = match tail.next() {
            None => true,
            // A full stop ends a sentence, as long as no more of a name follows it
            Some('.') => tail.next().is_none_or(|c| !in_name(c)),
            Some(c) => !in_name(c),
        };
        starts && ends
    })
}

// ---- 22i: every open and close is said live, with one event ----

/// Why an item left Needs you, as `waiting_updated`'s `item.reason` says it.
pub const REASON_LATER_REPLY: &str = "later_reply";
pub const REASON_PERSON_WROTE: &str = "person_wrote";
pub const REASON_ANSWERED: &str = "answered";
pub const REASON_REPLACED: &str = "replaced";
pub const REASON_RESUMED: &str = "resumed";
pub const REASON_PLACE_GONE: &str = "place_gone";
pub const REASON_DISMISSED: &str = "dismissed";
pub const REASON_CHANNEL_ARCHIVED: &str = "channel_archived";
/// steps-honour-always-merge: the Framework change the item asked about closed.
pub const REASON_CHANGE_CLOSED: &str = "change_closed";

/// A waiting item's kind as the event and `GET /api/waiting` name it.
fn kind_of(w: &WaitingItem) -> &'static str {
    match (&w.question_id, w.kind.as_deref()) {
        (Some(_), _) => "question",
        (None, Some(crate::db::waiting::STOPPED)) => "stopped",
        _ => "reply",
    }
}

/// The `item` of a `waiting_updated` event.
pub fn event_item(w: &WaitingItem, reason: Option<&str>) -> Value {
    json!({
        "id": w.id,
        "kind": kind_of(w),
        "status": if w.status == "closed" { "closed" } else { "open" },
        "reason": reason,
        "kwant_id": w.kwant_id,
        "channel_id": w.channel_id,
        "direct_kwant_id": w.direct_kwant_id,
        "thread_id": w.thread_id,
    })
}

/// A new item waits on the person: clients add it to Needs you now.
pub fn opened(state: &AppState, w: &WaitingItem) {
    let _ = state.event_sender.send(RuntimeEvent::WaitingUpdated { item: event_item(w, None) });
}

/// These items closed (`reason`): clients drop them from Needs you now, with the same event a
/// new item uses.
pub fn closed(state: &AppState, rows: &[WaitingItem], reason: &str) {
    for w in rows {
        let _ = state.event_sender.send(RuntimeEvent::WaitingUpdated { item: event_item(w, Some(reason)) });
    }
}

/// Failed or stuck items (`(kind, id)`: "delegation" or "routine_run") of `kwant_id` closed.
pub fn closed_failed(state: &AppState, kwant_id: &str, place: (Option<&str>, Option<&str>, Option<&str>), items: &[(String, String)], reason: &str) {
    let (channel_id, direct_kwant_id, thread_id) = place;
    for (kind, id) in items {
        let item = json!({
            "id": id,
            "kind": kind,
            "status": "closed",
            "reason": reason,
            "kwant_id": kwant_id,
            "channel_id": channel_id,
            "direct_kwant_id": direct_kwant_id,
            "thread_id": thread_id,
        });
        let _ = state.event_sender.send(RuntimeEvent::WaitingUpdated { item });
    }
}

/// The reminder's text: one short line quoting what the bot asked.
pub fn reminder_text(question: &str) -> String {
    let q: String = question.chars().take(REMINDER_QUOTE_CHARS).collect();
    let more = if q.chars().count() < question.chars().count() { "…" } else { "" };
    format!("Still waiting on you: “{q}{more}”. Answer here when you can.")
}

/// The body of a waiting-on-you reminder's push (pushes-say-what): its question card's choices
/// and then its text (question-push-choices-first C2: the title has no question in it, so the body
/// keeps it, but the choices lead), else the question the reply asked, else "Open the chat to answer.".
fn reminder_push_body(w: &WaitingItem, card: Option<&crate::db::questions::Question>) -> String {
    match card {
        Some(q) => super::questions::choices_first_body(&q.question, &q.choice_list()),
        None if w.kind.is_none() && !w.question.trim().is_empty() => super::questions::push_body(&w.question, &[]),
        None => super::questions::OPEN_TO_ANSWER.into(),
    }
}

/// Sends the reminders due by `now`, each once. With reminders switched off nothing is sent and
/// what was scheduled is unscheduled. Returns how many went out.
pub async fn run_due(state: &AppState, now: DateTime<Utc>) -> usize {
    if follow_up_hours(state).await == 0 {
        let _ = state.db.clear_waiting_due().await;
        return 0;
    }
    let due = state.db.take_due_waiting(now).await.unwrap_or_default();
    let mut sent = 0;
    for w in due {
        if remind(state, &w).await {
            sent += 1;
        }
    }
    sent
}

async fn remind(state: &AppState, w: &WaitingItem) -> bool {
    // Nobody is reminded about an archived channel: the item goes instead
    // (A failed read closes nothing and sends nothing: the next round reads again)
    match super::channel_archive::read_archived(state, w.channel_id.as_deref()).await {
        Some(false) => {}
        Some(true) => {
            if let Some(c) = &w.channel_id {
                closed(state, &state.db.close_channel_waits(c).await.unwrap_or_default(), REASON_CHANNEL_ARCHIVED);
            }
            return false;
        }
        None => return false,
    }
    // A question closed without its entry following (an older kwnt): nothing to remind of
    let mut card = None;
    if let Some(qid) = &w.question_id {
        card = state.db.get_question(qid).await.ok().flatten().filter(|q| q.status == "open");
        if card.is_none() {
            let rows = state.db.close_waiting_for_question(qid).await.unwrap_or_default();
            closed(state, &rows, REASON_ANSWERED);
            return false;
        }
    }
    // A question card of its bot waits in this chat too, and its reminder is still to come or went
    // out after this was asked: the card is the one that is reminded of
    // (A failed read sends this one: twice is better than never)
    if card.is_none() && w.kind.is_none() && !is_blocked_reply(w) && state.db.card_waits_beside(w).await.unwrap_or(false) {
        if let Ok(Some(row)) = state.db.close_waiting_item(&w.id).await {
            closed(state, std::slice::from_ref(&row), REASON_REPLACED);
        }
        return false;
    }
    let Ok(Some(kwant)) = state.db.get_kwant(&w.kwant_id).await else {
        return false;
    };
    let msg = NewMessage {
        channel_id: w.channel_id.clone(),
        direct_kwant_id: w.direct_kwant_id.clone(),
        sender_role: "kwant".into(),
        sender_id: kwant.name.clone(),
        text: reminder_text(&w.question),
        reasoning_content: None,
        tool_calls: None,
        tokens_used: 0,
    };
    let meta = json!({"kind": "waiting_reminder", "waiting_id": w.id, "question_id": w.question_id, "question": w.question});
    let extra = MessageExtra { thread_id: w.thread_id.clone(), meta: Some(meta) };
    let Ok(saved) = state.db.insert_message_with(&msg, &extra).await else {
        return false;
    };
    if let Some(t) = &w.thread_id {
        let _ = state.db.touch_thread(t).await;
    }
    let _ = state.event_sender.send(RuntimeEvent::MessageAdded { message: serde_json::to_value(&saved).unwrap_or(Value::Null) });
    notify(
        state,
        Notification {
            kind: "question_asked",
            kwant_id: kwant.id.clone(),
            kwant_name: kwant.name.clone(),
            channel_id: w.channel_id.clone(),
            title: format!("{} is still waiting on you", kwant.name),
            body: reminder_push_body(w, card.as_ref()),
            thread_id: w.thread_id.clone(),
            card_id: None,
        },
    )
    .await;
    tracing::info!(waiting_id = %w.id, kwant_id = %kwant.id, "sent a waiting-on-you reminder");
    true
}

/// `GET /api/waiting?space=`: everything the space's bots wait on the person for, oldest first:
/// open question cards, replies that asked something, and open browser steps. `follow_up_at` is
/// when the one reminder goes out (`null` once sent or with reminders off).
pub async fn list(State(state): State<AppState>, super::spaces::Scope(space): super::spaces::Scope) -> Response {
    let (Ok(waiting), Ok(questions), Ok(steps), Ok(kwants)) = (
        state.db.list_waiting(Some(&space)).await,
        state.db.list_questions(Some("open"), None, Some(&space)).await,
        state.db.list_human_steps(Some("open"), None, Some(&space)).await,
        state.db.list_kwants(&space).await,
    ) else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let name = |id: &str| kwants.iter().find(|k| k.id == id).map(|k| k.name.clone());
    let mut items = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for w in &waiting {
        if let Some(q) = &w.question_id {
            // Its question was closed without the entry following: not waiting any more
            if !questions.iter().any(|x| &x.id == q) {
                continue;
            }
            seen.insert(q.clone());
        }
        let kind = match (&w.question_id, w.kind.as_deref()) {
            (Some(_), _) => "question",
            (None, Some(crate::db::waiting::STOPPED)) => "stopped",
            _ => "reply",
        };
        items.push((w.created_at, json!({
            "kind": kind,
            "id": w.id,
            "retry": w.retry.as_deref().and_then(|r| serde_json::from_str::<Value>(r).ok()),
            "kwant_id": w.kwant_id,
            "kwant_name": name(&w.kwant_id),
            "channel_id": w.channel_id,
            "direct_kwant_id": w.direct_kwant_id,
            "thread_id": w.thread_id,
            "question_id": w.question_id,
            "message_id": w.message_id,
            "text": w.question,
            "asked_at": w.created_at,
            "follow_up_at": if w.status == "open" { w.due_at } else { None },
            "reminded_at": w.reminded_at,
        })));
    }
    // Questions whose turn is still running (or asked before this list existed)
    for q in questions.iter().filter(|q| !seen.contains(&q.id)) {
        items.push((q.created_at, json!({
            "kind": "question",
            "kwant_id": q.kwant_id,
            "kwant_name": name(&q.kwant_id),
            "channel_id": q.channel_id,
            "direct_kwant_id": q.direct_kwant_id,
            "thread_id": q.thread_id,
            "question_id": q.id,
            "message_id": q.message_id,
            "text": q.question,
            "asked_at": q.created_at,
            "follow_up_at": null,
            "reminded_at": null,
        })));
    }
    for s in &steps {
        items.push((s.created_at, json!({
            "kind": "human_step",
            "kwant_id": s.kwant_id,
            "kwant_name": name(&s.kwant_id),
            "channel_id": s.channel_id,
            "direct_kwant_id": s.direct_kwant_id,
            "thread_id": s.thread_id,
            "human_step_id": s.id,
            "text": s.reason,
            "asked_at": s.created_at,
            "follow_up_at": null,
            "reminded_at": null,
        })));
    }
    // Fix-it items past their PR's daily turn cap (dev::fix_it)
    items.extend(super::dev::fix_it::needs_you(&state, space.as_str(), &kwants).await);
    items.extend(super::telegram::customers::needs_you(&state, space.as_str(), &kwants).await);
    // pa13a: front desk guests the bot handed to the person
    items.extend(super::desk_turns::needs_you(&state, &kwants).await);
    // Connections only the person can fix (0.9.5): a sign-in that expired, an app to connect again
    items.extend(super::tool_failures::needs_you(&state, &kwants).await);
    items.sort_by_key(|(at, _)| *at);
    let mut items: Vec<Value> = items.into_iter().map(|(_, v)| v).collect();
    // Today's spending stop holds routines, goals, missions and AutoFix: one item, first, while it
    // does (its `id` names the day, so it is one item per day)
    // Bots paused at their monthly budget (G2): one item each, after the daily stop's
    let paused = super::bot_budget::needs_you_items(&state, &kwants).await;
    items.splice(0..0, paused);
    if let Some(stop) = super::spend_stop::needs_you_item(&state).await {
        items.insert(0, stop);
    }
    Json(json!({ "items": items, "follow_up_hours": follow_up_hours(&state).await })).into_response()
}

/// `POST /api/waiting/:id/dismiss`, optional body `{"kind": "<item kind from /api/away>"}`, the
/// person only (22i): clears one stopped, failed or stuck item from Needs attention without
/// resuming it. Records why (`attention_closed`, reason `dismissed`) and says so live with the
/// `waiting_updated` event a new item uses.
///
/// 200 `{id, kind, status: "closed", already_closed}`; 400 `bad_kind` / `bad_body`; 403
/// `person_only` for a bot's token; 404 `not_found`; 409 `use_question_answer`,
/// `use_approval_decide`, `use_step_decline` or `use_watch_decide` for an item that has its own
/// answer, which tells the bot.
pub async fn dismiss(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<String>, body: Bytes) -> Response {
    if let Err(r) = super::mcp_suggest::refuse_agent_tokens(&state, &headers, "only the person can dismiss what needs their attention").await {
        return r;
    }
    #[derive(serde::Deserialize, Default)]
    struct Body {
        kind: Option<String>,
    }
    let parsed: Body = if body.iter().all(u8::is_ascii_whitespace) {
        Body::default()
    } else {
        match serde_json::from_slice(&body) {
            Ok(b) => b,
            Err(_) => return dismiss_error(StatusCode::BAD_REQUEST, "bad_body", "The body must be JSON like {\"kind\": \"stopped\"}, or empty."),
        }
    };
    let kind = parsed.kind.as_deref().map(str::trim).filter(|k| !k.is_empty());
    use crate::db::away::Dismissed;
    match state.db.dismiss_attention(&id, kind).await {
        Ok(Dismissed::Closed { kind, kwant_id, waiting }) => {
            tracing::info!(target: "audit", item_id = %id, kind = %kind, kwant_id = kwant_id.as_deref().unwrap_or(""), "the person dismissed a Needs-attention item");
            match &waiting {
                Some(w) => closed(&state, std::slice::from_ref(w.as_ref()), REASON_DISMISSED),
                None => closed_failed(&state, kwant_id.as_deref().unwrap_or(""), (None, None, None), &[(kind.clone(), id.clone())], REASON_DISMISSED),
            }
            Json(json!({"id": id, "kind": kind, "status": "closed", "already_closed": false})).into_response()
        }
        Ok(Dismissed::AlreadyClosed { kind }) => Json(json!({"id": id, "kind": kind, "status": "closed", "already_closed": true})).into_response(),
        Ok(Dismissed::NotFound) => dismiss_error(StatusCode::NOT_FOUND, "not_found", "Nothing in Needs attention has that id."),
        Ok(Dismissed::Refused(code)) => dismiss_error(StatusCode::CONFLICT, code, refused_text(code)),
        Ok(Dismissed::BadKind) => dismiss_error(StatusCode::BAD_REQUEST, "bad_kind", "kind must be stopped, reply, delegation or routine_run."),
        Err(e) => {
            tracing::warn!(error = %e, "dismiss failed");
            dismiss_error(StatusCode::INTERNAL_SERVER_ERROR, "internal", "Couldn't dismiss that just now.")
        }
    }
}

pub(super) fn refused_text(code: &str) -> &'static str {
    match code {
        "use_question_answer" => "Answer or cancel the question instead, so the bot knows.",
        "use_approval_decide" => "Allow or deny the approval instead, so the bot knows.",
        "use_step_decline" => "Do or skip the browser step instead, so the bot knows.",
        _ => "Decide it in its own card instead, so the bot knows.",
    }
}

fn dismiss_error(status: StatusCode, code: &str, msg: &str) -> Response {
    (status, Json(json!({"error": msg, "code": code}))).into_response()
}

#[cfg(test)]
mod tests {
    // prepush-wait-closes-with-card: which texts a settled card of a branch closes
    #[test]
    fn a_wait_on_the_pre_push_card_names_its_exact_branch() {
        use super::waits_on_prepush_card as w;
        let live = "Blocked: pushing `feat/song-board-land` is waiting on you on the pre-push card in kwant (the push shares no history with main). Accept or dismiss it there and say continue, and I'll open the PR.";
        assert!(w(live, "feat/song-board-land"));
        assert!(w("Blocked: the Pre-push card holds feat/song-board-land.", "feat/song-board-land"));
        assert!(w("Waiting on the prepush card for origin/feat/song-board-land", "feat/song-board-land"));
        assert!(w("pre-push card on refs/heads/feat/song-board-land: push anyway?", "feat/song-board-land"));
        assert!(w("Can you settle the pre-push card? (feat/song-board-land)", "feat/song-board-land"));
        // Another branch, or the same name inside a longer one
        assert!(!w(live, "feat/song-board"));
        assert!(!w(live, "song-board-land"));
        assert!(!w("Blocked: pushing `feat/song-board-land-2` waits on the pre-push card", "feat/song-board-land"));
        assert!(!w("Blocked: pushing feat/song-board-land.v2 waits on the pre-push card", "feat/song-board-land"));
        assert!(!w("Blocked: pushing x/feat/song-board-land waits on the pre-push card", "feat/song-board-land"));
        // No pre-push card in it: another wait
        assert!(!w("Blocked: `feat/song-board-land` needs your GitHub token.", "feat/song-board-land"));
        assert!(!w(live, ""));
    }

    use super::*;

    #[test]
    fn reminders_are_short() {
        assert_eq!(reminder_text("Which city?"), "Still waiting on you: “Which city?”. Answer here when you can.");
        let long = reminder_text(&"x".repeat(500));
        assert!(long.contains("…") && long.chars().count() < 260);
    }

    /// pushes-say-what: the reminder's push says what the bot is waiting on.
    #[test]
    fn a_reminder_push_says_the_question() {
        let item = |question: &str, kind: Option<&str>| WaitingItem {
            id: "w".into(),
            kwant_id: "k".into(),
            channel_id: None,
            direct_kwant_id: Some("k".into()),
            thread_id: None,
            question_id: None,
            message_id: None,
            question: question.into(),
            due_at: None,
            status: "open".into(),
            created_at: Utc::now(),
            reminded_at: None,
            kind: kind.map(Into::into),
            retry: None,
            check_question: false,
            check_step: None,
        };
        let card = crate::db::questions::Question {
            id: "q".into(),
            kwant_id: "k".into(),
            channel_id: None,
            direct_kwant_id: Some("k".into()),
            thread_id: None,
            turn_id: None,
            question: "Hotel budget?".into(),
            choices: r#"["€20","€30","No limit"]"#.into(),
            status: "open".into(),
            answer: None,
            message_id: None,
            created_at: Utc::now(),
            answered_at: None,
            why_you: None,
            checked: None,
            answered_via: None,
            closed_reason: None,
        };
        assert_eq!(reminder_push_body(&item("Hotel budget?", None), Some(&card)), "€20 / €30 / No limit · Hotel budget?");
        assert_eq!(reminder_push_body(&item("Which city first?", None), None), "Which city first?");
        assert_eq!(reminder_push_body(&item("", None), None), "Open the chat to answer.");
        assert_eq!(reminder_push_body(&item("The build stopped.", Some("stopped")), None), "Open the chat to answer.");
    }
}
