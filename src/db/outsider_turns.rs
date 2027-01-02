//! Whose message a turn in a customer's or a guest's chat answered. Their thread also holds the
//! person's own turns (the person can type there), and work that comes back after the turn ended
//! (an answer, a browser step, a teammate's result) goes on as the turn it came from. One small
//! row per turn there, add-only; turns in every other chat are not recorded.

use super::{Database, DbError};
use chrono::Utc;

/// Rows older than this are dropped: what waits on a turn is over long before.
const KEEP_DAYS: i64 = 90;

impl Database {
    pub(super) async fn migrate_outsider_turns(&self) -> Result<(), DbError> {
        for stmt in [
            "CREATE TABLE IF NOT EXISTS outsider_thread_turns (
                turn_id TEXT PRIMARY KEY,
                thread_id TEXT NOT NULL,
                purpose TEXT NOT NULL,
                started_at TIMESTAMP NOT NULL
            )",
            "CREATE INDEX IF NOT EXISTS idx_outsider_thread_turns_started ON outsider_thread_turns(started_at)",
        ] {
            sqlx::query(stmt).execute(&self.pool).await?;
        }
        // no-late-reply-over-the-persons-own: the outsider's message the turn answers
        let _ = sqlx::query("ALTER TABLE outsider_thread_turns ADD COLUMN message_id TEXT").execute(&self.pool).await;
        Ok(())
    }

    /// Records a turn in a customer's or a guest's thread. `purpose` is the one of a turn that
    /// answers them; `""` is a turn of the person's own.
    pub async fn note_outsider_thread_turn(&self, turn_id: &str, thread_id: &str, purpose: &str) -> Result<(), DbError> {
        let now = Utc::now();
        sqlx::query("DELETE FROM outsider_thread_turns WHERE started_at < ?")
            .bind(now - chrono::Duration::days(KEEP_DAYS))
            .execute(&self.pool)
            .await?;
        sqlx::query("INSERT OR REPLACE INTO outsider_thread_turns (turn_id, thread_id, purpose, started_at) VALUES (?, ?, ?, ?)")
            .bind(turn_id)
            .bind(thread_id)
            .bind(purpose)
            .bind(now)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Records the outsider's message the recorded turn answers.
    pub async fn set_outsider_turn_message(&self, turn_id: &str, message_id: &str) -> Result<(), DbError> {
        sqlx::query("UPDATE outsider_thread_turns SET message_id = ? WHERE turn_id = ?").bind(message_id).bind(turn_id).execute(&self.pool).await?;
        Ok(())
    }

    /// Whether the person themselves replied to the outsider (`to_customer`, `to_guest`) in this
    /// thread after message `after`. By row order: `created_at` has whole seconds only.
    pub async fn person_replied_after(&self, thread_id: &str, after: &str) -> Result<bool, DbError> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM messages WHERE thread_id = ?1 AND sender_id = 'user' \
             AND rowid > (SELECT rowid FROM messages WHERE id = ?2) AND json_valid(meta) \
             AND COALESCE(json_extract(meta, '$.to_customer'), json_extract(meta, '$.to_guest')) IS NOT NULL)",
        )
        .bind(thread_id)
        .bind(after)
        .fetch_one(&self.pool)
        .await?)
    }

    /// The outsider's newest message in this thread.
    pub async fn outsiders_last_message(&self, thread_id: &str) -> Result<Option<String>, DbError> {
        Ok(sqlx::query_scalar(
            "SELECT id FROM messages WHERE thread_id = ? AND sender_role = 'user' AND json_valid(meta) \
             AND json_extract(meta, '$.from_customer') IS NOT NULL ORDER BY rowid DESC LIMIT 1",
        )
        .bind(thread_id)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Whether message `a` came after message `b`.
    pub async fn message_is_newer(&self, a: &str, b: &str) -> Result<bool, DbError> {
        let newer: Option<bool> = sqlx::query_scalar("SELECT (SELECT rowid FROM messages WHERE id = ?) > (SELECT rowid FROM messages WHERE id = ?)")
            .bind(a)
            .bind(b)
            .fetch_one(&self.pool)
            .await?;
        Ok(newer.unwrap_or(false))
    }

    /// The recorded turn's thread and purpose ([`Self::note_outsider_thread_turn`]), and the
    /// message it answers (`None` for a turn of the person's own, or an older row).
    pub async fn outsider_thread_turn(&self, turn_id: &str) -> Result<Option<(String, String, Option<String>)>, DbError> {
        Ok(sqlx::query_as("SELECT thread_id, purpose, message_id FROM outsider_thread_turns WHERE turn_id = ?")
            .bind(turn_id)
            .fetch_optional(&self.pool)
            .await?)
    }
}
