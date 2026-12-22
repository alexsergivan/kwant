//! [red proof, never merge] The empty shell of kwant Life's first read (onboarding spec §6,
//! slice G1h): its types, so `tests/life_first_read_test.rs` compiles on G1a. `run` does nothing
//! yet and the route isn't mounted, so every test fails.

use crate::db::life_sources::LifeSourceRow;
use crate::db::spaces::SpaceId;
use crate::db::DbError;
use crate::life::reader::LifeReader;
use crate::life::sources::{SyncCtx, Synced};
use crate::life::today::PrepCard;
use crate::server::AppState;
use serde::Serialize;
use std::sync::Arc;

pub const TIMEOUT_LINE: &str = "Still reading; it'll show up in Today.";
pub const EMPTY_LINE: &str = "Nothing coming up yet; I'll keep watching.";

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub overall: std::time::Duration,
    pub per_source: std::time::Duration,
}

#[async_trait::async_trait]
pub trait Syncer: Send + Sync + 'static {
    async fn sync(&self, state: &AppState, row: &LifeSourceRow, ctx: &SyncCtx) -> Synced;
}

#[derive(Debug)]
pub enum Refused {
    Running,
    LifeOff,
    Failed(DbError),
}

#[derive(Debug, Clone, Serialize)]
pub struct SourceLine {
    pub id: String,
    pub status: &'static str,
    pub line: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Preview {
    pub state: &'static str,
    pub sources: Vec<SourceLine>,
    pub moments: Vec<PrepCard>,
    pub line: Option<&'static str>,
}

pub async fn run(_state: &AppState, _space: &SpaceId, _syncer: Arc<dyn Syncer>, _reader: Arc<dyn LifeReader>, _limits: Limits) -> Result<Preview, Refused> {
    unimplemented!("G1h")
}
