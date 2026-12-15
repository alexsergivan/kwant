//! kwant Life nudges (spec autonomy/kwant-life/spec.md §5.4, §6, S10): the quiet budget's
//! one-statement take on `life_nudges` (made by [`super::life`]), the reminders the life loop
//! fires, the leave-by move, and `life_watch`, what the loop last saw of a Moment's time and
//! gate. Additive like every Life table.

use super::life::{LifeMoment, MOMENT_COLS};
use super::spaces::SpaceId;
use super::{Database, DbError};
use chrono::{DateTime, NaiveDate, Utc};
use sqlx::{FromRow, SqliteConnection};

/// An armed reminder the life loop may fire. `created_at` says which yes armed it: one armed
/// before the Moment's current yes belongs to a yes that a source change cleared.
#[derive(Debug, Clone, FromRow)]
pub struct DueReminder {
    pub id: String,
    pub moment_id: String,
    pub at_key: String,
    pub fire_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
}

const TABLES: [&str; 1] = [
    // A Moment's time and gate as the life loop last saw them (§6.2 "changed today").
    "CREATE TABLE IF NOT EXISTS life_watch ( \
       space_id TEXT NOT NULL, moment_id TEXT NOT NULL, seen TEXT NOT NULL, updated_at TIMESTAMP NOT NULL, \
       PRIMARY KEY (space_id, moment_id))",
];

/// A nudge is sent once per Moment and reason. The take checks it too, so a box that somehow
/// can't build the index still never sends twice.
const NUDGE_ONCE: &str = "CREATE UNIQUE INDEX IF NOT EXISTS idx_life_nudges_once ON life_nudges(space_id, moment_id, reason)";

fn day_text(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

/// The reason of a Moment version's "Ready in Today" nudge.
pub fn ready_reason(version: i64) -> String {
    format!("ready:v{version}")
}

/// Counts this version's "Ready in Today" as already said. The row names no day, so it takes
/// nothing from the budget.
pub(super) async fn skip_ready_nudge(conn: &mut SqliteConnection, space: &SpaceId, moment_id: &str, version: i64) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO life_nudges (id, space_id, moment_id, reason, critical, local_day, sent_at) SELECT ?, ?, ?, ?, 0, '', ? \
         WHERE NOT EXISTS (SELECT 1 FROM life_nudges WHERE space_id = ? AND moment_id = ? AND reason = ?)",
    )
    .bind(format!("lnudge_{}", uuid::Uuid::new_v4().simple()))
    .bind(space.as_str())
    .bind(moment_id)
    .bind(ready_reason(version))
    .bind(crate::clock::now())
    .bind(space.as_str())
    .bind(moment_id)
    .bind(ready_reason(version))
    .execute(conn)
    .await?;
    Ok(())
}

impl Database {
    pub(super) async fn migrate_life_nudge(&self) -> Result<(), DbError> {
        for stmt in TABLES {
            sqlx::query(stmt).execute(&self.pool).await?;
        }
        if let Err(e) = sqlx::query(NUDGE_ONCE).execute(&self.pool).await {
            tracing::warn!(error = %e, "life_nudges: could not add the once-per-reason index");
        }
        Ok(())
    }

    /// The spaces with Life on.
    pub async fn life_spaces_on(&self) -> Result<Vec<SpaceId>, DbError> {
        let ids: Vec<String> = sqlx::query_scalar("SELECT space_id FROM life_spaces WHERE on_ = 1 ORDER BY space_id").fetch_all(&self.pool).await?;
        Ok(ids.into_iter().map(SpaceId::new).collect())
    }

    /// §6.1: takes one nudge slot of `local_day` in ONE statement, the pattern of
    /// `store_offer`: the row goes in only while fewer than `cap` nudges of the same class
    /// (critical or not) were sent that day and this Moment/reason was never sent. Two ticks
    /// can't both take the last slot. True when this call took it.
    #[allow(clippy::too_many_arguments)]
    pub async fn life_nudge_take(
        &self,
        space: &SpaceId,
        moment_id: &str,
        reason: &str,
        critical: bool,
        local_day: NaiveDate,
        cap: i64,
        now: DateTime<Utc>,
    ) -> Result<bool, DbError> {
        let day = day_text(local_day);
        let done = sqlx::query(
            "INSERT OR IGNORE INTO life_nudges (id, space_id, moment_id, reason, critical, local_day, sent_at) \
             SELECT ?, ?, ?, ?, ?, ?, ? \
             WHERE NOT EXISTS (SELECT 1 FROM life_nudges WHERE space_id = ? AND moment_id = ? AND reason = ?) \
               AND (SELECT count(*) FROM life_nudges WHERE space_id = ? AND local_day = ? AND critical = ?) < ?",
        )
        .bind(format!("lnudge_{}", uuid::Uuid::new_v4().simple()))
        .bind(space.as_str())
        .bind(moment_id)
        .bind(reason)
        .bind(critical)
        .bind(&day)
        .bind(now)
        .bind(space.as_str())
        .bind(moment_id)
        .bind(reason)
        .bind(space.as_str())
        .bind(&day)
        .bind(critical)
        .bind(cap)
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected() == 1)
    }

    /// Whether this Moment's nudge for `reason` was ever sent.
    pub async fn life_nudge_sent(&self, space: &SpaceId, moment_id: &str, reason: &str) -> Result<bool, DbError> {
        Ok(sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM life_nudges WHERE space_id = ? AND moment_id = ? AND reason = ?)")
            .bind(space.as_str())
            .bind(moment_id)
            .bind(reason)
            .fetch_one(&self.pool)
            .await?)
    }

    /// The space's live Moments the loop looks at: not gone, never or snoozed, and not over before
    /// `since`. A yes ends as `done` long before the appointment itself (§1.3), so `done` counts
    /// while that yes stands; a Moment the person closed without a yes doesn't.
    pub async fn life_live_moments(&self, space: &SpaceId, since: DateTime<Utc>) -> Result<Vec<LifeMoment>, DbError> {
        Ok(sqlx::query_as::<_, LifeMoment>(&format!(
            "SELECT {MOMENT_COLS} FROM life_moments WHERE space_id = ? \
             AND (state IN ('noticed','preparing','ready','accepted','doing') OR (state = 'done' AND accepted_at IS NOT NULL)) \
             AND COALESCE(ends_at, starts_at) >= ? ORDER BY starts_at, id"
        ))
        .bind(space.as_str())
        .bind(since)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Whether the person turned pushes off for this kind (`life_kind_prefs.push_off`).
    pub async fn life_push_off(&self, space: &SpaceId, kind: &str) -> Result<bool, DbError> {
        let off: Option<bool> = sqlx::query_scalar("SELECT push_off FROM life_kind_prefs WHERE space_id = ? AND kind = ?")
            .bind(space.as_str())
            .bind(kind)
            .fetch_optional(&self.pool)
            .await?;
        Ok(off.unwrap_or(false))
    }

    /// The space's armed reminders that haven't fired and are due by `by`.
    pub async fn life_reminders_due(&self, space: &SpaceId, by: DateTime<Utc>) -> Result<Vec<DueReminder>, DbError> {
        Ok(sqlx::query_as::<_, DueReminder>(
            "SELECT id, moment_id, at_key, fire_at, created_at FROM life_reminders \
             WHERE space_id = ? AND fired_at IS NULL AND fire_at <= ? ORDER BY fire_at, rowid",
        )
        .bind(space.as_str())
        .bind(by)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Marks a reminder fired (sent, or too late to send). False when it already was.
    pub async fn life_reminder_fired(&self, space: &SpaceId, id: &str, now: DateTime<Utc>) -> Result<bool, DbError> {
        Ok(sqlx::query("UPDATE life_reminders SET fired_at = ? WHERE space_id = ? AND id = ? AND fired_at IS NULL")
            .bind(now)
            .bind(space.as_str())
            .bind(id)
            .execute(&self.pool)
            .await?
            .rows_affected()
            == 1)
    }

    /// Writes a route step's result again after a leave-by recheck, only if it is still `old`
    /// (compare-and-set: a prepare that ran meanwhile wins). With `moved`, in the same
    /// transaction the step's unfired reminders move to the new leave time and one "Done
    /// quietly" receipt says so. True when written.
    #[allow(clippy::too_many_arguments)]
    pub async fn life_leave_recheck(
        &self,
        space: &SpaceId,
        moment_id: &str,
        step_key: &str,
        old: &str,
        new: &str,
        moved: Option<(DateTime<Utc>, &str)>,
        now: DateTime<Utc>,
    ) -> Result<bool, DbError> {
        let mut tx = self.pool.begin().await?;
        let n = sqlx::query(
            "UPDATE life_steps SET result = ?, updated_at = ? \
             WHERE space_id = ? AND moment_id = ? AND step_key = ? AND state = 'ready' AND result = ?",
        )
        .bind(new)
        .bind(now)
        .bind(space.as_str())
        .bind(moment_id)
        .bind(step_key)
        .bind(old)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if n != 1 {
            return Ok(false);
        }
        if let Some((leave_at, summary)) = moved {
            sqlx::query(
                "UPDATE life_reminders SET fire_at = ? WHERE space_id = ? AND moment_id = ? AND at_key = ? AND fired_at IS NULL",
            )
            .bind(leave_at)
            .bind(space.as_str())
            .bind(moment_id)
            .bind(step_key)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "INSERT INTO life_receipts (id, space_id, moment_id, step_key, action, summary, detail, undo, created_at) \
                 VALUES (?, ?, ?, ?, 'leave.moved', ?, '', 'not_undoable', ?)",
            )
            .bind(format!("lrcpt_{}", uuid::Uuid::new_v4().simple()))
            .bind(space.as_str())
            .bind(moment_id)
            .bind(step_key)
            .bind(summary)
            .bind(now)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(true)
    }

    /// What the loop last saw of this Moment's time and gate, if it looked before.
    pub async fn life_watch_seen(&self, space: &SpaceId, moment_id: &str) -> Result<Option<String>, DbError> {
        Ok(sqlx::query_scalar("SELECT seen FROM life_watch WHERE space_id = ? AND moment_id = ?")
            .bind(space.as_str())
            .bind(moment_id)
            .fetch_optional(&self.pool)
            .await?)
    }

    pub async fn life_watch_put(&self, space: &SpaceId, moment_id: &str, seen: &str, now: DateTime<Utc>) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO life_watch (space_id, moment_id, seen, updated_at) VALUES (?, ?, ?, ?) \
             ON CONFLICT(space_id, moment_id) DO UPDATE SET seen = excluded.seen, updated_at = excluded.updated_at",
        )
        .bind(space.as_str())
        .bind(moment_id)
        .bind(seen)
        .bind(now)
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}
