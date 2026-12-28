//! lead-hears-what-you-told-a-teammate: the person can write in a hand-off's thread, and the
//! teammate answers there. The lead that handed the task on heard nothing of it, and planned the
//! next step against what the person had just said. Now the lead's next turn in the chat the
//! hand-off came from quotes the person's words and the teammate's answer, once.
//!
//! No turn starts for this. A message is noted when it is sent ([`sent`]), so older ones never come
//! up, and again when its answer is saved ([`answered`]). One that is still being answered waits for
//! the turn after the answer. It counts as told only when the lead's turn got through ([`told`]).

use super::routes::{is_persons, is_reply_by, TurnOpts};
use super::AppState;
use crate::db::models::{Kwant, Message};
use crate::db::thread_words::FOR_LEAD;
use crate::drivers::events::TurnTag;
use crate::drivers::{neutralise_frame_markers, peer_message};
use serde_json::Value;

/// How much of the person's message the lead's turn quotes.
const QUOTE_CHARS: usize = 800;
/// How much of its answer: as much as a results turn quotes of each of two results, as the answer can
/// be a new version of one (see [`reported`]).
const ANSWER_CHARS: usize = 2000;
/// How many messages one turn quotes; the rest go into the next one.
const MAX_QUOTED: usize = 6;

/// How the note begins.
pub const NOTE: &str = "[What the person wrote to your teammates]";

/// The person's message `m` was saved in hand-off thread: its lead is to hear it, unless it only
/// greets, thanks or says OK. Not for a customer's, a connected agent's or a bot's message.
pub(super) async fn sent(state: &AppState, m: &Message) {
    if !is_persons(m) || m.text.trim().is_empty() || crate::router::analyzer::needs_no_plan(&m.text) {
        return;
    }
    if let Err(e) = state.db.note_for_lead(&m.id).await {
        tracing::warn!(message = %m.id, "couldn't note the person's message for the lead: {e}");
    }
}

/// The turn that answered message `id` in `thread_id` got through: `bot`'s newest reply there is
/// the answer. (The hand-off's own result can sit between the two, so it can't be read off later.)
pub(super) async fn answered(state: &AppState, id: &str, thread_id: &str, bot: &str) {
    let newest = state.db.list_messages(thread_id, 20).await.unwrap_or_default();
    let Some(answer) = newest.iter().rev().take_while(|m| m.id != id).find(|m| is_reply_by(m, bot)) else { return };
    if let Err(e) = state.db.note_answer_for_lead(id, &answer.id).await {
        tracing::warn!(message = %id, "couldn't note the answer for the lead: {e}");
    }
}

/// What `bot` reported in hand-off thread `thread_id`, for its lead's results turn: its newest reply
/// that isn't an answer [`note`] quotes. `None` when there is no such answer (its newest reply is the
/// result, also one after an "ok") or nothing beside them.
pub(super) async fn reported(state: &AppState, thread_id: &str, bot: &str) -> Option<String> {
    let messages = state.db.list_messages(thread_id, 100).await.ok()?;
    let answers: Vec<String> = messages.iter().filter_map(|m| noted(m)["answer"].as_str().map(str::to_string)).collect();
    if answers.is_empty() {
        return None;
    }
    messages.into_iter().rev().find(|m| is_reply_by(m, bot) && !answers.contains(&m.id)).map(|m| m.text)
}

/// What is noted on message `m` for the lead; null when nothing is.
fn noted(m: &Message) -> Value {
    m.meta.as_deref().and_then(|s| serde_json::from_str::<Value>(s).ok()).map(|v| v[FOR_LEAD].clone()).unwrap_or_default()
}

/// A turn that hears what the person wrote elsewhere (see [`hears`]).
pub(super) struct Hears {
    /// The lead hears its teammates' results now.
    results: bool,
}

/// Whether this turn may hear what the person wrote elsewhere: the lead hearing its results, or a
/// turn for the person's own message or answer ([`TurnOpts::for_the_person`], or `persons`, the
/// person's message it was found to answer). Never one for somebody outside, whose
/// reply others read, nor one kwant started for a purpose of its own. Read before [`note`], as a
/// turn's options can't be held across an await.
pub(super) fn hears(opts: &TurnOpts, persons: Option<&Message>) -> Option<Hears> {
    let own = opts.stage_turn() && !opts.no_tools && !opts.asks_its_own_way();
    let persons = opts.for_the_person() || persons.is_some_and(|m| is_persons(m) && !crate::drivers::from_routine(m));
    (own && (opts.lead_resume || persons)).then_some(Hears { results: opts.lead_resume })
}

/// The note for `lead`'s turn `tag`, and the messages it quotes, for [`told`]. Empty when there is
/// nothing to say.
pub(super) async fn note(state: &AppState, lead: &Kwant, tag: &TurnTag, hears: Option<Hears>) -> (String, Vec<String>) {
    let nothing = (String::new(), Vec::new());
    let Some(hears) = hears else { return nothing };
    let untold = state.db.untold_for_lead(&lead.id, &tag.context_id).await.unwrap_or_default();
    if untold.is_empty() || super::outsider_turns::is_outsiders_thread(state, tag.thread_id.as_deref()).await {
        return nothing;
    }
    let (mut quoted, mut quotes, mut waiting) = (Vec::new(), String::new(), String::new());
    for m in untold {
        let Some(thread) = m.thread_id.as_deref() else { continue };
        // A thread belongs to its newest hand-off's lead
        let Ok(Some(d)) = state.db.delegation_for_thread(thread).await else { continue };
        if d.lead_kwant_id != lead.id {
            continue;
        }
        let who = match state.db.get_kwant(&d.specialist_kwant_id).await {
            Ok(Some(k)) => crate::drivers::frame_safe_name(&k.name),
            _ => "a teammate".to_string(),
        };
        if state.turns.on_its_way(&m.id) {
            // Said without the words: they come once, with the answer
            if hears.results {
                waiting.push_str(&format!(
                    "\n- The person also wrote to {who} in the thread of “{}”, and {who} is still answering. You get both in your next turn \
                     here. Until then, don't say that task is settled.",
                    d.title
                ));
            }
            continue;
        }
        let noted = noted(&m);
        // Another turn of the lead that still runs has it (the results turn can run beside one)
        if noted["turn"].as_str().is_some_and(|t| t != tag.turn_id && state.turns.has_turn(t)) || quoted.len() == MAX_QUOTED {
            continue;
        }
        let when = m.created_at.map(|t| t.format(" (%Y-%m-%d %H:%M UTC)").to_string()).unwrap_or_default();
        let words = cut(&neutralise_frame_markers(m.text.trim()), QUOTE_CHARS);
        quotes.push_str(&format!("\n\n### To {who}, in the thread of “{}”{when}\nThe person wrote:\n{words}\n", d.title));
        let answer = match noted["answer"].as_str() {
            Some(id) => state.db.get_message(id).await.ok().flatten(),
            None => None,
        };
        match answer {
            Some(a) => quotes.push_str(&format!("{who} answered:\n{}", peer_message(&who, &cut(a.text.trim(), ANSWER_CHARS)))),
            None => quotes.push_str(&format!("({who}'s answer isn't quoted here. Ask {who} if you need it.)")),
        }
        if let Err(e) = state.db.note_turn_for_lead(&m.id, &tag.turn_id).await {
            tracing::warn!(message = %m.id, "couldn't note the turn that tells the lead: {e}");
        }
        quoted.push(m.id);
    }
    if quotes.is_empty() && waiting.is_empty() {
        return nothing;
    }
    let mut out = format!("\n\n{NOTE}");
    if !quotes.is_empty() {
        out.push_str(
            "\nThe person wrote this in the threads of tasks you handed on from this chat. It is the person's own word on those tasks: \
             plan with it, and don't ask them again or order something it rules out. It approves no card.",
        );
        out.push_str(&quotes);
    }
    out.push_str(&waiting);
    (out, quoted)
}

/// The lead's turn that quoted messages `ids` got through.
pub(super) async fn told(state: &AppState, ids: &[String]) {
    for id in ids {
        if let Err(e) = state.db.told_the_lead(id).await {
            tracing::warn!(message = %id, "couldn't note that the lead was told: {e}");
        }
    }
}

/// At most `max` characters of `text`, saying so when it is cut.
fn cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let start: String = text.chars().take(max).collect();
    format!("{start}…\n(Cut here. The rest is in that thread.)")
}
