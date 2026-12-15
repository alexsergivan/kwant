//! Archived channels (archived-channel-quiet): `channels.archived_at`, what archiving one pauses,
//! and restoring it. Archived means read-only: nothing starts there and nothing is posted there;
//! its history stays readable and searchable.
//!
//! `routines.paused_by_channel_archive` marks the routines a channel's archive paused, so its
//! restore turns on only those. It is not `paused_by_archive`, which belongs to the SPACE archive:
//! restoring a space turns every one of those back on.

use super::models::Channel;
use super::waiting::WaitingItem;
use super::{Database, DbError};
use crate::routines::Schedule;
use chrono::{DateTime, Utc};

/// Every `SELECT` a [`Channel`] is read with: its columns and how many routines its archive paused.
pub(super) const CHANNEL_SELECT: &str = "SELECT c.*, (SELECT COUNT(*) FROM routines r \
     WHERE r.channel_id = c.id AND r.paused_by_channel_archive = 1) AS paused_routines FROM channels c";

/// Why a message, a turn or a run was refused, in words for the person (and a bot).
pub const CHANNEL_ARCHIVED: &str = "This channel is archived, so nothing new is posted or started there. Restore it first.";

/// Why a routine can't be on.
pub const ROUTINE_CHANNEL_ARCHIVED: &str =
    "This routine delivers to an archived channel. Restore the channel, or pick another one for the routine.";

/// Why an archived space's channel can't be restored on its own (409 `space_archived`).
pub const SPACE_ARCHIVED: &str = "This channel's space is archived: restore the space first.";

const PREFIX: &str = "archived-team-";

/// `name` without `prefix`, ignoring ASCII case.
fn without<'a>(name: &'a str, prefix: &str) -> Option<&'a str> {
    name.get(..prefix.len()).filter(|p| p.eq_ignore_ascii_case(prefix)).map(|_| &name[prefix.len()..])
}

/// What a restored channel is called: its name without `archived-team-`. Never `team-<name>`,
/// which would make it that team's chat (see [`Database::repair_team_channels`]). A name without the
/// prefix stays as it is.
fn plain_name(name: &str) -> String {
    let Some(mut rest) = without(name, PREFIX) else {
        return name.to_string();
    };
    while let Some(r) = without(rest, "team-").or_else(|| without(rest, "archived-")) {
        rest = r;
    }
    let rest = rest.trim();
    if rest.is_empty() { "restored".into() } else { rest.to_string() }
}

/// Marks channel `id` archived and pauses its enabled routines, inside the caller's transaction.
/// One already archived keeps its time. Returns how many routines were paused.
pub(super) async fn archive_on(conn: &mut sqlx::SqliteConnection, id: &str) -> Result<u64, DbError> {
    sqlx::query("UPDATE channels SET archived_at = COALESCE(archived_at, ?) WHERE id = ?")
        .bind(Utc::now())
        .bind(id)
        .execute(&mut *conn)
        .await?;
    Ok(sqlx::query(
        "UPDATE routines SET enabled = 0, next_run_at = NULL, paused_by_channel_archive = 1 WHERE channel_id = ? AND enabled = 1",
    )
    .bind(id)
    .execute(&mut *conn)
    .await?
    .rows_affected())
}

impl Database {
    /// Adds `channels.archived_at` and `routines.paused_by_channel_archive`. Additive, so an older
    /// binary still runs. Chats archived before the column existed (`archived-team-…`) are archived
    /// in the same transaction that adds it: once, so a restored channel is never archived again by
    /// a restart.
    pub(super) async fn migrate_channel_archive(&self) -> Result<(), DbError> {
        let has = |table: &'static str, column: &'static str| async move {
            let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM pragma_table_info(?) WHERE name = ?")
                .bind(table)
                .bind(column)
                .fetch_one(&self.pool)
                .await?;
            Ok::<bool, DbError>(n > 0)
        };
        let (channels, routines) = (has("channels", "archived_at").await?, has("routines", "paused_by_channel_archive").await?);
        if channels && routines {
            return Ok(());
        }
        let mut tx = self.begin_write().await?;
        if !routines {
            sqlx::query("ALTER TABLE routines ADD COLUMN paused_by_channel_archive INTEGER NOT NULL DEFAULT 0").execute(&mut *tx).await?;
        }
        if !channels {
            sqlx::query("ALTER TABLE channels ADD COLUMN archived_at TIMESTAMP").execute(&mut *tx).await?;
            let old: Vec<(String, String)> = sqlx::query_as("SELECT id, name FROM channels").fetch_all(&mut *tx).await?;
            for (id, name) in old.iter().filter(|(_, name)| without(name, PREFIX).is_some()) {
                let paused = archive_on(&mut tx, id).await?;
                tracing::info!(channel = %name, paused, "a deleted team's chat is now archived");
            }
        }
        tx.commit().await?;
        Ok(())
    }

    /// Whether channel `id` is archived. `false` for no such channel.
    pub async fn channel_archived(&self, id: &str) -> Result<bool, DbError> {
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM channels WHERE id = ? AND archived_at IS NOT NULL")
            .bind(id)
            .fetch_one(&self.pool)
            .await?;
        Ok(n > 0)
    }

    /// Every archived channel's id, in every space.
    pub async fn archived_channel_ids(&self) -> Result<Vec<String>, DbError> {
        Ok(sqlx::query_scalar("SELECT id FROM channels WHERE archived_at IS NOT NULL").fetch_all(&self.pool).await?)
    }

    /// Closes what still waits on the person in channel `id` and drops its parked turns. Returns the
    /// closed items, so each close can be said live.
    pub async fn close_channel_waits(&self, id: &str) -> Result<Vec<WaitingItem>, DbError> {
        let mut tx = self.begin_write().await?;
        let closed = sqlx::query_as::<_, WaitingItem>(
            "UPDATE waiting_on_person SET status = 'closed' WHERE channel_id = ? AND status != 'closed' RETURNING *",
        )
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;
        sqlx::query("UPDATE parked_turns SET status = 'dropped' WHERE channel_id = ? AND status = 'pending'")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(closed)
    }

    /// Takes channel `id`'s failed work out of Needs you: failed runs of the routines that deliver
    /// there and failed or interrupted hand-offs that started there. Nobody is reminded about an
    /// archived channel, and its Retry would only be refused. Records each in `attention_closed`
    /// (reason `channel_archived`) and returns them as `(kind, id, bot)`; one already closed isn't
    /// returned again.
    pub async fn close_failed_in_channel(&self, id: &str) -> Result<Vec<(String, String, String)>, DbError> {
        let mut found: Vec<(String, String, String)> = sqlx::query_as(
            "SELECT 'routine_run', r.id, rt.kwant_id FROM routine_runs r JOIN routines rt ON rt.id = r.routine_id
             WHERE rt.channel_id = ? AND r.status IN ('error', 'incomplete', 'needs_you')
               AND NOT EXISTS (SELECT 1 FROM attention_closed x WHERE x.kind = 'routine_run' AND x.ref_id = r.id)",
        )
        .bind(id)
        .fetch_all(&self.pool)
        .await?;
        found.extend(
            sqlx::query_as::<_, (String, String, String)>(
                "SELECT 'delegation', d.id, d.specialist_kwant_id FROM delegations d
                 WHERE d.origin_channel_id = ? AND d.status IN ('failed', 'interrupted')
                   AND NOT EXISTS (SELECT 1 FROM attention_closed x WHERE x.kind = 'delegation' AND x.ref_id = d.id)",
            )
            .bind(id)
            .fetch_all(&self.pool)
            .await?,
        );
        let mut closed = Vec::new();
        for (kind, item, bot) in found {
            if self.close_attention(&kind, &item, Some(&bot), super::away::CLOSED_CHANNEL_ARCHIVED).await? {
                closed.push((kind, item, bot));
            }
        }
        Ok(closed)
    }

    /// The person paused routine `id` themselves: it stays off when its channel is restored.
    pub async fn keep_routine_off(&self, id: &str) -> Result<(), DbError> {
        sqlx::query("UPDATE routines SET paused_by_channel_archive = 0 WHERE id = ? AND enabled = 0").bind(id).execute(&self.pool).await?;
        Ok(())
    }

    /// Open hand-offs that came from channel `id` and would post their result there.
    pub async fn open_delegations_from(&self, id: &str) -> Result<Vec<String>, DbError> {
        Ok(sqlx::query_scalar("SELECT id FROM delegations WHERE origin_channel_id = ? AND status IN ('queued', 'running') ORDER BY created_at")
            .bind(id)
            .fetch_all(&self.pool)
            .await?)
    }

    /// Restores channel `id` under its plain name ([`plain_name`], with `-2`, `-3`… when taken) and
    /// turns back on only the routines its archive paused, each with a next run after `now`: what it
    /// missed isn't run. A one-time routine whose time passed stays off. A channel that isn't
    /// archived comes back as it is; `None` for no such channel. An archived space's channel waits
    /// for its space ([`DbError::Conflict`]).
    pub async fn restore_channel(&self, id: &str, now: DateTime<Utc>) -> Result<Option<Channel>, DbError> {
        let mut tx = self.begin_write().await?;
        let row: Option<(String, String, bool, bool)> = sqlx::query_as(
            "SELECT name, space_id, archived_at IS NOT NULL, \
             space_id IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL) FROM channels WHERE id = ?",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((name, space, archived, space_archived)) = row else {
            tx.rollback().await?;
            return Ok(None);
        };
        if !archived {
            tx.rollback().await?;
            return self.get_channel(id).await;
        }
        if space_archived {
            tx.rollback().await?;
            return Err(DbError::Conflict(SPACE_ARCHIVED.into()));
        }
        let name = free_name(&mut tx, &space, id, &plain_name(&name)).await?;
        sqlx::query("UPDATE channels SET archived_at = NULL, name = ? WHERE id = ?").bind(&name).bind(id).execute(&mut *tx).await?;
        let paused: Vec<(String, String)> =
            sqlx::query_as("SELECT id, schedule FROM routines WHERE channel_id = ? AND paused_by_channel_archive = 1")
                .bind(id)
                .fetch_all(&mut *tx)
                .await?;
        for (routine, schedule) in paused {
            let schedule = serde_json::from_str::<Schedule>(&schedule).ok();
            let next = schedule.as_ref().and_then(|s| s.next_after(now, Some(now)));
            let on = next.is_some() || schedule.is_some_and(|s| s.event_only());
            sqlx::query("UPDATE routines SET enabled = ?, next_run_at = ?, paused_by_channel_archive = 0 WHERE id = ?")
                .bind(on)
                .bind(next)
                .bind(&routine)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        self.get_channel(id).await
    }
}

/// `base`, or `base-2`, `base-3`… when another channel of the space has it (ignoring case).
async fn free_name(conn: &mut sqlx::SqliteConnection, space: &str, id: &str, base: &str) -> Result<String, DbError> {
    for n in 1..1000 {
        let candidate = if n == 1 { base.to_string() } else { format!("{base}-{n}") };
        let taken: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM channels WHERE space_id = ? AND id != ? AND name = ? COLLATE NOCASE")
            .bind(space)
            .bind(id)
            .bind(&candidate)
            .fetch_one(&mut *conn)
            .await?;
        if taken == 0 {
            return Ok(candidate);
        }
    }
    Err(DbError::Conflict(format!("too many channels called #{base}")))
}

#[cfg(test)]
mod tests {
    use super::plain_name;

    #[test]
    fn a_restored_name_is_plain_and_never_a_teams_chat() {
        assert_eq!(plain_name("archived-team-tiktok"), "tiktok");
        assert_eq!(plain_name("Archived-Team-TikTok-2"), "TikTok-2");
        assert_eq!(plain_name("archived-team-team-sales"), "sales");
        assert_eq!(plain_name("archived-team-"), "restored");
        assert_eq!(plain_name("ideas"), "ideas");
        assert_eq!(plain_name("é-archived-team"), "é-archived-team");
    }
}
