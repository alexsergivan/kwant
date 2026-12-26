//! missed-routine-runs-after-sign-in: a scheduled run that comes due while nothing in its space can
//! run because a sign-in was lost waits instead of failing, and runs once when an account works
//! again. Its first held time is one skipped History row and one notice; later times add nothing.
//!
//! Only a run that hasn't started is ever held, so nothing a run did can happen twice. Runs started
//! by hand, by a web call or by new mail aren't held: they answer as before.

use super::continuity::{notify, Notification};
use super::{profile_turn, AppState};
use crate::db::continuity::{RoutineRow, RoutineRun};
use crate::db::models::LlmProfile;
use crate::db::spaces::SpaceId;
use crate::routines::Schedule;
use std::collections::{HashMap, HashSet};

/// The History note of the one late run.
pub const LATE_NOTE: &str = "Ran late: it was waiting for an account that works.";

/// The schedule of a routine that runs only once, for its held row: by the time it is held, the
/// scheduler has already turned such a routine off, so `enabled` no longer says it is wanted.
pub fn one_time(routine: &RoutineRow) -> Option<&str> {
    let once = matches!(serde_json::from_str(&routine.schedule), Ok(Schedule::Once { .. }));
    once.then_some(routine.schedule.as_str())
}

/// Whether a held time should still run: a repeating routine is still on, and a one-time routine
/// (`held`: its schedule then) wasn't given another time since.
pub fn still_wanted(routine: &RoutineRow, held: Option<&str>) -> bool {
    match held {
        Some(schedule) => routine.schedule == schedule,
        None => routine.enabled && one_time(routine).is_none(),
    }
}

/// Why a held routine waits, for its History row and its notice.
pub fn waiting_text(p: &LlmProfile, keyed: bool) -> String {
    if keyed {
        let (_, meta) = profile_turn::signed_out_notice("", p, true);
        let line = meta["line"].as_str().unwrap_or_default().trim_end_matches('.');
        return format!("{line}, so this routine is waiting. It runs once you update the key.");
    }
    let label = profile_turn::engine_label(p);
    let who = if p.kind == "system" { label } else { format!("The {label} account \"{}\"", p.name) };
    format!("{who} is signed out, so this routine is waiting. It runs once you sign in again.")
}

/// Why `routine` can't start now: nothing in its space can run a turn and signing in again fixes it.
/// The cheap questions come first, as every scheduled run waits for the answer: while an account is
/// known to work, or no sign-in was lost, nothing is checked that [`profile_turn::can_run`] would.
async fn lost(state: &AppState, routine: &RoutineRow) -> Option<String> {
    let kwant = state.db.get_kwant(&routine.kwant_id).await.ok().flatten()?;
    let space = SpaceId::new(&kwant.space_id);
    if profile_turn::pinned_to_custom(state, &kwant.preferred_model) || profile_turn::finish_first_checks(state, &space).await {
        return None;
    }
    profile_turn::lost_sign_in(state, &space).await?;
    match profile_turn::can_run(state, &space, &kwant.preferred_model).await {
        Err(profile_turn::Stuck::SignedOut(account, keyed)) => Some(waiting_text(&account, keyed)),
        _ => None,
    }
}

/// Holds a scheduled run that nothing can run now. `None`: not held, it starts. `Some(None)`: it
/// was held already, so this time adds nothing.
pub(super) async fn hold(state: &AppState, routine: &RoutineRow) -> Option<Option<RoutineRun>> {
    let why = lost(state, routine).await?;
    match state.db.hold_sign_in_routine(&routine.id, one_time(routine)).await {
        Ok(true) => {}
        Ok(false) => return Some(None),
        Err(e) => {
            // Not kept, so it would never run: it starts and says what is wrong, as before
            tracing::warn!(error = %e, routine = %routine.id, "could not hold a routine for a sign-in");
            return None;
        }
    }
    let run = state.db.start_routine_run(&routine.id, "schedule", "skipped", Some(&why)).await.ok();
    let kwant_name = state.db.get_kwant(&routine.kwant_id).await.ok().flatten().map(|k| k.name).unwrap_or_default();
    let thread_id = match &routine.thread_id {
        Some(t) => state.db.get_thread(t).await.ok().flatten().map(|t| t.id),
        None => None,
    };
    notify(
        state,
        Notification {
            kind: "routine_failed",
            kwant_id: routine.kwant_id.clone(),
            kwant_name,
            channel_id: routine.channel_id.clone(),
            title: format!("Routine \"{}\" is waiting", routine.name),
            body: why,
            thread_id,
            card_id: None,
        },
    )
    .await;
    Some(run)
}

/// Scheduler pass: starts each waiting routine once when its bot can run a turn again, oldest
/// first, and forgets those that were turned off, deleted or archived meanwhile.
pub async fn release_due(state: &AppState) {
    let held = state.db.sign_in_held_routines().await.unwrap_or_default();
    if held.is_empty() || super::scheduler::off() {
        return;
    }
    let mut checked = HashSet::new();
    let mut can_run: HashMap<(String, String), bool> = HashMap::new();
    for (id, once) in held {
        // A database that can't be read decides nothing: the routine waits for the next pass
        let Ok(routine) = state.db.get_routine(&id).await else { continue };
        let Some(routine) = routine else {
            let _ = state.db.take_sign_in_routine(&id).await;
            continue;
        };
        let space = SpaceId::new(&routine.space_id);
        let (Ok(archived), Ok(moved)) = (state.db.space_archived(&space).await, state.db.space_moved_to(&space).await) else {
            continue;
        };
        let channel_gone = match routine.channel_id.as_deref() {
            Some(c) => match state.db.channel_archived(c).await {
                Ok(gone) => gone,
                Err(_) => continue,
            },
            None => false,
        };
        if archived || channel_gone || !still_wanted(&routine, once.as_deref()) {
            let _ = state.db.take_sign_in_routine(&id).await;
            continue;
        }
        // Would only be skipped now, and then never run: it keeps waiting
        if moved.is_some()
            || state.running_routines.lock().await.contains(&id)
            || super::spend_stop::held(state, &routine.space_id).await.is_some()
        {
            continue;
        }
        let Ok(Some(kwant)) = state.db.get_kwant(&routine.kwant_id).await else { continue };
        if checked.insert(routine.space_id.clone()) {
            profile_turn::finish_first_checks(state, &space).await;
        }
        let key = (routine.space_id.clone(), kwant.preferred_model.clone());
        let ready = match can_run.get(&key) {
            Some(ready) => *ready,
            None => {
                let ready = profile_turn::can_run(state, &space, &kwant.preferred_model).await.is_ok();
                can_run.insert(key, ready);
                ready
            }
        };
        if ready && state.db.take_sign_in_routine(&id).await.unwrap_or(false) {
            tracing::info!(routine = %id, "a routine that waited for a sign-in starts");
            super::scheduler::start_run_noted(state, routine, "schedule", Some(LATE_NOTE)).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(kind: &str, name: &str) -> LlmProfile {
        serde_json::from_value(serde_json::json!({
            "id": "p", "space_id": "s", "name": name, "engine": "claude", "kind": kind, "home_dir": null,
            "priority": 1, "enabled": true, "is_default": false, "created_at": "2026-12-25T00:00:00Z",
        }))
        .unwrap()
    }

    #[test]
    fn the_waiting_sentence_names_the_account_and_what_to_do() {
        assert_eq!(
            waiting_text(&account("system", "This machine"), false),
            "Claude is signed out, so this routine is waiting. It runs once you sign in again."
        );
        assert_eq!(
            waiting_text(&account("cli_home", "Work"), false),
            "The Claude account \"Work\" is signed out, so this routine is waiting. It runs once you sign in again."
        );
        assert_eq!(
            waiting_text(&account("system", "This machine"), true),
            "The Claude key on this computer no longer works, so this routine is waiting. It runs once you update the key."
        );
    }
}
