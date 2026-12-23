//! kwant Life's Gmail and Outlook reply addresses (onboarding spec §5.7.4, slices G1f and G1l): for
//! each signal a `composio_gmail` or `composio_outlook_mail` message made, the thread it came from
//! (Outlook: the message's own id, which a reply names) and up to 3 addresses a reply could go
//! to, read by the mail header parser (never a model). A `Reply-To` on another domain than the
//! message's `From` is stored as new to you and never makes its address known (DMARC vouches for
//! `From`, not for `Reply-To`). Forget and "Disconnect and forget" delete the rows; a move leaves
//! them behind (bound to this server's Composio account).

use super::life_sources::source_alive;
use super::{Database, DbError};
use serde::{Deserialize, Serialize};

const TABLES: [&str; 2] = [
    "CREATE TABLE IF NOT EXISTS life_mail_threads ( \
       signal_id TEXT PRIMARY KEY, space_id TEXT NOT NULL, thread_id TEXT NOT NULL, message_id TEXT, \
       reply_addrs TEXT NOT NULL, created_at TIMESTAMP NOT NULL)",
    "CREATE INDEX IF NOT EXISTS life_mail_threads_space ON life_mail_threads (space_id)",
];

/// Most reply addresses kept per message.
pub const MAX_REPLY_ADDRS: usize = 3;

/// One address a reply could go to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplyAddr {
    pub addr: String,
    /// `from` or `reply_to`.
    pub via: String,
    /// A `reply_to` on another domain than the From: the card shows "new to you", always.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub new_to_you: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LifeMailThread {
    pub signal_id: String,
    pub thread_id: String,
    pub message_id: Option<String>,
    pub reply_addrs: Vec<ReplyAddr>,
}

impl Database {
    pub(super) async fn migrate_life_mail_threads(&self) -> Result<(), DbError> {
        for stmt in TABLES {
            sqlx::query(stmt).execute(&self.pool).await?;
        }
        Ok(())
    }

    /// Stores the reply addresses of the message that made `signal_id`, while `source_id` is
    /// still one of the space's sources (else [`DbError::Gone`] and nothing is written) and the
    /// signal is that source's.
    pub async fn life_mail_thread_put(
        &self,
        space: &str,
        source_id: &str,
        signal_id: &str,
        thread_id: &str,
        message_id: Option<&str>,
        addrs: &[ReplyAddr],
    ) -> Result<(), DbError> {
        let addrs: Vec<&ReplyAddr> = addrs.iter().take(MAX_REPLY_ADDRS).collect();
        let json = serde_json::to_string(&addrs)?;
        let mut tx = self.pool.begin().await?;
        source_alive(&mut tx, space, source_id).await?;
        let ours: Option<i64> = sqlx::query_scalar("SELECT 1 FROM life_signals WHERE id = ? AND space_id = ? AND source_id = ?")
            .bind(signal_id)
            .bind(space)
            .bind(source_id)
            .fetch_optional(&mut *tx)
            .await?;
        if ours.is_none() {
            return Err(DbError::OtherSpace("that signal isn't this source's".into()));
        }
        sqlx::query(
            "INSERT INTO life_mail_threads (signal_id, space_id, thread_id, message_id, reply_addrs, created_at) \
             VALUES (?, ?, ?, ?, ?, ?) \
             ON CONFLICT(signal_id) DO UPDATE SET thread_id = excluded.thread_id, message_id = excluded.message_id, \
               reply_addrs = excluded.reply_addrs",
        )
        .bind(signal_id)
        .bind(space)
        .bind(thread_id)
        .bind(message_id)
        .bind(json)
        .bind(crate::clock::now())
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn life_mail_thread(&self, space: &str, signal_id: &str) -> Result<Option<LifeMailThread>, DbError> {
        let row: Option<(String, String, Option<String>, String)> =
            sqlx::query_as("SELECT signal_id, thread_id, message_id, reply_addrs FROM life_mail_threads WHERE space_id = ? AND signal_id = ?")
                .bind(space)
                .bind(signal_id)
                .fetch_optional(&self.pool)
                .await?;
        Ok(row.map(|(signal_id, thread_id, message_id, addrs)| LifeMailThread {
            signal_id,
            thread_id,
            message_id,
            reply_addrs: serde_json::from_str(&addrs).unwrap_or_default(),
        }))
    }

    /// The mail thread of the newest signal that made `moment_id`, with that signal's source
    /// (G1n: the reschedule reply's `to: thread`).
    pub async fn life_mail_thread_of_moment(&self, space: &str, moment_id: &str) -> Result<Option<(LifeMailThread, Option<String>)>, DbError> {
        type Row = (String, String, Option<String>, String, Option<String>);
        let row: Option<Row> = sqlx::query_as(
            "SELECT t.signal_id, t.thread_id, t.message_id, t.reply_addrs, s.source_id FROM life_mail_threads t \
             JOIN life_signals s ON s.id = t.signal_id AND s.space_id = t.space_id \
             WHERE t.space_id = ? AND s.moment_id = ? ORDER BY s.observed_at DESC, s.created_at DESC, s.rowid DESC LIMIT 1",
        )
        .bind(space)
        .bind(moment_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|(signal_id, thread_id, message_id, addrs, source_id)| {
            (LifeMailThread { signal_id, thread_id, message_id, reply_addrs: serde_json::from_str(&addrs).unwrap_or_default() }, source_id)
        }))
    }

    /// Whether `addr` is known to the space's mail threads: some message had it as its `From`,
    /// or as a `Reply-To` on the From's own domain. A cross-domain `Reply-To` never makes it
    /// known, so a card to it shows "new to you" (§5.7.4). (G1m adds `life_people.email`.)
    pub async fn life_addr_known(&self, space: &str, addr: &str) -> Result<bool, DbError> {
        let addr = addr.trim().to_lowercase();
        let rows: Vec<(String,)> = sqlx::query_as("SELECT reply_addrs FROM life_mail_threads WHERE space_id = ?").bind(space).fetch_all(&self.pool).await?;
        Ok(rows.iter().any(|(json,)| {
            serde_json::from_str::<Vec<ReplyAddr>>(json).unwrap_or_default().iter().any(|a| !a.new_to_you && a.addr.to_lowercase() == addr)
        }))
    }
}
