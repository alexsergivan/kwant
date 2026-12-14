//! new-look-layers-counts: how far the person has read each channel, so the sidebar can show an
//! honest unread count. One marker per channel: the `(created_at, rowid)` of the last message the
//! person has read, the same order [`Database::list_messages`] uses (`created_at` has one-second
//! resolution, `rowid` breaks ties). Unread = bot messages after the marker.
//!
//! Every channel starts read: the update marks every existing channel read up to now, and a
//! trigger gives each new channel (made by the app, a team template, an import or a moved-in
//! space) a marker at the moment it is created, so history copied in with it never counts. A
//! channel without a marker has no unread messages.
//!
//! Add-only: one new table and two triggers, no foreign key, outside exports. Older binaries never
//! read it; their new channels still get a marker from the trigger.

use super::{Database, DbError};
use std::collections::HashMap;

const CREATE: &str = "CREATE TABLE IF NOT EXISTS channel_reads (\
     channel_id TEXT PRIMARY KEY, \
     read_at TIMESTAMP NOT NULL, \
     read_seq INTEGER NOT NULL)";

/// Recreated on every start: a rebuild of `channels` drops its triggers.
const TRIGGERS: [&str; 2] = [
    "CREATE TRIGGER IF NOT EXISTS channel_reads_new_channel AFTER INSERT ON channels BEGIN \
       INSERT OR IGNORE INTO channel_reads (channel_id, read_at, read_seq) \
       VALUES (NEW.id, CURRENT_TIMESTAMP, COALESCE((SELECT MAX(rowid) FROM messages), 0)); END",
    "CREATE TRIGGER IF NOT EXISTS channel_reads_channel_gone AFTER DELETE ON channels BEGIN \
       DELETE FROM channel_reads WHERE channel_id = OLD.id; END",
];

/// Every channel without a marker is read up to now (the update, or channels an older binary
/// made while the trigger was missing).
const BACKFILL: &str = "INSERT OR IGNORE INTO channel_reads (channel_id, read_at, read_seq) \
     SELECT id, CURRENT_TIMESTAMP, COALESCE((SELECT MAX(rowid) FROM messages), 0) FROM channels";

/// Bot messages of channel `c` after its marker `r`.
const UNREAD: &str = "(SELECT COUNT(*) FROM messages m WHERE m.channel_id = c.id AND m.sender_role = 'kwant' \
     AND (m.created_at, m.rowid) > (r.read_at, r.read_seq))";

impl Database {
    /// After every step that can rebuild `channels`, which would drop the triggers.
    pub(super) async fn migrate_channel_reads(&self) -> Result<(), DbError> {
        sqlx::query(CREATE).execute(&self.pool).await?;
        for sql in TRIGGERS {
            sqlx::query(sql).execute(&self.pool).await?;
        }
        sqlx::query(BACKFILL).execute(&self.pool).await?;
        Ok(())
    }

    /// Unread bot messages per channel of the space. A channel missing from the map has none.
    pub async fn channel_unread_counts(&self, space: &super::spaces::SpaceId) -> Result<HashMap<String, i64>, DbError> {
        let rows: Vec<(String, i64)> = sqlx::query_as(&format!(
            "SELECT c.id, {UNREAD} FROM channels c JOIN channel_reads r ON r.channel_id = c.id WHERE c.space_id = ?"
        ))
        .bind(space.as_str())
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().collect())
    }

    /// Unread bot messages in one channel (0 without a marker).
    pub async fn channel_unread(&self, channel_id: &str) -> Result<i64, DbError> {
        let n: Option<(i64,)> = sqlx::query_as(&format!(
            "SELECT {UNREAD} FROM channels c JOIN channel_reads r ON r.channel_id = c.id WHERE c.id = ?"
        ))
        .bind(channel_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(n.map(|(n,)| n).unwrap_or(0))
    }

    /// The person has read the channel up to `upto` (a message of this channel), or up to its
    /// latest message. The marker never moves back, so a late call from an older tab can't make
    /// read messages unread again. `false` when `upto` isn't a message of this channel.
    pub async fn mark_channel_read(&self, channel_id: &str, upto: Option<&str>) -> Result<bool, DbError> {
        // The SELECT keeps its WHERE: SQLite needs one before ON CONFLICT in INSERT … SELECT
        const UPSERT: &str = "ON CONFLICT(channel_id) DO UPDATE SET read_at = excluded.read_at, read_seq = excluded.read_seq \
             WHERE (excluded.read_at, excluded.read_seq) > (channel_reads.read_at, channel_reads.read_seq)";
        match upto {
            Some(message_id) => {
                let found: Option<(i64,)> = sqlx::query_as("SELECT 1 FROM messages WHERE id = ? AND channel_id = ?")
                    .bind(message_id)
                    .bind(channel_id)
                    .fetch_optional(&self.pool)
                    .await?;
                if found.is_none() {
                    return Ok(false);
                }
                sqlx::query(&format!(
                    "INSERT INTO channel_reads (channel_id, read_at, read_seq) \
                     SELECT m.channel_id, m.created_at, m.rowid FROM messages m \
                     WHERE m.id = ?1 AND m.channel_id = ?2 AND m.created_at IS NOT NULL {UPSERT}"
                ))
                .bind(message_id)
                .bind(channel_id)
                .execute(&self.pool)
                .await?;
            }
            None => {
                sqlx::query(&format!(
                    "INSERT INTO channel_reads (channel_id, read_at, read_seq) \
                     SELECT ch, at, seq FROM (SELECT m.channel_id AS ch, m.created_at AS at, m.rowid AS seq FROM messages m \
                       WHERE m.channel_id = ?1 AND m.created_at IS NOT NULL \
                       ORDER BY m.created_at DESC, m.rowid DESC LIMIT 1) WHERE true {UPSERT}"
                ))
                .bind(channel_id)
                .execute(&self.pool)
                .await?;
            }
        }
        Ok(true)
    }
}
