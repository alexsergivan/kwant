//! G1m red: API shell only (no table, no behaviour). kwant Life's sends (onboarding spec §5.7.2).

use super::spaces::SpaceId;
use super::{Database, DbError};
use chrono::{DateTime, Utc};
use sqlx::FromRow;

/// A draft lives this long after its last edit.
pub const DRAFT_HOURS: i64 = 24;
/// The Undo window between the tap and the send.
pub const HOLD_SECS: i64 = 10;
/// Sends approved per day in the person's time zone (§5.7.7). No setting in v1.
pub const SENDS_PER_DAY: i64 = 20;

#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct LifeSendRow {
    pub id: String,
    pub space_id: String,
    pub moment_id: String,
    pub step_key: String,
    pub kind: String,
    pub source_id: Option<String>,
    /// Canonical JSON (`send::canonical`).
    pub payload: String,
    pub hash: String,
    /// `[{addr, origin: people|thread|typed, new_to_you}]`.
    pub recipients: String,
    pub dropped: i64,
    pub state: String,
    pub approved_hash: Option<String>,
    pub approved_at: Option<DateTime<Utc>>,
    pub send_at: Option<DateTime<Utc>>,
    pub moment_version: Option<i64>,
    /// kwant's own line, and the provider's message id once sent; never Composio's body.
    pub result: Option<String>,
    pub expires_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl LifeSendRow {
    pub fn live(&self) -> bool {
        matches!(self.state.as_str(), "draft" | "held" | "sending")
    }
}

/// A new draft for a step.
#[derive(Debug, Clone)]
pub struct NewSend<'a> {
    pub moment_id: &'a str,
    pub step_key: &'a str,
    /// Canonical JSON from `send::canonical`; its kind and source are read from it.
    pub payload: &'a str,
    pub recipients: &'a str,
    pub dropped: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Drafted {
    Made(String),
    /// The step's newest row went out: nothing is drafted again.
    AlreadySent,
    /// A row is going out right now: the card shows "Sending…".
    Sending(String),
}

/// What the Send tap did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Approve {
    /// Held until `send_at`; the route then runs the card's other kept steps.
    Held { send_at: DateTime<Utc>, moment_id: String },
    Missing,
    /// Not a live draft (already approved, undone, cancelled or ended): 409 `already`.
    Already,
    /// 410 `expired`.
    Expired,
    /// The hash isn't the draft's: 409 `changed`.
    Changed,
    /// No Gmail/Calendar to send through: 409 `no_route`.
    NoRoute,
    /// The source is off, gone or on another account: 409 `reconnect`.
    Reconnect,
    /// 429 `daily_cap`.
    DailyCap,
    /// The card changed: 409 `stale`.
    Stale { current: i64 },
    /// The card isn't waiting for a yes: 409 `state`.
    State { current: i64 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UndoSend {
    Undone { draft_id: String, moment_id: String },
    /// Not held any more (the worker won, or it was never held): 409 `too_late`.
    TooLate,
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Again {
    /// A new draft (or the step's live row, which a new tap needs either way).
    Draft { id: String, state: String },
    /// The Moment is done, gone or never: 409 `state`.
    State,
    /// The step's newest row went out: 409 `already_sent`.
    AlreadySent,
    Missing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Redraft {
    /// Undo and the worker's version check: a new draft with the same payload, step back to ready.
    Yes,
    /// The card ended (gone, never, done): nothing to send, the step fails with the line.
    No,
}

pub const LINE_GONE: &str = "Not sent: this card ended.";
pub const LINE_NEVER: &str = "Not sent: you said never for this kind.";
pub const LINE_DONE: &str = "Not sent: you said you did it yourself.";

impl Database {
    /// G1m red: API shell.
    pub async fn life_send(&self, _space: &str, _id: &str) -> Result<Option<LifeSendRow>, DbError> {
        unimplemented!("G1m red: life_send")
    }

    /// G1m red: API shell.
    pub async fn life_send_draft(&self, _space: &SpaceId, _new: &NewSend<'_>, _now: DateTime<Utc>) -> Result<Drafted, DbError> {
        unimplemented!("G1m red: life_send_draft")
    }

    /// G1m red: API shell.
    pub async fn life_send_approve(
        &self,
        _space: &SpaceId,
        _id: &str,
        _hash: &str,
        _version: i64,
        _day_start: DateTime<Utc>,
        _now: DateTime<Utc>,
    ) -> Result<Approve, DbError> {
        unimplemented!("G1m red: life_send_approve")
    }
}
