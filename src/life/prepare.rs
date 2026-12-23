//! Shell for `tests/life_prepare_test.rs`: the prepare loop's names without its work, so the tests
//! build and fail. The loop itself is on juno-life-cards-get-prepared.

use crate::db::spaces::SpaceId;
use crate::db::{Database, DbError};
use crate::life::deps::Deps;
use crate::life::runner::Prepared;
use chrono::{DateTime, Utc};

/// Who hears that a card became ready.
pub trait CardReady: Send + Sync {
    fn ready(&self, space: &SpaceId, id: &str);
}

/// The server's own [`CardReady`].
pub struct Today(pub crate::server::AppState);

impl CardReady for Today {
    fn ready(&self, _space: &SpaceId, _id: &str) {}
}

/// Prepares nothing.
pub async fn pass(_db: &Database, _deps: &Deps, _out: &dyn CardReady, _now: DateTime<Utc>) -> Result<Vec<(String, Prepared)>, DbError> {
    Ok(vec![])
}
