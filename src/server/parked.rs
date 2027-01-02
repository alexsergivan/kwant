//! Turns a usage limit stopped before the bot did anything visible are parked until the limit
//! resets, then run again. A retry that meets the limit too waits once more, then it is over. The
//! scheduler runs due ones; they're kept in the database, so a restart in between doesn't lose them.

use super::mention_push::Gate;
use super::routes::{is_team_channel_lead, run_handoffs_boxed, scope_for, try_kwant_turn, TurnOpts, TurnScope};
use super::AppState;
use crate::db::models::{Kwant, Message};
use crate::db::parked::{Limited, NewParkedTurn, ParkedTurn, ANOTHER, HANDS_NOTHING_ON, RESULTS_TURN, SECOND_WAIT};
use chrono::{DateTime, Utc};
use std::sync::Arc;

/// The line added to the give-up notice when the turn was parked, with the time on the person's
/// clock: `tz` is the timezone setting ("" when unset). "at 16:42" on the same local day,
/// "tomorrow at 09:10" on the next, "on Mon 1 Dec at 09:10" later. An unset or unreadable zone
/// keeps UTC and says so, so the line never claims a zone it didn't convert to.
pub fn retry_line(at: DateTime<Utc>, now: DateTime<Utc>, tz: &str) -> String {
    let mins = (at - now).num_minutes().max(1);
    // From 48 h on, whole days (rounded) read better than "about 65 h"; the date names the exact time.
    let wait = if mins >= 48 * 60 {
        format!("about {} days", (mins + 720) / 1440)
    } else if mins >= 90 {
        format!("about {} h", (mins + 30) / 60)
    } else {
        format!("about {mins} min")
    };
    let zone = Some(tz.trim()).filter(|t| !t.is_empty());
    let local = zone.and_then(|t| Some((crate::routines::now_in(t, at).ok()?, crate::routines::now_in(t, now).ok()?)));
    let (when, suffix) = match local {
        Some((at, now)) => (day_and_time(at.date_naive(), now.date_naive(), at.time()), ""),
        None => (day_and_time(at.date_naive(), now.date_naive(), at.time()), " UTC"),
    };
    format!("{RETRY_ONCE}{when}{suffix} (in {wait}), when the limit resets.")
}

/// How [`retry_line`] begins.
const RETRY_ONCE: &str = "⏳ kwnt will retry this once ";
/// The line instead of [`retry_line`] when one already waits in that chat.
const ALREADY_SET: &str = "⏳ A retry for this chat is already set for when the limit resets.";

/// Whether a bot's message `text` promised that a turn a usage limit stopped runs again by itself:
/// [`retry_line`] or [`ALREADY_SET`] at its end, or `profile_turn::all_out_line`, also with
/// `profile_turn::ADD_ACCOUNT_HINT` after it.
fn is_promise(text: &str) -> bool {
    let text = text.strip_suffix(super::profile_turn::ADD_ACCOUNT_HINT).map_or(text, str::trim_end);
    let last = text.lines().last().unwrap_or_default();
    last.starts_with(RETRY_ONCE) || last == ALREADY_SET || (text.starts_with("Every model is out until ") && text.ends_with("; I'll answer then."))
}

/// "at 16:42", "tomorrow at 09:10" or "on Mon 1 Dec at 09:10", from dates on one clock.
fn day_and_time(at: chrono::NaiveDate, today: chrono::NaiveDate, time: chrono::NaiveTime) -> String {
    let clock = time.format("%H:%M");
    if at <= today {
        format!("at {clock}")
    } else if Some(at) == today.succ_opt() {
        format!("tomorrow at {clock}")
    } else {
        format!("on {} at {clock}", at.format("%a %-d %b"))
    }
}

/// [`retry_line`] on the clock `profile_turn::clock_text` uses for "out of usage until 09:00 CET"
/// (the timezone setting, else this computer's zone), so one screen shows one zone
/// (limit-stop-says-so). See [`retry_zone`] for UTC.
pub(super) async fn retry_line_for(state: &AppState, at: DateTime<Utc>) -> String {
    retry_line(at, Utc::now(), &retry_zone(crate::zombie::settings::local_tz(&state.db).await))
}

/// The zone [`retry_line`] gets from `local_tz`: a UTC zone (a server's usual host zone) is passed
/// as unset, so the line says "UTC" instead of an unlabelled time that reads as local.
fn retry_zone(tz: String) -> String {
    let utc = ["UTC", "Etc/UTC", "Etc/UCT", "UCT", "Universal", "Etc/Universal", "Zulu", "Etc/Zulu", "GMT", "Etc/GMT", "GMT0", "Etc/GMT0", "Etc/GMT+0", "Etc/GMT-0", "Greenwich", "Etc/Greenwich"];
    if utc.contains(&tz.trim()) { String::new() } else { tz }
}

/// What the row of a turn that waits keeps of its options (see `TurnOpts::kept`).
pub(super) struct Kept {
    pub(super) delegation_id: Option<String>,
    /// See [`ParkedTurn::marks`].
    pub(super) marks: i64,
    /// See `TurnOpts::waited`.
    pub(super) waited: Option<Arc<ParkedTurn>>,
}

/// How long a turn waits for accounts that are out: until the first is back, and until `second` when it
/// meets a limit again (`profiles::GlobalPlan::second_out_until`).
#[derive(Clone, Copy)]
pub(super) struct Back {
    pub(super) first: DateTime<Utc>,
    pub(super) second: DateTime<Utc>,
}

/// One account, or a budget: there is one time.
impl From<DateTime<Utc>> for Back {
    fn from(at: DateTime<Utc>) -> Self {
        Self { first: at, second: at }
    }
}

/// Parks the turn that just hit a usage limit, if it can be retried: not one that waited
/// twice, a discussion round, a no-tools turn or one with its own approval options (`no_park`, see
/// `TurnOpts::no_limit_wait`), and in a chat the retry can find again that isn't an outside person's.
/// Returns the line for the notice, and when it runs.
pub(super) async fn park(
    scope: &TurnScope,
    kwant: &Kwant,
    prompt: &str,
    no_park: bool,
    kept: Kept,
    back: Option<Back>,
) -> Option<(String, DateTime<Utc>)> {
    park_for(scope, kwant, prompt, no_park, kept, back, USAGE_LIMIT).await
}

/// Whether the routine whose run `run` is runs again by `until`: that run then does this one's work,
/// so this one isn't kept for the reset. Never so for a run a webhook call or a mail started, a
/// one-time follow-up or a routine that is off, nor when it can't be read: those are kept.
pub(super) async fn runs_again_by(state: &AppState, run: Option<String>, until: Option<DateTime<Utc>>) -> bool {
    let (Some(run), Some(until)) = (run, until) else { return false };
    let Ok(Some((routine, trigger))) = state.db.routine_run_trigger(&run).await else { return false };
    // What another app or a mail sent is in this run alone: the next one doesn't have it
    if matches!(trigger.as_str(), super::scheduler::WEBHOOK | super::scheduler::MAIL) {
        return false;
    }
    let Ok(Some(routine)) = state.db.get_routine(&routine).await else { return false };
    let schedule = serde_json::from_str::<crate::routines::Schedule>(&routine.schedule);
    let repeats = matches!(schedule, Ok(s) if !matches!(s, crate::routines::Schedule::Once { .. }));
    // The scheduler moves it on before it starts a run, so this is the time after this run's
    repeats && routine.enabled && routine.next_run_at.is_some_and(|next| next <= until)
}

/// Whether a turn that couldn't run may run again by itself, whatever it waits for: it allows that
/// (`no_park`), and it is in a chat its retry can open that isn't an outside person's.
pub(super) async fn can_park(scope: &TurnScope, kwant: &Kwant, no_park: bool, delegation_id: Option<&str>) -> bool {
    // A direct chat with another bot (a hand-off) isn't a chat this bot's retry can open
    if no_park || scope.kwant_id.as_deref().is_some_and(|k| k != kwant.id) {
        return false;
    }
    // [`retry`] runs nothing in an outside person's thread, so none is promised there. A hand-off
    // has its own record and its own retry
    delegation_id.is_some() || !super::outsider_turns::is_outsiders_thread(&scope.state, scope.thread_id.as_deref()).await
}

/// [`park`], with why it waits: "usage_limit" or "bot_budget" (G2, see
/// [`super::bot_budget`]). Both keep every message in the chat (appended, oldest first), so a line that
/// promises an answer always has its message in a row; `None`: it has none.
pub(super) async fn park_for(
    scope: &TurnScope,
    kwant: &Kwant,
    prompt: &str,
    no_park: bool,
    kept: Kept,
    back: Option<Back>,
    reason: &'static str,
) -> Option<(String, DateTime<Utc>)> {
    let Back { first: at, second } = back?;
    let Kept { delegation_id, marks, waited } = kept;
    if !can_park(scope, kwant, no_park, delegation_id.as_deref()).await {
        return None;
    }
    let turn = NewParkedTurn {
        kwant_id: kwant.id.clone(),
        channel_id: scope.channel_id.clone(),
        direct_kwant_id: scope.kwant_id.clone(),
        thread_id: scope.thread_id.clone(),
        delegation_id,
        depth: scope.delegation_depth,
        // A retry keeps the messages as they waited, without the note it ran with
        prompt: waited.as_ref().map_or(prompt, |w| w.prompt.as_str()).to_string(),
        retry_at: at,
        reason,
    };
    let db = &scope.state.db;
    if reason == "bot_budget" {
        let Some(row) = db.park_marked(marks, &turn).await.ok()? else {
            return Some(("⏳ Held with the earlier message: it runs when the bot can start new work again.".into(), at));
        };
        tracing::info!(kwant = %kwant.id, parked = %row.id, "turn held: the bot is paused at its monthly budget");
        scope.state.scheduler_wake.notify_one();
        return Some((format!("⏳ Held: it runs when {} can start new work again.", kwant.name), at));
    }
    // Boxed: a turn's future is large already (#1262)
    let limited = match &waited {
        Some(w) => Box::pin(db.park_limited_again(marks, &turn, second, w.created_at, answers_it)).await,
        None => Box::pin(db.park_limited(marks, &turn, |row| answers_it(row, prompt))).await,
    };
    // The row may run earlier than before
    scope.state.scheduler_wake.notify_one();
    let row = match limited {
        Ok(Limited::Parked(row)) => row,
        Ok(Limited::Joined(at)) => {
            tracing::info!(kwant = %kwant.id, retry_at = %at, "turn kept with the chat's earlier message until the usage limit resets");
            return Some((ALREADY_SET.into(), at));
        }
        Ok(Limited::Not) => {
            tracing::info!(kwant = %kwant.id, "turn not kept for the usage limit's reset: something else waits in its chat");
            return None;
        }
        Err(e) => {
            tracing::warn!(kwant = %kwant.id, error = %e, "couldn't keep a turn until the usage limit resets");
            return None;
        }
    };
    let at = row.retry_at;
    tracing::info!(kwant = %kwant.id, parked = %row.id, retry_at = %at, "turn parked until the usage limit resets");
    if let Some(d) = &row.delegation_id {
        emit_delegation(&scope.state, d).await;
    }
    Some((retry_line_for(&scope.state, at).await, at))
}

/// Sends a hand-off's record again after its parked retry was set or ran, so its card in the
/// lead's chat shows (or drops) "waits for the usage limit · back 16:42": `retry_at` comes from
/// the pending parked row (see `Database::get_delegation`).
async fn emit_delegation(state: &AppState, id: &str) {
    if let Ok(Some(d)) = state.db.get_delegation(id).await {
        let _ = state.event_sender.send(crate::drivers::events::RuntimeEvent::DelegationUpdated {
            delegation: serde_json::to_value(&d).unwrap_or(serde_json::Value::Null),
        });
    }
}

/// The reason a turn a usage limit stopped waits.
const USAGE_LIMIT: &str = "usage_limit";

/// The reason a reply a restart cut off waits to run again (see [`super::restart_resume`]); its
/// parked prompt already says what was cut off.
pub const RESTART: &str = "restart";

/// The prompt a held turn gets once its bot can start new work again (G2).
pub fn budget_retry_prompt(original: &str) -> String {
    format!(
        "[kwnt held this while you were paused at your monthly budget; the person has raised or continued it, or a new month started. Answer it now]\n\n{original}"
    )
}

/// The prompt a retried turn gets: the original request, marked as a retry. When several messages
/// waited, it asks for an answer to each.
pub fn retry_prompt(original: &str) -> String {
    let each = if original.contains(&between()) { EACH } else { "" };
    format!(
        "[kwnt is retrying your last turn: a usage limit stopped it before you could reply, and the limit has reset]\n\n{each}{original}"
    )
}

/// Before the messages of a retry that has several. [`without_notes`] takes it out, as all of kwant's
/// notes that begin like this.
const EACH: &str = "(kwant: several messages waited here. They follow, oldest first. Answer every one of them.)\n\n";

/// What stands between two messages in a row's prompt.
fn between() -> String {
    format!("\n\n{ANOTHER}\n\n")
}

/// The chat line when a newer turn dropped the retry the chat was promised for after a usage limit.
pub fn dropped_note(name: &str) -> String {
    format!("{name} went on with something newer here, so the earlier message isn't tried again by itself. Ask {name} if you still need it.")
}

/// The chat line when the run of an earlier turn that waited dropped the retry the chat was promised
/// for a newer message, after a usage limit or a busy browser step.
pub(super) fn went_back_note(name: &str) -> String {
    format!("{name} went back to an earlier message here, so the newer one isn't tried again by itself. Ask {name} if you still need it.")
}

/// `prompt` without what kwant puts before the request when it runs it again: after a usage limit, a
/// busy browser step or a restart, also one inside the other.
fn request(prompt: &str) -> &str {
    let limit = retry_prompt("");
    let mut own = prompt;
    while let Some(rest) = own.strip_prefix(&limit).or_else(|| super::busy_retry::request(own)).or_else(|| super::restart_resume::request(own)) {
        own = rest;
    }
    own
}

/// `prompt` without the notes kwant puts around the person's words (why it runs again, routing,
/// their yes, the list a message answers, why AutoFix runs it again): the same message sent again
/// can get other ones. Attached files stay.
fn without_notes(prompt: &str) -> String {
    const NOTES: [&str; 3] = [crate::drivers::ROUTING_NOTE, "(kwant: ", "[kwnt: this message answers the list"];
    // AutoFix's note is all the rest, see `missions::autofix::why_again`
    let prompt = request(prompt);
    let prompt = prompt.split_once("\n\n[AutoFix] This is attempt ").map_or(prompt, |(own, _)| own);
    let own: Vec<&str> = prompt.split("\n\n").filter(|p| !NOTES.iter().any(|n| p.starts_with(n))).collect();
    own.join("\n\n").trim().to_string()
}

/// Whether a turn with prompt `run` answers the very message `waited` held, all of them when it held
/// several: the person sent it again, or it was among those kept for a sign-in
/// ([`super::kept_messages::answer_prompt`]), held at a budget ([`budget_retry_prompt`]) or held at a
/// usage limit.
pub(super) fn answers_it(run: &str, waited: &str) -> bool {
    let (own, kept) = (without_notes(run), held_messages(run));
    let held = own.strip_prefix(&super::kept_messages::answer_prompt("")).or_else(|| own.strip_prefix(&budget_retry_prompt("")));
    let one = |old: &String| own == *old || kept.contains(old) || held.is_some_and(|held| format!("\n\n{held}\n\n").contains(&format!("\n\n{old}\n\n")));
    let old = held_messages(waited);
    if old.is_empty() { one(&without_notes(waited)) } else { old.iter().all(one) }
}

/// The usage-limit retry among `dropped` that a turn with prompt `run` left behind. `None` when
/// that turn answers the same message, and beside a busy browser's retry, which has its own line.
fn left_behind<'a>(dropped: &'a [ParkedTurn], run: &str) -> Option<&'a ParkedTurn> {
    if dropped.iter().any(|p| super::busy_retry::retries_of(&p.reason).is_some()) {
        return None;
    }
    dropped.iter().find(|p| p.reason == USAGE_LIMIT && !answers_it(run, &p.prompt))
}

/// A turn of `kwant` with this `prompt` got through and dropped what waited in its chat. When that
/// chat was told a usage limit's retry would come, it says once that it won't. A budget hold has
/// its own card. `older`: the turn is the run of one that waited itself, so what it dropped is newer.
pub(super) async fn after_drop(scope: &TurnScope, kwant: &Kwant, dropped: &[ParkedTurn], prompt: &str, older: bool) {
    let Some(p) = left_behind(dropped, prompt) else {
        return;
    };
    // A turn that saves no failure notice can have set it: then nobody was promised anything
    let said = scope.state.db.bot_said_since(&scope.context_id(kwant), &kwant.name, p.created_at).await.unwrap_or_default();
    if !said.iter().any(|t| is_promise(t)) {
        return;
    }
    let text = if older { went_back_note(&kwant.name) } else { dropped_note(&kwant.name) };
    let note = scope.message("system", "kwnt", text);
    scope.save(&note, Some(serde_json::json!({"kind": "limit_retry_dropped"}))).await;
    tracing::info!(kwant = %kwant.id, parked = %p.id, older, "another turn dropped the usage limit's retry");
}

/// Runs the parked turns due by `now`, each once. Returns how many it started.
pub async fn run_due(state: &AppState, now: DateTime<Utc>) -> usize {
    let Ok(due) = state.db.take_due_parked(now).await else {
        return 0;
    };
    let mut started = 0;
    for p in due {
        if retry(state, &p).await {
            started += 1;
        }
        let _ = state.db.set_parked_status(&p.id, "done").await;
        if let Some(d) = &p.delegation_id {
            emit_delegation(state, d).await;
        }
    }
    started
}

/// Test hook: one no-tools turn (`TurnOpts::no_tools`, as a Dev mode card or an idea take runs)
/// for `kwant_id` in its direct chat. Returns the reply, or the failure text.
#[doc(hidden)]
pub async fn no_tools_turn_for_tests(state: &AppState, kwant_id: &str, prompt: &str) -> Result<String, String> {
    let kwant = state.db.get_kwant(kwant_id).await.ok().flatten().ok_or("no such bot")?;
    let job = state.turns.start_job([kwant.id.clone()]);
    let scope = scope_for(state, &kwant, None, None, &job, 0).await?;
    let mut opts = TurnOpts::default();
    opts.no_tools = true;
    try_kwant_turn(&scope, &kwant, prompt.to_string(), opts).await
}

async fn retry(state: &AppState, p: &ParkedTurn) -> bool {
    // Parked before its channel was archived: it is over. A failed read retries: the turn's own
    // gate refuses an archived channel without dropping anything
    if super::channel_archive::read_archived(state, p.channel_id.as_deref()).await == Some(true) {
        return false;
    }
    if let Some(d) = &p.delegation_id {
        let budget = p.reason == "bot_budget";
        // The turn after the person's late answer: it goes on with that answer, not with the task
        let answer = p.late_answer().map(|a| if budget { budget_retry_prompt(a) } else { retry_prompt(a) });
        return super::delegation::retry_parked_for(state, d, budget, answer).await;
    }
    // A row from an older kwant in an outside person's thread: it doesn't say which options its
    // turn had, so it is over. After a limit or a busy browser that person already had an answer;
    // after a restart they had none
    if super::outsider_turns::is_outsiders_thread(state, p.thread_id.as_deref()).await {
        tracing::info!(kwant = %p.kwant_id, parked = %p.id, reason = %p.reason, "a parked turn in an outside person's thread isn't run again");
        if p.reason == RESTART {
            Box::pin(super::outsider_turns::no_answer(state, &p.kwant_id, p.thread_id.as_deref(), Some(&p.prompt))).await;
        }
        return false;
    }
    let Ok(Some(kwant)) = state.db.get_kwant(&p.kwant_id).await else {
        return false;
    };
    let context = p.channel_id.clone().or_else(|| p.thread_id.clone()).unwrap_or_else(|| kwant.id.clone());
    let job = state.turns.start_job([context, p.id.clone()]);
    let Ok(scope) = scope_for(state, &kwant, p.channel_id.clone(), p.thread_id.clone(), &job, p.depth).await else {
        return false;
    };
    let budget = p.reason == "bot_budget";
    let restart = p.reason == RESTART;
    // 0.9.5: a busy-browser retry (see [`super::busy_retry`]); its count rides on the reason
    let busy = super::busy_retry::retries_of(&p.reason);
    let results = p.marks & RESULTS_TURN != 0;
    let nothing_on = p.marks & HANDS_NOTHING_ON != 0;
    // A restart's continuation and a busy-browser retry said so in the chat when they were parked
    if !restart && busy.is_none() {
        let text = if budget {
            format!("{} can start new work again: running the message it held.", kwant.name)
        } else {
            format!("The usage limit has reset: retrying {}'s turn once.", kwant.name)
        };
        let note = scope.message("system", "kwnt", text);
        scope.save(&note, None).await;
    }
    let prompt = if budget {
        budget_retry_prompt(&p.prompt)
    } else if restart || busy.is_some() {
        p.prompt.clone()
    } else {
        retry_prompt(&p.prompt)
    };
    tracing::info!(kwant = %kwant.id, parked = %p.id, reason = %p.reason, "retrying a parked turn");
    let waited = Arc::new(p.clone());
    tokio::spawn(async move {
        let _job = job;
        // Read before the run: its own reply isn't part of what was there
        let msgs = scope.state.db.list_messages(&scope.context_id(&kwant), 100).await.unwrap_or_default();
        let asked = asked_of(&waited, &msgs);
        let spoken = spoken_before(&waited, &kwant, &scope.teammates, &msgs);
        // As after the person's own message: a team lead's push waits for the hand-offs it starts
        let gate = (!nothing_on && is_team_channel_lead(&scope, &kwant).await).then(Gate::new);
        let mut opts = TurnOpts::default();
        opts.mention_push = gate.as_ref().map(Gate::slot);
        opts.retried = true;
        opts.waited = waits_again(&waited).then(|| waited.clone());
        opts.resumed_after_restart = restart;
        opts.busy_retries = busy.unwrap_or(0);
        // The lead still hears its teammates' results: its `Done:` recaps them, as it would have then
        opts.lead_resume = results;
        opts.hands_nothing_on = nothing_on;
        // One that failed, was stopped or waits again without a reply hands nothing on
        let Ok(reply) = try_kwant_turn(&scope, &kwant, prompt, opts).await else {
            return;
        };
        // A thread is one bot's own conversation: nobody to hand it on to
        if scope.thread_id.is_some() || scope.cancel_token.is_cancelled() {
            return;
        }
        // Like any reply in a chat: its @mentions hand work on (a lead's "@Writer, please draft it"
        // after a wait used to end here, and nobody started)
        if !nothing_on {
            let handed = run_handoffs_boxed(&scope, &spoken, &[(kwant.clone(), reply)], &asked).await;
            if let Some(gate) = gate {
                gate.handed(handed);
            }
            super::asks::consolidate(&scope).await;
        }
        super::stage_engine::start_next(&scope, &kwant).await;
    });
    true
}

/// Whether the run of a turn that `waited` waits once more when it meets a usage limit: only after its
/// first wait for one. A budget's, a restart's or a busy browser's run doesn't.
fn waits_again(waited: &ParkedTurn) -> bool {
    waited.reason == USAGE_LIMIT && waited.marks & SECOND_WAIT == 0
}

/// What was asked in the turn that `waited`, for the hand-offs of its run: the messages it held, as
/// they were sent, without a turn of kwant's that a budget held with them. Else (only kwant's own) what
/// the person had asked in the chat by then. A "thanks!" they sent during the wait is neither, so it
/// doesn't keep the hand-offs from starting.
fn asked_of(waited: &ParkedTurn, msgs: &[Message]) -> String {
    let held = held_messages(&waited.prompt);
    let is_all_of = |text: &str, part: &str| !text.is_empty() && part.strip_prefix(text).is_some_and(|rest| rest.is_empty() || rest.starts_with("\n\n"));
    let sent = |part: &String| {
        let m = msgs.iter().rev().find(|m| m.sender_role == "user" && is_all_of(m.text.trim(), part))?;
        Some(super::delegation::as_asked(m, part.clone()))
    };
    let asked: Vec<String> = held.iter().filter_map(sent).collect();
    if !asked.is_empty() {
        return asked.join("\n\n");
    }
    super::human_steps::asked_besides_steps(until(waited, msgs)).unwrap_or_else(|| held.join("\n\n"))
}

/// The messages in the prompt of a turn that waited, each without kwant's notes: one, or all that a
/// budget or a usage limit held.
fn held_messages(prompt: &str) -> Vec<String> {
    let (budget, sign_in) = (budget_retry_prompt(""), super::kept_messages::answer_prompt(""));
    let mut held = request(prompt);
    while let Some(rest) = held.strip_prefix(&budget).or_else(|| held.strip_prefix(&sign_in)) {
        held = request(rest);
    }
    held.split(&between()).map(without_notes).filter(|part| !part.is_empty()).collect()
}

/// Who took part in the request of the turn that `waited` before it ran again, `kwant` first: who
/// wrote in it, and whom `kwant` itself had handed work to. A reply that only credits one of them
/// ("@Writer wrote it") starts nobody, as when the turn didn't wait. What came after the person's next
/// message is another request.
fn spoken_before(waited: &ParkedTurn, kwant: &Kwant, teammates: &[Kwant], msgs: &[Message]) -> Vec<String> {
    let names: Vec<&str> = teammates.iter().map(|k| k.name.as_str()).collect();
    let from = until(waited, msgs).iter().rposition(|m| m.sender_role == "user").map_or(0, |i| i + 1);
    let mut spoken = vec![kwant.id.clone()];
    for m in msgs[from..].iter().take_while(|m| m.sender_role != "user").filter(|m| m.sender_role == "kwant") {
        if m.sender_id == kwant.name {
            spoken.extend(crate::router::handoff_mentions(&m.text, &names).targets.into_iter().map(|i| teammates[i].id.clone()));
        } else {
            spoken.extend(teammates.iter().filter(|k| k.name == m.sender_id).map(|k| k.id.clone()));
        }
    }
    let mut seen = std::collections::HashSet::new();
    spoken.retain(|id| seen.insert(id.clone()));
    spoken
}

/// The messages (oldest first) that were in the chat when the turn began to wait.
fn until<'a>(waited: &ParkedTurn, msgs: &'a [Message]) -> &'a [Message] {
    let end = msgs.iter().rposition(|m| m.created_at.is_some_and(|at| at <= waited.created_at)).map_or(0, |i| i + 1);
    &msgs[..end]
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn the_retry_line_is_on_the_persons_clock() {
        // limit-stop-says-so: "retry this once at 01:09 UTC" next to "out until 02:09 CET" was one
        // screen in two zones. retry_line_for takes local_tz's zone, the one clock_text uses.
        let now = Utc.with_ymd_and_hms(2026, 11, 3, 7, 0, 0).unwrap();
        let at = Utc.with_ymd_and_hms(2026, 11, 3, 8, 0, 0).unwrap();
        let line = |tz: &str| retry_line(at, now, &retry_zone(tz.to_string()));
        assert_eq!(line("Europe/Ljubljana"), "⏳ kwnt will retry this once at 09:00 (in about 60 min), when the limit resets.");
        let summer = Utc.with_ymd_and_hms(2026, 7, 3, 8, 0, 0).unwrap();
        assert_eq!(
            retry_line(summer, summer - chrono::Duration::hours(3), &retry_zone("Europe/Ljubljana".into())),
            "⏳ kwnt will retry this once at 10:00 (in about 3 h), when the limit resets."
        );
        // A UTC host zone, or one that can't be read, stays honest: UTC, labelled UTC
        for tz in ["UTC", "Etc/UTC", " Etc/UTC ", "GMT", "Not/AZone", ""] {
            assert_eq!(line(tz), "⏳ kwnt will retry this once at 08:00 UTC (in about 60 min), when the limit resets.", "{tz:?}");
        }
        assert_eq!(retry_zone("Asia/Tokyo".into()), "Asia/Tokyo");
    }

    #[test]
    fn a_promise_is_told_from_other_words() {
        let now = Utc.with_ymd_and_hms(2026, 11, 3, 7, 0, 0).unwrap();
        let line = retry_line(now + chrono::Duration::hours(1), now, "Europe/Ljubljana");
        for text in [format!("⚠️ Ann's account is out of usage.\n\n{line}"), format!("Out.\n\n{ALREADY_SET}"), crate::server::profile_turn::all_out_line("09:00 CET")] {
            assert!(is_promise(&text), "{text}");
        }
        // a-limit-names-its-day: with the day, and with what one can do after it
        use crate::server::profile_turn::{all_out_line, all_out_no_promise, ADD_ACCOUNT_HINT};
        let (kept, not) = (all_out_line("Mon 4 Jan, 15:00 CET"), all_out_no_promise("Mon 4 Jan, 15:00 CET"));
        for text in [&kept, &format!("{kept} {ADD_ACCOUNT_HINT}")] {
            assert!(is_promise(text), "{text}");
        }
        for text in [&not, &format!("{not} {ADD_ACCOUNT_HINT}"), &format!("{kept} Something else."), ADD_ACCOUNT_HINT] {
            assert!(!is_promise(text), "{text}");
        }
        for text in ["Every model is out until 09:00 CET.", "⚠️ Ann's account is out of usage.", "Done.", "", &format!("It said: {line}\n\nWhat now?")] {
            assert!(!is_promise(text), "{text}");
        }
    }

    fn waited(reason: &str, prompt: &str) -> ParkedTurn {
        let at = Utc.with_ymd_and_hms(2026, 11, 3, 7, 0, 0).unwrap();
        ParkedTurn {
            id: "p1".into(),
            kwant_id: "ann".into(),
            channel_id: None,
            direct_kwant_id: Some("ann".into()),
            thread_id: None,
            delegation_id: None,
            depth: 0,
            prompt: prompt.into(),
            retry_at: at,
            status: "dropped".into(),
            created_at: at,
            reason: reason.into(),
            marks: 0,
        }
    }

    #[test]
    fn the_same_message_again_leaves_nothing_behind() {
        let routed = format!("Plan my week\n\n{} kwnt picked you for this message.)", crate::drivers::ROUTING_NOTE);
        let kept = super::super::kept_messages::answer_prompt;
        for (newer, held) in [
            ("Plan my week".to_string(), "Plan my week".to_string()),
            // Sent again in a channel: only one of the two was routed by its words
            ("Plan my week".into(), routed.clone()),
            (routed.clone(), "Plan my week".into()),
            ("eu".into(), "eu\n\n(kwant: the push goes ahead now.)".into()),
            // A routine AutoFix runs again
            ("Plan my week\n\n[AutoFix] This is attempt 2 of 3 (strategy retry_same). The last attempt failed: out of usage.\nNo external calls are recorded for this task yet.".into(), "Plan my week".into()),
            // Kept for a sign-in, alone or with the next message
            (kept("Plan my week"), routed.clone()),
            (kept("Plan my week\n\n[the person's next message, sent while still signed out]\n\nAnd book it"), "Plan my week".into()),
        ] {
            assert!(left_behind(&[waited(USAGE_LIMIT, &held)], &newer).is_none(), "{newer:?} / {held:?}");
        }
        let file = |id: &str| format!("Read this\n\n[Attached files]\n- a.pdf (application/pdf, 3 KB) id {id}");
        for (newer, held) in [
            ("Something else".to_string(), "Plan my week".to_string()),
            ("Plan my week, and hi to all".into(), "hi".into()),
            ("Look:\n\nhi".into(), "hi".into()),
            (kept("Something else"), "Plan my week".into()),
            (file("a2"), file("a1")),
        ] {
            assert!(left_behind(&[waited(USAGE_LIMIT, &held)], &newer).is_some(), "{newer:?} / {held:?}");
        }
    }

    #[test]
    fn a_run_again_is_told_by_the_request_it_holds() {
        use super::super::{busy_retry, restart_resume};
        let busy = |of: &str| busy_retry::prompt(&busy_retry::Step { tool: "browser_open".into(), args: r#"{"url":"a.com"}"#.into(), sends: false, ..Default::default() }, of);
        let restarted = |of: &str| {
            let t = crate::db::continuity::RunningTurn { prompt: Some(of.into()), ..Default::default() };
            restart_resume::prompt(&t).expect("continued")
        };
        let two = "Plan my week\n\nWith the gym";
        for run in [retry_prompt(two), busy(two), restarted(two), busy(&retry_prompt(two)), busy(&restarted(two)), retry_prompt(&format!("{two}\n\n(kwant: the push goes ahead now.)"))] {
            for held in [two.to_string(), busy(two)] {
                assert!(answers_it(&run, &held), "{run:?} / {held:?}");
            }
            for other in ["Plan my week", "With the gym", "Something else"] {
                assert!(!answers_it(&run, other) && !answers_it(&run, &busy(other)), "{run:?} / {other:?}");
            }
        }
        // A budget hold can carry several messages
        let held = budget_retry_prompt(&format!("Book it\n\n[another message arrived while the bot was paused]\n\n{two}"));
        assert!(answers_it(&held, two) && answers_it(&held, "Book it") && !answers_it(&held, "Something else"));
    }

    fn bot(name: &str) -> Kwant {
        serde_json::from_value(serde_json::json!({
            "id": name.to_lowercase(), "name": name, "title": "Bot", "persona_prompt": "", "avatar_sprite": "architect", "driver_type": "api",
            "preferred_model": "auto", "temperature": 0.7, "max_tokens": 0, "level": 1, "turns_completed": 0
        }))
        .unwrap()
    }

    /// `(who, text, minutes)`: a message that long after the turn began to wait (before it: negative).
    fn chat(lines: &[(&str, &str, i64)]) -> Vec<Message> {
        let line = |(who, text, mins): &(&str, &str, i64)| {
            let role = match *who {
                "user" => "user",
                "kwnt" => "system",
                _ => "kwant",
            };
            let at = waited(USAGE_LIMIT, "").created_at + chrono::Duration::minutes(*mins);
            serde_json::from_value(serde_json::json!({"id": "m", "sender_role": role, "sender_id": who, "text": text, "tokens_used": 0, "created_at": at})).unwrap()
        };
        lines.iter().map(line).collect()
    }

    #[test]
    fn a_hand_off_after_a_wait_gets_the_persons_own_words() {
        let msgs = chat(&[("user", "Plan my week", -2), ("Ann", "⏳ I'll answer then", 0), ("user", "thanks!", 5)]);
        let asked = |prompt: &str| asked_of(&waited(USAGE_LIMIT, prompt), &msgs);
        assert_eq!(asked("Plan my week"), "Plan my week", "not the thanks sent since");
        let routed = format!("Plan my week\n\n{} kwnt picked you for this message.)", crate::drivers::ROUTING_NOTE);
        assert_eq!(asked(&routed), "Plan my week");
        let file = "Plan my week\n\n[Attached files]\n- a.pdf (application/pdf, 3 KB) id a1";
        assert_eq!(asked(file), file, "with the files they sent");
        let both = "Plan my week\n\n[another message arrived while the bot was paused]\n\nthanks!";
        assert_eq!(asked(both), "Plan my week\n\nthanks!", "every message a budget held");
        // A turn kwant started: what the person had asked by then, never kwant's own prompt
        assert_eq!(asked("Ben finished the task you delegated (“Book it”)."), "Plan my week");
        assert_eq!(asked("Plan my weekend"), "Plan my week", "only a whole message is theirs");
        // A budget held a turn of kwant's with their message: only theirs, whichever came first
        let results = "Ben finished the task you delegated (“Book it”).\n\nCheck each result against what the user asked.";
        for held in [format!("Plan my week\n\n{ANOTHER}\n\n{results}"), format!("{results}\n\n{ANOTHER}\n\nPlan my week")] {
            assert_eq!(asked(&budget_retry_prompt(&held)), "Plan my week", "{held}");
        }
    }

    #[test]
    fn an_older_thanks_doesnt_stand_in_for_what_was_asked() {
        let mut msgs = chat(&[("user", "Build the page", -9), ("user", "thanks!", -5)]);
        // Held at the budget, and its run was cut off or met a busy browser
        let step = super::super::busy_retry::Step { tool: "browser_open".into(), args: "{}".into(), sends: false, ..Default::default() };
        let again = super::super::busy_retry::prompt(&step, &budget_retry_prompt("Build the page"));
        assert_eq!(asked_of(&waited("browser_busy_1", &again), &msgs), "Build the page");
        // A bot sent it through the chat API: its words count, framed as that bot's
        msgs[0].meta = Some(r#"{"sent_by_bot":true,"sent_by_bot_name":"Zoe"}"#.into());
        let asked = asked_of(&waited(USAGE_LIMIT, "Build the page"), &msgs);
        assert!(asked.contains("Build the page") && asked != "Build the page", "{asked}");
    }

    #[test]
    fn who_took_part_before_the_wait_is_known() {
        let (ann, all) = (bot("Ann"), [bot("Ann"), bot("Ben"), bot("Cat"), bot("Dan")]);
        let spoken = |lines: &[(&str, &str, i64)]| spoken_before(&waited(USAGE_LIMIT, "x"), &ann, &all, &chat(lines));
        assert_eq!(spoken(&[("Ben", "Old news", -9), ("user", "Plan my week", -2), ("kwnt", "@Cat", 0)]), ["ann"]);
        // Ben reported; Ann's first reply had asked Cat; the person's next message starts nothing over
        let lines = [("user", "Plan my week", -5), ("Ann", "@Cat please draft it", -4), ("Ben", "Built.", -3), ("user", "thanks!", 5), ("Ben", "Welcome.", 6)];
        assert_eq!(spoken(&lines), ["ann", "cat", "ben"]);
        assert_eq!(spoken(&[]), ["ann"]);
        // Ben answered something else during the wait: he can still be asked for this
        assert_eq!(spoken(&[("user", "Plan my week", -2), ("user", "@Ben what's the weather?", 60), ("Ben", "Sunny.", 61)]), ["ann"]);
        // A busy browser's first reply went on at once: who answered it has spoken
        assert_eq!(spoken(&[("user", "Plan my week", -2), ("Ann", "@Ben please build it", -1), ("Cat", "Drawn.", 1)]), ["ann", "ben", "cat"]);
    }

    /// every-promised-answer-is-kept: a usage limit's row holds several messages too.
    #[test]
    fn a_retry_of_several_messages_asks_for_an_answer_to_each() {
        let three = ["Check the first game", "Plan my week\n\nWith the gym", "And the weather?"];
        let row = three.join(&between());
        let run = retry_prompt(&row);
        assert!(run.starts_with("[kwnt is retrying your last turn") && run.contains("Answer every one of them") && run.ends_with(&row), "{run}");
        assert!(!retry_prompt(three[1]).contains("Answer every one"), "one message: as before");
        assert_eq!(held_messages(&run), three);
        // The run answers each of them, also when it holds them for another reason in between
        for held in three.iter().map(|m| m.to_string()).chain([row.clone(), three[1..].join(&between())]) {
            assert!(answers_it(&run, &held) && answers_it(&row, &held) && answers_it(&budget_retry_prompt(&row), &held), "{held}");
        }
        for other in ["With the gym", "Something else"] {
            assert!(!answers_it(&run, other), "{other}");
        }
        // One of them sent again isn't an answer to the others: the chat says what is left
        let left = |run: &str| left_behind(&[waited(USAGE_LIMIT, &row)], run).is_some();
        assert!(left(three[0]) && left("Something else") && !left(&run));
        // The same message with a note of kwant's around it is the same message
        let routed = format!("And the weather?\n\n{} kwnt picked you for this message.)", crate::drivers::ROUTING_NOTE);
        assert!(answers_it(&row, &routed));
        let msgs = chat(&[("user", three[1], -2), ("user", three[2], 5), ("user", "thanks!", 9)]);
        assert_eq!(asked_of(&waited(USAGE_LIMIT, &row), &msgs), format!("{}\n\n{}", three[1], three[2]), "the person's own ones, for the hand-offs");
    }

    #[test]
    fn only_the_first_wait_for_a_limit_has_a_second() {
        let waits = |reason: &str, marks: i64| waits_again(&ParkedTurn { marks, ..waited(reason, "Plan my week") });
        assert!(waits(USAGE_LIMIT, 0) && waits(USAGE_LIMIT, RESULTS_TURN | HANDS_NOTHING_ON));
        assert!(!waits(USAGE_LIMIT, SECOND_WAIT) && !waits(USAGE_LIMIT, SECOND_WAIT | RESULTS_TURN));
        for reason in ["bot_budget", RESTART, "browser_busy_1", "browser_busy_2"] {
            assert!(!waits(reason, 0), "{reason}");
        }
    }

    #[test]
    fn the_line_about_a_newer_message_says_which_one_is_left() {
        assert_eq!(
            went_back_note("Ann"),
            "Ann went back to an earlier message here, so the newer one isn't tried again by itself. Ask Ann if you still need it."
        );
    }

    #[test]
    fn only_a_limit_retry_alone_is_left_behind() {
        let limit = waited(USAGE_LIMIT, "Plan my week");
        for reason in ["bot_budget", RESTART, "browser_busy_1", "browser_busy_2"] {
            assert!(left_behind(&[waited(reason, "Plan my week")], "Something else").is_none(), "{reason}");
        }
        // Both dropped at once: the busy step's line is the one line
        assert!(left_behind(&[limit.clone(), waited("browser_busy_1", "Read it")], "Something else").is_none());
        assert_eq!(left_behind(&[waited("bot_budget", "Read it"), limit.clone()], "Something else"), Some(&limit));
    }
}
