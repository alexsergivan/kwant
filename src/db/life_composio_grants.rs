//! "My bots may use it too" (kwant Life onboarding spec §7, slice G1i): one row per Life
//! Composio source whose app the person also gave their bots, on the bots' **own** Composio
//! project. No row means off. `bots_account_id` is the bots' connected account Life made (none
//! when the bots had the app before, or on Composio Connect), and `created_by_life` says whether
//! turning the grant off may remove it. Forget and removing the source delete the row; it is not
//! moved with the space (the bots' Composio is this install's), and a moved-in half copy's
//! delete clears it (`delete_moved_in_space`).

use super::{Database, DbError};
use chrono::{DateTime, Utc};

const TABLES: [&str; 1] = [
    "CREATE TABLE IF NOT EXISTS life_composio_grants ( \
       id TEXT PRIMARY KEY, space_id TEXT NOT NULL, source_id TEXT NOT NULL UNIQUE, \
       toolkit TEXT NOT NULL, bots_account_id TEXT, \
       created_by_life INTEGER NOT NULL CHECK (created_by_life IN (0, 1)), \
       granted_at TEXT NOT NULL)",
];

/// One grant: the bots may use a Life source's app on their own Composio.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct LifeGrantRow {
    pub id: String,
    pub space_id: String,
    pub source_id: String,
    pub toolkit: String,
    pub bots_account_id: Option<String>,
    pub created_by_life: bool,
    pub granted_at: DateTime<Utc>,
}

impl Database {
    pub(super) async fn migrate_life_composio_grants(&self) -> Result<(), DbError> {
        for stmt in TABLES {
            sqlx::query(stmt).execute(&self.pool).await?;
        }
        Ok(())
    }

    /// The grant of a source of `space`, if it is on.
    pub async fn life_grant(&self, space: &str, source_id: &str) -> Result<Option<LifeGrantRow>, DbError> {
        Ok(sqlx::query_as::<_, LifeGrantRow>(
            "SELECT id, space_id, source_id, toolkit, bots_account_id, created_by_life, granted_at \
             FROM life_composio_grants WHERE space_id = ? AND source_id = ?",
        )
        .bind(space)
        .bind(source_id)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// The ids of `space`'s sources whose grant is on.
    pub async fn life_granted_sources(&self, space: &str) -> Result<Vec<String>, DbError> {
        Ok(sqlx::query_scalar("SELECT source_id FROM life_composio_grants WHERE space_id = ? ORDER BY source_id")
            .bind(space)
            .fetch_all(&self.pool)
            .await?)
    }

    /// Turns a source's grant on. Only for a source of `space` that still exists; whether it was
    /// recorded. Recorded twice (two answers at once), an account Life made stays Life's:
    /// `created_by_life` never goes from 1 back to 0, and a known account id is never lost.
    pub async fn life_grant_set(
        &self,
        space: &str,
        source_id: &str,
        toolkit: &str,
        bots_account_id: Option<&str>,
        created_by_life: bool,
        at: DateTime<Utc>,
    ) -> Result<bool, DbError> {
        let res = sqlx::query(
            "INSERT INTO life_composio_grants (id, space_id, source_id, toolkit, bots_account_id, created_by_life, granted_at) \
             SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7 WHERE EXISTS (SELECT 1 FROM life_sources WHERE space_id = ?2 AND id = ?3) \
             ON CONFLICT (source_id) DO UPDATE SET toolkit = excluded.toolkit, \
               bots_account_id = COALESCE(excluded.bots_account_id, life_composio_grants.bots_account_id), \
               created_by_life = MAX(excluded.created_by_life, life_composio_grants.created_by_life), granted_at = excluded.granted_at \
             WHERE life_composio_grants.space_id = excluded.space_id",
        )
        .bind(format!("lgrt_{}", uuid::Uuid::new_v4().simple()))
        .bind(space)
        .bind(source_id)
        .bind(toolkit)
        .bind(bots_account_id)
        .bind(created_by_life)
        .bind(at)
        .execute(&self.pool)
        .await?;
        Ok(res.rows_affected() == 1)
    }

    /// Turns a source's grant off (the row only; Composio is the caller's). Whether one was on.
    pub async fn life_grant_delete(&self, space: &str, source_id: &str) -> Result<bool, DbError> {
        let n = sqlx::query("DELETE FROM life_composio_grants WHERE space_id = ? AND source_id = ?")
            .bind(space)
            .bind(source_id)
            .execute(&self.pool)
            .await?
            .rows_affected();
        Ok(n > 0)
    }
}
