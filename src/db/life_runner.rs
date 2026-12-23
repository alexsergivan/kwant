//! The prep runner's rows (spec §4, S7): step results, receipts with their Undo, the reminders a
//! `reminder.arm` step arms, and when a failed model or drive step may try again. `life_steps`
//! and `life_receipts` are S1's tables ([`super::life`]); this slice adds `life_reminders` and
//! `life_step_retries`, additive like every Life table, and `life_steps.made_version`:
//! the Moment version a ready step was made for.
//!
//! The yes is still guarded by S1's triggers: an `ask` step can't reach `doing` or `done` unless
//! its Moment has the person's yes, whoever writes the row.

use super::spaces::SpaceId;
use super::{Database, DbError};
use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use sqlx::{FromRow, SqliteConnection};

const TABLES: [&str; 2] = [
    // Armed by a reminder.arm step after the yes; the life loop (S10) fires them. Undo deletes the
    // ones that haven't fired.
    "CREATE TABLE IF NOT EXISTS life_reminders ( \
       id TEXT PRIMARY KEY, space_id TEXT NOT NULL, moment_id TEXT NOT NULL, step_key TEXT NOT NULL, \
       receipt_id TEXT NOT NULL, at_key TEXT NOT NULL, fire_at TIMESTAMP NOT NULL, fired_at TIMESTAMP, \
       created_at TIMESTAMP NOT NULL)",
    // A `gen.*` or drive step that failed: when it may run again, at this Moment version. No
    // row = run when due. `retry_at` NULL = not again until a fact changes (the version moves).
    "CREATE TABLE IF NOT EXISTS life_step_retries ( \
       space_id TEXT NOT NULL, moment_id TEXT NOT NULL, step_key TEXT NOT NULL, version INTEGER NOT NULL, \
       attempts INTEGER NOT NULL, retry_at TIMESTAMP, updated_at TIMESTAMP NOT NULL, \
       PRIMARY KEY (space_id, moment_id, step_key))",
];

const INDEXES: [&str; 2] = [
    "CREATE INDEX IF NOT EXISTS idx_life_reminders_due ON life_reminders(fired_at, fire_at)",
    "CREATE INDEX IF NOT EXISTS idx_life_reminders_moment ON life_reminders(space_id, moment_id)",
];

#[derive(Debug, Clone, FromRow)]
pub struct LifeStep {
    pub id: String,
    pub moment_id: String,
    pub step_key: String,
    pub mode: String,
    pub state: String,
    /// JSON shown on the card.
    pub result: Option<String>,
    /// The card's "I couldn't …" line when the step failed.
    pub error: Option<String>,
    pub updated_at: DateTime<Utc>,
    /// The Moment version a ready step was made for, so a pass that starts again keeps it. `None`:
    /// not finished, or written by an older kwant.
    pub made_version: Option<i64>,
}

#[derive(Debug, Clone, FromRow)]
pub struct LifeReceipt {
    pub id: String,
    pub space_id: String,
    pub moment_id: String,
    pub step_key: String,
    pub action: String,
    pub summary: String,
    /// JSON: what Undo needs (the pocket id, the reminder ids, the draft).
    pub detail: String,
    /// `undoable`, `undone` or `not_undoable`.
    pub undo: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, FromRow)]
pub struct LifeReminder {
    pub id: String,
    pub moment_id: String,
    pub step_key: String,
    pub receipt_id: String,
    pub at_key: String,
    pub fire_at: DateTime<Utc>,
    pub fired_at: Option<DateTime<Utc>>,
}

/// What a lookup brought for a card that is prepared already ([`Database::life_late_line`]).
pub struct LateLine<'a> {
    pub key: &'a str,
    pub mode: &'a str,
    /// The Moment version the lookup was made for.
    pub version: i64,
    /// The step's state, result and "I couldn't" line. `None`: nothing to show yet, the row stays.
    pub shown: Option<(&'a str, Option<&'a str>, Option<&'a str>)>,
    /// Attempts and the next time. `None`: it worked, nothing to try again.
    pub retry: Option<(i64, Option<DateTime<Utc>>)>,
}

/// The reminder a late line makes possible, for a card whose yes already set its reminders.
pub struct LateReminder<'a> {
    /// The `reminder.arm` step the person said yes to.
    pub step_key: &'a str,
    pub at_key: &'a str,
    pub fire_at: DateTime<Utc>,
}

/// "1 reminder set": the receipt's line.
pub fn reminders_line(n: usize) -> String {
    if n == 1 {
        "1 reminder set".to_string()
    } else {
        format!("{n} reminders set")
    }
}

fn new_id(prefix: &str) -> String {
    format!("{prefix}_{}", uuid::Uuid::new_v4().simple())
}

/// The rows of a receipt's reminders, in the caller's transaction.
async fn reminders_in(
    tx: &mut SqliteConnection,
    space: &SpaceId,
    moment_id: &str,
    step_key: &str,
    receipt_id: &str,
    items: &[(String, DateTime<Utc>)],
    now: DateTime<Utc>,
) -> Result<Vec<String>, DbError> {
    let mut ids = Vec::new();
    for (at_key, fire_at) in items {
        let id = new_id("lrem");
        sqlx::query(
            "INSERT INTO life_reminders (id, space_id, moment_id, step_key, receipt_id, at_key, fire_at, created_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(space.as_str())
        .bind(moment_id)
        .bind(step_key)
        .bind(receipt_id)
        .bind(at_key)
        .bind(fire_at)
        .bind(now)
        .execute(&mut *tx)
        .await?;
        ids.push(id);
    }
    Ok(ids)
}

/// Sets a reminder whose time came after the yes set the others. Only when the person's yes stands
/// and its reminder step ran (`done`, or `failed` because it had no time yet): a step left out or
/// undone stays that way, and one that hasn't run yet finds the time itself. Once per yes and
/// `at_key`. It joins that yes's receipt, so one Undo takes all of its reminders back.
async fn late_reminder_in(
    tx: &mut SqliteConnection,
    space: &SpaceId,
    moment_id: &str,
    r: &LateReminder<'_>,
    now: DateTime<Utc>,
) -> Result<(), DbError> {
    let yes: Option<DateTime<Utc>> = sqlx::query_scalar(
        "SELECT m.accepted_at FROM life_moments m JOIN life_steps s ON s.space_id = m.space_id AND s.moment_id = m.id \
         WHERE m.space_id = ? AND m.id = ? AND m.state IN ('doing', 'done') AND m.accepted_by = ? \
         AND m.accepted_at IS NOT NULL AND s.step_key = ? AND s.mode = 'ask' AND s.state IN ('done', 'failed')",
    )
    .bind(space.as_str())
    .bind(moment_id)
    .bind("person")
    .bind(r.step_key)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(yes) = yes else { return Ok(()) };
    if r.fire_at <= now {
        return Ok(());
    }
    let set: Vec<DateTime<Utc>> =
        sqlx::query_scalar("SELECT created_at FROM life_reminders WHERE space_id = ? AND moment_id = ? AND at_key = ?")
            .bind(space.as_str())
            .bind(moment_id)
            .bind(r.at_key)
            .fetch_all(&mut *tx)
            .await?;
    if set.iter().any(|at| *at >= yes) {
        return Ok(());
    }
    let newest: Option<(String, String, String, DateTime<Utc>)> = sqlx::query_as(
        "SELECT id, detail, undo, created_at FROM life_receipts WHERE space_id = ? AND moment_id = ? AND step_key = ? \
         AND action = 'reminder.arm' ORDER BY created_at DESC, rowid DESC LIMIT 1",
    )
    .bind(space.as_str())
    .bind(moment_id)
    .bind(r.step_key)
    .fetch_optional(&mut *tx)
    .await?;
    let newest = newest.filter(|(_, _, _, at)| *at >= yes);
    if newest.as_ref().is_some_and(|(_, _, undo, _)| undo != "undoable") {
        return Ok(()); // the person took this yes's reminders back
    }
    let mut items: Vec<Value> = match &newest {
        Some((_, detail, _, _)) => serde_json::from_str::<Value>(detail)?.get("at").and_then(Value::as_array).cloned().unwrap_or_default(),
        None => vec![],
    };
    items.push(json!({"at": r.at_key, "fire_at": r.fire_at}));
    let (summary, detail) = (reminders_line(items.len()), json!({ "at": items }).to_string());
    // Never older than the yes: the nudge drops such a reminder
    let made = now.max(yes);
    let receipt = match newest {
        Some((id, ..)) => {
            sqlx::query("UPDATE life_receipts SET summary = ?, detail = ? WHERE space_id = ? AND id = ?")
                .bind(&summary)
                .bind(&detail)
                .bind(space.as_str())
                .bind(&id)
                .execute(&mut *tx)
                .await?;
            id
        }
        None => {
            let id = new_id("lrcpt");
            sqlx::query(
                "INSERT INTO life_receipts (id, space_id, moment_id, step_key, action, summary, detail, undo, created_at) \
                 VALUES (?, ?, ?, ?, 'reminder.arm', ?, ?, 'undoable', ?)",
            )
            .bind(&id)
            .bind(space.as_str())
            .bind(moment_id)
            .bind(r.step_key)
            .bind(&summary)
            .bind(&detail)
            .bind(made)
            .execute(&mut *tx)
            .await?;
            id
        }
    };
    sqlx::query(
        "INSERT INTO life_reminders (id, space_id, moment_id, step_key, receipt_id, at_key, fire_at, created_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(new_id("lrem"))
    .bind(space.as_str())
    .bind(moment_id)
    .bind(r.step_key)
    .bind(&receipt)
    .bind(r.at_key)
    .bind(r.fire_at)
    .bind(made)
    .execute(&mut *tx)
    .await?;
    sqlx::query("UPDATE life_steps SET state = 'done', result = ?, error = NULL, updated_at = ? WHERE space_id = ? AND moment_id = ? AND step_key = ?")
        .bind(json!({"type": "reminders", "items": items}).to_string())
        .bind(now)
        .bind(space.as_str())
        .bind(moment_id)
        .bind(r.step_key)
        .execute(&mut *tx)
        .await?;
    Ok(())
}

/// The yes a Moment had is over: its reminders that haven't fired go, their receipt says so, and a
/// reminder step that ran is ready again, so the next yes sets them for the card as it is then. A
/// step the person undid or left out stays that way. In the transaction that ends the yes: the
/// nudge drops a reminder older than the yes that stands, so one that is kept would never fire.
pub(super) async fn reminders_reopen_in(conn: &mut SqliteConnection, space: &SpaceId, moment_id: &str, now: DateTime<Utc>) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE life_steps SET state = 'ready', result = NULL, error = NULL, made_version = NULL, updated_at = ?1 \
         WHERE space_id = ?2 AND moment_id = ?3 AND state = 'done' AND step_key IN \
           (SELECT step_key FROM life_receipts WHERE space_id = ?2 AND moment_id = ?3 AND action = 'reminder.arm')",
    )
    .bind(now)
    .bind(space.as_str())
    .bind(moment_id)
    .execute(&mut *conn)
    .await?;
    // A receipt whose reminders all went off has nothing left to undo
    sqlx::query(
        "UPDATE life_receipts SET undo = CASE WHEN EXISTS (SELECT 1 FROM life_reminders r WHERE r.space_id = life_receipts.space_id \
           AND r.receipt_id = life_receipts.id AND r.fired_at IS NULL) THEN 'undone' ELSE 'not_undoable' END \
         WHERE space_id = ? AND moment_id = ? AND action = 'reminder.arm' AND undo = 'undoable'",
    )
    .bind(space.as_str())
    .bind(moment_id)
    .execute(&mut *conn)
    .await?;
    sqlx::query("DELETE FROM life_reminders WHERE space_id = ? AND moment_id = ? AND fired_at IS NULL")
        .bind(space.as_str())
        .bind(moment_id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// The person asked for a change: a text that an earlier yes saved on the card is ready again, so
/// it is written with their words like the others, and the next yes saves the new one. The text
/// stays on the step until then. One they undid or left out stays that way.
pub(super) async fn drafts_reopen_in(conn: &mut SqliteConnection, space: &SpaceId, moment_id: &str, now: DateTime<Utc>) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE life_steps SET state = 'ready', error = NULL, made_version = NULL, updated_at = ?1 \
         WHERE space_id = ?2 AND moment_id = ?3 AND state = 'done' AND step_key IN \
           (SELECT step_key FROM life_receipts WHERE space_id = ?2 AND moment_id = ?3 AND action = 'draft.text')",
    )
    .bind(now)
    .bind(space.as_str())
    .bind(moment_id)
    .execute(&mut *conn)
    .await?;
    sqlx::query("UPDATE life_receipts SET undo = 'undone' WHERE space_id = ? AND moment_id = ? AND action = 'draft.text' AND undo = 'undoable'")
        .bind(space.as_str())
        .bind(moment_id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

pub(super) const STEP_COLS: &str = "id, moment_id, step_key, mode, state, result, error, updated_at, made_version";
pub(super) const RECEIPT_COLS: &str = "id, space_id, moment_id, step_key, action, summary, detail, undo, created_at";

impl Database {
    pub(super) async fn migrate_life_runner(&self) -> Result<(), DbError> {
        for stmt in TABLES.iter().chain(INDEXES.iter()) {
            sqlx::query(stmt).execute(&self.pool).await?;
        }
        // Add-only; older binaries ignore it
        let has: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pragma_table_info('life_steps') WHERE name = 'made_version')")
            .fetch_one(&self.pool)
            .await?;
        if !has {
            sqlx::query("ALTER TABLE life_steps ADD COLUMN made_version INTEGER").execute(&self.pool).await?;
        }
        Ok(())
    }

    /// A Moment's step rows (any order; the runner orders them by the playbook).
    pub async fn life_steps(&self, space: &SpaceId, moment_id: &str) -> Result<Vec<LifeStep>, DbError> {
        Ok(sqlx::query_as::<_, LifeStep>(&format!(
            "SELECT {STEP_COLS} FROM life_steps WHERE space_id = ? AND moment_id = ? ORDER BY rowid"
        ))
        .bind(space.as_str())
        .bind(moment_id)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Writes one step's state and result. A `left_out` step is never touched (the person left it
    /// out), and an `ask` step reaches `doing`/`done` only after the yes (S1's trigger refuses it
    /// otherwise, and this returns that error). Returns whether the row was written.
    #[allow(clippy::too_many_arguments)]
    pub async fn life_step_put(
        &self,
        space: &SpaceId,
        moment_id: &str,
        key: &str,
        mode: &str,
        state: &str,
        result: Option<&str>,
        error: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<bool, DbError> {
        self.life_step_put_made(space, moment_id, key, mode, state, result, error, None, now).await
    }

    /// [`Database::life_step_put`] with the Moment version the result was made for. Writes nothing
    /// when the Moment is gone, so "Forget my Life data" in the middle of a pass leaves no row.
    #[allow(clippy::too_many_arguments)]
    pub async fn life_step_put_made(
        &self,
        space: &SpaceId,
        moment_id: &str,
        key: &str,
        mode: &str,
        state: &str,
        result: Option<&str>,
        error: Option<&str>,
        made_version: Option<i64>,
        now: DateTime<Utc>,
    ) -> Result<bool, DbError> {
        let res = sqlx::query(
            "INSERT INTO life_steps (id, space_id, moment_id, step_key, mode, state, result, error, updated_at, made_version) \
             SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10 \
             WHERE EXISTS (SELECT 1 FROM life_moments WHERE space_id = ?2 AND id = ?3) \
             ON CONFLICT(moment_id, step_key) DO UPDATE SET state = excluded.state, result = excluded.result, \
             error = excluded.error, updated_at = excluded.updated_at, made_version = excluded.made_version \
             WHERE life_steps.space_id = excluded.space_id AND life_steps.state != 'left_out'",
        )
        .bind(new_id("lstep"))
        .bind(space.as_str())
        .bind(moment_id)
        .bind(key)
        .bind(mode)
        .bind(state)
        .bind(result)
        .bind(error)
        .bind(now)
        .bind(made_version)
        .execute(&self.pool)
        .await?;
        Ok(res.rows_affected() == 1)
    }

    /// A step whose `when`/`if` no longer holds goes away, unless it already ran after the yes or
    /// the person left it out. Its send draft ends in the same transaction (G1n), so no draft
    /// outlives the step that shows it. Only a draft: a held or sending row is the person's own
    /// Send tap, and stays.
    pub async fn life_step_drop(&self, space: &SpaceId, moment_id: &str, key: &str, now: DateTime<Utc>) -> Result<(), DbError> {
        let mut tx = self.begin_write().await?;
        sqlx::query(
            "DELETE FROM life_steps WHERE space_id = ? AND moment_id = ? AND step_key = ? \
             AND state IN ('pending', 'running', 'ready', 'failed')",
        )
        .bind(space.as_str())
        .bind(moment_id)
        .bind(key)
        .execute(&mut *tx)
        .await?;
        let kept: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM life_steps WHERE space_id = ? AND moment_id = ? AND step_key = ?")
            .bind(space.as_str())
            .bind(moment_id)
            .bind(key)
            .fetch_one(&mut *tx)
            .await?;
        if kept == 0 {
            super::life_sends::end_draft_in(&mut tx, space.as_str(), moment_id, key, super::life_sends::LINE_NOTHING, now).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// The person's Change: the steps they tapped out (`(key, mode)`) stay out for good.
    pub async fn life_leave_out(&self, space: &SpaceId, moment_id: &str, steps: &[(&str, &str)], now: DateTime<Utc>) -> Result<(), DbError> {
        let mut tx = self.pool.begin().await?;
        for (key, mode) in steps {
            sqlx::query(
                "INSERT INTO life_steps (id, space_id, moment_id, step_key, mode, state, updated_at) \
                 VALUES (?, ?, ?, ?, ?, 'left_out', ?) \
                 ON CONFLICT(moment_id, step_key) DO UPDATE SET state = 'left_out', updated_at = excluded.updated_at \
                 WHERE life_steps.space_id = excluded.space_id AND life_steps.state NOT IN ('doing', 'done', 'undone')",
            )
            .bind(new_id("lstep"))
            .bind(space.as_str())
            .bind(moment_id)
            .bind(key)
            .bind(mode)
            .bind(now)
            .execute(&mut *tx)
            .await?;
            // A left-out send step's draft ends with it, so the card never waits on it (G1n).
            // Only a draft: a held or sending row is the person's own Send tap, and stays
            super::life_sends::end_draft_in(&mut tx, space.as_str(), moment_id, key, "Left out", now).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn life_receipt_add(
        &self,
        space: &SpaceId,
        moment_id: &str,
        step_key: &str,
        action: &str,
        summary: &str,
        detail: &str,
        undo: &str,
        now: DateTime<Utc>,
    ) -> Result<String, DbError> {
        let id = new_id("lrcpt");
        sqlx::query(
            "INSERT INTO life_receipts (id, space_id, moment_id, step_key, action, summary, detail, undo, created_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(space.as_str())
        .bind(moment_id)
        .bind(step_key)
        .bind(action)
        .bind(summary)
        .bind(detail)
        .bind(undo)
        .bind(now)
        .execute(&self.pool)
        .await?;
        Ok(id)
    }

    /// A Moment's receipts, newest first (the order Undo all goes in).
    pub async fn life_receipts(&self, space: &SpaceId, moment_id: &str) -> Result<Vec<LifeReceipt>, DbError> {
        Ok(sqlx::query_as::<_, LifeReceipt>(&format!(
            "SELECT {RECEIPT_COLS} FROM life_receipts WHERE space_id = ? AND moment_id = ? ORDER BY created_at DESC, rowid DESC"
        ))
        .bind(space.as_str())
        .bind(moment_id)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn life_receipt(&self, space: &SpaceId, id: &str) -> Result<Option<LifeReceipt>, DbError> {
        Ok(sqlx::query_as::<_, LifeReceipt>(&format!("SELECT {RECEIPT_COLS} FROM life_receipts WHERE space_id = ? AND id = ?"))
            .bind(space.as_str())
            .bind(id)
            .fetch_optional(&self.pool)
            .await?)
    }

    /// A receipt written after this one for the same step, not undone: Undo of the older one would
    /// undo something the newer one relies on (409).
    pub async fn life_receipt_newer(&self, space: &SpaceId, r: &LifeReceipt) -> Result<bool, DbError> {
        let n: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM life_receipts WHERE space_id = ? AND moment_id = ? AND step_key = ? AND id != ? \
             AND undo != 'undone' AND (created_at > ? OR (created_at = ? AND rowid > (SELECT rowid FROM life_receipts WHERE id = ?)))",
        )
        .bind(space.as_str())
        .bind(&r.moment_id)
        .bind(&r.step_key)
        .bind(&r.id)
        .bind(r.created_at)
        .bind(r.created_at)
        .bind(&r.id)
        .fetch_one(&self.pool)
        .await?;
        Ok(n > 0)
    }

    /// Marks an undoable receipt undone, once. Returns whether this call did it.
    pub async fn life_receipt_mark(&self, space: &SpaceId, id: &str, undo: &str) -> Result<bool, DbError> {
        let res = sqlx::query("UPDATE life_receipts SET undo = ? WHERE space_id = ? AND id = ? AND undo = 'undoable'")
            .bind(undo)
            .bind(space.as_str())
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(res.rows_affected() == 1)
    }

    /// An after-yes step that was undone: the card stops showing it as done.
    pub async fn life_step_undone(&self, space: &SpaceId, moment_id: &str, key: &str, now: DateTime<Utc>) -> Result<(), DbError> {
        sqlx::query(
            "UPDATE life_steps SET state = 'undone', updated_at = ? WHERE space_id = ? AND moment_id = ? AND step_key = ? \
             AND state = 'done'",
        )
        .bind(now)
        .bind(space.as_str())
        .bind(moment_id)
        .bind(key)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn life_reminders_add(
        &self,
        space: &SpaceId,
        moment_id: &str,
        step_key: &str,
        receipt_id: &str,
        items: &[(String, DateTime<Utc>)],
        now: DateTime<Utc>,
    ) -> Result<Vec<String>, DbError> {
        let mut tx = self.pool.begin().await?;
        let ids = reminders_in(&mut tx, space, moment_id, step_key, receipt_id, items, now).await?;
        tx.commit().await?;
        Ok(ids)
    }

    /// The reminders of the person's yes and their receipt, in one transaction, and only while
    /// that yes still stands for this version of the card: a change that lands right then leaves
    /// neither. Returns whether it wrote.
    pub async fn life_reminders_arm(
        &self,
        space: &SpaceId,
        moment_id: &str,
        version: i64,
        step_key: &str,
        items: &[(String, DateTime<Utc>)],
        now: DateTime<Utc>,
    ) -> Result<bool, DbError> {
        let mut tx = self.begin_write().await?;
        let stands: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM life_moments WHERE space_id = ? AND id = ? AND version = ? \
             AND state IN ('accepted', 'doing') AND accepted_by = ?)",
        )
        .bind(space.as_str())
        .bind(moment_id)
        .bind(version)
        .bind("person")
        .fetch_one(&mut *tx)
        .await?;
        if !stands {
            return Ok(false);
        }
        let detail = json!({"at": items.iter().map(|(k, t)| json!({"at": k, "fire_at": t})).collect::<Vec<_>>()}).to_string();
        let receipt = new_id("lrcpt");
        sqlx::query(
            "INSERT INTO life_receipts (id, space_id, moment_id, step_key, action, summary, detail, undo, created_at) \
             VALUES (?, ?, ?, ?, 'reminder.arm', ?, ?, 'undoable', ?)",
        )
        .bind(&receipt)
        .bind(space.as_str())
        .bind(moment_id)
        .bind(step_key)
        .bind(reminders_line(items.len()))
        .bind(detail)
        .bind(now)
        .execute(&mut *tx)
        .await?;
        reminders_in(&mut tx, space, moment_id, step_key, &receipt, items, now).await?;
        tx.commit().await?;
        Ok(true)
    }

    pub async fn life_reminders(&self, space: &SpaceId, moment_id: &str) -> Result<Vec<LifeReminder>, DbError> {
        Ok(sqlx::query_as::<_, LifeReminder>(
            "SELECT id, moment_id, step_key, receipt_id, at_key, fire_at, fired_at FROM life_reminders \
             WHERE space_id = ? AND moment_id = ? ORDER BY fire_at, rowid",
        )
        .bind(space.as_str())
        .bind(moment_id)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Undo of a reminder.arm receipt: the reminders it armed that haven't fired yet.
    pub async fn life_reminders_drop(&self, space: &SpaceId, receipt_id: &str) -> Result<u64, DbError> {
        Ok(sqlx::query("DELETE FROM life_reminders WHERE space_id = ? AND receipt_id = ? AND fired_at IS NULL")
            .bind(space.as_str())
            .bind(receipt_id)
            .execute(&self.pool)
            .await?
            .rows_affected())
    }

    /// A failed `gen.*` or drive step's retry row: `(version, attempts, retry_at)`.
    pub async fn life_step_retry(&self, space: &SpaceId, moment_id: &str, step_key: &str) -> Result<Option<(i64, i64, Option<DateTime<Utc>>)>, DbError> {
        Ok(sqlx::query_as("SELECT version, attempts, retry_at FROM life_step_retries WHERE space_id = ? AND moment_id = ? AND step_key = ?")
            .bind(space.as_str())
            .bind(moment_id)
            .bind(step_key)
            .fetch_optional(&self.pool)
            .await?)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn life_step_retry_set(
        &self,
        space: &SpaceId,
        moment_id: &str,
        step_key: &str,
        version: i64,
        attempts: i64,
        retry_at: Option<DateTime<Utc>>,
        now: DateTime<Utc>,
    ) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO life_step_retries (space_id, moment_id, step_key, version, attempts, retry_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?) \
             ON CONFLICT(space_id, moment_id, step_key) DO UPDATE SET version = excluded.version, attempts = excluded.attempts, \
             retry_at = excluded.retry_at, updated_at = excluded.updated_at",
        )
        .bind(space.as_str())
        .bind(moment_id)
        .bind(step_key)
        .bind(version)
        .bind(attempts)
        .bind(retry_at)
        .bind(now)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Fills in one line of a card that is prepared, and touches nothing else: not the Moment's
    /// state or version, so a yes on the way still counts. In one transaction it checks that the
    /// line is still wanted: the Moment is there at the same version and prepared, Life and its
    /// lookups are on, the step has no row or a failed one (not left out, not filled in
    /// meanwhile), and nobody said not to ask again (the person's Done). Returns whether it wrote.
    ///
    /// `remind`: set in the same transaction when the yes already set this card's reminders
    /// without it ([`late_reminder_in`]).
    pub async fn life_late_line(
        &self,
        space: &SpaceId,
        moment_id: &str,
        line: &LateLine<'_>,
        remind: Option<&LateReminder<'_>>,
        now: DateTime<Utc>,
    ) -> Result<bool, DbError> {
        let mut tx = self.begin_write().await?;
        let wanted: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM life_moments m JOIN life_spaces p ON p.space_id = m.space_id \
               WHERE m.space_id = ?1 AND m.id = ?2 AND m.version = ?3 AND m.state IN ('ready', 'accepted', 'doing', 'done') \
               AND p.on_ != 0 AND p.geo_on != 0 \
               AND NOT EXISTS (SELECT 1 FROM life_steps s WHERE s.space_id = m.space_id AND s.moment_id = m.id \
                 AND s.step_key = ?4 AND s.state != 'failed') \
               AND NOT EXISTS (SELECT 1 FROM life_step_retries r WHERE r.space_id = m.space_id AND r.moment_id = m.id \
                 AND r.step_key = ?4 AND r.version = m.version AND r.retry_at IS NULL))",
        )
        .bind(space.as_str())
        .bind(moment_id)
        .bind(line.version)
        .bind(line.key)
        .fetch_one(&mut *tx)
        .await?;
        if !wanted {
            return Ok(false);
        }
        if let Some((state, result, error)) = line.shown {
            sqlx::query(
                "INSERT INTO life_steps (id, space_id, moment_id, step_key, mode, state, result, error, updated_at, made_version) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?) \
                 ON CONFLICT(moment_id, step_key) DO UPDATE SET state = excluded.state, result = excluded.result, \
                 error = excluded.error, updated_at = excluded.updated_at, made_version = excluded.made_version",
            )
            .bind(new_id("lstep"))
            .bind(space.as_str())
            .bind(moment_id)
            .bind(line.key)
            .bind(line.mode)
            .bind(state)
            .bind(result)
            .bind(error)
            .bind(now)
            .bind((state == "ready").then_some(line.version))
            .execute(&mut *tx)
            .await?;
        }
        sqlx::query("DELETE FROM life_step_retries WHERE space_id = ? AND moment_id = ? AND step_key = ?")
            .bind(space.as_str())
            .bind(moment_id)
            .bind(line.key)
            .execute(&mut *tx)
            .await?;
        if let Some((attempts, retry_at)) = line.retry {
            sqlx::query(
                "INSERT INTO life_step_retries (space_id, moment_id, step_key, version, attempts, retry_at, updated_at) \
                 VALUES (?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(space.as_str())
            .bind(moment_id)
            .bind(line.key)
            .bind(line.version)
            .bind(attempts)
            .bind(retry_at)
            .bind(now)
            .execute(&mut *tx)
            .await?;
        }
        if let Some(r) = remind {
            late_reminder_in(&mut tx, space, moment_id, r, now).await?;
        }
        tx.commit().await?;
        Ok(true)
    }

    /// The timed retries at this Moment version, the soonest first, by step key: only steps that are
    /// still on the card and still failed (a retry row outlives a step that was left out or dropped).
    pub async fn life_step_retries_timed(&self, space: &SpaceId, moment_id: &str, version: i64) -> Result<Vec<(String, DateTime<Utc>)>, DbError> {
        Ok(sqlx::query_as(
            "SELECT r.step_key, r.retry_at FROM life_step_retries r JOIN life_steps s \
               ON s.space_id = r.space_id AND s.moment_id = r.moment_id AND s.step_key = r.step_key AND s.state = 'failed' \
             WHERE r.space_id = ? AND r.moment_id = ? AND r.version = ? AND r.retry_at IS NOT NULL \
             ORDER BY r.retry_at",
        )
        .bind(space.as_str())
        .bind(moment_id)
        .bind(version)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn life_step_retry_clear(&self, space: &SpaceId, moment_id: &str, step_key: &str) -> Result<(), DbError> {
        sqlx::query("DELETE FROM life_step_retries WHERE space_id = ? AND moment_id = ? AND step_key = ?")
            .bind(space.as_str())
            .bind(moment_id)
            .bind(step_key)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// §9: whether the space turned Life on (`life_spaces.on_`). Off by default.
    pub async fn life_space_on(&self, space: &SpaceId) -> Result<bool, DbError> {
        let on: Option<i64> = sqlx::query_scalar("SELECT on_ FROM life_spaces WHERE space_id = ?")
            .bind(space.as_str())
            .fetch_optional(&self.pool)
            .await?;
        Ok(on.unwrap_or(0) != 0)
    }

    /// §7: `life_spaces.geo_on`. A space with no row yet has the default, on.
    pub async fn life_geo_on(&self, space: &SpaceId) -> Result<bool, DbError> {
        let on: Option<i64> = sqlx::query_scalar("SELECT geo_on FROM life_spaces WHERE space_id = ?")
            .bind(space.as_str())
            .fetch_optional(&self.pool)
            .await?;
        Ok(on.unwrap_or(1) != 0)
    }

    /// Other live Moments in the space that overlap `[from, to)` (the appointment conflict check).
    pub async fn life_overlapping(
        &self,
        space: &SpaceId,
        moment_id: &str,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<Vec<(String, DateTime<Utc>)>, DbError> {
        let rows: Vec<(String, DateTime<Utc>, Option<DateTime<Utc>>)> = sqlx::query_as(
            "SELECT title, starts_at, ends_at FROM life_moments WHERE space_id = ? AND id != ? \
             AND state NOT IN ('gone', 'never') AND starts_at < ?",
        )
        .bind(space.as_str())
        .bind(moment_id)
        .bind(to)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .filter(|(_, s, e)| e.unwrap_or(*s + chrono::Duration::hours(1)) > from)
            .map(|(t, s, _)| (t, s))
            .collect())
    }
}
