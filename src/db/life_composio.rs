//! G1e API shell (red proof, not for merge): kwant Life's monthly Composio call budget.
use super::{Database, DbError};
use chrono::{DateTime, Utc};

pub fn budget_month(_now: DateTime<Utc>) -> String {
    String::new()
}

impl Database {
    pub async fn life_composio_claim_read(&self, _space: &str, _cap: i64, _now: DateTime<Utc>) -> Result<bool, DbError> {
        Ok(false)
    }

    pub async fn life_composio_count_send(&self, _space: &str, _now: DateTime<Utc>) -> Result<(), DbError> {
        Ok(())
    }

    pub async fn life_composio_calls(&self, _space: &str, _now: DateTime<Utc>) -> Result<(i64, i64), DbError> {
        Ok((0, 0))
    }
}
