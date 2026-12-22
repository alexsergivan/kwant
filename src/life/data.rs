//! Stand-in for the tests-only pull request: the names `tests/life_data_test.rs` calls, answering
//! like kwant Life does before its map and weather lookups are there. Never merged.

use super::{
    deps::{LifeData, NotYet},
    geo::Geo,
};
use crate::{db::Database, server::AppState};
use std::sync::Arc;

pub fn server_data(_state: &AppState) -> Arc<dyn LifeData> {
    Arc::new(NotYet)
}

pub fn data_with(_db: Database, _geo: Geo) -> Arc<dyn LifeData> {
    Arc::new(NotYet)
}
