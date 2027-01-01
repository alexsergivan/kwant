//! teammate-at-work-isnt-asked-twice: who works in a chat right now, for whom and on what.
//!
//! A teammate that another member @mentions (or that the person writes to) in a team's chat works in
//! that chat itself. That isn't a hand-off, so no hand-off guard knew of it: a lead that looked at a
//! still empty folder handed the same teammate the same job again, and it ran twice at once in one
//! folder. Now
//! - the lead's turn in the chat says who is at work there ([`note`]);
//! - a hand-off from the chat to such a teammate starts once that run has ended, with its reply
//!   ([`wait`]).
//!
//! In memory only: a restart ends every run, so nothing waits for one after it.

use super::routes::{truncate_chars, TurnScope};
use super::turns::JobGuard;
use super::AppState;
use crate::db::models::Kwant;
use crate::db::threads::Delegation;
use crate::drivers::{frame_safe_name, neutralise_frame_markers};
use chrono::{DateTime, Utc};
use std::sync::{Arc, Mutex};
use tokio::sync::watch;

/// How the lead's note begins.
pub const NOTE: &str = "[At work in this chat now]";
/// How much of what was asked the note quotes, in bytes.
const ASKED_BYTES: usize = 200;

/// Who asked for a run, and for what.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Asked {
    pub by: String,
    pub what: String,
}

impl Asked {
    /// `what`: the first line of `text` that says something.
    pub(super) fn new(by: &str, text: &str) -> Self {
        let line = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
        let clipped = truncate_chars(line, ASKED_BYTES);
        let dots = if clipped.len() < line.len() { "…" } else { "" };
        Self { by: by.to_string(), what: format!("{}{dots}", neutralise_frame_markers(clipped.trim_end())) }
    }
}

/// One bot's run in a chat: from its message until its last reply, a held reply's second go and the
/// delivery check's continuation included, so also while it waits for its slot.
#[derive(Clone)]
struct Run {
    id: u64,
    bot: String,
    chat: String,
    job: String,
    since: DateTime<Utc>,
    asked: Option<Asked>,
    /// Closes when the run is over; then it holds the reply, if there was one.
    over: watch::Receiver<Option<Arc<str>>>,
}

#[derive(Default)]
struct Runs {
    last_id: u64,
    list: Vec<Run>,
}

/// The runs that go on in chats now (see [`super::turns::TurnRegistry::at_work`]).
#[derive(Clone, Default)]
pub struct AtWork(Arc<Mutex<Runs>>);

/// Lists its run while it lives: however the run ends (a reply, an error, a Stop, a panic), it is off
/// the list and whoever waits for it goes on.
pub(super) struct Working {
    at_work: AtWork,
    id: u64,
    reply: watch::Sender<Option<Arc<str>>>,
}

impl Working {
    /// The run ends with `reply`.
    pub(super) fn replied(&self, reply: &Result<String, String>) {
        if let Ok(text) = reply {
            self.reply.send_replace(Some(text.as_str().into()));
        }
    }
}

impl Drop for Working {
    fn drop(&mut self) {
        // Off the list before `reply` closes: whoever that wakes no longer finds it
        self.at_work.lock().list.retain(|r| r.id != self.id);
    }
}

impl AtWork {
    fn lock(&self) -> std::sync::MutexGuard<'_, Runs> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn add(&self, bot: &str, chat: &str, job: &str, asked: Option<Asked>) -> Working {
        let (reply, over) = watch::channel(None);
        let mut runs = self.lock();
        runs.last_id += 1;
        let id = runs.last_id;
        runs.list.push(Run { id, bot: bot.into(), chat: chat.into(), job: job.into(), since: Utc::now(), asked, over });
        Working { at_work: self.clone(), id, reply }
    }

    /// The runs in `chat` that `of` picks, oldest first.
    fn runs(&self, chat: &str, of: impl Fn(&Run) -> bool) -> Vec<Run> {
        self.lock().list.iter().filter(|r| r.chat == chat && of(r)).cloned().collect()
    }
}

/// Lists `bot`'s run in a channel. Not one in a thread or a direct chat: nobody hands work on from
/// there to the bot whose chat it is. The caller leaves hidden runs out.
pub(super) fn start(scope: &TurnScope, bot: &Kwant, asked: Option<Asked>) -> Option<Working> {
    let chat = scope.channel_id.as_deref().filter(|_| scope.thread_id.is_none())?;
    Some(scope.state.turns.at_work.add(&bot.id, chat, &scope.job_id, asked))
}

/// What `lead`'s turn in its team's chat reads about the teammates at work there; empty when nobody is.
pub(super) fn note(scope: &TurnScope, lead: &Kwant) -> String {
    let Some(chat) = scope.channel_id.as_deref() else { return String::new() };
    let name_of = |id: &str| scope.teammates.iter().find(|k| k.id == id).map(|k| frame_safe_name(&k.name));
    let now = Utc::now();
    let runs = scope.state.turns.at_work.runs(chat, |r| r.bot != lead.id);
    let lines: Vec<String> = runs.iter().filter_map(|r| Some(line(&name_of(&r.bot)?, r.since, r.asked.as_ref(), now))).collect();
    if lines.is_empty() {
        return String::new();
    }
    format!(
        "\n\n{NOTE}\n{}\nThey are still working, so a result that isn't there yet doesn't mean that nobody is on it. Don't hand them \
         the same job again and don't start on it yourself: the reply comes here. You can still answer questions about it. \
         Other work you hand one of them starts once that run has ended.",
        lines.join("\n")
    )
}

fn line(name: &str, since: DateTime<Utc>, asked: Option<&Asked>, now: DateTime<Utc>) -> String {
    let mut line = format!("- {name}, since {} UTC ({} min so far)", since.format("%H:%M"), (now - since).num_minutes().max(0));
    if let Some(a) = asked {
        line.push_str(&format!(", asked by {}: “{}”", frame_safe_name(&a.by), a.what));
    }
    line
}

/// The runs hand-off `d` waits for: its teammate's, in the channel it came from.
fn before(state: &AppState, d: &Delegation) -> Vec<Run> {
    match d.origin_channel_id.as_deref() {
        Some(chat) => state.turns.at_work.runs(chat, |r| r.bot == d.specialist_kwant_id),
        None => Vec::new(),
    }
}

/// Whether hand-off `d` has to wait (see [`wait`]).
pub(super) fn is_busy(state: &AppState, d: &Delegation) -> bool {
    !before(state, d).is_empty()
}

/// Waits until the runs of `d`'s teammate that go on now in the chat `d` came from are over. `Err` when
/// `job` was stopped first, else their replies, oldest run first: a short answer to "how far is it?"
/// doesn't stand for the result before it. A run that failed or was stopped has none and holds nothing
/// up. Runs that begin later aren't waited for, so this always ends when these do.
pub(super) async fn wait(state: &AppState, d: &Delegation, job: &JobGuard) -> Result<Vec<Arc<str>>, ()> {
    let mut runs = before(state, d);
    let mut replies = Vec::new();
    if !runs.is_empty() {
        tracing::info!(delegation = %d.id, bot = %d.specialist_kwant_id, runs = runs.len(), "the hand-off waits: its bot is at work in the chat it came from");
    }
    while !runs.is_empty() {
        let mut capped = Vec::new();
        for mut run in std::mem::take(&mut runs) {
            loop {
                tokio::select! {
                    _ = job.token.cancelled() => return Err(()),
                    more = run.over.changed() => if more.is_err() { break },
                }
            }
            if let Some(text) = run.over.borrow().clone() {
                if crate::drivers::api::hit_call_cap(&text) {
                    capped.push(run.job.clone());
                }
                replies.push(text);
            }
        }
        // Out of model calls: its one automatic continuation follows in the same job, right away
        if !capped.is_empty() {
            tokio::time::sleep(CONTINUES_WITHIN).await;
            runs = before(state, d).into_iter().filter(|r| capped.contains(&r.job)).collect();
        }
    }
    Ok(replies)
}

/// How soon a reply cut at the limit of model calls is continued (see
/// [`super::routes::continue_once_if_capped`]).
const CONTINUES_WITHIN: std::time::Duration = std::time::Duration::from_millis(500);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_is_listed_until_it_ends_and_leaves_its_reply() {
        let at_work = AtWork::default();
        let first = at_work.add("ben", "team", "j1", None);
        let other = at_work.add("cleo", "team", "j2", None);
        let elsewhere = at_work.add("ben", "other", "j3", None);
        let of_ben = || at_work.runs("team", |r| r.bot == "ben");
        let run = of_ben().remove(0);
        assert_eq!((of_ben().len(), run.job.as_str()), (1, "j1"));
        assert!(run.over.has_changed().is_ok(), "it still goes on");
        first.replied(&Ok("The chart is done.".into()));
        drop(first);
        assert!(of_ben().is_empty() && run.over.has_changed().is_err(), "it is over");
        assert_eq!(run.over.borrow().as_deref(), Some("The chart is done."));
        // One that failed leaves none
        let run = at_work.runs("team", |r| r.bot == "cleo").remove(0);
        other.replied(&Err("boom".into()));
        drop(other);
        assert!(run.over.has_changed().is_err() && run.over.borrow().is_none());
        drop(elsewhere);
        assert!(at_work.lock().list.is_empty());
    }

    #[test]
    fn the_line_says_who_since_when_for_whom_and_on_what() {
        let since = "2026-12-01T07:23:42Z".parse::<DateTime<Utc>>().unwrap();
        let now = since + chrono::Duration::seconds(301);
        let asked = Asked::new("Ada", "\n  @Ben please draw the chart.\nUse the blue one.");
        assert_eq!(line("Ben", since, Some(&asked), now), "- Ben, since 07:23 UTC (5 min so far), asked by Ada: “@Ben please draw the chart.”");
        // Nobody asked: kwant goes on with a reply a restart cut off
        assert_eq!(line("Ben", since, None, since), "- Ben, since 07:23 UTC (0 min so far)");
    }

    #[test]
    fn a_long_ask_is_cut_between_characters() {
        let asked = Asked::new("Ada", &"é".repeat(300));
        assert_eq!(asked.what, format!("{}…", "é".repeat(ASKED_BYTES / 2)));
    }
}
