//! kwant Life: kwant notices what's coming (a trip, a birthday, an appointment), prepares it, and
//! the person says Looks good, Change or Not now. Off by default, per space. The design is in
//! autonomy/kwant-life/spec.md (L0c, reviewed by Lin).
//!
//! Everything here sits behind the per-space `life` switch (spec §9). The parsers (`ics`, `vcard`)
//! are pure: they read text a source already fetched and never touch the network or the database.
//! `playbook` holds the life-playbook/1 format and its checker.

pub mod ics;
pub mod playbook;
pub mod vcard;
