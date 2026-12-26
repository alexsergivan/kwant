//! The routines waiting for a sign-in (see `crate::server::sign_in_hold`): one row per routine that
//! came due while nothing in its space could run, kept over a restart.

use super::{Database, DbError};
use chrono::Utc;

/// A held routine: its id and, when the held time was its only one, the schedule it had then.
pub type HeldRoutine = (String, Option<String>);

impl Database {
    /// Add-only. An older kwant never reads the table or the column.
    pub(super) async fn migrate_sign_in_hold(&self) -> Result<(), DbError> {
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS sign_in_held_routines (
                routine_id TEXT PRIMARY KEY,
                one_time TEXT,
                first_due_at TIMESTAMP NOT NULL
            )",
        )
        .execute(&self.pool)
        .await?;
        // Fails harmlessly when already there
        let _ = sqlx::query("ALTER TABLE budget_held_routines ADD COLUMN one_time TEXT").execute(&self.pool).await;
        Ok(())
    }

    /// Holds a routine that came due while no account could run it; true the first time.
    pub async fn hold_sign_in_routine(&self, routine_id: &str, one_time: Option<&str>) -> Result<bool, DbError> {
        let res = sqlx::query("INSERT OR IGNORE INTO sign_in_held_routines (routine_id, one_time, first_due_at) VALUES (?, ?, ?)")
            .bind(routine_id)
            .bind(one_time)
            .bind(Utc::now())
            .execute(&self.pool)
            .await?;
        Ok(res.rows_affected() == 1)
    }

    /// The routines waiting for a sign-in, oldest first.
    pub async fn sign_in_held_routines(&self) -> Result<Vec<HeldRoutine>, DbError> {
        Ok(sqlx::query_as("SELECT routine_id, one_time FROM sign_in_held_routines ORDER BY first_due_at, routine_id")
            .fetch_all(&self.pool)
            .await?)
    }

    /// Takes a routine off the list; true for the one caller that did, so it never starts twice.
    pub async fn take_sign_in_routine(&self, routine_id: &str) -> Result<bool, DbError> {
        let res = sqlx::query("DELETE FROM sign_in_held_routines WHERE routine_id = ?").bind(routine_id).execute(&self.pool).await?;
        Ok(res.rows_affected() == 1)
    }
}
