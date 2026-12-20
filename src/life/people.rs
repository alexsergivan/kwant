//! RED PROOF ONLY, NOT FOR MERGE: the API shell `tests/life_people_test.rs` compiles against
//! (G1d life-people, round 2). Nothing here is built.

use crate::db::life_sources::LifeSourceRow;
use crate::db::spaces::SpaceId;
use crate::db::DbError;
use crate::server::AppState;

/// Shell: not built.
pub async fn ensure_source(_state: &AppState, _space: &SpaceId) -> Result<LifeSourceRow, DbError> {
    Err(DbError::Conflict("G1d life-people is not built".into()))
}

/// Test seam: runs after each birthday a people sync wrote.
#[async_trait::async_trait]
pub trait AfterBirthday: Send + Sync {
    async fn after(&self, written: usize);
}

/// Shell: not built, writes nothing.
pub async fn sync_people_with(_state: &AppState, _space: &SpaceId, _row: &LifeSourceRow, _pause: &dyn AfterBirthday) -> Result<(usize, Option<String>), DbError> {
    Ok((0, None))
}
