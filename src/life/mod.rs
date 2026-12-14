//! kwant Life: kwant notices what's coming (a trip, a birthday, an appointment), prepares it, and
//! the person says Looks good, Change or Not now. Off by default, per space; nothing here runs
//! until a space turns Life on. Spec: autonomy/kwant-life/spec.md (the Lin review at its end wins).
//!
//! The tables and their guards live in [`crate::db::life`]. The parsers (`ics`, `vcard`) are pure:
//! they read text a source already fetched and never touch the network or the database.

pub mod ics;
pub mod moments;
pub mod reader;
pub mod sources;
pub mod vcard;
