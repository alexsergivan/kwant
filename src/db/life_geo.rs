//! kwant Life S8: the cache of public map and weather answers (`life/geo.rs`, spec
//! autonomy/kwant-life/spec.md §7 and §13.5b).
//!
//! One row per request shape: the key is the provider plus the rounded coordinates or the address
//! string that was sent, never a title or an id, so the table has no `space_id` and can be
//! rebuilt at any time (a space move leaves it behind, spec §13.5c). An address is personal all the
//! same: the Life loop removes old rows and "Forget my Life data" removes them all, and
//! an answer that is on its way at that moment isn't saved. An expired row is kept for a week so MET
//! Norway can be revalidated with `If-Modified-Since`.
//!
//! Add-only: one new table, no foreign key, outside exports. Older binaries never read it.

use super::{Database, DbError};
use chrono::{DateTime, Duration, Utc};

const CREATE: &str = "CREATE TABLE IF NOT EXISTS life_geo_cache (\
     key TEXT PRIMARY KEY, \
     provider TEXT NOT NULL, \
     body TEXT NOT NULL, \
     fetched_at TIMESTAMP NOT NULL, \
     expires_at TIMESTAMP NOT NULL, \
     last_modified TEXT, \
     etag TEXT)";

/// How long an expired answer is kept for revalidation before [`Database::life_geo_cache_prune`]
/// removes it.
pub const KEEP_EXPIRED_DAYS: i64 = 7;

/// One cached answer.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct GeoCacheRow {
    pub provider: String,
    pub body: String,
    pub fetched_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub last_modified: Option<String>,
    pub etag: Option<String>,
}

impl GeoCacheRow {
    pub fn fresh_at(&self, now: DateTime<Utc>) -> bool {
        self.expires_at > now
    }
}

impl Database {
    pub(super) async fn migrate_life_geo(&self) -> Result<(), DbError> {
        sqlx::query(CREATE).execute(&self.pool).await?;
        Ok(())
    }

    /// The cached answer for `key`, expired or not.
    pub async fn life_geo_cache_get(&self, key: &str) -> Result<Option<GeoCacheRow>, DbError> {
        Ok(sqlx::query_as(
            "SELECT provider, body, fetched_at, expires_at, last_modified, etag FROM life_geo_cache WHERE key = ?",
        )
        .bind(key)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Stores (or replaces) the answer for `key`, unless Life data was forgotten since the lookup
    /// started: `forgets` is [`Database::life_forgets`] from before it. Returns whether it was
    /// stored. The check is made inside the write transaction, which Forget needs too, so no Forget
    /// fits between the check and the write.
    pub async fn life_geo_cache_put(&self, key: &str, row: &GeoCacheRow, forgets: u64) -> Result<bool, DbError> {
        let mut tx = self.begin_write().await?;
        if self.life_forgets() != forgets {
            tx.rollback().await?;
            return Ok(false);
        }
        sqlx::query(
            "INSERT INTO life_geo_cache (key, provider, body, fetched_at, expires_at, last_modified, etag) \
             VALUES (?, ?, ?, ?, ?, ?, ?) \
             ON CONFLICT(key) DO UPDATE SET provider = excluded.provider, body = excluded.body, \
             fetched_at = excluded.fetched_at, expires_at = excluded.expires_at, \
             last_modified = excluded.last_modified, etag = excluded.etag",
        )
        .bind(key)
        .bind(&row.provider)
        .bind(&row.body)
        .bind(row.fetched_at)
        .bind(row.expires_at)
        .bind(&row.last_modified)
        .bind(&row.etag)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(true)
    }

    /// A revalidated answer (a 304) stays valid until `expires_at`.
    pub async fn life_geo_cache_touch(&self, key: &str, expires_at: DateTime<Utc>) -> Result<(), DbError> {
        sqlx::query("UPDATE life_geo_cache SET expires_at = ? WHERE key = ?")
            .bind(expires_at)
            .bind(key)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Marks every answer whose key starts with `prefix` as expired now ("" = all of them), so the
    /// next lookup asks again (MET with `If-Modified-Since`). Returns how many rows it marked.
    pub async fn life_geo_cache_expire(&self, prefix: &str) -> Result<u64, DbError> {
        let past = crate::clock::now() - Duration::seconds(1);
        let done = sqlx::query("UPDATE life_geo_cache SET expires_at = ? WHERE substr(key, 1, ?) = ?")
            .bind(past)
            .bind(prefix.chars().count() as i64)
            .bind(prefix)
            .execute(&self.pool)
            .await?;
        Ok(done.rows_affected())
    }

    /// Removes answers that expired more than [`KEEP_EXPIRED_DAYS`] before `now`. The Life loop
    /// calls this every minute, so it only reads while there is nothing to remove.
    pub async fn life_geo_cache_prune(&self, now: DateTime<Utc>) -> Result<u64, DbError> {
        let before = now - Duration::days(KEEP_EXPIRED_DAYS);
        let any: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM life_geo_cache WHERE expires_at < ?)").bind(before).fetch_one(&self.pool).await?;
        if !any {
            return Ok(0);
        }
        let done = sqlx::query("DELETE FROM life_geo_cache WHERE expires_at < ?")
            .bind(before)
            .execute(&self.pool)
            .await?;
        Ok(done.rows_affected())
    }
}
