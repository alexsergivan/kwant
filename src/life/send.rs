//! G1m red: API shell only (no behaviour). kwant Life's send door (onboarding spec §5.7, slice G1m): what goes out, and the one token
//! that lets it go out.
//!
//! - `canonical` is the one byte string of a draft (fixed field order, every field present,
//!   addresses lower-cased and trimmed, `\r\n` → `\n`), checked against §5.7.4's limits.
//! - `hash` is `sha256("life-send/1\n" || payload)`; approve binds it, and any edit changes it.
//! - `Approved` can be built only here, by `approved`, for a row in `sending` whose
//!   `approved_hash` equals its `hash` and the recomputed hash of its stored payload.
//! - `run_approved` is the only caller of `composio::run_send`: it re-checks the source's
//!   account and sends the stored payload, never anything a caller passes in.
//!
//! There is no BCC field and no attachment field in any argument struct, and mail is plain text.

use crate::life::sources::Kind;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What the hash is salted with, so a payload hash can't be any other kwant hash.
/// The stored payload's limit (the table's CHECK).
pub const MAX_PAYLOAD: usize = 16_384;
pub const MAX_ADDR: usize = 254;
/// To and Cc together.
pub const MAX_RECIPIENTS: usize = 10;
pub const MAX_GUESTS: usize = 20;
pub const MAX_SUBJECT: usize = 200;
pub const MAX_BODY: usize = 10_000;

/// The three things Life can send in v1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendKind {
    EmailNew,
    EmailReply,
    CalendarInvite,
}

impl SendKind {
    pub fn as_str(self) -> &'static str {
        match self {
            SendKind::EmailNew => "email.new",
            SendKind::EmailReply => "email.reply",
            SendKind::CalendarInvite => "calendar.invite",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "email.new" => SendKind::EmailNew,
            "email.reply" => SendKind::EmailReply,
            "calendar.invite" => SendKind::CalendarInvite,
            _ => return None,
        })
    }

    /// The source kind it goes out through.
    pub fn source_kind(self) -> Kind {
        match self {
            SendKind::EmailNew | SendKind::EmailReply => Kind::ComposioGmail,
            SendKind::CalendarInvite => Kind::ComposioCalendar,
        }
    }

    /// The one `SEND_AFTER_YES` slug that sends it.
    pub fn slug(self) -> &'static str {
        match self {
            SendKind::EmailNew => "GMAIL_SEND_EMAIL",
            SendKind::EmailReply => "GMAIL_REPLY_TO_THREAD",
            SendKind::CalendarInvite => "GOOGLECALENDAR_CREATE_EVENT",
        }
    }
}

/// The event of a `calendar.invite`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventPart {
    pub title: String,
    /// RFC 3339.
    pub start: String,
    pub end: String,
    pub tz: String,
    pub place: Option<String>,
    pub guests: Vec<String>,
}

/// One draft, in the canonical field order (§5.7.3). No field is ever skipped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Payload {
    pub v: u8,
    pub kind: String,
    pub source_id: Option<String>,
    /// The connected account recorded on the source: a reconnect to another account voids the
    /// approval.
    pub account_id: Option<String>,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub subject: String,
    pub body: String,
    pub thread_id: Option<String>,
    pub in_reply_to: Option<String>,
    pub event: Option<EventPart>,
}

/// Why a draft can't be stored (422 on PATCH). Each names the field, never its content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Invalid {
    Kind,
    Address,
    TooManyRecipients,
    TooManyGuests,
    SubjectNewline,
    SubjectTooLong,
    BodyTooLong,
    Event,
    TooBig,
}

impl Invalid {
    pub fn code(self) -> &'static str {
        match self {
            Invalid::Kind => "bad_kind",
            Invalid::Address => "bad_address",
            Invalid::TooManyRecipients => "too_many_recipients",
            Invalid::TooManyGuests => "too_many_guests",
            Invalid::SubjectNewline => "subject_newline",
            Invalid::SubjectTooLong => "subject_too_long",
            Invalid::BodyTooLong => "body_too_long",
            Invalid::Event => "bad_event",
            Invalid::TooBig => "too_big",
        }
    }

    /// kwant's own line for the card.
    pub fn message(self) -> &'static str {
        match self {
            Invalid::Kind => "That isn't something kwant can send.",
            Invalid::Address => "One address isn't a plain email address. Write each one in full, like name@example.com.",
            Invalid::TooManyRecipients => "That's more than 10 people in To and Cc.",
            Invalid::TooManyGuests => "That's more than 20 guests.",
            Invalid::SubjectNewline => "The subject must be one line.",
            Invalid::SubjectTooLong => "The subject is longer than 200 characters.",
            Invalid::BodyTooLong => "The message is longer than 10,000 characters.",
            Invalid::Event => "The event needs a title, a start and an end.",
            Invalid::TooBig => "This draft is too long to send.",
        }
    }
}

/// G1m red: API shell.
pub fn canonical(_p: &Payload) -> Result<String, Invalid> {
    unimplemented!("G1m red: canonical")
}

/// G1m red: API shell.
pub fn hash(_payload: &str) -> String {
    unimplemented!("G1m red: hash")
}

/// G1m red: API shell.
pub fn day_start(_tz: &str, _now: DateTime<Utc>) -> DateTime<Utc> {
    unimplemented!("G1m red: day_start")
}

/// G1m red: API shell.
pub fn args_for(_p: &Payload) -> Option<Value> {
    unimplemented!("G1m red: args_for")
}
