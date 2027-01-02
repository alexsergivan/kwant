//! message-answered-after-sign-in: the person's message met a signed-out account, so no turn could
//! run. It is kept, and its bot answers it by itself once an account works again: once, within
//! [`KEEP_HOURS`], and never when the person moved on (they wrote in that chat again) or the bot
//! already picked it up by working ahead.
//!
//! Only the person's own message or answer is kept, and only before its turn did anything. The card
//! in the chat says so only while it is true: it names its row (`parked_id`) and what became of it
//! (`parked`: "waiting", then "ran"; no `parked` when nothing answers it by itself). While something
//! else holds it too, `parked_for` says what: the space moved, its spending stop, the bot's budget.
//!
//! A message nothing answered within [`KEEP_HOURS`] asks the person to send it again, in Needs you.

use super::routes::{is_persons, run_handoffs_boxed, scope_for, try_kwant_turn, TurnOpts, TurnScope};
use super::stopped::{self, Resume};
use super::{mention_push, profile_turn, AppState};
use crate::db::kept_messages::{CARD_ROW, CARD_STATE, HOLD_BUDGET, HOLD_MOVED, HOLD_MOVING, HOLD_SPENDING, RAN, SIGNED_OUT, WAITING};
use crate::db::models::{Kwant, Message};
use crate::db::parked::{NewParkedTurn, ParkedTurn};
use crate::db::spaces::SpaceId;
use crate::drivers::{events::RuntimeEvent, from_routine};
use chrono::{DateTime, Duration, Utc};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex};
use std::time::Instant;
use tokio_util::sync::CancellationToken;

/// A message waits this long for a sign-in; after that its card offers to send it again.
pub const KEEP_HOURS: i64 = 24;

/// A stopped turn whose notification never asked what it waits for is forgotten after this.
const NOTE_FOR: std::time::Duration = std::time::Duration::from_secs(600);

/// What puts the account right that stopped a kept message's turn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Fix {
    SignIn,
    NewKey,
}

impl Fix {
    /// From the card's `account.fix`.
    pub(super) fn of(meta: &Value) -> Self {
        if meta["account"]["fix"] == "update_key" { Fix::NewKey } else { Fix::SignIn }
    }
}

/// Turn id → what its kept message waits for. The turn's end says only that it failed, so its
/// notification reads here that the message isn't lost.
static STOPPED: LazyLock<Mutex<HashMap<String, (Instant, Fix)>>> = LazyLock::new(Default::default);

/// What the kept message of the ended turn `turn_id` waits for; `None` when none was kept.
pub(super) fn waits_for(turn_id: &str) -> Option<Fix> {
    STOPPED.lock().ok()?.remove(turn_id).map(|(_, fix)| fix)
}

/// The prompt of the turn that answers a kept message.
pub fn answer_prompt(kept: &str) -> String {
    format!("[kwnt kept this while no account was signed in, and one works again now. Answer it]\n\n{kept}")
}

/// Keeps the turn of the person's message that a signed-out account stopped, and returns the row its
/// card names. `None`: not kept, for the same reasons as after a usage limit
/// ([`super::parked::can_park`]), or because no scheduler runs here that would answer it.
pub(super) async fn keep(scope: &TurnScope, kwant: &Kwant, prompt: &str, no_park: bool) -> Option<String> {
    if super::scheduler::off() || !super::parked::can_park(scope, kwant, no_park, None).await {
        return None;
    }
    let turn = NewParkedTurn {
        kwant_id: kwant.id.clone(),
        channel_id: scope.channel_id.clone(),
        direct_kwant_id: scope.kwant_id.clone(),
        thread_id: scope.thread_id.clone(),
        delegation_id: None,
        depth: scope.delegation_depth,
        prompt: prompt.to_string(),
        retry_at: Utc::now() + Duration::hours(KEEP_HOURS),
        reason: SIGNED_OUT,
    };
    match scope.state.db.keep_message(&turn).await {
        Ok(row) => {
            tracing::info!(kwant = %kwant.id, parked = %row.id, "a message is kept until an account works again");
            Some(row.id)
        }
        Err(e) => {
            tracing::warn!(error = %e, kwant = %kwant.id, "could not keep a message for a sign-in");
            None
        }
    }
}

/// `meta` of a sign-in card, saying that its message waits in row `id`.
pub(super) fn on_card(mut meta: Value, id: &str) -> Value {
    meta[CARD_ROW] = json!(id);
    meta[CARD_STATE] = json!(WAITING);
    meta
}

/// After the card of row `id` is saved, by the turn `turn_id` that `fix` would have let run: the row
/// may have been answered or given up in between, and then neither the card nor the turn's
/// notification must say that its message waits.
pub(super) async fn card_saved(state: &AppState, id: &str, turn_id: &str, fix: Fix) {
    match state.db.kept_message_status(id).await.ok().flatten().as_deref() {
        Some("done") => {
            mark(state, id, Some(RAN)).await;
        }
        Some("dropped") => {
            mark(state, id, None).await;
        }
        _ => {
            if let Ok(mut stopped) = STOPPED.lock() {
                stopped.retain(|_, (at, _)| at.elapsed() < NOTE_FOR);
                stopped.insert(turn_id.to_string(), (Instant::now(), fix));
            }
        }
    }
}

/// Writes what became of kept turn `id` on its cards, here and on every open screen. Returns the
/// cards it changed.
async fn mark(state: &AppState, id: &str, what: Option<&str>) -> Vec<Message> {
    show(state, id, state.db.mark_kept_cards(id, what).await).await
}

/// Shows the changed `cards` of kept turn `id` on every open screen.
async fn show(state: &AppState, id: &str, cards: Result<Vec<Message>, crate::db::DbError>) -> Vec<Message> {
    let mut cards = cards.unwrap_or_else(|e| {
        tracing::warn!(error = %e, parked = %id, "could not update a sign-in card");
        Vec::new()
    });
    state.db.attach_chat_fields(&mut cards).await;
    for card in &cards {
        let _ = state.event_sender.send(RuntimeEvent::MessageAdded { message: serde_json::to_value(card).unwrap_or_default() });
    }
    cards
}

/// Kept turn `p`, in status `from`, won't run by itself. Returns its cards, which say so now.
async fn give_up(state: &AppState, id: &str, from: &str, why: &str) -> Vec<Message> {
    if !state.db.move_kept_message(id, from, "dropped").await.unwrap_or(false) {
        return Vec::new();
    }
    tracing::info!(parked = %id, why, "a kept message isn't answered by itself");
    mark(state, id, None).await
}

/// Kept turn `p` waited too long: it is given up, and the person is asked to send it again when
/// they still can and haven't moved on. While that can't be told, `p` stays kept and the next pass
/// looks again: giving it up now would lose it without a word.
async fn too_late(state: &AppState, p: &ParkedTurn) {
    // Read before the card changes: `moved_on` finds what came since by what the card says
    let Ok(ask) = still_theirs_to_send(state, p).await else { return };
    // A message that joined `p` since it was listed started its time again, so both wait on
    if !state.db.drop_late_message(p).await.unwrap_or(false) {
        return;
    }
    tracing::info!(parked = %p.id, "a kept message waited too long");
    let cards = mark(state, &p.id, None).await;
    let Some(card) = cards.iter().max_by_key(|m| m.created_at).filter(|_| ask) else { return };
    let place = stopped::Place {
        kwant_id: p.kwant_id.clone(),
        channel_id: p.channel_id.clone(),
        direct_kwant_id: p.direct_kwant_id.clone(),
        thread_id: p.thread_id.clone(),
    };
    // Names no button, unlike `stopped::reply_line`: the card may say Send again, Retry or Sign in again
    let line = format!("Your message waited {KEEP_HOURS} hours without an answer. Send it again in the chat.");
    stopped::ask(state, &place, Some(&card.id), &line, Resume::ResendMessage).await;
}

/// Whether the person can still send the message of `p` in its chat and hasn't moved on. `Err` when
/// that can't be told now, which ends by itself: the database is read again, the card is saved or is
/// two minutes late, the person's next message has its answer or was refused too and joined `p`.
async fn still_theirs_to_send(state: &AppState, p: &ParkedTurn) -> Result<bool, ()> {
    let kwant = state.db.get_kwant(&p.kwant_id).await.map_err(|_| ())?;
    if place_gone(state, p, kwant.as_ref()).await? || moved_on(state, p).await?.is_some() {
        return Ok(false);
    }
    let Some(kwant) = kwant else { return Ok(false) };
    Ok(state.db.space_moved_to(&SpaceId::new(&kwant.space_id)).await.map_err(|_| ())?.is_none())
}

/// What would refuse a turn of `kwant` now, whatever its accounts do. `Err` when the database can't
/// be read.
async fn held_by(state: &AppState, kwant: &Kwant) -> Result<Option<&'static str>, ()> {
    if let Some(to) = state.db.space_moved_to(&SpaceId::new(&kwant.space_id)).await.map_err(|_| ())? {
        return Ok(Some(if to.is_moving() { HOLD_MOVING } else { HOLD_MOVED }));
    }
    if super::spend_stop::held(state, &kwant.space_id).await.is_some() {
        return Ok(Some(HOLD_SPENDING));
    }
    Ok(super::bot_budget::held(state, &kwant.id).await.map(|_| HOLD_BUDGET))
}

/// The chat of `p`, as its messages are listed.
fn chat_of(p: &ParkedTurn) -> &str {
    p.channel_id.as_deref().or(p.thread_id.as_deref()).unwrap_or(&p.kwant_id)
}

/// Whether the turn of the person's message `m` is still to come or running: it has no answer and no
/// card yet. The turn that takes an answer to a question is known by the question.
fn on_its_way(state: &AppState, m: &Message) -> bool {
    let meta = m.meta.as_deref().and_then(|meta| serde_json::from_str::<Value>(meta).ok()).unwrap_or_default();
    state.turns.on_its_way(&m.id) || meta["question_id"].as_str().is_some_and(|q| state.turns.on_its_way(q))
}

/// Whether the person wrote `m` in the chat themselves. A routine's own text is their request too, but
/// it says nothing about a message they sent before it.
fn person_typed(m: &Message) -> bool {
    is_persons(m) && !from_routine(m)
}

/// What the kept message `kept` passes on as the request when its bot hands work on: the person's
/// newest message in `msgs`, not the text of a routine that ran since.
fn asked_there(mut msgs: Vec<Message>, kept: &str) -> String {
    msgs.retain(|m| !from_routine(m));
    super::delegation::asked_text(&msgs).unwrap_or_else(|| kept.to_string())
}

/// Why nothing should answer `p` any more; `None` when it still waits for its answer. `Err` when
/// that can't be told now: the database can't be read, its card isn't saved yet, or the person's
/// next message is still on its way. That one may be answered, and then `p` is over, or meet the
/// same signed-out account, and then both wait.
async fn moved_on(state: &AppState, p: &ParkedTurn) -> Result<Option<&'static str>, ()> {
    let since = || async { state.db.since_kept_card(&p.id, chat_of(p)).await.map_err(|_| ()) };
    let Some(first) = since().await? else {
        return if Utc::now() - p.created_at < Duration::minutes(2) { Err(()) } else { Ok(Some("its card is gone from the chat")) };
    };
    let theirs: Vec<&Message> = first.iter().filter(|m| person_typed(m)).collect();
    let over: Vec<&str> = theirs.iter().filter(|m| !on_its_way(state, m)).map(|m| m.id.as_str()).collect();
    if !over.is_empty() {
        // Read again: its card may have been saved, and its turn ended, since the first read
        let still = since().await?.is_some_and(|now| now.iter().any(|m| over.contains(&m.id.as_str())));
        return if still { Ok(Some("the person wrote again")) } else { Err(()) };
    }
    if first.iter().any(|m| m.sender_role != "user") {
        return Ok(Some("the bot worked ahead on it"));
    }
    if theirs.is_empty() { Ok(None) } else { Err(()) }
}

/// Whether the place `p` runs in is gone: its bot, space, channel or thread was deleted or archived,
/// or it is an outside person's. `Err` when the database can't be read.
async fn place_gone(state: &AppState, p: &ParkedTurn, kwant: Option<&Kwant>) -> Result<bool, ()> {
    let db = &state.db;
    let Some(kwant) = kwant else { return Ok(true) };
    if db.space_archived(&SpaceId::new(&kwant.space_id)).await.map_err(|_| ())? {
        return Ok(true);
    }
    if let Some(c) = &p.channel_id {
        if db.get_channel(c).await.map_err(|_| ())?.is_none() || db.channel_archived(c).await.map_err(|_| ())? {
            return Ok(true);
        }
    }
    if let Some(t) = &p.thread_id {
        if db.get_thread(t).await.map_err(|_| ())?.is_none_or(|t| t.archived) {
            return Ok(true);
        }
        return Ok(super::outsider_turns::is_outsiders_thread(state, Some(t)).await);
    }
    Ok(false)
}

/// Scheduler pass: gives up what is too late or no longer wanted, and starts each of the others once
/// when its bot can run a turn again, oldest first.
pub async fn release_due(state: &AppState, now: DateTime<Utc>) {
    let kept = state.db.kept_messages().await.unwrap_or_default();
    if kept.is_empty() || super::scheduler::off() {
        return;
    }
    let mut checked = HashSet::new();
    let mut can_answer: HashMap<(String, String), bool> = HashMap::new();
    for p in kept {
        if p.retry_at <= now {
            too_late(state, &p).await;
            continue;
        }
        // A database that can't be read decides nothing: the message waits for the next pass
        let Ok(kwant) = state.db.get_kwant(&p.kwant_id).await else { continue };
        match place_gone(state, &p, kwant.as_ref()).await {
            Ok(false) => {}
            Ok(true) => {
                give_up(state, &p.id, SIGNED_OUT, "its chat or bot is gone").await;
                continue;
            }
            Err(()) => continue,
        }
        let Some(kwant) = kwant else { continue };
        match moved_on(state, &p).await {
            Ok(None) => {}
            Ok(Some(why)) => {
                give_up(state, &p.id, SIGNED_OUT, why).await;
                continue;
            }
            Err(()) => continue,
        }
        // Would only be refused now: it keeps waiting, and its card says for what
        let Ok(hold) = held_by(state, &kwant).await else { continue };
        show(state, &p.id, state.db.hold_kept_cards(&p.id, hold).await).await;
        if hold.is_some() {
            continue;
        }
        let space = SpaceId::new(&kwant.space_id);
        if checked.insert(kwant.space_id.clone()) {
            profile_turn::finish_first_checks(state, &space).await;
        }
        let key = (kwant.space_id.clone(), kwant.preferred_model.clone());
        let ready = match can_answer.get(&key) {
            Some(ready) => *ready,
            None => {
                let ready = profile_turn::can_answer(state, &space, &kwant.preferred_model).await.is_ok();
                can_answer.insert(key, ready);
                ready
            }
        };
        if ready {
            if let Ok(Some(p)) = state.db.claim_kept_message(&p.id).await {
                start(state, kwant, p).await;
            }
        }
    }
}

/// Starts the turn of claimed row `p`. It looks at the chat once more when it has its place there,
/// so a message the person sent meanwhile gets the one answer.
async fn start(state: &AppState, kwant: Kwant, p: ParkedTurn) {
    let job = state.turns.start_job([chat_of(&p).to_string(), p.id.clone()]);
    let Ok(scope) = scope_for(state, &kwant, p.channel_id.clone(), p.thread_id.clone(), &job, p.depth).await else {
        let _ = state.db.move_kept_message(&p.id, "running", SIGNED_OUT).await;
        return;
    };
    tracing::info!(kwant = %kwant.id, parked = %p.id, "an account works again: answering a kept message");
    tokio::spawn(async move {
        let _job = job;
        let in_chat = p.thread_id.is_none();
        // As after the person's own message: a team lead's push waits for the hand-offs it starts
        let gate = (in_chat && super::routes::is_team_channel_lead(&scope, &kwant).await).then(mention_push::Gate::new);
        let mut opts = TurnOpts::default();
        // Never kept a second time: when the sign-in is lost again, its new card offers to send it
        opts.retried = true;
        opts.source = Some(super::bot_status::TurnSource::person());
        opts.mention_push = gate.as_ref().map(mention_push::Gate::slot);
        opts.goes_ahead = Some(Box::pin(goes_ahead(scope.state.clone(), p.clone(), scope.cancel_token.clone())));
        let result = try_kwant_turn(&scope, &kwant, answer_prompt(&p.prompt), opts).await;
        let Ok(reply) = result else {
            // Stopped by the person while it waited for its place: over. Ended by anything else (a
            // bot's Stop, the silent-turn sweep, a spending stop since the pass looked): it waits
            // on, and the next pass gives it up if its chat is gone
            if scope.state.turns.stopped_by_person(&scope.job_id) {
                give_up(&scope.state, &p.id, "running", "the person stopped it").await;
            } else {
                let _ = scope.state.db.move_kept_message(&p.id, "running", SIGNED_OUT).await;
            }
            return;
        };
        if !in_chat {
            return;
        }
        let msgs = scope.state.db.list_messages(&scope.context_id(&kwant), 100).await.unwrap_or_default();
        let asked = asked_there(msgs, &p.prompt);
        let handed = run_handoffs_boxed(&scope, std::slice::from_ref(&kwant.id), &[(kwant.clone(), reply)], &asked).await;
        if let Some(gate) = gate {
            gate.handed(handed);
        }
        super::asks::consolidate(&scope).await;
        super::stage_engine::start_next(&scope, &kwant).await;
    });
}

/// [`TurnOpts::goes_ahead`] of a kept message's turn: whether it still wants its answer. If so, it
/// counts as answered from here on, whatever happens to the turn or to kwant. Not once `cancel` is
/// cancelled: that turn would end without an answer, so [`start`] decides what becomes of `p`.
async fn goes_ahead(state: AppState, p: ParkedTurn, cancel: CancellationToken) -> bool {
    match moved_on(&state, &p).await {
        Ok(None) => {}
        Ok(Some(why)) => {
            give_up(&state, &p.id, "running", why).await;
            return false;
        }
        // Not now. It waits again before this turn gives up its place in the chat: the message that
        // has the place next joins it there if it is refused too, so one turn answers both
        Err(()) => {
            let _ = state.db.move_kept_message(&p.id, "running", SIGNED_OUT).await;
            return false;
        }
    }
    if cancel.is_cancelled() || !state.db.move_kept_message(&p.id, "running", "done").await.unwrap_or(false) {
        return false;
    }
    mark(&state, &p.id, Some(RAN)).await;
    true
}

/// What `tests/message_answered_after_sign_in_test.rs` can't time: a message that joins a kept one
/// between a pass's list and its look at that one.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::broker::PermissionBroker;
    use crate::config::Config;
    use crate::db::{models::{MessageExtra, NewMessage}, Database};
    use crate::router::LayaRouter;
    use crate::tools::ToolRunner;

    /// A hand-off from a kept message's answer carries the message, not a routine's text that came after.
    #[test]
    fn a_kept_message_hands_on_what_the_person_asked_not_a_routines_text() {
        let said = |by: &str, text: &str| -> Message {
            serde_json::from_value(json!({
                "id": text, "channel_id": "ch", "direct_kwant_id": null, "sender_role": "user", "sender_id": by, "text": text,
                "reasoning_content": null, "tool_calls": null, "tokens_used": 1, "created_at": null, "meta": null,
            }))
            .unwrap()
        };
        let chat = vec![said("user", "The BLUE list."), said("Routine: Report", "Write the report.")];
        assert_eq!(asked_there(chat.clone(), "kept"), "The BLUE list.");
        assert_eq!(asked_there(chat[1..].to_vec(), "kept"), "kept", "the message is too far up in the chat");
    }

    /// The person's message `text` to `bot` is refused: it is kept until `until`, and its card says so.
    async fn refused(state: &AppState, bot: &str, text: &str, until: DateTime<Utc>) {
        let turn = NewParkedTurn {
            kwant_id: bot.into(),
            channel_id: None,
            direct_kwant_id: Some(bot.into()),
            thread_id: None,
            delegation_id: None,
            depth: 0,
            prompt: text.into(),
            retry_at: until,
            reason: SIGNED_OUT,
        };
        let row = state.db.keep_message(&turn).await.unwrap();
        let card = on_card(json!({"kind": "setup_needed", "reason": "signed_out"}), &row.id);
        for (role, text, meta) in [("user", text, None), ("kwant", "signed out", Some(card))] {
            let msg = NewMessage {
                channel_id: None,
                direct_kwant_id: Some(bot.into()),
                sender_role: role.into(),
                sender_id: role.into(),
                text: text.into(),
                reasoning_content: None,
                tool_calls: None,
                tokens_used: 0,
            };
            state.db.insert_message_with(&msg, &MessageExtra { thread_id: None, meta }).await.unwrap();
        }
    }

    #[tokio::test]
    async fn a_message_that_joined_a_day_old_one_is_not_given_up_with_it() {
        let tmp = tempfile::tempdir().unwrap();
        let config = Config { data_dir: tmp.path().to_path_buf(), ..Config::default() };
        let state = AppState::new(
            config.clone(),
            Database::init(tmp.path()).await.unwrap(),
            ToolRunner::new(tmp.path().join("workspace")),
            PermissionBroker::new(),
            LayaRouter::new(config.laya_url.clone()),
        );
        let bot = state.db.list_kwants(&SpaceId::default_space()).await.unwrap()[0].id.clone();
        refused(&state, &bot, "The BLUE list.", Utc::now() - Duration::minutes(1)).await;
        let listed = state.db.kept_messages().await.unwrap().remove(0);
        refused(&state, &bot, "The GREEN list.", Utc::now() + Duration::hours(KEEP_HOURS)).await;
        too_late(&state, &listed).await;
        let kept = state.db.kept_messages().await.unwrap();
        assert_eq!(kept.len(), 1, "both wait on in one row");
        assert!(kept[0].prompt.starts_with("The BLUE list.") && kept[0].prompt.ends_with("The GREEN list."), "{}", kept[0].prompt);
        assert!(state.db.list_waiting(None).await.unwrap().is_empty(), "nothing waited 24 hours");

        // Guard: once the new time is over too, it is given up and asks
        let late = ParkedTurn { retry_at: kept[0].retry_at + Duration::minutes(1), ..listed };
        too_late(&state, &late).await;
        assert!(state.db.kept_messages().await.unwrap().is_empty());
        assert_eq!(state.db.list_waiting(None).await.unwrap().len(), 1);
    }
}
