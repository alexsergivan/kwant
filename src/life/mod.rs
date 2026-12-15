//! kwant Life: kwant notices what's coming (a trip, a birthday, an appointment), prepares it, and
//! waits for the person's yes: Looks good, Change or Not now. Off by default, per space. Spec:
//! `/home/maus/shared/ship-software-safely/autonomy/kwant-life/spec.md` (the Lin review at its end
//! wins over the sections above it).
//!
//! Everything here sits behind the per-space `life` switch (spec §9). The parsers (`ics`, `vcard`)
//! are pure: they read text a source already fetched and never touch the network or the database.
//! `playbook` holds the life-playbook/1 format and its checker.

pub mod geo;
pub mod ics;
pub mod playbook;
pub mod vcard;
