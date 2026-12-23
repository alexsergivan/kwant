//! kwant Life: kwant notices what's coming (a trip, a birthday, an appointment), prepares it, and
//! waits for the person's yes: Looks good, Change or Not now. Off by default, per space; nothing
//! here runs until a space turns Life on. Spec:
//! `/home/maus/shared/ship-software-safely/autonomy/kwant-life/spec.md` (the Lin review at its end
//! wins over the sections above it).
//!
//! Everything here sits behind the per-space `life` switch (spec §9). The parsers (`ics`, `vcard`)
//! are pure: they read text a source already fetched and never touch the network or the database.
//! `playbook` holds the life-playbook/1 format and its checker. The tables and their guards live
//! in [`crate::db::life`].

pub mod change;
pub mod composio;
pub mod data;
pub mod deps;
pub mod event_ics;
pub mod fact_names;
pub mod first_read;
pub mod geo;
pub mod grant;
pub mod ics;
pub mod key_guard;
pub mod moments;
pub mod people;
pub mod places;
pub mod nudge;
pub mod onboarding;
pub mod playbook;
pub mod pockets;
pub mod prepare;
pub mod runner;
pub mod reader;
pub mod send;
pub mod send_worker;
pub mod sources;
pub mod today;
pub mod vcard;

/// The vault owner a Life source's secret (a calendar link, a mailbox password) is saved under,
/// with the source's id as its user name. "Forget my Life data" removes them by that name.
pub const VAULT_OWNER: &str = "kwnt-life";

/// The life loops (spec §5.4, §3.4): nudges and leave-by, and next to them the cards that are due
/// to be prepared. Two tasks, so a slow model call never holds up a nudge; each looks once a
/// minute. While no space has Life on, the first only removes old map answers and the second does
/// nothing. Registered in `spawn_background` next to the documents reminders.
pub fn spawn(state: crate::server::AppState, shutdown: tokio_util::sync::CancellationToken) {
    nudge::spawn(state.clone(), shutdown.clone());
    prepare::spawn(state, shutdown);
}
