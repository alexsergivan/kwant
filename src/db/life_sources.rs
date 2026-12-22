//! kwant Life sources (S4, spec §2): the `life_sources` rows the person added (the table is
//! S1's, in [`super::life`]), the mails a mailbox source already read, and the reads S4 needs
//! from Camera-to-Completed. Secrets are never here: a source's link or password is in the vault
//! (owner `kwnt-life`, user name = the source id); `config` holds only what isn't secret.

use super::{Database, DbError};
use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::FromRow;

const TABLES: [&str; 2] = [
    // A mailbox source's mails already read, by Message-ID (no text), so a mail goes to the
    // reader once. Dropped after 30 days.
    "CREATE TABLE IF NOT EXISTS life_mail_seen ( \
       source_id TEXT NOT NULL, ref TEXT NOT NULL, space_id TEXT NOT NULL, seen_at TIMESTAMP NOT NULL, \
       PRIMARY KEY (source_id, ref))",
    "CREATE INDEX IF NOT EXISTS life_mail_seen_space ON life_mail_seen (space_id)",
];

/// Kept this long, then a mail may be read again (it is outside every lookback by then).
pub const MAIL_SEEN_KEEP_DAYS: i64 = 30;

/// G1f's API shell: Gmail and Google Calendar sync every 4 h (not wired yet).
pub const COMPOSIO_SYNC_EVERY_HOURS: i64 = 4;

#[derive(Debug, Clone, FromRow, PartialEq, Serialize)]
pub struct LifeSourceRow {
    pub id: String,
    pub space_id: String,
    /// `ics`, `vcard`, `mailbox`, `letters` or `chat` (the Tell box).
    pub kind: String,
    /// "Google Calendar · …a3f9": never the secret.
    pub label: String,
    /// JSON without secrets.
    #[serde(skip)]
    pub config: String,
    pub enabled: bool,
    #[serde(skip)]
    pub etag: Option<String>,
    pub last_sync_at: Option<DateTime<Utc>>,
    /// `ok`, `error`, `waiting` (the reader said later) or `reconnect`.
    pub last_status: Option<String>,
    /// kwant's sentence, never the link or the source's text.
    pub last_error: Option<String>,
    pub created_at: DateTime<Utc>,
}

const COLS: &str = "id, space_id, kind, label, config, enabled, etag, last_sync_at, last_status, last_error, created_at";

impl Database {
    pub(super) async fn migrate_life_sources(&self) -> Result<(), DbError> {
        for stmt in TABLES {
            sqlx::query(stmt).execute(&self.pool).await?;
        }
        Ok(())
    }

    pub async fn life_source_add(&self, row: &LifeSourceRow) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO life_sources (id, space_id, kind, label, config, enabled, etag, last_sync_at, last_status, last_error, created_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&row.id)
        .bind(&row.space_id)
        .bind(&row.kind)
        .bind(&row.label)
        .bind(&row.config)
        .bind(row.enabled)
        .bind(&row.etag)
        .bind(row.last_sync_at)
        .bind(&row.last_status)
        .bind(&row.last_error)
        .bind(row.created_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn life_sources(&self, space: &str) -> Result<Vec<LifeSourceRow>, DbError> {
        Ok(sqlx::query_as::<_, LifeSourceRow>(&format!("SELECT {COLS} FROM life_sources WHERE space_id = ? ORDER BY created_at, id"))
            .bind(space)
            .fetch_all(&self.pool)
            .await?)
    }

    pub async fn life_source(&self, space: &str, id: &str) -> Result<Option<LifeSourceRow>, DbError> {
        Ok(sqlx::query_as::<_, LifeSourceRow>(&format!("SELECT {COLS} FROM life_sources WHERE space_id = ? AND id = ?"))
            .bind(space)
            .bind(id)
            .fetch_optional(&self.pool)
            .await?)
    }

    /// The space's source of `kind` (the one Tell box, the one Letters source).
    pub async fn life_source_of_kind(&self, space: &str, kind: &str) -> Result<Option<LifeSourceRow>, DbError> {
        Ok(sqlx::query_as::<_, LifeSourceRow>(&format!("SELECT {COLS} FROM life_sources WHERE space_id = ? AND kind = ? ORDER BY created_at LIMIT 1"))
            .bind(space)
            .bind(kind)
            .fetch_optional(&self.pool)
            .await?)
    }

    /// Deletes the row and its read-mail marks. Its signals stay until the Moments they made
    /// end (or Forget my Life data).
    pub async fn life_source_delete(&self, space: &str, id: &str) -> Result<bool, DbError> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("DELETE FROM life_mail_seen WHERE space_id = ? AND source_id = ?").bind(space).bind(id).execute(&mut *tx).await?;
        let n = sqlx::query("DELETE FROM life_sources WHERE space_id = ? AND id = ?").bind(space).bind(id).execute(&mut *tx).await?.rows_affected();
        tx.commit().await?;
        Ok(n > 0)
    }

    pub async fn life_source_synced(&self, id: &str, etag: Option<&str>, status: &str, error: Option<&str>, at: DateTime<Utc>) -> Result<(), DbError> {
        sqlx::query("UPDATE life_sources SET etag = ?, last_status = ?, last_error = ?, last_sync_at = ? WHERE id = ?")
            .bind(etag)
            .bind(status)
            .bind(error)
            .bind(at)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Enabled sources of spaces with Life on that kwant fetches, last synced before `before`
    /// (or never), oldest first.
    pub async fn life_sources_due(&self, before: DateTime<Utc>, limit: i64) -> Result<Vec<LifeSourceRow>, DbError> {
        Ok(sqlx::query_as::<_, LifeSourceRow>(
            "SELECT s.id, s.space_id, s.kind, s.label, s.config, s.enabled, s.etag, s.last_sync_at, s.last_status, s.last_error, s.created_at \
             FROM life_sources s JOIN life_spaces l ON l.space_id = s.space_id AND l.on_ = 1 \
             WHERE s.enabled = 1 AND s.kind IN ('ics', 'vcard', 'mailbox', 'letters') \
               AND (s.last_sync_at IS NULL OR s.last_sync_at < ?) \
             ORDER BY s.last_sync_at IS NOT NULL, s.last_sync_at LIMIT ?",
        )
        .bind(before)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Whether `source_id` already read the mail `mail_ref`.
    /// G1f's API shell: no mail threads are kept yet.
    pub async fn life_addr_known(&self, _space: &str, _addr: &str) -> Result<bool, DbError> {
        Ok(false)
    }

    pub async fn life_mail_seen(&self, source_id: &str, mail_ref: &str) -> Result<bool, DbError> {
        Ok(sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM life_mail_seen WHERE source_id = ? AND ref = ?")
            .bind(source_id)
            .bind(mail_ref)
            .fetch_one(&self.pool)
            .await?
            > 0)
    }

    pub async fn life_mail_mark_seen(&self, space: &str, source_id: &str, mail_ref: &str, at: DateTime<Utc>) -> Result<(), DbError> {
        sqlx::query("INSERT OR IGNORE INTO life_mail_seen (source_id, ref, space_id, seen_at) VALUES (?, ?, ?, ?)")
            .bind(source_id)
            .bind(mail_ref)
            .bind(space)
            .bind(at)
            .execute(&self.pool)
            .await?;
        sqlx::query("DELETE FROM life_mail_seen WHERE seen_at < ?").bind(at - chrono::Duration::days(MAIL_SEEN_KEEP_DAYS)).execute(&self.pool).await?;
        Ok(())
    }

    /// The person's own words (the Tell box): the facts this signal made are confirmed unless
    /// the reader marked them uncertain (a date it couldn't read).
    pub async fn life_confirm_person_facts(&self, space: &str, signal_id: &str) -> Result<u64, DbError> {
        Ok(sqlx::query("UPDATE life_facts SET confirmed = 1 WHERE space_id = ? AND signal_id = ? AND uncertain = 0")
            .bind(space)
            .bind(signal_id)
            .execute(&self.pool)
            .await?
            .rows_affected())
    }

    /// Open letter cases of `space` with what was read from them: (case id, title, fields JSON).
    pub async fn life_letter_cases(&self, space: &str) -> Result<Vec<(String, String, String)>, DbError> {
        Ok(sqlx::query_as::<_, (String, String, String)>(
            "SELECT c.id, c.title, e.fields FROM zombie_cases c JOIN document_extractions e ON e.case_id = c.id \
             WHERE c.source = 'document' AND c.space_id = ? AND c.status IN ('open', 'snoozed', 'waiting_reply') \
             ORDER BY c.first_seen LIMIT 200",
        )
        .bind(space)
        .fetch_all(&self.pool)
        .await?)
    }
}
