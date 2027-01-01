//! The routines waiting for a sign-in (see `crate::server::sign_in_hold`): one row per routine that
//! came due while nothing in its space could run, kept over a restart.

use super::{Database, DbError};
use chrono::Utc;

/// A held routine: its id and, when the held time was its only one, the schedule it had then.
pub type HeldRoutine = (String, Option<String>);

/// A routine held for a sign-in: a [`HeldRoutine`] and what it waits for (`waits_for`, see
/// `crate::server::sign_in_hold`), `None` when it was held by a kwant that didn't keep that.
pub type WaitingRoutine = (String, Option<String>, Option<String>);

impl Database {
    /// Add-only. An older kwant never reads the table or the columns.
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
        // Each fails harmlessly when already there
        let _ = sqlx::query("ALTER TABLE sign_in_held_routines ADD COLUMN waits_for TEXT").execute(&self.pool).await;
        let _ = sqlx::query("ALTER TABLE budget_held_routines ADD COLUMN one_time TEXT").execute(&self.pool).await;
        Ok(())
    }

    /// Holds a routine that came due while no account could run it; true the first time. A later
    /// time only keeps what it waits for up to date.
    pub async fn hold_sign_in_routine(&self, routine_id: &str, one_time: Option<&str>, waits_for: &str) -> Result<bool, DbError> {
        let res = sqlx::query("INSERT OR IGNORE INTO sign_in_held_routines (routine_id, one_time, first_due_at, waits_for) VALUES (?, ?, ?, ?)")
            .bind(routine_id)
            .bind(one_time)
            .bind(Utc::now())
            .bind(waits_for)
            .execute(&self.pool)
            .await?;
        if res.rows_affected() == 1 {
            return Ok(true);
        }
        // Not an error: the caller would start a run that is held already
        let updated = sqlx::query("UPDATE sign_in_held_routines SET waits_for = ? WHERE routine_id = ?")
            .bind(waits_for)
            .bind(routine_id)
            .execute(&self.pool)
            .await;
        if let Err(e) = updated {
            tracing::warn!(error = %e, routine = %routine_id, "could not update what a held routine waits for");
        }
        Ok(false)
    }

    /// The routines waiting for a sign-in, oldest first.
    pub async fn sign_in_held_routines(&self) -> Result<Vec<WaitingRoutine>, DbError> {
        Ok(sqlx::query_as("SELECT routine_id, one_time, waits_for FROM sign_in_held_routines ORDER BY first_due_at, routine_id")
            .fetch_all(&self.pool)
            .await?)
    }

    /// Takes a routine off the list; true for the one caller that did, so it never starts twice.
    pub async fn take_sign_in_routine(&self, routine_id: &str) -> Result<bool, DbError> {
        let res = sqlx::query("DELETE FROM sign_in_held_routines WHERE routine_id = ?").bind(routine_id).execute(&self.pool).await?;
        Ok(res.rows_affected() == 1)
    }
}
