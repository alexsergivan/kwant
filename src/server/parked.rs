//! Turns a usage limit stopped before the bot did anything visible are parked until the limit
//! resets, then run once more (the retry never parks again). The scheduler runs due ones; they're
//! kept in the database, so a restart in between doesn't lose them.

use super::routes::{scope_for, try_kwant_turn, TurnOpts, TurnScope};
use super::AppState;
use crate::db::models::Kwant;
use crate::db::parked::{NewParkedTurn, ParkedTurn};
use chrono::{DateTime, Utc};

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

/// Parks the turn that just hit a usage limit, if it can be retried: not already a retry, a
/// discussion round, a no-tools turn or one with its own approval options (`no_park`, see
/// `TurnOpts::no_park`), and in a chat the retry can find again that isn't an outside person's.
/// Returns the line for the notice.
pub(super) async fn park(
    scope: &TurnScope,
    kwant: &Kwant,
    prompt: &str,
    no_park: bool,
    delegation_id: Option<String>,
    retry_at: Option<DateTime<Utc>>,
) -> Option<String> {
    park_for(scope, kwant, prompt, no_park, delegation_id, retry_at, USAGE_LIMIT).await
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
/// [`super::bot_budget`]). Budget holds keep every message in the chat (appended, oldest first).
pub(super) async fn park_for(
    scope: &TurnScope,
    kwant: &Kwant,
    prompt: &str,
    no_park: bool,
    delegation_id: Option<String>,
    retry_at: Option<DateTime<Utc>>,
    reason: &'static str,
) -> Option<String> {
    let at = retry_at?;
    if !can_park(scope, kwant, no_park, delegation_id.as_deref()).await {
        return None;
    }
    let row = scope
        .state
        .db
        .park_turn(&NewParkedTurn {
            kwant_id: kwant.id.clone(),
            channel_id: scope.channel_id.clone(),
            direct_kwant_id: scope.kwant_id.clone(),
            thread_id: scope.thread_id.clone(),
            delegation_id,
            depth: scope.delegation_depth,
            prompt: prompt.to_string(),
            retry_at: at,
            reason,
        })
        .await
        .ok()?;
    let budget = reason == "bot_budget";
    let Some(row) = row else {
        return Some(if budget {
            "⏳ Held with the earlier message: it runs when the bot can start new work again.".into()
        } else {
            ALREADY_SET.into()
        });
    };
    if budget {
        tracing::info!(kwant = %kwant.id, parked = %row.id, "turn held: the bot is paused at its monthly budget");
        scope.state.scheduler_wake.notify_one();
        return Some(format!("⏳ Held: it runs when {} can start new work again.", kwant.name));
    }
    tracing::info!(kwant = %kwant.id, parked = %row.id, retry_at = %at, "turn parked until the usage limit resets");
    scope.state.scheduler_wake.notify_one();
    if let Some(d) = &row.delegation_id {
        emit_delegation(&scope.state, d).await;
    }
    Some(retry_line_for(&scope.state, at).await)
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

/// The prompt a retried turn gets: the original request, marked as a retry.
pub fn retry_prompt(original: &str) -> String {
    format!(
        "[kwnt is retrying your last turn: a usage limit stopped it before you could reply, and the limit has reset]\n\n{original}"
    )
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

/// Whether a turn with prompt `run` answers the very message `waited` held: the person sent it
/// again, or it was among those kept for a sign-in ([`super::kept_messages::answer_prompt`]) or held
/// at a budget ([`budget_retry_prompt`]).
pub(super) fn answers_it(run: &str, waited: &str) -> bool {
    let (run, old) = (without_notes(run), without_notes(waited));
    let held = run.strip_prefix(&super::kept_messages::answer_prompt("")).or_else(|| run.strip_prefix(&budget_retry_prompt("")));
    run == old || held.is_some_and(|held| format!("\n\n{held}\n\n").contains(&format!("\n\n{old}\n\n")))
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
    tokio::spawn(async move {
        let _job = job;
        let mut opts = TurnOpts::default();
        opts.retried = true;
        opts.resumed_after_restart = restart;
        opts.busy_retries = busy.unwrap_or(0);
        let _ = try_kwant_turn(&scope, &kwant, prompt, opts).await;
    });
    true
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
