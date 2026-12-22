//! kwant Life's monthly Composio call budget (Life spec §5.8): one row per space and UTC month.
//! Every Life read claims one call here before it reaches Composio; sends are counted for
//! visibility only and are never blocked by the read budget. Forget deletes the rows, and they
//! are not moved with the space.

use super::{Database, DbError};
use chrono::{DateTime, Utc};

const TABLES: [&str; 1] = [
    "CREATE TABLE IF NOT EXISTS life_composio_calls ( \
       space_id TEXT NOT NULL, month TEXT NOT NULL, \
       reads INTEGER NOT NULL DEFAULT 0, sends INTEGER NOT NULL DEFAULT 0, \
       PRIMARY KEY (space_id, month))",
];

/// The budget month of `now`: `YYYY-MM` in UTC.
pub fn budget_month(now: DateTime<Utc>) -> String {
    now.format("%Y-%m").to_string()
}

impl Database {
    pub(super) async fn migrate_life_composio(&self) -> Result<(), DbError> {
        for stmt in TABLES {
            sqlx::query(stmt).execute(&self.pool).await?;
        }
        Ok(())
    }

    /// Claims one Composio read for `space` in the month of `now` while that month has fewer
    /// than `cap` reads. One statement checks and counts, so two racing reads can't pass the
    /// cap. Whether the read may run.
    pub async fn life_composio_claim_read(&self, space: &str, cap: i64, now: DateTime<Utc>) -> Result<bool, DbError> {
        let res = sqlx::query(
            "INSERT INTO life_composio_calls (space_id, month, reads, sends) SELECT ?1, ?2, 1, 0 WHERE ?3 > 0 \
             ON CONFLICT (space_id, month) DO UPDATE SET reads = reads + 1 WHERE reads < ?3",
        )
        .bind(space)
        .bind(budget_month(now))
        .bind(cap)
        .execute(&self.pool)
        .await?;
        Ok(res.rows_affected() == 1)
    }

    /// Counts one approved send for `space` in the month of `now`. Never refused.
    pub async fn life_composio_count_send(&self, space: &str, now: DateTime<Utc>) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO life_composio_calls (space_id, month, reads, sends) VALUES (?1, ?2, 0, 1) \
             ON CONFLICT (space_id, month) DO UPDATE SET sends = sends + 1",
        )
        .bind(space)
        .bind(budget_month(now))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// `(reads, sends)` of `space` in the month of `now`; `(0, 0)` when it has none.
    pub async fn life_composio_calls(&self, space: &str, now: DateTime<Utc>) -> Result<(i64, i64), DbError> {
        let row: Option<(i64, i64)> = sqlx::query_as("SELECT reads, sends FROM life_composio_calls WHERE space_id = ? AND month = ?")
            .bind(space)
            .bind(budget_month(now))
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.unwrap_or((0, 0)))
    }
}

impl Database {
    /// Life's Composio key was removed: every Composio source of every space waits for a new
    /// sign-in. How many sources changed.
    pub async fn life_composio_sources_reconnect(&self, why: &str) -> Result<u64, DbError> {
        let res = sqlx::query("UPDATE life_sources SET last_status = 'reconnect', last_error = ? WHERE kind LIKE 'composio\\_%' ESCAPE '\\'")
            .bind(why)
            .execute(&self.pool)
            .await?;
        Ok(res.rows_affected())
    }
}
