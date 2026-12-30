//! 0.9.5 "Runs never stop silently": when a bot's work in a person's chat stops without finishing
//! and nothing will pick it up by itself, the person gets exactly one ask. It goes in the chat (the
//! notice the stop already posts, which carries Retry or Continue) and in Needs you, as a
//! `waiting_on_person` item of kind `stopped` whose line says what stopped, why, and the one action
//! that resumes it. The item closes when the person writes in that chat (Retry resends their
//! message), when a later reply of that bot there finishes, when its Continue or Retry runs, or
//! when the stop resolves itself. One that asks whether a step went out closes only when the person
//! writes there or dismisses it: a turn kwant starts by itself, or a later stop, leaves it open.
//!
//! Stops that already resume by themselves get no item: a turn parked behind a usage limit (it
//! retries at the reset), a stall's one automatic retry, the delivery check's one continuation.
//! Hand-offs, routine runs and mission tasks have their own Inbox and board entries, so their
//! turns add none here (see [`for_turn`]).

use super::AppState;
use crate::db::waiting::WaitingItem;
use serde_json::{json, Value};

/// Longest line a stopped item keeps (it is shown on one row).
pub const MAX_LINE_CHARS: usize = 200;

/// Longest text of a stopped item: such a line and what to do about it.
const MAX_ASK_CHARS: usize = MAX_LINE_CHARS + 120;

/// The chat a stop happened in.
#[derive(Debug, Clone, Default)]
pub struct Place {
    pub kwant_id: String,
    pub channel_id: Option<String>,
    pub direct_kwant_id: Option<String>,
    pub thread_id: Option<String>,
}

impl Place {
    /// `kwant`'s place in a turn's chat; a thread keeps only its thread id (as messages do).
    pub(super) fn of_turn(scope: &super::routes::TurnScope, kwant_id: &str) -> Self {
        Self {
            kwant_id: kwant_id.to_string(),
            channel_id: scope.channel_id.clone(),
            direct_kwant_id: scope.kwant_id.clone(),
            thread_id: scope.thread_id.clone(),
        }
    }
}

/// What resumes a stop when it isn't the chat's own Retry.
#[derive(Debug, Clone, PartialEq)]
pub enum Resume {
    /// Retry resends the person's last message in that chat (the notice's Retry button).
    ResendMessage,
    /// The notice's Continue button (a chain paused at its budget or hand-off cap).
    Continue,
    /// `POST /api/approvals/:id/retry` asks again for an approval that expired unanswered.
    Approval { approval_id: String },
}

impl Resume {
    fn json(&self) -> Option<String> {
        match self {
            Resume::ResendMessage => None,
            Resume::Continue => Some(json!({"type": "continue"}).to_string()),
            Resume::Approval { approval_id } => Some(json!({"type": "approval", "approval_id": approval_id}).to_string()),
        }
    }
}

/// One short line: the text with a leading "⚠️ [Bot] " cut, its first non-empty line, clipped.
pub fn short_line(text: &str) -> String {
    let t = text.trim_start();
    let t = t.strip_prefix("⚠️").map(str::trim_start).unwrap_or(t);
    let t = match t.strip_prefix('[').and_then(|r| r.split_once("] ")) {
        Some((name, rest)) if !name.contains('\n') && name.chars().count() <= 80 => rest,
        _ => t,
    };
    let first = t.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let clipped: String = first.chars().take(MAX_LINE_CHARS).collect();
    if clipped.chars().count() < first.chars().count() {
        format!("{}…", clipped.trim_end())
    } else {
        clipped
    }
}

/// The Needs-you line for a reply that stopped: what stopped (in the bot's notice's own words, so
/// the why is there) and what resumes it.
pub fn reply_line(notice: &str) -> String {
    let what = short_line(notice);
    // The notice's own "send it again" advice is replaced by the one action below, not repeated
    let what = what.trim_end().strip_suffix(OWN_RETRY_ADVICE).unwrap_or(what.trim_end()).trim_end();
    let what = what.trim_end_matches('.');
    if what.is_empty() {
        "The reply stopped before it finished. Retry in the chat sends your message again.".into()
    } else {
        format!("{what}. Retry in the chat sends your message again.")
    }
}

/// The advice a stall notice ends with (`turns::stall_stop_line`), which the item's action replaces.
const OWN_RETRY_ADVICE: &str = "Send your message again to retry.";

/// `text` on one line, at most `max` characters: when it's too long, what stopped is clipped and
/// the sentence that says what to do ([`kept_from`]) is kept whole. An item's one-row title, and
/// the item's own text ([`ask`]).
pub fn title(text: &str, max: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= max {
        return line;
    }
    for start in kept_from(&line).into_iter().flatten() {
        let (what, action) = line.split_at(start);
        let room = max.saturating_sub(action.chars().count() + 2);
        if room >= 24 {
            let what = what.trim_end().trim_end_matches(SENTENCE_ENDS);
            let what: String = what.chars().take(room).collect();
            return format!("{}… {action}", what.trim_end());
        }
    }
    let cut: String = line.chars().take(max.saturating_sub(1)).collect();
    format!("{}…", cut.trim_end())
}

const SENTENCE_ENDS: [char; 4] = ['.', '!', '?', '…'];

/// Where the sentence to keep may start in `line` (single spaces), the best place first: at "Check
/// whether" (as the row finds it, `checkLine` in frontend/src/chatsTab.ts), since the question
/// names the bot and a "Dr. Ann" in it looks like the end of a sentence; else at the last sentence.
/// A text this clipped before has "…" in front of that one.
fn kept_from(line: &str) -> [Option<usize>; 2] {
    let ends = |before: &str| before.strip_suffix(' ').is_some_and(|b| b.ends_with(SENTENCE_ENDS));
    let check = line.match_indices("Check whether ").map(|(i, _)| i).find(|&i| ends(&line[..i]));
    let after_stop = line.trim_end_matches('.').rfind(". ").map(|i| i + 2);
    let after_clip = line.rmatch_indices("… ").map(|(i, m)| i + m.len()).find(|&i| line[i..].starts_with(char::is_uppercase));
    [check, after_stop.max(after_clip)]
}

/// 22i: whether a stop may become a Needs-you item. Only with its notice saved in the chat: the
/// row opens that chat, and the notice is what says what is needed and carries Retry or
/// Continue. An item without one (Quant's case: "The model sent nothing…" pinned, the chat it
/// opened showing nothing to do) is worse than none. An expired approval is the exception: its
/// Retry runs from Needs you itself (`POST /api/approvals/:id/retry`).
pub(super) fn may_ask(message_id: Option<&str>, resume: &Resume) -> bool {
    message_id.is_some_and(|m| !m.is_empty()) || matches!(resume, Resume::Approval { .. })
}

/// Records the ask and says so live (`waiting_updated`), closing the chat's earlier stop or plain
/// ask it replaces (one about a step to check first only when it says the same). `None`, with no
/// item, when its notice wasn't saved ([`may_ask`]). A `line` that is too long loses the end of its
/// explanation, never what the person is asked to do ([`title`]); any other is kept as it is.
pub async fn ask(state: &AppState, place: &Place, message_id: Option<&str>, line: &str, resume: Resume) -> Option<WaitingItem> {
    if !may_ask(message_id, &resume) {
        tracing::warn!(kwant_id = %place.kwant_id, "a bot's work stopped but its notice wasn't saved: no Needs-you item, it would open a chat with nothing to do");
        return None;
    }
    let line = if line.chars().count() > MAX_ASK_CHARS { title(line, MAX_ASK_CHARS) } else { line.to_string() };
    let (item, replaced) = state
        .db
        .add_stopped(
            &place.kwant_id,
            place.channel_id.as_deref(),
            place.direct_kwant_id.as_deref(),
            place.thread_id.as_deref(),
            message_id,
            &line,
            resume.json().as_deref(),
        )
        .await
        .ok()?;
    tracing::info!(waiting_id = %item.id, kwant_id = %place.kwant_id, "a bot's work stopped: asked the person to resume it");
    super::waiting::closed(state, &replaced, super::waiting::REASON_REPLACED);
    super::waiting::opened(state, &item);
    Some(item)
}

/// A reply of the bot in that chat finished: whatever stopped there before has moved on, and so
/// has a failed hand-off or routine run of this bot there (22i). A step to check first still waits
/// on the person. Each close is said live. `own` is the item this very reply opened, if it did: it
/// stays.
pub async fn recovered(state: &AppState, place: &Place, own: Option<&str>) {
    let (channel, direct, thread) = (place.channel_id.as_deref(), place.direct_kwant_id.as_deref(), place.thread_id.as_deref());
    let rows = state.db.close_stopped(&place.kwant_id, channel, direct, thread, own).await.unwrap_or_default();
    super::waiting::closed(state, &rows, super::waiting::REASON_LATER_REPLY);
    let failed = state.db.close_failed_in_chat(&place.kwant_id, channel, direct, thread).await.unwrap_or_default();
    super::waiting::closed_failed(state, &place.kwant_id, (channel, direct, thread), &failed, super::waiting::REASON_LATER_REPLY);
}

/// Whether a turn that stopped gets a Needs-you item of its own: only a person's chat (depth 0)
/// whose stop notice was saved. A hand-off, a routine run, a mission task, a discussion round, a
/// replay or an unsaved view is reported where it belongs (Inbox, board, its caller).
pub(super) fn for_turn(depth: i64, quiet_failure: bool, unsaved: bool, discussion: bool, rehearse: bool, routine: bool) -> bool {
    depth == 0 && !quiet_failure && !unsaved && !discussion && !rehearse && !routine
}

/// The `meta` key of a line that only says a turn waits for a usage limit to reset, never a reply
/// ([`crate::db::Database::first_reply_since`]).
pub const PARKED: &str = "parked";

/// The meta a gave-up reply is saved with when it has none of its own: marks it as a failure the
/// chat offers Retry on. A turn that resumes by itself (parked behind a limit) gets no `kind`, so
/// no Retry, only [`PARKED`]: its line is under the bot's name but answers nothing.
pub fn gave_up_meta(meta: Option<Value>, resumes_itself: bool) -> Option<Value> {
    match (meta, resumes_itself) {
        (Some(m), _) => Some(m),
        (None, true) => Some(json!({ PARKED: true })),
        (None, false) => Some(json!({"kind": "turn_failed", "gave_up": true})),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 22i (Quant's case): no Needs-you item for a stop whose notice wasn't saved; the chat the
    /// row opens would show nothing to do. An expired approval's Retry works from the row itself.
    #[test]
    fn a_stop_becomes_an_item_only_with_its_notice_saved() {
        assert!(may_ask(Some("m1"), &Resume::ResendMessage));
        assert!(may_ask(Some("m1"), &Resume::Continue));
        assert!(!may_ask(None, &Resume::ResendMessage));
        assert!(!may_ask(Some(""), &Resume::ResendMessage));
        assert!(!may_ask(None, &Resume::Continue));
        assert!(may_ask(None, &Resume::Approval { approval_id: "a1".into() }));
    }

    #[test]
    fn lines_are_short_and_drop_the_bot_tag() {
        assert_eq!(short_line("⚠️ [Ben] Couldn't finish this reply: boom\nmore"), "Couldn't finish this reply: boom");
        assert_eq!(short_line("\n  plain line  \n"), "plain line");
        let long = short_line(&format!("⚠️ [B] {}", "x".repeat(400)));
        assert!(long.ends_with('…') && long.chars().count() == MAX_LINE_CHARS + 1, "{long}");
        // A bracket that isn't a bot tag stays
        assert_eq!(short_line("[draft without close"), "[draft without close");
    }

    #[test]
    fn reply_lines_say_what_resumes_it() {
        assert_eq!(
            reply_line("⚠️ [Ben] The model sent nothing for 300 s, so this reply was stopped."),
            "The model sent nothing for 300 s, so this reply was stopped. Retry in the chat sends your message again."
        );
        assert!(reply_line("").starts_with("The reply stopped before it finished."));
        // A stall notice's own advice isn't repeated next to the action
        assert_eq!(
            reply_line(&super::super::turns::stall_stop_line("Ben", 2, true)),
            "The model sent nothing for 2 s, twice (it was retried once), so this reply was stopped. Retry in the chat sends your message again."
        );
    }

    #[test]
    fn a_long_title_keeps_the_action_that_resumes_it() {
        let action = "Retry in the chat sends your message again.";
        let long = format!("Couldn't finish this reply: {}. {action}", "the driver failed with a long error ".repeat(5));
        let t = title(&long, 120);
        assert!(t.chars().count() <= 120 && t.ends_with(&format!("… {action}")) && t.starts_with("Couldn't finish this reply:"), "{t}");
        assert_eq!(title("  Short.   Retry here. ", 120), "Short. Retry here.");
        // No sentence to keep: plain clip
        let one = "x".repeat(300);
        assert_eq!(title(&one, 120).chars().count(), 120);
        assert!(title(&one, 120).ends_with('…'));
    }

    /// check-sentence-ends-cleanly: the question is kept from "Check whether" on, also when the bot's
    /// name has a full stop in it, and what follows an earlier clip's "…" is a sentence too.
    #[test]
    fn a_long_title_keeps_the_whole_question_of_a_dr_ann_and_after_a_clip() {
        let question = "Check whether it went out, then tell Dr. Ann in the chat whether to do it again.";
        let why = "Dr. Ann's reply was cut off when kwant restarted, in the middle of sending a message on Slack";
        for end in [".", "…"] {
            let t = title(&format!("{why}{end} {question}"), 120);
            assert!(t.chars().count() <= 120 && t.starts_with("Dr. Ann's reply") && t.ends_with(&format!("… {question}")), "{t}");
        }
        let action = "Retry in the chat sends your message again.";
        let t = title(&format!("{why}… {action}"), 120);
        assert!(t.chars().count() <= 120 && t.ends_with(&format!("… {action}")), "{t}");
    }

    /// Guard: "…" inside a sentence doesn't end it, and a question too long for a title is clipped
    /// as before.
    #[test]
    fn other_long_titles_are_clipped_as_before() {
        let inside = format!("Loading the page… then nothing came back {}", "for a long time ".repeat(8));
        let t = title(&inside, 120);
        assert!(t.starts_with("Loading the page… then nothing") && t.ends_with('…') && t.chars().count() <= 120, "{t}");
        let name = "N".repeat(40);
        let t = title(&format!("{name} stopped. Check whether it went out, then tell {name} in the chat whether to do it again."), 120);
        assert!(t.starts_with(&format!("{name} stopped. Check whether it went out")) && t.ends_with('…') && t.chars().count() == 120, "{t}");
    }

    #[test]
    fn only_a_persons_own_chat_gets_an_item() {
        assert!(for_turn(0, false, false, false, false, false));
        assert!(!for_turn(1, false, false, false, false, false), "hand-offs are in the Inbox");
        assert!(!for_turn(0, true, false, false, false, false), "quiet failures: the caller reports");
        assert!(!for_turn(0, false, true, false, false, false));
        assert!(!for_turn(0, false, false, true, false, false));
        assert!(!for_turn(0, false, false, false, true, false));
        assert!(!for_turn(0, false, false, false, false, true), "routine runs are in the Inbox");
    }

    #[test]
    fn a_parked_turn_gets_no_retry_meta() {
        let parked = gave_up_meta(None, true).unwrap();
        assert_eq!((parked["kind"].is_null(), &parked["gave_up"], &parked["parked"]), (true, &Value::Null, &json!(true)), "{parked}");
        assert_eq!(gave_up_meta(None, false), Some(json!({"kind": "turn_failed", "gave_up": true})));
        let stall = json!({"kind": "turn_stalled"});
        assert_eq!(gave_up_meta(Some(stall.clone()), false), Some(stall));
    }

    #[test]
    fn resume_kinds_serialize() {
        assert_eq!(Resume::ResendMessage.json(), None);
        let a = Resume::Approval { approval_id: "ap1".into() }.json().unwrap();
        assert_eq!(serde_json::from_str::<Value>(&a).unwrap(), json!({"type": "approval", "approval_id": "ap1"}));
    }
}
