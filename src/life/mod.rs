//! kwant Life: kwant notices what's coming (a trip, a birthday, an appointment), prepares it, and
//! waits for the person's yes: Looks good, Change or Not now. Off by default, per space. Spec:
//! `/home/maus/shared/ship-software-safely/autonomy/kwant-life/spec.md` (the Lin review at its end
//! wins over the sections above it).
//!
//! The parsers (`ics`, `vcard`) are pure: they read text a source already fetched and never touch
//! the network or the database.

pub mod geo;
pub mod ics;
pub mod vcard;
