//! What the prep runner (S7) reaches outside its own tables, behind traits so its tests can bring
//! their own (spec §11 row S7):
//!
//! - [`LifeData`]: public map and weather lookups (S8, [`crate::life::data`]).
//! - [`LifeReader`]: the one no-tools model call behind `gen.*` and `draft.text` (S5,
//!   [`crate::life::reader`]).
//! - [`LifePockets`]: making and ending the pocket a `pocket.create` step shares
//!   ([`crate::life::pockets`]).
//!
//! A running kwant gets its own from `server::life_runner_routes::deps`. [`NotYet`] answers for a
//! helper that isn't there yet with a plain "not in this kwant yet", so the step fails and its
//! card line says "I couldn't …". It never guesses, and nothing outside kwant is reached.

use crate::db::spaces::SpaceId;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::Value;
use std::sync::Arc;

/// [`LifeData::fetch`]'s reasons that can be gone a little later, with nothing on the card changed.
pub const NO_SETTINGS: &str = "kwant couldn't read your settings";
pub const NO_HOME: &str = "add your city in Settings, so kwant knows where you start";
pub const MAP_BUSY: &str = "the map service is busy right now";
pub const MAP_SILENT: &str = "the map service didn't answer";
/// A drive that failed for one of these is asked about again ([`crate::life::runner`]). Any other
/// reason (an unknown place, too far) would be the same again until a fact changes.
pub const PASSING: [&str; 4] = [NO_SETTINGS, NO_HOME, MAP_BUSY, MAP_SILENT];

/// MET Norway's forecast reaches about this many days ahead. The one number for it: a weather step
/// isn't due before its day is this near ([`crate::life::runner`]), and a later day is never asked
/// about ([`crate::life::data`]).
pub const FORECAST_DAYS: i64 = 9;
/// [`LifeData::fetch`]'s reason when the forecast doesn't cover the whole day (yet), so the runner
/// can tell it from a lookup that failed.
pub const NO_FORECAST: &str = "the forecast doesn't cover that day";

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

/// The one no-tools model call behind `gen.*` and `draft.text` (S5).
pub use crate::life::reader::{Ask, GenItem, GenShape, LifeReader, Proposal, ReadError, ReadOutput, ReadRequest, Started};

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
    /// Every lookup, read and pocket fails plainly.
    pub fn not_yet() -> Self {
        Deps { data: Arc::new(NotYet), reader: Arc::new(NotYet), pockets: Arc::new(NotYet) }
    }
}

/// The stand-in for a helper that isn't there yet.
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
