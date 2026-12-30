//! Which bots the person turned screen control on for (screen-control S3a). A bot is off until the
//! person turns it on (`PUT /api/kwants/:id/screen`, person-only); bots can't change it.
//!
//! Kept in its own table, outside exports and imports (like `approval_modes`), so a bundle can't
//! bring a bot that may use the screen. A row goes when its bot is deleted (the trigger below,
//! whichever path deleted it). Add-only; no foreign key, so a rebuild of `kwants` can't drop it.

use super::{Database, DbError};
use chrono::Utc;

const CREATE_SCREEN_BOTS: &str = "CREATE TABLE IF NOT EXISTS screen_bots (
    kwant_id TEXT PRIMARY KEY,
    updated_at TIMESTAMP NOT NULL
)";

/// Made again on every start, after every step that can rebuild `kwants` (and drop the trigger).
const BOT_GONE: &str = "CREATE TRIGGER IF NOT EXISTS screen_bots_bot_gone AFTER DELETE ON kwants BEGIN \
    DELETE FROM screen_bots WHERE kwant_id = OLD.id; END";

impl Database {
    pub(super) async fn migrate_screen_bots(&self) -> Result<(), DbError> {
        sqlx::query(CREATE_SCREEN_BOTS).execute(&self.pool).await?;
        sqlx::query(BOT_GONE).execute(&self.pool).await?;
        Ok(())
    }

    /// Turns screen control on or off for one bot.
    pub async fn set_screen_bot(&self, kwant_id: &str, on: bool) -> Result<(), DbError> {
        if on {
            sqlx::query("INSERT INTO screen_bots (kwant_id, updated_at) VALUES (?, ?) ON CONFLICT(kwant_id) DO UPDATE SET updated_at = excluded.updated_at")
                .bind(kwant_id)
                .bind(Utc::now())
                .execute(&self.pool)
                .await?;
        } else {
            sqlx::query("DELETE FROM screen_bots WHERE kwant_id = ?").bind(kwant_id).execute(&self.pool).await?;
        }
        Ok(())
    }

    /// Whether the person turned screen control on for this bot.
    pub async fn screen_bot_on(&self, kwant_id: &str) -> Result<bool, DbError> {
        let row: Option<(String,)> = sqlx::query_as("SELECT kwant_id FROM screen_bots WHERE kwant_id = ?")
            .bind(kwant_id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.is_some())
    }

    /// The bots with screen control on that still exist, oldest switch first.
    pub async fn screen_bots_on(&self) -> Result<Vec<String>, DbError> {
        let rows: Vec<(String,)> = sqlx::query_as(
            "SELECT s.kwant_id FROM screen_bots s JOIN kwants k ON k.id = s.kwant_id ORDER BY s.updated_at, s.kwant_id",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(|(id,)| id).collect())
    }
}
