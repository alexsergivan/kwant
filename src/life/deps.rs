//! What the prep runner (S7) needs from slices that aren't merged yet, behind traits so the
//! runner and its tests don't wait for them (spec §11 row S7):
//!
//! - [`LifeData`]: public map and weather lookups (S8, `life/geo.rs`).
//! - [`LifeReader`]: the one no-tools model call behind `gen.*` and `draft.text` (S5, `life::reader`).
//! - [`LifePockets`]: making and ending the pocket a `pocket.create` step shares (pocket kits, S11
//!   for the wishlist).
//!
//! [`Deps::not_yet`] is what a running kwant uses until those land: every call answers with a
//! plain "not in this kwant yet", so the step fails and its card line says "I couldn't …". It
//! never guesses, and nothing outside kwant is reached.

use crate::db::spaces::SpaceId;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::Value;
use std::sync::Arc;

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

/// One model call for a `gen.list`, `gen.note` or `draft.text` step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenAsk {
    /// `gen.list`, `gen.note` or `draft.text`.
    pub verb: &'static str,
    /// The playbook template id (`packing`, `out_of_office`, …).
    pub template: String,
    /// The facts the step `uses`, as `key: value`.
    pub facts: Vec<(String, String)>,
    /// The person's own words the answer may quote (fact quotes). An item that claims a fact must
    /// quote this text word for word, or the runner drops it.
    pub source: String,
}

#[async_trait]
pub trait LifeReader: Send + Sync {
    /// The reader's raw JSON answer: `{"items":[{"text", "quote"?, "idea"?}]}` for `gen.list`,
    /// `{"text"}` for `gen.note` and `draft.text`. The runner checks it; nothing here is trusted.
    async fn write(&self, space: &SpaceId, ask: &GenAsk) -> Result<Value, String>;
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
    async fn write(&self, _: &SpaceId, _: &GenAsk) -> Result<Value, String> {
        Err(NOT_YET_READER.into())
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
