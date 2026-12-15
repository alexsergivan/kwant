//! kwant Cloud O2: the one row `GET /api/ready` writes to prove the database still takes writes
//! (`crate::server::ready`). Add-only, no foreign key and no space column, so exports, space
//! moves and restores never carry it; a restored copy just gets a new value at its first check.

use super::{Database, DbError};

const CREATE: &str = "CREATE TABLE IF NOT EXISTS ready_heartbeat (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    at TEXT NOT NULL
)";

impl Database {
    pub(super) async fn migrate_ready(&self) -> Result<(), DbError> {
        sqlx::query(CREATE).execute(&self.pool).await?;
        Ok(())
    }

    /// Upserts the single heartbeat row with `at` (RFC 3339). Idempotent: the table never holds
    /// more than one row.
    pub async fn write_ready_heartbeat(&self, at: &str) -> Result<(), DbError> {
        sqlx::query("INSERT INTO ready_heartbeat (id, at) VALUES (1, ?) ON CONFLICT(id) DO UPDATE SET at = excluded.at")
            .bind(at)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}
