//! kwant Life sources (S4, spec §2): the `life_sources` rows the person added (the table is
//! S1's, in [`super::life`]), the mails a mailbox source already read, and the reads S4 needs
//! from Camera-to-Completed. Secrets are never here: a source's link or password is in the vault
//! (owner `kwnt-life`, user name = the source id); `config` holds only what isn't secret.

use super::{spaces::SpaceId, Database, DbError};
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

/// In `life_mail_seen`, a mail that was fetched but still waits for the reader has this before its
/// id. It isn't read: the mark only says when it was last tried.
const MAIL_WAITS: &str = "waits:";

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

/// Links, mailboxes and letters sync this often.
pub const LINK_SYNC_EVERY_MINUTES: i64 = 30;
/// Gmail, Google Calendar and Outlook through Composio sync this often (every read is billed, §5.8).
pub const COMPOSIO_SYNC_EVERY_HOURS: i64 = 4;
/// The picked Notion pages are read this often, through Composio or with a token (§5.8).
pub const NOTION_SYNC_EVERY_HOURS: i64 = 24;

/// What "Disconnect and forget" removed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct SourceForgot {
    pub source: bool,
    pub signals: u64,
    pub moments: u64,
    pub threads: u64,
    pub people: u64,
}

/// A source tile's counts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct SourceSeen {
    pub events: i64,
    pub trips: i64,
    pub birthdays: i64,
}

/// The ingest guard (onboarding spec §6): inside a write's own transaction, the source must
/// still be one of the space's. A sync that outlived its source (removed, or Forget my Life
/// data) gets [`DbError::Gone`] and the transaction writes nothing.
pub(crate) async fn source_alive(tx: &mut sqlx::SqliteConnection, space: &str, source_id: &str) -> Result<(), DbError> {
    let alive: Option<i64> = sqlx::query_scalar("SELECT 1 FROM life_sources WHERE id = ? AND space_id = ?").bind(source_id).bind(space).fetch_optional(&mut *tx).await?;
    alive.map(|_| ()).ok_or(DbError::Gone)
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

    /// Deletes the row, its read-mail marks, its bots grant (G1i) and the contacts it brought
    /// (onboarding spec §8.3). Its signals stay until the Moments they made end (or Forget my
    /// Life data).
    pub async fn life_source_delete(&self, space: &str, id: &str) -> Result<bool, DbError> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("DELETE FROM life_mail_seen WHERE space_id = ? AND source_id = ?").bind(space).bind(id).execute(&mut *tx).await?;
        sqlx::query("DELETE FROM life_composio_grants WHERE space_id = ? AND source_id = ?").bind(space).bind(id).execute(&mut *tx).await?;
        sqlx::query("DELETE FROM life_people WHERE space_id = ? AND origin_source_id = ? AND origin = 'contacts'").bind(space).bind(id).execute(&mut *tx).await?;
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

    /// Enabled sources of spaces with Life on that kwant fetches and that are due at `now`, oldest
    /// first: links, mailboxes and letters [`LINK_SYNC_EVERY_MINUTES`] after their last sync,
    /// Gmail, Google Calendar and Outlook (Composio, every read billed) [`COMPOSIO_SYNC_EVERY_HOURS`]
    /// after theirs, Notion [`NOTION_SYNC_EVERY_HOURS`] after its last (onboarding spec §5.8).
    /// Never synced is always due.
    pub async fn life_sources_due(&self, now: DateTime<Utc>, limit: i64) -> Result<Vec<LifeSourceRow>, DbError> {
        Ok(sqlx::query_as::<_, LifeSourceRow>(
            "SELECT s.id, s.space_id, s.kind, s.label, s.config, s.enabled, s.etag, s.last_sync_at, s.last_status, s.last_error, s.created_at \
             FROM life_sources s JOIN life_spaces l ON l.space_id = s.space_id AND l.on_ = 1 \
             WHERE s.enabled = 1 \
               AND ((s.kind IN ('ics', 'vcard', 'mailbox', 'letters', 'people') AND (s.last_sync_at IS NULL OR s.last_sync_at < ?1)) \
                 OR (s.kind IN ('composio_gmail', 'composio_calendar', 'composio_outlook_mail', 'composio_outlook_calendar') AND (s.last_sync_at IS NULL OR s.last_sync_at < ?2)) \
                 OR (s.kind IN ('composio_notion', 'notion_token') AND (s.last_sync_at IS NULL OR s.last_sync_at < ?3))) \
             ORDER BY s.last_sync_at IS NOT NULL, s.last_sync_at LIMIT ?4",
        )
        .bind(now - chrono::Duration::minutes(LINK_SYNC_EVERY_MINUTES))
        .bind(now - chrono::Duration::hours(COMPOSIO_SYNC_EVERY_HOURS))
        .bind(now - chrono::Duration::hours(NOTION_SYNC_EVERY_HOURS))
        .bind(limit)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Writes one key of a source's `config` (never a secret: a Composio source keeps its read
    /// session id here) and leaves the others as they are now, so a sync and
    /// the person can't overwrite each other. False: the source is gone.
    pub async fn life_source_config_put(&self, space: &str, id: &str, key: &'static str, value: &serde_json::Value) -> Result<bool, DbError> {
        let n = sqlx::query(
            "UPDATE life_sources SET config = json_set(CASE WHEN json_valid(config) THEN config ELSE '{}' END, '$.' || ?, json(?)) WHERE space_id = ? AND id = ?",
        )
        .bind(key)
        .bind(value.to_string())
        .bind(space)
        .bind(id)
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(n > 0)
    }

    /// "Disconnect and forget what I learned" (onboarding spec §5.6): in one transaction, the
    /// source's signals, the Moments whose only signals came from it (with their facts, steps,
    /// receipts, nudges, reminders and retries), what it said in other Moments' facts (what the
    /// sources that stay say takes its place, `super::life_forget`), its mail threads, its read-mail marks and the row. People it brought (`life_people`, G1d) go too
    /// once that table is here. A sync still running sees no source and writes nothing (§6).
    pub async fn life_source_forget(&self, space: &str, id: &str) -> Result<SourceForgot, DbError> {
        let people = self.life_table_has("life_people", "origin_source_id").await?;
        let mut tx = self.begin_write().await?;
        let exists: Option<i64> = sqlx::query_scalar("SELECT 1 FROM life_sources WHERE id = ? AND space_id = ?").bind(id).bind(space).fetch_optional(&mut *tx).await?;
        if exists.is_none() {
            return Ok(SourceForgot::default());
        }
        // A send through it is held or going out: the person Undoes it first (409 `sending`)
        if super::life_sends::in_flight_in(&mut tx, space, Some(id)).await? {
            return Err(DbError::Conflict(super::life_sends::SENDING.into()));
        }
        // Its bots grant (G1i): the caller already took back the bots' account Life made
        sqlx::query("DELETE FROM life_composio_grants WHERE space_id = ? AND source_id = ?").bind(space).bind(id).execute(&mut *tx).await?;
        // Its drafts (G1m): nothing it would have sent stays
        sqlx::query("DELETE FROM life_sends WHERE space_id = ? AND source_id = ? AND state = 'draft'").bind(space).bind(id).execute(&mut *tx).await?;
        let mut forgot = SourceForgot { source: true, ..SourceForgot::default() };
        let moments: Vec<(String,)> = sqlx::query_as(
            "SELECT DISTINCT moment_id FROM life_signals WHERE space_id = ?1 AND source_id = ?2 AND moment_id IS NOT NULL \
               AND moment_id NOT IN (SELECT moment_id FROM life_signals WHERE space_id = ?1 AND source_id <> ?2 AND moment_id IS NOT NULL)",
        )
        .bind(space)
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;
        const SIGNALS: &str = "SELECT id FROM life_signals WHERE space_id = ?1 AND source_id = ?2";
        forgot.threads = sqlx::query(&format!("DELETE FROM life_mail_threads WHERE space_id = ?1 AND signal_id IN ({SIGNALS})"))
            .bind(space)
            .bind(id)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        for (moment,) in &moments {
            for table in ["life_sends", "life_facts", "life_steps", "life_receipts", "life_nudges", "life_watch", "life_reminders", "life_step_retries"] {
                sqlx::query(&format!("DELETE FROM {table} WHERE space_id = ? AND moment_id = ?")).bind(space).bind(moment).execute(&mut *tx).await?;
            }
            forgot.moments += sqlx::query("DELETE FROM life_moments WHERE space_id = ? AND id = ?").bind(space).bind(moment).execute(&mut *tx).await?.rows_affected();
        }
        // What it told Moments that other sources keep
        super::life_forget::forget_facts(&mut tx, &SpaceId::new(space), id).await?;
        forgot.signals = sqlx::query("DELETE FROM life_signals WHERE space_id = ? AND source_id = ?").bind(space).bind(id).execute(&mut *tx).await?.rows_affected();
        if people {
            forgot.people = sqlx::query("DELETE FROM life_people WHERE space_id = ? AND origin_source_id = ?").bind(space).bind(id).execute(&mut *tx).await?.rows_affected();
        }
        sqlx::query("DELETE FROM life_mail_seen WHERE space_id = ? AND source_id = ?").bind(space).bind(id).execute(&mut *tx).await?;
        sqlx::query("DELETE FROM life_sources WHERE space_id = ? AND id = ?").bind(space).bind(id).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(forgot)
    }

    /// Whether `table` exists with the column `column` (a table a later slice brings).
    async fn life_table_has(&self, table: &str, column: &str) -> Result<bool, DbError> {
        Ok(sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM pragma_table_info(?) WHERE name = ?").bind(table).bind(column).fetch_one(&self.pool).await? > 0)
    }

    /// What a source's tile says it saw (onboarding spec §5.6 `seen`): its signals, and the
    /// trips and birthdays among the Moments they made.
    pub async fn life_source_seen(&self, space: &str, id: &str) -> Result<SourceSeen, DbError> {
        let (events, trips, birthdays): (i64, i64, i64) = sqlx::query_as(
            "SELECT COUNT(DISTINCT s.id), \
                    COUNT(DISTINCT CASE WHEN m.kind = 'trip' THEN m.id END), \
                    COUNT(DISTINCT CASE WHEN m.kind IN ('birthday_mine', 'birthday_theirs') THEN m.id END) \
             FROM life_signals s LEFT JOIN life_moments m ON m.id = s.moment_id AND m.space_id = s.space_id AND m.state <> 'gone' \
             WHERE s.space_id = ? AND s.source_id = ?",
        )
        .bind(space)
        .bind(id)
        .fetch_one(&self.pool)
        .await?;
        Ok(SourceSeen { events, trips, birthdays })
    }

    /// Whether `source_id` already read the mail `mail_ref`.
    pub async fn life_mail_seen(&self, source_id: &str, mail_ref: &str) -> Result<bool, DbError> {
        Ok(sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM life_mail_seen WHERE source_id = ? AND ref = ?")
            .bind(source_id)
            .bind(mail_ref)
            .fetch_one(&self.pool)
            .await?
            > 0)
    }

    /// Marks `mail_ref` read, while `source_id` is still one of the space's sources (else
    /// [`DbError::Gone`] and nothing is written).
    pub async fn life_mail_mark_seen(&self, space: &str, source_id: &str, mail_ref: &str, at: DateTime<Utc>) -> Result<(), DbError> {
        let mut tx = self.pool.begin().await?;
        source_alive(&mut tx, space, source_id).await?;
        sqlx::query("INSERT OR IGNORE INTO life_mail_seen (source_id, ref, space_id, seen_at) VALUES (?, ?, ?, ?)")
            .bind(source_id)
            .bind(mail_ref)
            .bind(space)
            .bind(at)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        sqlx::query("DELETE FROM life_mail_seen WHERE seen_at < ?").bind(at - chrono::Duration::days(MAIL_SEEN_KEEP_DAYS)).execute(&self.pool).await?;
        Ok(())
    }

    /// The mails of `source_id` that wait for the reader, the one tried longest ago first.
    pub async fn life_mail_waiting(&self, source_id: &str) -> Result<Vec<String>, DbError> {
        Ok(sqlx::query_scalar("SELECT substr(ref, ?2) FROM life_mail_seen WHERE source_id = ?1 AND substr(ref, 1, ?2 - 1) = ?3 ORDER BY seen_at, ref")
            .bind(source_id)
            .bind(MAIL_WAITS.len() as i64 + 1)
            .bind(MAIL_WAITS)
            .fetch_all(&self.pool)
            .await?)
    }

    /// Notes that `mail` was tried at `at` and waits for the reader, while `source_id` is still
    /// one of the space's sources (else [`DbError::Gone`]). Once it is read its read mark counts
    /// and this one ages out with the others.
    pub async fn life_mail_mark_waiting(&self, space: &str, source_id: &str, mail: &str, at: DateTime<Utc>) -> Result<(), DbError> {
        let mut tx = self.pool.begin().await?;
        source_alive(&mut tx, space, source_id).await?;
        sqlx::query(
            "INSERT INTO life_mail_seen (source_id, ref, space_id, seen_at) VALUES (?, ?, ?, ?) \
             ON CONFLICT (source_id, ref) DO UPDATE SET seen_at = excluded.seen_at",
        )
        .bind(source_id)
        .bind(format!("{MAIL_WAITS}{mail}"))
        .bind(space)
        .bind(at)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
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
