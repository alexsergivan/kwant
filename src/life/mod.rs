//! kwant Life: kwant notices what's coming (a trip, a birthday, an appointment), prepares it, and
//! the person says Looks good, Change or Not now. Off by default, per space; nothing here runs
//! until a space turns Life on. Spec: autonomy/kwant-life/spec.md (the Lin review at its end wins).
//!
//! The tables and their guards live in [`crate::db::life`].

pub mod moments;

/// The vault owner a Life source's secret (a calendar link, a mailbox password) is saved under,
/// with the source's id as its user name. "Forget my Life data" removes them by that name.
pub const VAULT_OWNER: &str = "kwnt-life";
