//! The chain token budget: one person message can start a chain of hand-offs, and every turn in it
//! adds its fresh tokens (see [`crate::drivers::TurnUsage::fresh`]) to the dispatch's job (see
//! [`super::turns`]). Once a chain is over the budget, no more teammates are handed the turn: the
//! person gets one notice in the chat, and the chain carries on only when they press Continue on it
//! or type "continue".

use super::routes::TurnScope;
use super::AppState;
use crate::db::models::{Kwant, Message, MessageExtra, NewMessage};
use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use chrono::{DateTime, Utc};
use serde_json::json;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

/// Setting key: fresh tokens one chain may use before hand-offs pause; 0 turns the guard off.
pub const SETTING: &str = "chain_token_budget";
/// Off unless the person sets a budget, like task and mission limits (docs/mission-control.md §15).
/// The hand-off guards still stop a chain that loops.
pub const DEFAULT: u64 = 0;
/// The budget every install had before it became opt-in; a stored value equal to it is cleared
/// once ([`crate::db::Database::migrate_chain_budget_default`]).
pub const OLD_DEFAULT: u64 = 200_000;
pub const MAX: u64 = 100_000_000;
/// Message meta kind of the notice.
pub const KIND: &str = "budget_paused";
/// Message meta kind of the notice a lead's @mentions leave past the hard ceiling on hand-offs
/// for one message ([`super::routes::MAX_DELEGATIONS_PER_REQUEST`]).
/// Carried on like a paused chain: Continue on it, or "continue" typed after it.
pub const CAPPED_KIND: &str = "handoff_capped";

/// The budget in fresh tokens; 0 when the guard is off.
pub async fn limit(state: &AppState) -> u64 {
    state.db.get_setting(SETTING).await.ok().flatten().and_then(|v| v.parse::<u64>().ok()).unwrap_or(DEFAULT).min(MAX)
}

/// Whether the person's message asks a paused chain to carry on.
pub fn is_continue(text: &str) -> bool {
    let t = text.trim().trim_end_matches(['.', '!']).trim().to_lowercase();
    matches!(t.as_str(), "continue" | "continue please" | "please continue" | "go on" | "keep going" | "carry on" | "go ahead")
}

/// Short token counts for the notice: 950, 12k, 1.2M.
fn short(n: u64) -> String {
    match n {
        0..=999 => n.to_string(),
        1_000..=999_999 => format!("{}k", n / 1_000),
        _ => format!("{:.1}M", n as f64 / 1_000_000.0),
    }
}

/// Before handing the turn on: when this chain is over the budget and `replies` would hand it to
/// someone who hasn't spoken, saves one notice instead and returns true, so the caller stops.
/// The notice keeps what is needed to carry on: who spoke, and the replies whose @mentions
/// were waiting.
pub(super) async fn pause_if_over(scope: &TurnScope, spoken: &[String], replies: &[(String, String)], user_prompt: &str) -> bool {
    let budget = limit(&scope.state).await;
    let used = scope.state.turns.job_tokens(&scope.job_id);
    if budget == 0 || used <= budget || scope.teammates.is_empty() {
        return false;
    }
    let names: Vec<&str> = scope.teammates.iter().map(|k| k.name.as_str()).collect();
    let mut waiting: Vec<String> = Vec::new();
    for (from, text) in replies {
        for i in crate::router::handoff_mentions(text, &names).targets {
            let k = &scope.teammates[i];
            if &k.name != from && !spoken.contains(&k.id) && !waiting.contains(&k.name) {
                waiting.push(k.name.clone());
            }
        }
    }
    if waiting.is_empty() {
        return false;
    }
    tracing::info!(job = %scope.job_id, used, budget, waiting = ?waiting, "chain over its token budget: hand-offs paused");
    let text = format!(
        "Paused before handing on to {}: this request has used {} fresh tokens, over the {} budget. \
         Say \"continue\" to let them take their turn, or change the budget in Settings › All spaces › Usage.",
        waiting.join(", "),
        short(used),
        short(budget),
    );
    let meta = json!({
        "kind": KIND,
        "used": used,
        "budget": budget,
        "waiting": waiting,
        "spoken": spoken,
        "replies": replies.iter().map(|(from, text)| json!({"from": from, "text": text})).collect::<Vec<_>>(),
        "user_prompt": user_prompt,
        "resumed": false,
    });
    let msg = scope.message("system", "kwant", text);
    let saved = scope.save(&msg, Some(meta)).await;
    // …and in Needs you, with the same Continue (0.9.5). The chain is the last bot's that spoke
    let by = replies.last().and_then(|(from, _)| scope.teammates.iter().find(|k| &k.name == from)).or(scope.teammates.first());
    if let (Some(by), Some(m)) = (by, &saved) {
        let line = format!("Paused before handing on to {}: over this request's token budget. Continue in the chat carries on.", waiting.join(", "));
        super::stopped::ask(&scope.state, &super::stopped::Place::of_turn(scope, &by.id), Some(&m.id), &line, super::stopped::Resume::Continue).await;
    }
    true
}

/// The teammates a capped-hand-offs notice held back, as saved in its meta.
pub(super) struct HeldBack {
    pub(super) waiting: Vec<String>,
    /// `None` on a notice an older version saved.
    waits_for: Option<HashMap<String, String>>,
    /// The notice, and the number of this try to carry it on.
    notice_id: String,
    this_try: i64,
    /// When the notice was saved, if an earlier try didn't get to the end (a restart, or the
    /// database couldn't be read or written): that one may have sent some.
    cut_short_since: Option<DateTime<Utc>>,
    /// See [`Self::keep_open`].
    kept_open: AtomicBool,
}

impl HeldBack {
    fn read(meta: &serde_json::Value) -> Self {
        let text = |v: &serde_json::Value| v.as_str().map(str::to_string);
        Self {
            waiting: meta["waiting_ids"].as_array().into_iter().flatten().filter_map(text).collect(),
            waits_for: meta["waits_for"].as_object().map(|m| m.iter().filter_map(|(k, v)| Some((k.clone(), text(v)?))).collect()),
            notice_id: String::new(),
            this_try: 1,
            cut_short_since: None,
            kept_open: AtomicBool::new(false),
        }
    }

    /// Whether an earlier Continue on this notice, which didn't get to the end, may have sent `d`.
    pub(super) fn sent_before(&self, d: &crate::db::threads::Delegation) -> bool {
        self.cut_short_since.is_some_and(|t| d.created_at >= t)
    }

    /// Everything it held back is saved: a restart finds it there from here on, so the notice is
    /// done. If that can't be saved, Continue stays, and pressed again it sends none of it twice.
    pub(super) async fn handed_on(&self, state: &AppState) {
        match state.db.claim_pause(&self.notice_id, Some(self.this_try), &json!({"resumed": true})).await {
            Ok(true) => answered(state, &self.notice_id).await,
            Ok(false) => {}
            Err(why) => tracing::warn!(notice = %self.notice_id, "a carried-on notice can't be marked as done: {why}"),
        }
    }

    /// Somebody wasn't sent their work because the database couldn't be read or written: the notice
    /// and its Needs-you item stay, and Continue pressed again sends what is missing.
    pub(super) fn keep_open(&self) {
        tracing::warn!(notice = %self.notice_id, "a database error kept work from being handed on: Continue can be pressed again");
        self.kept_open.store(true, Ordering::Relaxed);
    }

    /// The hand-off whose result teammate `id` is to wait for, when it was sent before the pause.
    pub(super) fn waits_for(&self, id: &str) -> Option<&str> {
        self.waits_for.as_ref()?.get(id).map(String::as_str)
    }

    /// Whether the notice tells that `awaited`, whom teammate `id` is to wait for, was refused before
    /// the pause: it neither has a hand-off to wait for nor gets one now.
    pub(super) fn wasnt_sent(&self, awaited: &str, id: &str) -> bool {
        self.waits_for.as_ref().is_some_and(|w| !w.contains_key(id)) && !self.waiting.iter().any(|w| w == awaited)
    }
}

/// A lead's @mentions went past the hard ceiling on hand-offs for one message: saves one notice
/// naming the teammates `capped` (`sent` hand-offs so far for this request), which the person
/// carries on with one press. `waits_for`: see [`HeldBack::waits_for`].
pub(super) async fn pause_capped(
    scope: &TurnScope,
    lead: &Kwant,
    capped: &[&Kwant],
    waits_for: &HashMap<String, String>,
    sent: usize,
    text: &str,
    user_prompt: &str,
) {
    let names: Vec<String> = capped.iter().map(|k| k.name.clone()).collect();
    tracing::info!(lead = %lead.id, sent, waiting = ?names, "hand-off ceiling reached: waiting for Continue");
    let line = format!(
        "Paused after {} hand-offs for one message: {} not sent yet. Press Continue or say \"continue\" to carry on.",
        super::routes::MAX_DELEGATIONS_PER_REQUEST,
        names.join(", "),
    );
    let meta = json!({
        "kind": CAPPED_KIND,
        "lead": lead.id,
        "waiting": names,
        "waiting_ids": capped.iter().map(|k| k.id.clone()).collect::<Vec<_>>(),
        "waits_for": waits_for,
        "sent": sent,
        "text": text,
        "user_prompt": user_prompt,
        "resumed": false,
    });
    if let Some(saved) = scope.save(&scope.message("system", "kwnt", line), Some(meta)).await {
        let _ = scope.state.event_sender.send(crate::drivers::events::RuntimeEvent::MessageAdded { message: serde_json::to_value(&saved).unwrap_or_default() });
        // …and in Needs you, with the same Continue (0.9.5)
        let ask = format!("{} paused after {} hand-offs: {} not sent yet. Continue in the chat carries on.", lead.name, super::routes::MAX_DELEGATIONS_PER_REQUEST, names.join(", "));
        super::stopped::ask(&scope.state, &super::stopped::Place::of_turn(scope, &lead.id), Some(&saved.id), &ask, super::stopped::Resume::Continue).await;
    }
}

/// The newest notice in a channel that can be carried on (a paused chain or capped hand-offs) and
/// hasn't been, if it's the newest message from a bot or kwant (a later reply means the chat
/// moved on).
async fn open_pause(state: &AppState, channel_id: &str) -> Option<Message> {
    let recent = state.db.list_messages(channel_id, 10).await.ok()?;
    let last = recent.into_iter().rev().find(|m| m.sender_role != "user")?;
    let meta: serde_json::Value = serde_json::from_str(last.meta.as_deref()?).ok()?;
    ((meta["kind"] == KIND || meta["kind"] == CAPPED_KIND) && meta["resumed"] != true).then_some(last)
}

const ALREADY_CONTINUED: (StatusCode, &str) = (StatusCode::CONFLICT, "this chain was already continued");

/// The answer to the button when the database kept somebody from getting their work: the app gives
/// the button back and says this.
const TRY_AGAIN: (StatusCode, &str) =
    (StatusCode::INTERNAL_SERVER_ERROR, "not everyone has their work yet: database error. Press Continue again.");

/// The notice's Needs-you item is answered.
async fn answered(state: &AppState, notice_id: &str) {
    let rows = state.db.close_waiting_for_message(notice_id).await.unwrap_or_default();
    super::waiting::closed(state, &rows, super::waiting::REASON_RESUMED);
}

/// Of two presses at the same moment one gets the notice, and the other changes nothing. When that
/// can't be saved nothing starts, and the person can press again.
async fn claim(state: &AppState, notice_id: &str, tries: Option<i64>, patch: serde_json::Value) -> Result<(), (StatusCode, &'static str)> {
    super::delegation::pause_point(notice_id).await;
    match state.db.claim_pause(notice_id, tries, &patch).await {
        Ok(true) => Ok(()),
        Ok(false) => Err(ALREADY_CONTINUED),
        Err(why) => {
            tracing::warn!(notice = %notice_id, "Continue can't be saved, so nothing is carried on: {why}");
            Err((StatusCode::INTERNAL_SERVER_ERROR, "could not save that you pressed Continue"))
        }
    }
}

/// Carries a paused chain on from its notice, once: hands the turn to the bots that were waiting, as
/// a new dispatch with its own budget. `Err` says why it can't.
///
/// Capped hand-offs count their `tries` first and are `resumed` once every hand-off is saved. So
/// after a restart in between, or when the database couldn't be read or written, Continue is still
/// there and sends what is missing. A paused chain saves no hand-offs to compare with, so it is
/// `resumed` at once.
///
/// `button`: pressed rather than typed. That saves the person's "continue" in the chat, and for
/// capped hand-offs it answers once they are saved, so it can say that some aren't.
async fn resume(state: &AppState, notice_id: &str, button: bool) -> Result<(), (StatusCode, &'static str)> {
    let notice = state.db.get_message(notice_id).await.ok().flatten().ok_or((StatusCode::NOT_FOUND, "no such message"))?;
    let meta: serde_json::Value =
        notice.meta.as_deref().and_then(|m| serde_json::from_str(m).ok()).ok_or((StatusCode::BAD_REQUEST, "not a paused chain"))?;
    if meta["kind"] != KIND && meta["kind"] != CAPPED_KIND {
        return Err((StatusCode::BAD_REQUEST, "not a paused chain"));
    }
    // A try that is still at it, or one a restart cut short?
    if meta["resumed"] == true || (meta["tries"].is_i64() && state.turns.has_job(notice_id)) {
        return Err(ALREADY_CONTINUED);
    }
    let channel_id = notice.channel_id.clone().ok_or((StatusCode::BAD_REQUEST, "not a channel message"))?;
    let done = if meta["kind"] == CAPPED_KIND {
        resume_capped(state, &notice, &meta, channel_id, button).await
    } else {
        let done = resume_paused(state, notice_id, &meta, channel_id.clone()).await;
        if button && done.is_ok() {
            say_continue(state, channel_id).await;
        }
        done
    };
    // Nothing is left to press when its bots are gone
    if matches!(done, Err((StatusCode::GONE | StatusCode::NOT_FOUND, _))) {
        answered(state, notice_id).await;
    }
    done
}

/// The person's "continue" in the chat, for a press on the button.
async fn say_continue(state: &AppState, channel_id: String) {
    let msg = NewMessage {
        channel_id: Some(channel_id),
        direct_kwant_id: None,
        sender_role: "user".into(),
        sender_id: "user".into(),
        text: "continue".into(),
        reasoning_content: None,
        tool_calls: None,
        tokens_used: 0,
    };
    let _ = state.db.insert_message_with(&msg, &MessageExtra::default()).await;
}

/// Carries a chain paused at its token budget on.
async fn resume_paused(state: &AppState, notice_id: &str, meta: &serde_json::Value, channel_id: String) -> Result<(), (StatusCode, &'static str)> {
    let channel = state.db.get_channel(&channel_id).await.ok().flatten().ok_or((StatusCode::NOT_FOUND, "the channel is gone"))?;
    let space = crate::db::spaces::SpaceId::new(&channel.space_id);
    let all: Vec<Kwant> = state.db.list_kwants(&space).await.map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "could not load the bots"))?;
    let replies: Vec<(Kwant, String)> = meta["replies"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let from = all.iter().find(|k| r["from"].as_str().is_some_and(|f| k.name == f))?;
            Some((from.clone(), r["text"].as_str()?.to_string()))
        })
        .collect();
    let Some((first, _)) = replies.first().cloned() else {
        return Err((StatusCode::GONE, "the bots of this chain are gone"));
    };
    let spoken: Vec<String> = meta["spoken"].as_array().into_iter().flatten().filter_map(|s| s.as_str().map(str::to_string)).collect();
    let user_prompt = meta["user_prompt"].as_str().unwrap_or_default().to_string();

    let job = state.turns.start_job([channel_id.clone(), notice_id.to_string()]);
    let scope = super::routes::scope_for(state, &first, Some(channel_id), None, &job, 0)
        .await
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "could not set up the chat"))?;
    claim(state, notice_id, None, json!({"resumed": true})).await?;
    answered(state, notice_id).await;
    tokio::spawn(async move {
        let _job = job;
        super::routes::run_handoffs_boxed(&scope, &spoken, &replies, &user_prompt).await;
    });
    Ok(())
}

/// Carries capped hand-offs on: the lead hands the waiting teammates their work, with a fresh
/// allowance of hand-offs. The button (see [`resume`]) changes nothing when the lead's earlier
/// hand-offs can't be read; a typed "continue" is answered at once, and the chat says who wasn't sent
/// their work.
async fn resume_capped(
    state: &AppState,
    notice: &Message,
    meta: &serde_json::Value,
    channel_id: String,
    button: bool,
) -> Result<(), (StatusCode, &'static str)> {
    let lead_id = meta["lead"].as_str().unwrap_or_default().to_string();
    let unread = |why: crate::db::DbError| {
        tracing::warn!(notice = %notice.id, "Continue can't read what it needs, so nothing is carried on: {why}");
        TRY_AGAIN
    };
    let lead = state.db.get_kwant(&lead_id).await.map_err(unread)?.ok_or((StatusCode::GONE, "the lead of this chat is gone"))?;
    if button {
        // The same list `delegate_mentions` reads: this chat's, so a row in another chat that can't be
        // read doesn't stop this one
        state.db.list_delegations_from_channel(&lead.id, &channel_id, 4 * super::routes::MAX_DELEGATIONS_PER_REQUEST as i64).await.map_err(unread)?;
    }
    let tries = meta["tries"].as_i64();
    let held_back = HeldBack {
        notice_id: notice.id.clone(),
        this_try: tries.unwrap_or(0) + 1,
        cut_short_since: tries.map(|_| notice.created_at.unwrap_or_default()),
        ..HeldBack::read(meta)
    };
    let text = meta["text"].as_str().unwrap_or_default().to_string();
    let user_prompt = meta["user_prompt"].as_str().unwrap_or_default().to_string();

    let job = state.turns.start_job([channel_id.clone(), notice.id.clone()]);
    let scope = super::routes::scope_for(state, &lead, Some(channel_id.clone()), None, &job, 0)
        .await
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "could not set up the chat"))?;
    claim(state, &notice.id, tries, json!({"tries": held_back.this_try})).await?;
    if button {
        // Before the hand-offs: it stands above them in the chat, and they count from it
        say_continue(state, channel_id).await;
    }
    // A task of its own, so a browser that goes away doesn't cut it short
    let round = tokio::spawn(async move {
        let _job = job;
        super::routes::delegate_mentions(&scope, &lead, &text, &user_prompt, &[], Some(&held_back), None).await;
        held_back.kept_open.load(Ordering::Relaxed)
    });
    // The hand-offs are saved by then; the teammates' turns run on their own
    if button && round.await.unwrap_or(true) {
        return Err(TRY_AGAIN);
    }
    Ok(())
}

/// For `send_chat`: the person's "continue" right after a paused chain carries it on. Returns the
/// notice's id when it did, or when a press at the same moment does. Bots' tokens never get here
/// (`from_person` false).
pub async fn resume_if_continue(state: &AppState, channel_id: &str, prompt: &str, from_person: bool) -> Option<String> {
    if !from_person || !is_continue(prompt) {
        return None;
    }
    let notice = open_pause(state, channel_id).await?;
    match resume(state, &notice.id, false).await {
        Ok(()) | Err(ALREADY_CONTINUED) => Some(notice.id),
        Err(_) => None,
    }
}

/// `POST /api/chains/:message_id/continue` (person only): the Continue button on the notice.
pub async fn continue_chain(State(state): State<AppState>, Path(message_id): Path<String>) -> Response {
    match resume(&state, &message_id, true).await {
        Ok(()) => Json(json!({"status": "continued"})).into_response(),
        Err((status, why)) => (status, Json(json!({"error": why}))).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn continue_words() {
        for t in ["continue", "Continue.", " go on ", "Keep going!", "please continue", "go ahead"] {
            assert!(is_continue(t), "{t}");
        }
        for t in ["continue with the plan but shorter", "don't continue", "stop", ""] {
            assert!(!is_continue(t), "{t}");
        }
    }

    #[test]
    fn a_notice_tells_who_waits_for_what() {
        let read = |v: serde_json::Value| HeldBack::read(&v);
        let new = read(json!({"waiting_ids": ["cy", "di", "ed"], "waits_for": {"cy": "task-of-ben", "di": 7}}));
        assert_eq!(new.waiting, ["cy", "di", "ed"]);
        assert_eq!((new.waits_for("cy"), new.waits_for("di")), (Some("task-of-ben"), None));
        assert!(!new.wasnt_sent("ben", "cy"), "Ben was sent it");
        assert!(new.wasnt_sent("ben", "di"), "Ben was refused");
        assert!(!new.wasnt_sent("cy", "di"), "Cy gets it now");
        // An older version's notice doesn't say
        let old = read(json!({"waiting_ids": ["cy"]}));
        assert_eq!((old.waiting.as_slice(), old.waits_for("cy")), (["cy".to_string()].as_slice(), None));
        assert!(!old.wasnt_sent("ben", "cy"));
        assert!(read(json!({})).waiting.is_empty());
    }

    #[test]
    fn short_counts() {
        assert_eq!((short(950), short(12_400), short(1_250_000)), ("950".into(), "12k".into(), "1.2M".into()));
    }
}
