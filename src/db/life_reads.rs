//! kwant Life's read log: one row per model read, so background reads stay at most
//! [`crate::life::reader::BACKGROUND_READS_PER_DAY`] per space per local day (Life spec, Lin
//! review R3.5). Add-only, no foreign key; rows older than 30 days are dropped as new ones come.

use super::{Database, DbError};
use chrono::{DateTime, Utc};

const TABLES: [&str; 2] = [
    "CREATE TABLE IF NOT EXISTS life_reads ( \
       id INTEGER PRIMARY KEY AUTOINCREMENT, space_id TEXT NOT NULL, local_day TEXT NOT NULL, \
       started TEXT NOT NULL CHECK (started IN ('person','background')), created_at TIMESTAMP NOT NULL)",
    "CREATE INDEX IF NOT EXISTS life_reads_day ON life_reads (space_id, local_day, started)",
];

impl Database {
    pub(super) async fn migrate_life_reads(&self) -> Result<(), DbError> {
        for stmt in TABLES {
            sqlx::query(stmt).execute(&self.pool).await?;
        }
        Ok(())
    }

    /// Logs one read of `space` on `local_day` (`YYYY-MM-DD` in the person's time zone). A
    /// background read is logged only while that day has fewer than `background_cap` of them:
    /// one statement checks and inserts, so two racing reads can't pass the cap. Whether it may run.
    pub async fn life_claim_read(&self, space: &str, local_day: &str, background: bool, background_cap: i64, now: DateTime<Utc>) -> Result<bool, DbError> {
        let started = if background { "background" } else { "person" };
        let cap = if background { background_cap } else { i64::MAX };
        let res = sqlx::query(
            "INSERT INTO life_reads (space_id, local_day, started, created_at) \
             SELECT ?1, ?2, ?3, ?4 \
             WHERE (SELECT COUNT(*) FROM life_reads WHERE space_id = ?1 AND local_day = ?2 AND started = ?3) < ?5",
        )
        .bind(space)
        .bind(local_day)
        .bind(started)
        .bind(now)
        .bind(cap)
        .execute(&self.pool)
        .await?;
        let _ = sqlx::query("DELETE FROM life_reads WHERE created_at < ?").bind(now - chrono::Duration::days(30)).execute(&self.pool).await;
        Ok(res.rows_affected() == 1)
    }

    /// How many reads `space` logged on `local_day` (`background` or person-started).
    pub async fn life_reads_on(&self, space: &str, local_day: &str, background: bool) -> Result<i64, DbError> {
        let started = if background { "background" } else { "person" };
        let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM life_reads WHERE space_id = ? AND local_day = ? AND started = ?")
            .bind(space)
            .bind(local_day)
            .bind(started)
            .fetch_one(&self.pool)
            .await?;
        Ok(n)
    }

    /// The bot that reads for `space`: its Life prep bot, else its first bot. `None` when it has none.
    pub async fn life_reader_bot(&self, space: &str) -> Result<Option<String>, DbError> {
        let prep: Option<(Option<String>,)> = sqlx::query_as("SELECT prep_bot FROM life_spaces WHERE space_id = ?").bind(space).fetch_optional(&self.pool).await?;
        if let Some(id) = prep.and_then(|(p,)| p).filter(|p| !p.trim().is_empty()) {
            return Ok(Some(id));
        }
        let first: Option<(String,)> = sqlx::query_as("SELECT id FROM kwants WHERE space_id = ? ORDER BY created_at ASC LIMIT 1").bind(space).fetch_optional(&self.pool).await?;
        Ok(first.map(|(id,)| id))
    }
}
