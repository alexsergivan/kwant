//! kwant Life: kwant notices what's coming (a trip, a birthday, an appointment), prepares it, and
//! the person says Looks good, Change or Not now. Off by default, per space. The design is in
//! autonomy/kwant-life/spec.md (L0c, reviewed by Lin).
//!
//! The parsers here are pure: they read text a source already fetched and never touch the
//! network or the database.

pub mod ics;
pub mod vcard;
