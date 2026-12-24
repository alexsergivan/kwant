//! Tickets from "Open my kwant" that were used (see [`crate::server::cloud_signin`]): each works once,
//! also after a restart. A ticket lives about a minute, so a used one is forgotten after ten.

use super::{Database, DbError};

const KEEP_SECS: i64 = 600;

impl Database {
    pub(super) async fn migrate_cloud_handoffs(&self) -> Result<(), DbError> {
        sqlx::query("CREATE TABLE IF NOT EXISTS cloud_handoffs (jti TEXT PRIMARY KEY, used_at INTEGER NOT NULL)")
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Uses up the ticket `jti` at `now` (unix seconds). False when it was used before: of two calls
    /// at the same moment, one gets true.
    pub async fn use_cloud_handoff(&self, jti: &str, now: i64) -> Result<bool, DbError> {
        sqlx::query("DELETE FROM cloud_handoffs WHERE used_at < ?").bind(now - KEEP_SECS).execute(&self.pool).await?;
        let added = sqlx::query("INSERT OR IGNORE INTO cloud_handoffs (jti, used_at) VALUES (?, ?)")
            .bind(jti)
            .bind(now)
            .execute(&self.pool)
            .await?;
        Ok(added.rows_affected() == 1)
    }
}
