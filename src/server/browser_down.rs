//! browser-outage-cause: which unwatched work stopped because the bot browser was down, from the
//! error its own browser calls got, never from the bot's text.
//!
//! A turn that works for a routine run (its meta carries [`super::scheduler::ROUTINE_RUN_KEY`])
//! is watched under that run's id for as long as it runs ([`watch`]); so are the run's busy
//! retries and its automatic continuation, which carry the same meta. Each browser call the turn
//! makes through `continuity::call_browser_tool` (or the screenshot tool) records how the browser
//! answered ([`note`]): down when its page was refused as unavailable while nothing answers at the
//! browser's address ([`crate::sandbox::service::BrowserService::down_since`]), up otherwise. The
//! last call wins: a run whose browser came back before it ended isn't marked. The scheduler reads
//! the mark once the run ended ([`take`]) and stores `routine_runs.cause = 'browser_down'` when
//! the run ended not-ok.
//!
//! It also says when the browser goes down and comes back: [`say_if_changed`] sends
//! `sandbox_status` with `down_since` when that flips, and [`watch_until_back`] keeps asking a
//! VM browser that is down, so the "browser is back" event comes even when nobody opens a page.

use crate::drivers::events::RuntimeEvent;
use super::AppState;
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// How often a VM browser that is down is asked again (see [`watch_until_back`]).
pub const WATCH_EVERY: Duration = Duration::from_secs(30);

#[derive(Default)]
struct Marks {
    /// Live turn id -> the run it works for.
    turns: HashMap<String, String>,
    /// Run id -> whether its last browser call found the browser down.
    runs: HashMap<String, bool>,
    /// Teams that heard the browser went down, told again when it is back.
    teams: HashSet<String>,
    /// Whether a [`watch_until_back`] loop is running.
    watching: bool,
}

fn marks() -> &'static Mutex<Marks> {
    static MARKS: OnceLock<Mutex<Marks>> = OnceLock::new();
    MARKS.get_or_init(Default::default)
}

fn lock() -> std::sync::MutexGuard<'static, Marks> {
    marks().lock().unwrap_or_else(|e| e.into_inner())
}

/// Forgets the turn when dropped (the turn ended however it ended).
#[must_use]
pub struct Watched(String);

impl Drop for Watched {
    fn drop(&mut self) {
        lock().turns.remove(&self.0);
    }
}

/// Counts the turn's browser calls toward `run_id`'s mark while the guard lives.
pub fn watch(turn_id: &str, run_id: &str) -> Watched {
    lock().turns.insert(turn_id.to_string(), run_id.to_string());
    Watched(turn_id.to_string())
}

/// Records how one of the turn's browser calls went: `down` when the browser didn't answer at
/// all. A turn that works for no run is ignored.
pub fn note(turn_id: &str, down: bool) {
    if turn_id.is_empty() {
        return;
    }
    let mut marks = lock();
    if let Some(run) = marks.turns.get(turn_id).cloned() {
        marks.runs.insert(run, down);
    }
}

/// Whether the run's last browser call found the browser down. Forgets it.
pub fn take(run_id: &str) -> bool {
    lock().runs.remove(run_id).unwrap_or(false)
}

/// The `sandbox_status` event for a team as the browser is now.
pub fn status_event(state: &AppState, team_id: &str) -> RuntimeEvent {
    let down_since = state.browser_service.down_since();
    RuntimeEvent::SandboxStatusChanged {
        team_id: team_id.to_string(),
        container_name: "browser-service".into(),
        is_running: down_since.is_none(),
        down_since: down_since.map(super::away::rfc3339),
    }
}

/// After a call that asked the browser: when whether it is down changed since `was_down`, says so
/// to `team_id` (`sandbox_status` with `down_since`); when it is back, also to every team that
/// heard it went down. A VM browser that went down is watched until it is back.
pub fn say_if_changed(state: &AppState, team_id: &str, was_down: bool) {
    let down = state.browser_service.down_since().is_some();
    if down == was_down {
        return;
    }
    let teams: Vec<String> = {
        let mut marks = lock();
        if down {
            marks.teams.insert(team_id.to_string());
            vec![team_id.to_string()]
        } else {
            let mut teams: Vec<String> = marks.teams.drain().collect();
            if !teams.iter().any(|t| t == team_id) {
                teams.push(team_id.to_string());
            }
            teams
        }
    };
    for team in &teams {
        let _ = state.event_sender.send(status_event(state, team));
    }
    if down {
        watch_until_back(state);
    }
}

/// F3: on a switch of browser (mode, or local Chrome's window), which drops every connection and
/// forgets the old browser's outage: tells `teams` (those with a connection) and every team that
/// heard the browser went down, once each, that their connection is gone
/// (`is_running: false`) with `down_since` as it now is (null after a switch).
pub fn say_switched(state: &AppState, teams: impl IntoIterator<Item = String>) {
    let mut teams: std::collections::BTreeSet<String> = teams.into_iter().collect();
    teams.extend(lock().teams.drain());
    let down_since = state.browser_service.down_since().map(super::away::rfc3339);
    for team_id in teams {
        let _ = state.event_sender.send(RuntimeEvent::SandboxStatusChanged {
            team_id,
            container_name: "browser-service".into(),
            is_running: false,
            down_since: down_since.clone(),
        });
    }
}

/// While the VM browser is down, asks it again every [`WATCH_EVERY`] (the status check's own
/// ping), so it is noticed back and said (`sandbox_status`, `down_since: null`) without anyone
/// opening a page. One loop at a time; it ends once the browser answers, or when the computer
/// is switched to local Chrome (whose own checks start it on demand), which forgets the outage
/// and says it over (F3).
pub fn watch_until_back(state: &AppState) {
    {
        let mut marks = lock();
        if marks.watching {
            return;
        }
        marks.watching = true;
    }
    let state = state.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(WATCH_EVERY).await;
            if state.browser_service.down_since().is_none() {
                break;
            }
            if state.browser_service.mode() == crate::sandbox::computer::ComputerMode::Local {
                // F3: local Chrome is started on demand, so it isn't watched; the outage is
                // forgotten and said over, so nothing stays hidden as "browser down"
                state.browser_service.forget_down();
                break;
            }
            let _ = state.browser_service.ping().await;
            if state.browser_service.down_since().is_none() {
                break;
            }
        }
        lock().watching = false;
        // Whoever brought it back may have said so already; the teams left haven't heard
        let teams: Vec<String> = lock().teams.drain().collect();
        if state.browser_service.down_since().is_none() {
            for team in &teams {
                let _ = state.event_sender.send(status_event(&state, team));
            }
        } else {
            lock().teams.extend(teams);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_runs_mark_is_its_last_browser_call() {
        let run = format!("run-{}", uuid::Uuid::new_v4());
        let turn = format!("turn-{}", uuid::Uuid::new_v4());
        {
            let _w = watch(&turn, &run);
            note(&turn, true);
            note(&turn, false);
            note(&turn, true);
        }
        // the turn ended: later notes for it count for nothing
        note(&turn, false);
        assert!(take(&run), "the last call found the browser down");
        assert!(!take(&run), "taken once");

        let back = format!("run-{}", uuid::Uuid::new_v4());
        let retry = format!("turn-{}", uuid::Uuid::new_v4());
        let first = format!("turn-{}", uuid::Uuid::new_v4());
        {
            let _w = watch(&first, &back);
            note(&first, true);
        }
        {
            // a busy retry of the same run: the browser answered this time
            let _w = watch(&retry, &back);
            note(&retry, false);
        }
        assert!(!take(&back), "the browser came back before the run ended");
    }

    #[test]
    fn a_turn_for_no_run_marks_nothing() {
        let run = format!("run-{}", uuid::Uuid::new_v4());
        let watched = format!("turn-{}", uuid::Uuid::new_v4());
        let other = format!("turn-{}", uuid::Uuid::new_v4());
        let _w = watch(&watched, &run);
        note(&other, true);
        note("", true);
        assert!(!take(&run), "only the run's own turns mark it");
    }
}
