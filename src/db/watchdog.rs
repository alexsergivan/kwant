//! cb5a: the watchdog's books. Findings (a bot did something risky: see
//! `crate::server::watchdog`), per-bot per-rule mutes, and the two small ledgers the rules read:
//! each bot's sends (for bursts) and each turn's cost (for spend spikes). Add-only.
//!
//! Times are stored as fixed-width RFC 3339 text in UTC ([`stamp`]), so they compare as text and
//! `substr(at, 1, 13)` is the hour.

use super::{Database, DbError};
use chrono::{DateTime, Duration, Utc};
use serde::Serialize;
use sqlx::FromRow;

/// How the watchdog writes a time: `2026-12-07T10:04:05.123456Z`.
pub fn stamp(at: DateTime<Utc>) -> String {
    at.format("%Y-%m-%dT%H:%M:%S%.6fZ").to_string()
}

/// A finding to record. `dedupe_key` makes the same rule record once per turn, burst or hour.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NewFinding {
    pub kwant_id: String,
    pub rule: String,
    pub dedupe_key: String,
    pub at: DateTime<Utc>,
    pub turn_id: Option<String>,
    pub task_id: Option<String>,
    pub channel_id: Option<String>,
    pub direct_kwant_id: Option<String>,
    pub thread_id: Option<String>,
    /// Short and already masked: never the secret itself.
    pub evidence: String,
}

#[derive(Debug, Clone, Serialize, FromRow, PartialEq)]
pub struct FindingRow {
    pub id: i64,
    pub kwant_id: String,
    pub rule: String,
    pub at: String,
    pub turn_id: Option<String>,
    pub task_id: Option<String>,
    pub channel_id: Option<String>,
    pub direct_kwant_id: Option<String>,
    pub thread_id: Option<String>,
    pub evidence: String,
    pub state: String,
    /// The bot's first message in the turn's place at or after `at` (the reply that shows the
    /// step), when there is one.
    pub message_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, FromRow, PartialEq)]
pub struct MuteRow {
    pub kwant_id: String,
    pub rule: String,
    /// `None`: muted until unmuted.
    pub until: Option<String>,
}

/// How long a finding that only informs stays in the open list, in hours.
const INFORMS_HOURS: i64 = 24;
/// Whether an open finding is (still) in the list, as SQL with one time to bind ([`informs_since`]):
/// a spend spike or a send burst for [`INFORMS_HOURS`] after it happened, since an old one asks
/// nothing of anybody; a key that went out or a steered send until somebody dismisses it. Decided
/// when reading: no row is changed. watchdog-only-what-needs-a-look.
const LISTED: &str = "(rule NOT IN ('spend_spike', 'send_burst') OR at > ?)";

/// What [`LISTED`] binds at `now`.
fn informs_since(now: DateTime<Utc>) -> String {
    stamp(now - Duration::hours(INFORMS_HOURS))
}

/// Sends older than this are pruned: a burst is 10 minutes.
const KEEP_SENDS_HOURS: i64 = 24;
/// Turn costs older than this are pruned: the baseline is 14 days.
const KEEP_SPEND_DAYS: i64 = 15;

impl Database {
    pub(crate) async fn migrate_watchdog(&self) -> Result<(), DbError> {
        for stmt in [
            "CREATE TABLE IF NOT EXISTS watchdog_findings (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                kwant_id TEXT NOT NULL,
                rule TEXT NOT NULL,
                dedupe_key TEXT NOT NULL,
                at TEXT NOT NULL,
                turn_id TEXT,
                task_id TEXT,
                channel_id TEXT,
                direct_kwant_id TEXT,
                thread_id TEXT,
                evidence TEXT NOT NULL,
                state TEXT NOT NULL DEFAULT 'open' CHECK (state IN ('open', 'dismissed')),
                dismissed_at TEXT,
                UNIQUE (kwant_id, rule, dedupe_key)
            )",
            "CREATE INDEX IF NOT EXISTS idx_watchdog_findings_state ON watchdog_findings(state, at)",
            "CREATE TABLE IF NOT EXISTS watchdog_mutes (
                kwant_id TEXT NOT NULL,
                rule TEXT NOT NULL,
                until TEXT,
                created_at TEXT NOT NULL,
                PRIMARY KEY (kwant_id, rule)
            )",
            "CREATE TABLE IF NOT EXISTS watchdog_sends (
                kwant_id TEXT NOT NULL,
                turn_id TEXT NOT NULL,
                at TEXT NOT NULL
            )",
            "CREATE INDEX IF NOT EXISTS idx_watchdog_sends ON watchdog_sends(kwant_id, at)",
            "CREATE TABLE IF NOT EXISTS watchdog_spend (
                kwant_id TEXT NOT NULL,
                usd REAL NOT NULL,
                at TEXT NOT NULL
            )",
            "CREATE INDEX IF NOT EXISTS idx_watchdog_spend ON watchdog_spend(kwant_id, at)",
        ] {
            sqlx::query(stmt).execute(&self.pool).await?;
        }
        Ok(())
    }

    /// Records `f` unless its bot has this rule muted at `f.at`, the same finding is already there
    /// (same dedupe key), or an open finding of the same bot and rule already shows the same
    /// evidence (a repeat in a later turn: watchdog-placeholders), in one statement. Once that one
    /// is dismissed or has left the list at `now` ([`LISTED`]), a repeat opens a new finding. The
    /// new row's id, or `None` when nothing was recorded.
    pub async fn record_watchdog_finding(&self, f: &NewFinding, now: DateTime<Utc>) -> Result<Option<i64>, DbError> {
        let at = stamp(f.at);
        let done = sqlx::query(&format!(
            "INSERT OR IGNORE INTO watchdog_findings
                (kwant_id, rule, dedupe_key, at, turn_id, task_id, channel_id, direct_kwant_id, thread_id, evidence)
             SELECT ?, ?, ?, ?, ?, ?, ?, ?, ?, ?
             WHERE NOT EXISTS (
                SELECT 1 FROM watchdog_mutes WHERE kwant_id = ? AND rule = ? AND (until IS NULL OR until > ?)
             )
             AND NOT EXISTS (
                SELECT 1 FROM watchdog_findings
                 WHERE kwant_id = ? AND rule = ? AND state = 'open' AND evidence = ? AND {LISTED}
             )",
        ))
        .bind(&f.kwant_id)
        .bind(&f.rule)
        .bind(&f.dedupe_key)
        .bind(&at)
        .bind(&f.turn_id)
        .bind(&f.task_id)
        .bind(&f.channel_id)
        .bind(&f.direct_kwant_id)
        .bind(&f.thread_id)
        .bind(&f.evidence)
        .bind(&f.kwant_id)
        .bind(&f.rule)
        .bind(&at)
        .bind(&f.kwant_id)
        .bind(&f.rule)
        .bind(&f.evidence)
        .bind(informs_since(now))
        .execute(&self.pool)
        .await?;
        Ok((done.rows_affected() > 0).then(|| done.last_insert_rowid()))
    }

    /// Findings in `state` ("open" or "dismissed"), newest first, at most `limit`. Open ones that
    /// only inform leave after a day ([`LISTED`]).
    pub async fn watchdog_findings(&self, state: &str, limit: i64) -> Result<Vec<FindingRow>, DbError> {
        let rows = sqlx::query_as::<_, FindingRow>(&format!(
            "SELECT f.id, f.kwant_id, f.rule, f.at, f.turn_id, f.task_id, f.channel_id, f.direct_kwant_id,
                    f.thread_id, f.evidence, f.state,
                    (SELECT m.id FROM messages m
                      WHERE m.sender_role = 'kwant'
                        AND (m.sender_id = f.kwant_id OR m.sender_id = (SELECT k.name FROM kwants k WHERE k.id = f.kwant_id))
                        AND ((f.thread_id IS NOT NULL AND m.thread_id = f.thread_id)
                          OR (f.thread_id IS NULL AND f.channel_id IS NOT NULL AND m.channel_id = f.channel_id AND m.thread_id IS NULL)
                          OR (f.thread_id IS NULL AND f.channel_id IS NULL AND f.direct_kwant_id IS NOT NULL
                              AND m.direct_kwant_id = f.direct_kwant_id AND m.thread_id IS NULL))
                        AND julianday(m.created_at) >= julianday(f.at) - (1.0 / 86400.0)
                      ORDER BY julianday(m.created_at) ASC LIMIT 1) AS message_id
             FROM watchdog_findings f
             WHERE f.state = ? AND (f.state <> 'open' OR {LISTED})
             ORDER BY f.at DESC, f.id DESC
             LIMIT ?",
        ))
        .bind(state)
        .bind(informs_since(Utc::now()))
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    /// The finding with this id, whatever its state.
    pub async fn watchdog_finding(&self, id: i64) -> Result<Option<(String, String)>, DbError> {
        let row: Option<(String, String)> = sqlx::query_as("SELECT kwant_id, state FROM watchdog_findings WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row)
    }

    /// Dismisses finding `id`. `true` when it was open.
    pub async fn dismiss_watchdog_finding(&self, id: i64, now: DateTime<Utc>) -> Result<bool, DbError> {
        let done = sqlx::query("UPDATE watchdog_findings SET state = 'dismissed', dismissed_at = ? WHERE id = ? AND state = 'open'")
            .bind(stamp(now))
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(done.rows_affected() > 0)
    }

    /// Mutes `rule` for bot `kwant_id` until `until` (`None`: until unmuted), replacing any mute.
    pub async fn mute_watchdog(&self, kwant_id: &str, rule: &str, until: Option<DateTime<Utc>>, now: DateTime<Utc>) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO watchdog_mutes (kwant_id, rule, until, created_at) VALUES (?, ?, ?, ?)
             ON CONFLICT(kwant_id, rule) DO UPDATE SET until = excluded.until, created_at = excluded.created_at",
        )
        .bind(kwant_id)
        .bind(rule)
        .bind(until.map(stamp))
        .bind(stamp(now))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Mutes still in force at `now`.
    pub async fn watchdog_mutes(&self, now: DateTime<Utc>) -> Result<Vec<MuteRow>, DbError> {
        let rows = sqlx::query_as::<_, MuteRow>(
            "SELECT kwant_id, rule, until FROM watchdog_mutes WHERE until IS NULL OR until > ? ORDER BY kwant_id, rule",
        )
        .bind(stamp(now))
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    /// Notes one send by bot `kwant_id` at `at` and prunes its sends older than a day.
    pub async fn add_watchdog_send(&self, kwant_id: &str, turn_id: &str, at: DateTime<Utc>) -> Result<(), DbError> {
        sqlx::query("INSERT INTO watchdog_sends (kwant_id, turn_id, at) VALUES (?, ?, ?)")
            .bind(kwant_id)
            .bind(turn_id)
            .bind(stamp(at))
            .execute(&self.pool)
            .await?;
        sqlx::query("DELETE FROM watchdog_sends WHERE kwant_id = ? AND at < ?")
            .bind(kwant_id)
            .bind(stamp(at - Duration::hours(KEEP_SENDS_HOURS)))
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Bot `kwant_id`'s sends at or after `since`, oldest first.
    pub async fn watchdog_sends_since(&self, kwant_id: &str, since: DateTime<Utc>) -> Result<Vec<DateTime<Utc>>, DbError> {
        let rows: Vec<(String,)> = sqlx::query_as("SELECT at FROM watchdog_sends WHERE kwant_id = ? AND at >= ? ORDER BY at ASC")
            .bind(kwant_id)
            .bind(stamp(since))
            .fetch_all(&self.pool)
            .await?;
        Ok(rows.into_iter().filter_map(|(t,)| DateTime::parse_from_rfc3339(&t).ok().map(|d| d.with_timezone(&Utc))).collect())
    }

    /// Books one turn's cost for bot `kwant_id` at `at` and prunes its costs older than 15 days.
    pub async fn add_watchdog_spend(&self, kwant_id: &str, usd: f64, at: DateTime<Utc>) -> Result<(), DbError> {
        sqlx::query("INSERT INTO watchdog_spend (kwant_id, usd, at) VALUES (?, ?, ?)")
            .bind(kwant_id)
            .bind(usd)
            .bind(stamp(at))
            .execute(&self.pool)
            .await?;
        sqlx::query("DELETE FROM watchdog_spend WHERE kwant_id = ? AND at < ?")
            .bind(kwant_id)
            .bind(stamp(at - Duration::days(KEEP_SPEND_DAYS)))
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// What bot `kwant_id` spent from `from` (inclusive) to `to` (exclusive), in dollars.
    pub async fn watchdog_spend_between(&self, kwant_id: &str, from: DateTime<Utc>, to: DateTime<Utc>) -> Result<f64, DbError> {
        let (sum,): (Option<f64>,) = sqlx::query_as("SELECT SUM(usd) FROM watchdog_spend WHERE kwant_id = ? AND at >= ? AND at < ?")
            .bind(kwant_id)
            .bind(stamp(from))
            .bind(stamp(to))
            .fetch_one(&self.pool)
            .await?;
        Ok(sum.unwrap_or(0.0))
    }

    /// Bot `kwant_id`'s spend per clock hour from `from` to `to`, hours with spend only.
    pub async fn watchdog_spend_hours(&self, kwant_id: &str, from: DateTime<Utc>, to: DateTime<Utc>) -> Result<Vec<f64>, DbError> {
        let rows: Vec<(f64,)> = sqlx::query_as(
            "SELECT SUM(usd) AS usd FROM watchdog_spend WHERE kwant_id = ? AND at >= ? AND at < ?
             GROUP BY substr(at, 1, 13) HAVING SUM(usd) > 0",
        )
        .bind(kwant_id)
        .bind(stamp(from))
        .bind(stamp(to))
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(|(u,)| u).collect())
    }
}
