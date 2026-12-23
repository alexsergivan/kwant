//! What the prep runner (S7) needs from slices that aren't merged yet, behind traits so the
//! runner and its tests don't wait for them (spec §11 row S7):
//!
//! - [`LifeData`]: public map and weather lookups (S8, `life/geo.rs`).
//! - [`LifeReader`]: the one no-tools model call behind `gen.*` and `draft.text` (S5, Lin's
//!   `life::reader` contract, copied here until it lands).
//! - [`LifePockets`]: making and ending the pocket a `pocket.create` step shares (pocket kits, S11
//!   for the wishlist).
//!
//! [`Deps::not_yet`] is what a running kwant uses until those land: every call answers with a
//! plain "not in this kwant yet", so the step fails and its card line says "I couldn't …". It
//! never guesses, and nothing outside kwant is reached.

use crate::db::life::SignalField;
use crate::db::spaces::SpaceId;
use crate::life::moments::SignalKind;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Shell for `tests/life_prepare_test.rs`: nothing here looks a drive up again.
pub const MAP_SILENT: &str = "the map service didn't answer";

/// One public lookup a `data.*` step asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DataAsk {
    /// `data.weather`: the forecast at a place around a time.
    Weather { place: String, at: DateTime<Utc> },
    /// `data.route`: the drive (or walk) to a place, to arrive by a time.
    Route { to: String, arrive_by: DateTime<Utc>, travel: String },
    /// `data.nearby`: parking or a parcel drop-off near a place.
    Nearby { what: String, near: String },
}

impl DataAsk {
    /// The words a "couldn't" line uses for this lookup.
    pub fn what(&self) -> &'static str {
        match self {
            DataAsk::Weather { .. } => "the weather",
            DataAsk::Route { .. } => "the drive time",
            DataAsk::Nearby { what, .. } if what == "parcel_dropoff" => "a parcel drop-off nearby",
            DataAsk::Nearby { .. } => "parking nearby",
        }
    }
}

/// A provider's answer. The runner's check (spec §4) needs it non-empty and no older than `ttl_secs`.
#[derive(Debug, Clone, PartialEq)]
pub struct DataAnswer {
    pub value: Value,
    pub fetched_at: DateTime<Utc>,
    pub ttl_secs: i64,
    /// "Data from MET Norway", "from OpenStreetMap" (the card's credit note).
    pub credit: Option<String>,
}

#[async_trait]
pub trait LifeData: Send + Sync {
    /// `Err` holds a short reason the card can show after "I couldn't get …: ".
    async fn fetch(&self, space: &SpaceId, ask: &DataAsk) -> Result<DataAnswer, String>;
}

// ---------------------------------------------------------------------------------------------
// S5 reader: a copy of Lin's final contract (`crate::life::reader` on lin-life-reader, Dec 14
// 16:38 UTC; autonomy/kwant-life/s7/s5-reader-contract.md). Same names and shapes, so when that
// branch lands this block becomes `pub use crate::life::reader::{...};` and nothing else changes.
// `line()` and `retry_at()` here are stand-ins; Lin's wording and times win.
// ---------------------------------------------------------------------------------------------

/// Background = sync fallback or a scheduled `gen.*` step (counts toward the 10 a day, pauses
/// while kwant AI is `light`). Person = Tell, Change, Make my wishlist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Started {
    Person,
    Background,
}

/// `gen.list` / `gen.note` / `draft.text`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenShape {
    List,
    Note,
    Draft,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    /// §2.7: facts in untrusted source text (mail, chat, a Change line). Not used by the runner.
    Signals,
    /// §3.2: one gen step; `template` is one of `playbook::TEMPLATES`.
    Gen { shape: GenShape, template: String },
}

#[derive(Debug, Clone)]
pub struct ReadRequest {
    pub space_id: String,
    pub started: Started,
    pub ask: Ask,
    /// Untrusted text. For Gen: the person's own words; item quotes are checked against it.
    pub text: String,
    /// Gen only: the facts the template uses.
    pub facts: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Proposal {
    pub kind: SignalKind,
    pub fields: BTreeMap<String, SignalField>,
}

/// `idea`: kwant's suggestion (or the whole note/draft text), never a fact. A non-idea item
/// always has a quote that passed `quote_in` against the request's `text`.
#[derive(Debug, Clone, PartialEq)]
pub struct GenItem {
    pub text: String,
    pub quote: Option<String>,
    pub idea: bool,
}

/// Note and Draft are `Items` with exactly one idea item.
#[derive(Debug, Clone, PartialEq)]
pub enum ReadOutput {
    Signals(Vec<Proposal>),
    Items(Vec<GenItem>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum ReadError {
    /// Estimate over 60k tokens; nothing sent.
    TooLong,
    /// 10 background reads used today.
    DailyLimit,
    /// Background only; `until` = the 1st of next month, UTC.
    Light { until: DateTime<Utc> },
    Paused { message: String, resets_at: Option<DateTime<Utc>> },
    /// 503 or unreachable: the runner applies 1 min → 10 min → 1 h.
    Unavailable,
    SpendStop(String),
    /// No Claude and not hosted.
    NoReader(String),
    Failed(String),
}

impl ReadError {
    /// The card's "I couldn't …" sentence.
    pub fn line(&self) -> String {
        match self {
            ReadError::TooLong => "I couldn't write this: there was too much to read.".into(),
            ReadError::DailyLimit => "I couldn't write this today: kwant used today's background reads.".into(),
            ReadError::Light { .. } => "I couldn't write this: kwant AI is on light until next month.".into(),
            ReadError::Paused { message, .. } => format!("I couldn't write this: {message}"),
            ReadError::Unavailable => "I couldn't write this: the AI didn't answer. kwant tries again soon.".into(),
            ReadError::SpendStop(m) | ReadError::NoReader(m) | ReadError::Failed(m) => format!("I couldn't write this: {m}"),
        }
    }

    /// Earliest retry; `None` = no automatic retry.
    pub fn retry_at(&self, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        match self {
            ReadError::TooLong | ReadError::NoReader(_) | ReadError::Failed(_) | ReadError::SpendStop(_) => None,
            ReadError::Unavailable => Some(now + chrono::Duration::minutes(1)),
            ReadError::DailyLimit => (now.date_naive() + chrono::Duration::days(1)).and_hms_opt(0, 0, 0).map(|d| d.and_utc()),
            ReadError::Light { until } => Some(*until),
            ReadError::Paused { resets_at, .. } => *resets_at,
        }
    }
}

#[async_trait]
pub trait LifeReader: Send + Sync {
    async fn read(&self, req: &ReadRequest) -> Result<ReadOutput, ReadError>;
}

/// A pocket a `pocket.create` step made. The person shares the link themselves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PocketMade {
    pub pocket_id: String,
    pub link: String,
}

#[async_trait]
pub trait LifePockets: Send + Sync {
    async fn create(&self, space: &SpaceId, kit: &str, title: &str, moment_id: &str) -> Result<PocketMade, String>;
    /// How many guests have done something in the pocket (opened, claimed, answered).
    async fn guests_acted(&self, space: &SpaceId, pocket_id: &str) -> Result<u32, String>;
    async fn end(&self, space: &SpaceId, pocket_id: &str) -> Result<(), String>;
}

/// Everything the runner reaches outside its own tables.
#[derive(Clone)]
pub struct Deps {
    pub data: Arc<dyn LifeData>,
    pub reader: Arc<dyn LifeReader>,
    pub pockets: Arc<dyn LifePockets>,
}

impl Deps {
    /// Until S5, S8 and the pocket wiring land: every lookup, read and pocket fails plainly.
    pub fn not_yet() -> Self {
        Deps { data: Arc::new(NotYet), reader: Arc::new(NotYet), pockets: Arc::new(NotYet) }
    }
}

/// The stand-in for the slices that aren't merged yet.
pub struct NotYet;

pub const NOT_YET_DATA: &str = "map and weather lookups come in a later kwant";
pub const NOT_YET_READER: &str = "writing this comes in a later kwant";
pub const NOT_YET_POCKET: &str = "shared links from Life come in a later kwant";

#[async_trait]
impl LifeData for NotYet {
    async fn fetch(&self, _: &SpaceId, _: &DataAsk) -> Result<DataAnswer, String> {
        Err(NOT_YET_DATA.into())
    }
}

#[async_trait]
impl LifeReader for NotYet {
    async fn read(&self, _: &ReadRequest) -> Result<ReadOutput, ReadError> {
        Err(ReadError::NoReader(NOT_YET_READER.into()))
    }
}

#[async_trait]
impl LifePockets for NotYet {
    async fn create(&self, _: &SpaceId, _: &str, _: &str, _: &str) -> Result<PocketMade, String> {
        Err(NOT_YET_POCKET.into())
    }
    async fn guests_acted(&self, _: &SpaceId, _: &str) -> Result<u32, String> {
        Err(NOT_YET_POCKET.into())
    }
    async fn end(&self, _: &SpaceId, _: &str) -> Result<(), String> {
        Err(NOT_YET_POCKET.into())
    }
}
