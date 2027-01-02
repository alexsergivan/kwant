//! Turns a usage limit stopped before the bot did anything: parked until the limit resets
//! (`retry_at`), then run again. A run that meets the limit too waits once more ([`SECOND_WAIT`]), mostly
//! longer, and then it is over.

use super::{Database, DbError};
use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::FromRow;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, FromRow, PartialEq)]
pub struct ParkedTurn {
    pub id: String,
    pub kwant_id: String,
    pub channel_id: Option<String>,
    pub direct_kwant_id: Option<String>,
    pub thread_id: Option<String>,
    /// Set when the turn was a delegated task; then the delegation runs again instead.
    pub delegation_id: Option<String>,
    pub depth: i64,
    pub prompt: String,
    pub retry_at: DateTime<Utc>,
    /// "pending", "running", "done" or "dropped" (the chat moved on before the retry).
    pub status: String,
    pub created_at: DateTime<Utc>,
    /// Why it waits: "usage_limit" (the engine's limit) or "bot_budget" (G2: the bot is paused
    /// at its monthly budget; released early by Continue or a raise). "signed_out" rows wait for a
    /// sign-in with a status of their own (see [`super::kept_messages`]).
    #[sqlx(default)]
    pub reason: String,
    /// What its retry must still know of the turn, as bits: [`RESULTS_TURN`], [`HANDS_NOTHING_ON`],
    /// [`SECOND_WAIT`].
    /// 0: nothing, or a row from an older kwnt.
    #[serde(skip)]
    #[sqlx(default)]
    pub marks: i64,
}

/// The turn is the lead hearing its hand-offs' results (`server::routes::TurnOpts::lead_resume`).
pub const RESULTS_TURN: i64 = 1;

/// The @mentions in the turn's reply start nobody: it only follows up a reply that was handed on
/// already, or is one nobody hands on (`server::routes::TurnOpts::marks`). 2 is kept free.
pub const HANDS_NOTHING_ON: i64 = 4;

/// The turn waited for a usage limit before and met one again: its next run doesn't wait any more. A
/// new message in its row takes this away, as somebody asks again. So every run needs a message from
/// outside: one gives two runs at most.
pub const SECOND_WAIT: i64 = 8;

/// Stands between the messages one waiting row keeps (a budget's or a usage limit's).
pub const ANOTHER: &str = "[another message arrived while the bot was paused]";

/// A held prompt never grows past this; the oldest part goes first.
const MAX_HELD_PROMPT: usize = 64 * 1024;

pub struct NewParkedTurn {
    pub kwant_id: String,
    pub channel_id: Option<String>,
    pub direct_kwant_id: Option<String>,
    pub thread_id: Option<String>,
    pub delegation_id: Option<String>,
    pub depth: i64,
    pub prompt: String,
    pub retry_at: DateTime<Utc>,
    /// "usage_limit" or "bot_budget" (see [`ParkedTurn::reason`]).
    pub reason: &'static str,
}

/// What became of a turn a usage limit stopped, see [`Database::park_limited`].
#[derive(Debug, PartialEq)]
pub enum Limited {
    /// It waits in a row of its own.
    Parked(Box<ParkedTurn>),
    /// It waits in the row that was there already: one retry runs for all its messages, at this time.
    Joined(DateTime<Utc>),
    /// It doesn't wait, so nobody may be told that it will be answered.
    Not,
}

/// Starts the prompt of a parked row whose turn carried the person's late answer to a hand-off
/// that was opened again to wait (see [`Database::reopen_delegation_late`]): its retry runs that
/// prompt, not the hand-off's task. Never sent to a bot.
const LATE_ANSWER: &str = "[late answer]\n";

impl ParkedTurn {
    /// The prompt with the person's late answer, when the hand-off waits with one.
    pub fn late_answer(&self) -> Option<&str> {
        self.delegation_id.as_ref().and_then(|_| self.prompt.strip_prefix(LATE_ANSWER))
    }
}

/// `held` with `more` after it, kept under [`MAX_HELD_PROMPT`] by dropping the oldest part. A
/// late answer's mark stays.
fn appended(held: &str, more: &str) -> String {
    if let Some(answer) = held.strip_prefix(LATE_ANSWER) {
        return format!("{LATE_ANSWER}{}", appended(answer, more));
    }
    joined(held, ANOTHER, more)
}

/// The messages of `older` and after them those of `newer`, each once (`has(held, message)`).
fn older_first(older: &str, newer: &str, has: impl Fn(&str, &str) -> bool) -> String {
    newer.split(&format!("\n\n{ANOTHER}\n\n")).fold(older.to_string(), |held, m| if has(&held, m) { held } else { joined(&held, ANOTHER, m) })
}

/// `held`, the line `note` and `more`, kept under [`MAX_HELD_PROMPT`] by dropping the oldest part.
pub(super) fn joined(held: &str, note: &str, more: &str) -> String {
    let mut s = format!("{held}\n\n{note}\n\n{more}");
    if s.len() > MAX_HELD_PROMPT {
        let mut cut = s.len() - MAX_HELD_PROMPT;
        while !s.is_char_boundary(cut) {
            cut += 1;
        }
        s = s[cut..].to_string();
    }
    s
}

/// The chat a turn ran in, matched the way it was parked.
pub(super) const SAME_CHAT: &str = "kwant_id = ? AND COALESCE(channel_id, '') = ? AND COALESCE(direct_kwant_id, '') = ? \
     AND COALESCE(thread_id, '') = ?";

async fn insert_parked(tx: &mut sqlx::SqliteConnection, marks: i64, t: &NewParkedTurn, retry_at: DateTime<Utc>, since: DateTime<Utc>) -> Result<ParkedTurn, DbError> {
    Ok(sqlx::query_as::<_, ParkedTurn>(
        "INSERT INTO parked_turns (id, kwant_id, channel_id, direct_kwant_id, thread_id, delegation_id, depth, prompt, retry_at, status, created_at, reason, marks) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 'pending', ?, ?, ?) RETURNING *",
    )
    .bind(Uuid::new_v4().to_string())
    .bind(&t.kwant_id)
    .bind(&t.channel_id)
    .bind(&t.direct_kwant_id)
    .bind(&t.thread_id)
    .bind(&t.delegation_id)
    .bind(t.depth)
    .bind(&t.prompt)
    .bind(retry_at)
    .bind(since)
    .bind(t.reason)
    .bind(marks)
    .fetch_one(&mut *tx)
    .await?)
}

impl Database {
    pub(super) async fn migrate_parked(&self) -> Result<(), DbError> {
        for stmt in [
            "CREATE TABLE IF NOT EXISTS parked_turns (
                id TEXT PRIMARY KEY,
                kwant_id TEXT NOT NULL,
                channel_id TEXT,
                direct_kwant_id TEXT,
                thread_id TEXT,
                delegation_id TEXT,
                depth INTEGER NOT NULL DEFAULT 0,
                prompt TEXT NOT NULL,
                retry_at TIMESTAMP NOT NULL,
                status TEXT NOT NULL DEFAULT 'pending',
                created_at TIMESTAMP NOT NULL
            )",
            "CREATE INDEX IF NOT EXISTS parked_turns_due ON parked_turns (status, retry_at)",
            // A delegation restarted after a kwnt restart is restarted only once
            "ALTER TABLE delegations ADD COLUMN retries INTEGER NOT NULL DEFAULT 0",
            // held-results-turn-keeps-its-mark: see `ParkedTurn::marks`
            "ALTER TABLE parked_turns ADD COLUMN marks INTEGER NOT NULL DEFAULT 0",
        ] {
            let _ = sqlx::query(stmt).execute(&self.pool).await;
        }
        Ok(())
    }

    /// Whether a usage-limit retry or budget hold is still waiting for `kwant_id` in the chat with
    /// that channel and thread (any direct chat of the bot when both are `None`). The P1 watcher
    /// leaves a task alone while its bot has one waiting where the mission runs it (D9).
    pub async fn parked_waiting_in(&self, kwant_id: &str, channel_id: Option<&str>, thread_id: Option<&str>) -> Result<bool, DbError> {
        let n: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM parked_turns WHERE status = 'pending' AND kwant_id = ? \
             AND COALESCE(channel_id, '') = ? AND COALESCE(thread_id, '') = ?",
        )
        .bind(kwant_id)
        .bind(channel_id.unwrap_or(""))
        .bind(thread_id.unwrap_or(""))
        .fetch_one(&self.pool)
        .await?;
        Ok(n > 0)
    }

    /// [`Database::park_marked`] for a turn without marks.
    pub async fn park_turn(&self, t: &NewParkedTurn) -> Result<Option<ParkedTurn>, DbError> {
        self.park_marked(0, t).await
    }

    /// Parks a turn; `None` when one is already waiting for that bot in that chat (it keeps its
    /// time, so a chat gets at most one retry). A turn a usage limit stopped goes through
    /// [`Database::park_limited`], which keeps every message. `marks`: see
    /// [`ParkedTurn::marks`]. A turn that answers several messages keeps only the marks all of them
    /// had: a `Done:` to the person's own message counts, whatever is held with it.
    pub async fn park_marked(&self, marks: i64, t: &NewParkedTurn) -> Result<Option<ParkedTurn>, DbError> {
        let mut tx = self.begin_write().await?;
        let waiting: Option<(String, String, String, DateTime<Utc>)> = sqlx::query_as(&format!(
            "SELECT id, prompt, reason, retry_at FROM parked_turns WHERE status = 'pending' AND {SAME_CHAT}"
        ))
        .bind(&t.kwant_id)
        .bind(t.channel_id.as_deref().unwrap_or(""))
        .bind(t.direct_kwant_id.as_deref().unwrap_or(""))
        .bind(t.thread_id.as_deref().unwrap_or(""))
        .fetch_optional(&mut *tx)
        .await?;
        if let Some((id, prompt, reason, retry_at)) = waiting {
            // A budget hold keeps every message, oldest first (G2: held, not dropped); a usage-limit
            // retry already waiting in that chat becomes a budget hold
            if t.reason != "bot_budget" && prompt.starts_with(LATE_ANSWER) {
                // The person answered another question meanwhile: the one retry gets both answers
                sqlx::query("UPDATE parked_turns SET prompt = ? WHERE id = ?").bind(appended(&prompt, &t.prompt)).bind(&id).execute(&mut *tx).await?;
                tx.commit().await?;
            } else if t.reason == "bot_budget" {
                sqlx::query("UPDATE parked_turns SET prompt = ?, reason = 'bot_budget', retry_at = ?, marks = marks & ? WHERE id = ?")
                    .bind(appended(&prompt, &t.prompt))
                    .bind(if reason == "bot_budget" { retry_at } else { retry_at.max(t.retry_at) })
                    .bind(marks)
                    .bind(&id)
                    .execute(&mut *tx)
                    .await?;
                tx.commit().await?;
            } else {
                tx.rollback().await?;
            }
            return Ok(None);
        }
        let row = insert_parked(&mut tx, marks, t, t.retry_at, Utc::now()).await?;
        tx.commit().await?;
        Ok(Some(row))
    }

    /// Parks a turn a usage limit stopped, so that the promise "I'll answer then" holds for every
    /// message: the chat's waiting row takes it in, oldest first, as a budget hold does. `has` says
    /// whether the row's prompt has that message already (sent again: kept once). The row then runs at
    /// `t.retry_at`, the newest word on when an account is back and the time this message is told.
    ///
    /// Not kept beside a row that runs something else than its messages: a hand-off's (it runs the
    /// task), a restart's or a busy browser's (its prompt is about one cut-off reply). Nor is a
    /// hand-off's own turn put among a chat's messages: the hand-off wouldn't know that it waits.
    pub async fn park_limited(&self, marks: i64, t: &NewParkedTurn, has: impl Fn(&str) -> bool) -> Result<Limited, DbError> {
        // A late answer is always added: its hand-off looks for it at the end
        let with = |row: &ParkedTurn| if row.late_answer().is_none() && has(&row.prompt) { row.prompt.clone() } else { appended(&row.prompt, &t.prompt) };
        self.park_at_limit(marks, t, t.retry_at, Utc::now(), with).await
    }

    /// [`Database::park_limited`] for the run of a turn that had waited since `since` and met the limit
    /// again: it waits once more ([`SECOND_WAIT`]), still since then. `t.prompt` holds its messages as they
    /// waited. A message that opened a row of its own meanwhile stands after them; of two runs that met the
    /// limit one after the other, the one that waited longer stands first. `has(held, message)`: whether
    /// `held` has it already.
    ///
    /// It waits until `second_at` (`profiles::GlobalPlan::second_out_until`), as no try follows. Beside a
    /// message that has its first wait the row runs at `t.retry_at`, which that message was promised, and
    /// can wait again.
    pub async fn park_limited_again(&self, marks: i64, t: &NewParkedTurn, second_at: DateTime<Utc>, since: DateTime<Utc>, has: impl Fn(&str, &str) -> bool) -> Result<Limited, DbError> {
        let with = |row: &ParkedTurn| match row.late_answer() {
            // Its mark stays, and its last answer is kept as it is
            Some(answer) => format!("{LATE_ANSWER}{}", joined(&t.prompt, ANOTHER, answer)),
            None if row.created_at < since => older_first(&row.prompt, &t.prompt, &has),
            None => older_first(&t.prompt, &row.prompt, &has),
        };
        self.park_at_limit(marks | SECOND_WAIT, t, second_at, since, with).await
    }

    /// `second_at`: when a row runs that has its second wait. `with`: the prompt of the chat's waiting row once
    /// it takes the turn in.
    async fn park_at_limit(&self, marks: i64, t: &NewParkedTurn, second_at: DateTime<Utc>, since: DateTime<Utc>, with: impl Fn(&ParkedTurn) -> String) -> Result<Limited, DbError> {
        let time = |marks: i64| if marks & SECOND_WAIT == 0 { t.retry_at } else { second_at };
        let mut tx = self.begin_write().await?;
        let waiting: Option<ParkedTurn> = sqlx::query_as(&format!("SELECT * FROM parked_turns WHERE status = 'pending' AND {SAME_CHAT}"))
            .bind(&t.kwant_id)
            .bind(t.channel_id.as_deref().unwrap_or(""))
            .bind(t.direct_kwant_id.as_deref().unwrap_or(""))
            .bind(t.thread_id.as_deref().unwrap_or(""))
            .fetch_optional(&mut *tx)
            .await?;
        let Some(row) = waiting else {
            let row = insert_parked(&mut tx, marks, t, time(marks), since).await?;
            tx.commit().await?;
            return Ok(Limited::Parked(Box::new(row)));
        };
        let retry_at = if row.late_answer().is_some() {
            // The person answered another question meanwhile: the one retry gets both answers
            row.retry_at
        } else if row.reason == t.reason && row.delegation_id.is_none() && t.delegation_id.is_none() {
            time(row.marks & marks)
        } else {
            return Ok(Limited::Not);
        };
        sqlx::query("UPDATE parked_turns SET prompt = ?, retry_at = ?, created_at = ?, marks = marks & ? WHERE id = ?")
            .bind(with(&row))
            .bind(retry_at)
            .bind(row.created_at.min(since))
            .bind(marks)
            .bind(&row.id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(Limited::Joined(retry_at))
    }

    /// The parked turns due by `now`, each claimed (`running`) so it runs once, with every message it
    /// has by then.
    pub async fn take_due_parked(&self, now: DateTime<Utc>) -> Result<Vec<ParkedTurn>, DbError> {
        let due = sqlx::query_as::<_, ParkedTurn>("SELECT * FROM parked_turns WHERE status = 'pending' AND retry_at <= ? ORDER BY retry_at, created_at")
            .bind(now)
            .fetch_all(&self.pool)
            .await?;
        let mut claimed = Vec::new();
        for p in due {
            // As it is now: a message may have joined since it was read, which can also move its time
            let now_running = sqlx::query_as::<_, ParkedTurn>(
                "UPDATE parked_turns SET status = 'running' WHERE id = ? AND status = 'pending' AND retry_at <= ? RETURNING *",
            )
            .bind(&p.id)
            .bind(now)
            .fetch_optional(&self.pool)
            .await?;
            claimed.extend(now_running);
        }
        Ok(claimed)
    }

    pub async fn next_parked_due(&self) -> Result<Option<DateTime<Utc>>, DbError> {
        let row: Option<(DateTime<Utc>,)> =
            sqlx::query_as("SELECT retry_at FROM parked_turns WHERE status = 'pending' ORDER BY retry_at LIMIT 1")
                .fetch_optional(&self.pool)
                .await?;
        Ok(row.map(|(at,)| at))
    }

    pub async fn set_parked_status(&self, id: &str, status: &str) -> Result<(), DbError> {
        sqlx::query("UPDATE parked_turns SET status = ? WHERE id = ?").bind(status).bind(id).execute(&self.pool).await?;
        Ok(())
    }

    /// A later turn in the same chat got through: the parked one would repeat it, so it's dropped.
    /// Returns what it dropped, each row once.
    pub async fn drop_parked_for_chat(
        &self,
        kwant_id: &str,
        channel_id: Option<&str>,
        direct_kwant_id: Option<&str>,
        thread_id: Option<&str>,
    ) -> Result<Vec<ParkedTurn>, DbError> {
        Ok(sqlx::query_as::<_, ParkedTurn>(&format!(
            "UPDATE parked_turns SET status = 'dropped' WHERE status = 'pending' AND delegation_id IS NULL AND {SAME_CHAT} \
             RETURNING *"
        ))
        .bind(kwant_id)
        .bind(channel_id.unwrap_or(""))
        .bind(direct_kwant_id.unwrap_or(""))
        .bind(thread_id.unwrap_or(""))
        .fetch_all(&self.pool)
        .await?)
    }

    /// The first messages the bot called `name` left in chat `context` from `since` on (its whole
    /// second counts), oldest first: whether that chat was told a parked turn runs again.
    pub async fn bot_said_since(&self, context: &str, name: &str, since: DateTime<Utc>) -> Result<Vec<String>, DbError> {
        Ok(sqlx::query_scalar(
            "SELECT text FROM messages WHERE (channel_id = ?1 OR direct_kwant_id = ?1 OR thread_id = ?1) \
             AND sender_role = 'kwant' AND sender_id = ?2 AND CAST(strftime('%s', created_at) AS INTEGER) >= ?3 \
             ORDER BY created_at, rowid LIMIT 20",
        )
        .bind(context)
        .bind(name)
        .bind(since.timestamp())
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn parked_for_delegation(&self, delegation_id: &str) -> Result<Option<ParkedTurn>, DbError> {
        Ok(sqlx::query_as::<_, ParkedTurn>("SELECT * FROM parked_turns WHERE delegation_id = ? AND status = 'pending' LIMIT 1")
            .bind(delegation_id)
            .fetch_optional(&self.pool)
            .await?)
    }

    /// The hand-off's waiting retry won't run: the hand-off was stopped, or it went on without it.
    /// With `prompt`, only the row that waits with exactly that one.
    pub async fn drop_parked_for_delegation(&self, delegation_id: &str, prompt: Option<&str>) -> Result<u64, DbError> {
        let res = sqlx::query(
            "UPDATE parked_turns SET status = 'dropped' WHERE delegation_id = ?1 AND status = 'pending' AND (?2 IS NULL OR prompt = ?2)",
        )
        .bind(delegation_id)
        .bind(prompt)
        .execute(&self.pool)
        .await?;
        Ok(res.rows_affected())
    }

    /// Opens a delegation that had ended (at `ended_at`) again, because the turn after a late
    /// answer waits as `parked`: it runs until that retry has. Its first result is no longer its
    /// result, its old follow-up time gives no "still working" note, and it waits for no other
    /// hand-off. `false`, and nothing changes, when it was opened again since (sent back, carried
    /// on) or `parked` doesn't wait any more.
    pub async fn reopen_delegation_late(&self, id: &str, ended_at: Option<DateTime<Utc>>, parked: &str) -> Result<bool, DbError> {
        let mut tx = self.begin_write().await?;
        let waits = sqlx::query("UPDATE parked_turns SET prompt = ? || prompt WHERE id = ? AND status = 'pending'")
            .bind(LATE_ANSWER)
            .bind(parked)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        let opened = sqlx::query(
            "UPDATE delegations SET status = 'running', error = NULL, result_message_id = NULL, ended_at = NULL, retries = 0, followed_up = 1, \
             after_delegation_id = NULL \
             WHERE id = ? AND ended_at IS ? AND status NOT IN ('queued', 'running')",
        )
        .bind(id)
        .bind(ended_at)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if waits == 0 || opened == 0 {
            tx.rollback().await?;
            return Ok(false);
        }
        tx.commit().await?;
        Ok(true)
    }

    /// Usage-limit retries still waiting (not budget holds), for the bots' status.
    pub async fn pending_limit_retries(&self) -> Result<Vec<ParkedTurn>, DbError> {
        Ok(sqlx::query_as::<_, ParkedTurn>("SELECT * FROM parked_turns WHERE status = 'pending' AND reason = 'usage_limit' ORDER BY retry_at")
            .fetch_all(&self.pool)
            .await?)
    }

    /// The turns still waiting for a usage limit to reset (pending, reason "usage_limit"), oldest
    /// first: a bot with one reads "waits for the usage limit" in its status (limit-wait-status).
    pub async fn pending_usage_limit_parked(&self) -> Result<Vec<ParkedTurn>, DbError> {
        Ok(sqlx::query_as::<_, ParkedTurn>(
            "SELECT * FROM parked_turns WHERE status = 'pending' AND reason = 'usage_limit' ORDER BY created_at",
        )
        .fetch_all(&self.pool)
        .await?)
    }

    /// The chats (channel, thread or bot ids) with work that is under way or goes on by itself or
    /// when the person answers: a running, parked or kept turn, a hand-off and the chat that waits
    /// for it, an open question, step, reminder, approval card or app suggestion, a mission's task
    /// that is due and a task that waits for its check or its next try. A try that has begun is a
    /// turn or a due task itself; it stays 'running' while its task lies in review, so it doesn't
    /// count. A chat that such a chat handed work to counts too when that ended after
    /// `handed_in_since`: its files are read next.
    pub async fn chats_with_open_work(&self, handed_in_since: DateTime<Utc>) -> Result<std::collections::HashSet<String>, DbError> {
        let ids: Vec<String> = sqlx::query_scalar(
            "WITH RECURSIVE open(a, b, c) AS (
                SELECT COALESCE(channel_id, thread_id, direct_kwant_id, kwant_id), thread_id, direct_kwant_id FROM running_turns
                UNION ALL SELECT channel_id, thread_id, direct_kwant_id FROM parked_turns WHERE status NOT IN ('done', 'dropped')
                UNION ALL SELECT channel_id, thread_id, direct_kwant_id FROM questions WHERE status = 'open'
                UNION ALL SELECT channel_id, thread_id, direct_kwant_id FROM human_steps WHERE status = 'open'
                UNION ALL SELECT channel_id, thread_id, direct_kwant_id FROM waiting_on_person WHERE status <> 'closed'
                UNION ALL SELECT channel_id, thread_id, direct_kwant_id FROM mcp_suggestions WHERE status IN ('pending', 'installing')
                UNION ALL SELECT json_extract(resume, '$.channel_id'), json_extract(resume, '$.thread_id'), json_extract(resume, '$.direct_kwant_id')
                    FROM approvals WHERE status IN ('pending', 'waiting') AND json_valid(resume)
                UNION ALL SELECT origin_channel_id, origin_thread_id, origin_kwant_id FROM delegations WHERE status IN ('queued', 'running')
                UNION ALL SELECT thread_id, NULL, NULL FROM delegations WHERE status IN ('queued', 'running')
                UNION ALL SELECT COALESCE(m.channel_id, t.channel_id), COALESCE(m.thread_id, t.thread_id),
                    COALESCE(t.owner_kwant_id, t.suggested_kwant_id, m.lead_kwant_id, t.direct_kwant_id)
                    FROM tasks t LEFT JOIN missions m ON m.id = t.mission_id
                    WHERE (m.status = 'active' AND t.state IN ('ready', 'working'))
                       OR (t.state = 'review' AND t.id IN (SELECT task_id FROM outcome_checks WHERE status IN ('running', 'waiting')))
                       OR t.id IN (SELECT task_id FROM autofix_attempts WHERE status = 'scheduled')
             ),
             chats(id) AS (
                SELECT a FROM open WHERE a IS NOT NULL UNION SELECT b FROM open WHERE b IS NOT NULL UNION SELECT c FROM open WHERE c IS NOT NULL
                UNION SELECT d.thread_id FROM chats JOIN delegations d ON chats.id IN (d.origin_channel_id, d.origin_thread_id, d.origin_kwant_id)
                    WHERE d.ended_at > ?
             )
             SELECT id FROM chats",
        )
        .bind(handed_in_since)
        .fetch_all(&self.pool)
        .await?;
        Ok(ids.into_iter().collect())
    }

    /// Whether a turn of `chat` (a channel, thread or bot id) that a restart cut off is about to go
    /// on: a reply that waits to, or was claimed ([`Self::take_due_parked`]) and has no job yet, or a
    /// hand-off that [`Self::restart_open_delegations`] starts again. A turn that waits for a limit
    /// isn't one: that can take days. Only right after a start: a line nobody could update, on a full
    /// disk, says so for good.
    pub async fn chat_goes_on(&self, chat: &str) -> Result<bool, DbError> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (
                SELECT 1 FROM parked_turns
                    WHERE COALESCE(channel_id, thread_id, direct_kwant_id, kwant_id) = ?1 AND status IN ('pending', 'running') AND reason = 'restart'
                UNION ALL SELECT 1 FROM delegations d
                    WHERE d.thread_id = ?1 AND d.status IN ('queued', 'running') AND d.after_delegation_id IS NULL
                    AND NOT EXISTS (SELECT 1 FROM parked_turns p WHERE p.delegation_id = d.id AND p.status = 'pending'))",
        )
        .bind(chat)
        .fetch_one(&self.pool)
        .await?)
    }

    pub async fn list_parked(&self) -> Result<Vec<ParkedTurn>, DbError> {
        Ok(sqlx::query_as::<_, ParkedTurn>("SELECT * FROM parked_turns ORDER BY created_at").fetch_all(&self.pool).await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(kwant: &str, thread: &str, retry_at: DateTime<Utc>, reason: &'static str) -> NewParkedTurn {
        NewParkedTurn {
            kwant_id: kwant.into(),
            channel_id: None,
            direct_kwant_id: None,
            thread_id: Some(thread.into()),
            delegation_id: None,
            depth: 0,
            prompt: "hi".into(),
            retry_at,
            reason,
        }
    }

    /// A held turn that answers the person's own message too isn't a results turn any more; a row an
    /// older kwnt wrote isn't one either. What waits keeps its mark over a restart.
    #[tokio::test]
    async fn a_held_turn_is_a_results_turn_only_when_all_it_answers_was() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let back = Utc::now() + chrono::Duration::hours(1);
        let (results, own) = (RESULTS_TURN, 0);
        for (chat, held, marks) in [
            ("one", vec![("usage_limit", results)], results),
            ("own", vec![("usage_limit", own)], own),
            ("both", vec![("bot_budget", results), ("bot_budget", results)], results),
            ("person-second", vec![("bot_budget", results), ("bot_budget", own)], own),
            ("person-first", vec![("bot_budget", own), ("bot_budget", results)], own),
            ("limit-then-budget", vec![("usage_limit", results), ("bot_budget", own)], own),
            // The second one isn't kept: the retry runs the first
            ("limit-twice", vec![("usage_limit", results), ("usage_limit", own)], results),
        ] {
            for (reason, marks) in held {
                db.park_marked(marks, &turn("lead", chat, back, reason)).await.unwrap();
            }
            let rows = db.list_parked().await.unwrap();
            let row: Vec<i64> = rows.iter().filter(|p| p.thread_id.as_deref() == Some(chat)).map(|p| p.marks).collect();
            assert_eq!(row, [marks], "{chat}");
        }
        sqlx::query("INSERT INTO parked_turns (id, kwant_id, thread_id, prompt, retry_at, created_at) VALUES ('old', 'lead', 'old', 'hi', ?1, ?1)")
            .bind(back)
            .execute(&db.pool)
            .await
            .unwrap();
        drop(db);
        let db = Database::init(tmp.path()).await.unwrap();
        let due = db.take_due_parked(back).await.unwrap();
        let marked: Vec<&str> = due.iter().filter(|p| p.marks == RESULTS_TURN).filter_map(|p| p.thread_id.as_deref()).collect();
        assert_eq!((due.len(), marked), (8, vec!["one", "both", "limit-twice"]));
    }

    #[tokio::test]
    async fn dropping_a_chats_parked_turn_says_what_it_dropped_once() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let back = Utc::now() + chrono::Duration::hours(1);
        db.park_turn(&turn("res", "th1", back, "browser_busy_1")).await.unwrap().unwrap();
        db.park_turn(&turn("res", "th2", back, "usage_limit")).await.unwrap().unwrap();
        let handed = NewParkedTurn { delegation_id: Some("d1".into()), ..turn("res", "th3", back, "browser_busy_1") };
        db.park_turn(&handed).await.unwrap().unwrap();
        for (thread, dropped) in [("th1", vec!["browser_busy_1"]), ("th1", vec![]), ("th2", vec!["usage_limit"]), ("th3", vec![])] {
            let rows = db.drop_parked_for_chat("res", None, None, Some(thread)).await.unwrap();
            assert_eq!(rows.iter().map(|p| p.reason.as_str()).collect::<Vec<_>>(), dropped, "{thread}");
            assert!(rows.iter().all(|p| p.status == "dropped" && p.prompt == "hi"), "{rows:?}");
        }
        assert!(db.parked_for_delegation("d1").await.unwrap().is_some(), "a hand-off's own retry stays");
    }

    #[tokio::test]
    async fn only_pending_usage_limit_rows_count_as_a_limit_wait() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let back = Utc::now() + chrono::Duration::hours(1);
        let limit = db.park_turn(&turn("res", "th1", back, "usage_limit")).await.unwrap().unwrap();
        db.park_turn(&turn("wri", "th2", back, "bot_budget")).await.unwrap().unwrap();
        db.park_turn(&turn("ed", "th3", back, "restart")).await.unwrap().unwrap();
        let waits = db.pending_usage_limit_parked().await.unwrap();
        assert_eq!(waits.iter().map(|p| (p.kwant_id.as_str(), p.retry_at)).collect::<Vec<_>>(), vec![("res", limit.retry_at)]);
        // A bot_budget hold keeps its own paused flow; once the retry runs, the wait is over
        db.set_parked_status(&limit.id, "running").await.unwrap();
        assert!(db.pending_usage_limit_parked().await.unwrap().is_empty());
    }

    fn says(t: NewParkedTurn, prompt: &str) -> NewParkedTurn {
        NewParkedTurn { prompt: prompt.into(), ..t }
    }

    /// Whether a row has exactly this message.
    fn exactly(prompt: &str) -> impl Fn(&str) -> bool + '_ {
        move |row| row.split(&format!("\n\n{ANOTHER}\n\n")).any(|m| m == prompt)
    }

    #[tokio::test]
    async fn a_usage_limits_row_takes_in_every_message_once() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let back = Utc::now() + chrono::Duration::hours(1);
        let later = back + chrono::Duration::hours(2);
        let limited = |thread: &str, at, prompt: &str| says(turn("res", thread, at, "usage_limit"), prompt);
        let marks = RESULTS_TURN | HANDS_NOTHING_ON;
        assert!(matches!(db.park_limited(marks, &limited("th1", back, "one"), exactly("one")).await.unwrap(), Limited::Parked(_)));
        for (at, prompt, marks) in [(back, "two", HANDS_NOTHING_ON), (back, "one", HANDS_NOTHING_ON), (later, "three", HANDS_NOTHING_ON), (later, "two", HANDS_NOTHING_ON)] {
            assert_eq!(db.park_limited(marks, &limited("th1", at, prompt), exactly(prompt)).await.unwrap(), Limited::Joined(at), "{prompt}");
        }
        let rows = db.list_parked().await.unwrap();
        assert_eq!(rows.len(), 1, "one retry for all: {rows:?}");
        assert_eq!(rows[0].prompt, ["one", "two", "three"].join(&format!("\n\n{ANOTHER}\n\n")), "oldest first");
        assert_eq!(rows[0].marks, HANDS_NOTHING_ON, "only what all of them had");
        assert_eq!(rows[0].retry_at, later, "when the newest line says an account is back");

        // Another thread and another bot have a row of their own
        for t in [limited("th2", back, "two"), NewParkedTurn { kwant_id: "wri".into(), ..limited("th1", back, "two") }] {
            assert!(matches!(db.park_limited(0, &t, exactly("two")).await.unwrap(), Limited::Parked(_)));
        }
        // Once the retry has begun, the next message waits anew
        db.set_parked_status(&rows[0].id, "running").await.unwrap();
        assert!(matches!(db.park_limited(0, &limited("th1", back, "one"), exactly("one")).await.unwrap(), Limited::Parked(_)));
    }

    #[tokio::test]
    async fn a_usage_limits_row_drops_the_oldest_part_when_it_grows_too_long() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let back = Utc::now() + chrono::Duration::hours(1);
        for prompt in [format!("oldest {}", "é".repeat(MAX_HELD_PROMPT / 2)), "newest".to_string()] {
            let kept = db.park_limited(0, &says(turn("res", "th1", back, "usage_limit"), &prompt), |_| false).await.unwrap();
            assert_ne!(kept, Limited::Not);
        }
        let row = db.list_parked().await.unwrap().remove(0);
        assert!(row.prompt.len() <= MAX_HELD_PROMPT && !row.prompt.contains("oldest") && row.prompt.ends_with("newest"), "{}", row.prompt.len());
    }

    /// Whether `held` has exactly this message.
    fn has(held: &str, message: &str) -> bool {
        exactly(message)(held)
    }

    fn all(messages: &[&str]) -> String {
        messages.join(&format!("\n\n{ANOTHER}\n\n"))
    }

    /// a-retry-at-the-limit-waits-once-more: the run of a turn that waited met the limit too.
    #[tokio::test]
    async fn a_run_that_meets_the_limit_again_waits_as_it_did() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let back = Utc::now();
        let later = back + chrono::Duration::hours(1);
        let second_at = back + chrono::Duration::days(3);
        let since = back - chrono::Duration::days(3);
        let limited = |prompt: &str| says(turn("res", "th1", later, "usage_limit"), prompt);
        let row = || async { db.list_parked().await.unwrap().into_iter().find(|p| p.status == "pending").unwrap() };

        let two = all(&["one", "two"]);
        assert!(matches!(db.park_limited_again(RESULTS_TURN, &limited(&two), second_at, since, has).await.unwrap(), Limited::Parked(_)));
        let second = row().await;
        assert_eq!((second.prompt.as_str(), second.marks, second.created_at, second.retry_at), (two.as_str(), RESULTS_TURN | SECOND_WAIT, since, second_at), "until the second time");
        // Somebody asks again: all of them get another go, also with the same words, and at the time told now
        for (message, held) in [("three", all(&["one", "two", "three"])), ("two", two.clone())] {
            db.set_parked_status(&row().await.id, "done").await.unwrap();
            db.park_limited_again(0, &limited(&two), second_at, since, has).await.unwrap();
            assert_eq!(db.park_limited(0, &limited(message), exactly(message)).await.unwrap(), Limited::Joined(later));
            let now = row().await;
            assert_eq!((now.prompt, now.marks, now.created_at, now.retry_at), (held, 0, since, later), "{message}");
        }
    }

    /// While the retry ran, newer messages opened a row of their own.
    #[tokio::test]
    async fn a_run_that_meets_the_limit_again_stands_before_what_came_since() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let (first, newest) = (Utc::now() + chrono::Duration::hours(1), Utc::now() + chrono::Duration::hours(2));
        let second_at = Utc::now() + chrono::Duration::days(3);
        let since = Utc::now() - chrono::Duration::days(3);
        let limited = |thread: &str, at, prompt: &str| says(turn("res", thread, at, "usage_limit"), prompt);
        let row = |thread: &'static str| {
            let db = &db;
            async move { db.list_parked().await.unwrap().into_iter().find(|p| p.thread_id.as_deref() == Some(thread)).unwrap() }
        };
        let old = all(&["one", "two"]);
        // One of the old ones was sent again too: once, where it stood
        for message in ["two", "three", "four"] {
            db.park_limited(0, &limited("th1", first, message), exactly(message)).await.unwrap();
        }
        assert_eq!(db.park_limited_again(0, &limited("th1", newest, &old), second_at, since, has).await.unwrap(), Limited::Joined(newest));
        let now = row("th1").await;
        assert_eq!(now.prompt, all(&["one", "two", "three", "four"]));
        assert_eq!((now.marks, now.created_at, now.retry_at), (0, since, newest), "the new ones have their first wait before them");

        // Both had waited before: one run is left for them, whichever met the limit first
        let (one, two) = (("one", since), ("two", since + chrono::Duration::hours(1)));
        for (thread, order) in [("th2", [two, one]), ("th8", [one, two])] {
            for (message, since) in order {
                db.park_limited_again(RESULTS_TURN, &limited(thread, first, message), second_at, since, has).await.unwrap();
            }
            let now = row(thread).await;
            assert_eq!((now.prompt, now.marks, now.created_at, now.retry_at), (all(&["one", "two"]), RESULTS_TURN | SECOND_WAIT, since, second_at), "{thread}");
        }

        // A late answer's row keeps its mark, its time and its last answer
        let handed = NewParkedTurn { delegation_id: Some("d1".into()), ..limited("th3", first, &format!("{LATE_ANSWER}eu")) };
        db.park_turn(&handed).await.unwrap().unwrap();
        assert_eq!(db.park_limited_again(0, &limited("th3", newest, &all(&["one", "eu"])), second_at, since, has).await.unwrap(), Limited::Joined(first));
        let late = row("th3").await;
        assert_eq!((late.late_answer(), late.retry_at), (Some(all(&["one", "eu", "eu"]).as_str()), first));

        // Where it wouldn't run it isn't put, as any message
        for (thread, reason) in [("th4", "restart"), ("th5", "browser_busy_1"), ("th6", "bot_budget")] {
            let there = db.park_turn(&turn("res", thread, first, reason)).await.unwrap().unwrap();
            assert_eq!(db.park_limited_again(0, &limited(thread, newest, "one"), second_at, since, has).await.unwrap(), Limited::Not, "{reason}");
            assert_eq!(db.list_parked().await.unwrap().into_iter().find(|p| p.id == there.id), Some(there), "{reason}");
        }
        // Too long together: the oldest part goes
        let long = "é".repeat(MAX_HELD_PROMPT / 2);
        db.park_limited(0, &limited("th7", first, "newest"), |_| false).await.unwrap();
        db.park_limited_again(0, &limited("th7", newest, &format!("oldest {long}")), second_at, since, has).await.unwrap();
        let cut = row("th7").await.prompt;
        assert!(cut.len() <= MAX_HELD_PROMPT && !cut.contains("oldest") && cut.ends_with("newest"), "{}", cut.len());
    }

    /// A message can join a row after the due ones were read: it was promised an answer too.
    #[tokio::test]
    async fn a_message_that_joins_as_the_retries_start_is_run() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let now = Utc::now();
        for (thread, secs) in [("th1", 3), ("th2", 2), ("th3", 1)] {
            let t = says(turn("res", thread, now - chrono::Duration::seconds(secs), "usage_limit"), "one");
            assert_ne!(db.park_limited(0, &t, |_| false).await.unwrap(), Limited::Not);
        }
        // While the first is claimed, a message joins the second, and one joins the third and moves its time
        let joins = "CREATE TRIGGER joins AFTER UPDATE OF status ON parked_turns WHEN NEW.thread_id = 'th1' BEGIN \
            UPDATE parked_turns SET prompt = prompt || ' and two' WHERE thread_id <> 'th1'; \
            UPDATE parked_turns SET retry_at = '2999-01-01T00:00:00+00:00' WHERE thread_id = 'th3'; END";
        sqlx::query(joins).execute(&db.pool).await.unwrap();
        let run = db.take_due_parked(now).await.unwrap();
        let run: Vec<_> = run.iter().map(|p| (p.thread_id.as_deref().unwrap(), p.prompt.as_str(), p.status.as_str())).collect();
        assert_eq!(run, [("th1", "one", "running"), ("th2", "one and two", "running")], "the third waits for its new time");
        let waits: Vec<_> = db.list_parked().await.unwrap().into_iter().filter(|p| p.status == "pending").map(|p| p.prompt).collect();
        assert_eq!(waits, ["one and two"]);
    }

    /// Their retry runs something else than the messages in the row, so a message put there is lost.
    #[tokio::test]
    async fn a_message_isnt_put_where_it_wouldnt_run() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let back = Utc::now() + chrono::Duration::hours(1);
        let handed = |thread: &str| NewParkedTurn { delegation_id: Some("d1".into()), ..says(turn("res", thread, back, "usage_limit"), "the task") };
        let message = |thread: &str| says(turn("res", thread, back, "usage_limit"), "a message");
        let cases = [
            ("a hand-off waits", handed("th1"), message("th1")),
            ("a restart's", says(turn("res", "th2", back, "restart"), "cut off"), message("th2")),
            ("a busy browser's", says(turn("res", "th3", back, "browser_busy_1"), "a step"), message("th3")),
            ("a hand-off comes to a message", message("th4"), handed("th4")),
        ];
        for (what, waits, comes) in cases {
            let row = db.park_turn(&waits).await.unwrap().unwrap();
            assert_eq!(db.park_limited(0, &comes, |_| false).await.unwrap(), Limited::Not, "{what}");
            let now = db.list_parked().await.unwrap().into_iter().filter(|p| p.thread_id == row.thread_id).collect::<Vec<_>>();
            assert_eq!(now, [row], "{what}: nothing changed");
        }
    }

    /// A completed hand-off with an old follow-up time, and its thread's parked late answer.
    async fn late(db: &Database) -> (crate::db::threads::Delegation, ParkedTurn, NewParkedTurn) {
        let kwants = db.list_kwants(&crate::db::spaces::SpaceId::default_space()).await.unwrap();
        let new = crate::db::threads::NewDelegation {
            lead_kwant_id: kwants[0].id.clone(),
            specialist_kwant_id: kwants[1].id.clone(),
            origin_channel_id: None,
            origin_kwant_id: Some(kwants[0].id.clone()),
            origin_thread_id: None,
            team_id: None,
            task: "the task".into(),
            title: "Task".into(),
            continue_lead: true,
            depth: 1,
            follow_up_at: Some(Utc::now() - chrono::Duration::minutes(5)),
        };
        let (_, d) = db.create_delegation(&new).await.unwrap();
        assert!(db.finish_delegation(&d.id, "completed", None, Some("m1")).await.unwrap());
        let d = db.get_delegation(&d.id).await.unwrap().unwrap();
        let back = Utc::now() + chrono::Duration::hours(1);
        let again = || NewParkedTurn {
            delegation_id: Some(d.id.clone()),
            prompt: "eu".into(),
            ..turn(&d.specialist_kwant_id, &d.thread_id, back, "usage_limit")
        };
        let parked = db.park_turn(&again()).await.unwrap().unwrap();
        let next = again();
        (d, parked, next)
    }

    #[tokio::test]
    async fn a_hand_off_opens_again_for_its_late_answer_and_keeps_every_answer() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let (d, parked, next) = late(&db).await;
        assert_eq!(parked.late_answer(), None, "an ordinary retry until the hand-off is open again");
        assert!(db.reopen_delegation_late(&d.id, d.ended_at, &parked.id).await.unwrap());
        let open = db.get_delegation(&d.id).await.unwrap().unwrap();
        assert_eq!((open.status.as_str(), open.ended_at, open.result_message_id), ("running", None, None));
        assert!(db.take_due_follow_ups(Utc::now()).await.unwrap().is_empty(), "no note for the old follow-up time");
        // The answer to a second question at the same limit joins the one retry, however long it is
        let more = "x".repeat(MAX_HELD_PROMPT);
        assert_eq!(db.park_limited(0, &NewParkedTurn { prompt: "us".into(), ..next }, |_| false).await.unwrap(), Limited::Joined(parked.retry_at));
        let p = db.parked_for_delegation(&d.id).await.unwrap().unwrap();
        let both = p.late_answer().expect("still a late answer");
        assert!(both.starts_with("eu") && both.ends_with("us"), "{both}");
        assert_eq!((p.retry_at, p.reason.as_str()), (parked.retry_at, "usage_limit"));
        assert!(appended(&p.prompt, &more).starts_with(LATE_ANSWER), "the mark stays when the oldest part goes");
    }

    /// parked-task-moves-on-by-itself: a task that ended without starting keeps its link to what it
    /// waited for. Opened again it runs, so that one's end must not find it any more.
    #[tokio::test]
    async fn a_hand_off_opened_again_waits_for_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let (d, parked, _) = late(&db).await;
        for how in ["late", "failed", "completed"] {
            if how == "failed" {
                assert!(db.finish_delegation(&d.id, "failed", Some("not started: no luck"), None).await.unwrap());
            } else if how == "completed" {
                assert!(db.finish_delegation(&d.id, "completed", None, None).await.unwrap());
            }
            sqlx::query("UPDATE delegations SET after_delegation_id = 'first' WHERE id = ?").bind(&d.id).execute(&db.pool).await.unwrap();
            let ended_at = db.get_delegation(&d.id).await.unwrap().unwrap().ended_at;
            let opened = match how {
                "late" => db.reopen_delegation_late(&d.id, ended_at, &parked.id).await.unwrap(),
                "failed" => db.reopen_delegation(&d.id).await.unwrap(),
                _ => db.reopen_reviewed_delegation(&d.id).await.unwrap(),
            };
            assert!(opened, "{how}");
            assert_eq!(db.get_delegation(&d.id).await.unwrap().unwrap().after_delegation_id, None, "{how}");
        }
    }

    #[tokio::test]
    async fn a_hand_off_that_went_on_isnt_opened_for_a_late_answer() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let (d, parked, _) = late(&db).await;
        // Sent back meanwhile: that run is the one that counts
        assert!(db.reopen_reviewed_delegation(&d.id).await.unwrap());
        assert!(!db.reopen_delegation_late(&d.id, d.ended_at, &parked.id).await.unwrap());
        let p = db.parked_for_delegation(&d.id).await.unwrap().unwrap();
        assert_eq!((p.late_answer(), p.prompt.as_str()), (None, "eu"), "nothing is changed halfway");
        assert_eq!(db.drop_parked_for_delegation(&d.id, Some("another")).await.unwrap(), 0, "only this turn's own retry");
        assert_eq!(db.drop_parked_for_delegation(&d.id, Some("eu")).await.unwrap(), 1);
        assert!(db.parked_for_delegation(&d.id).await.unwrap().is_none());
        // Nothing waits any more, so nothing opens either
        db.finish_delegation(&d.id, "completed", None, None).await.unwrap();
        let d = db.get_delegation(&d.id).await.unwrap().unwrap();
        assert!(!db.reopen_delegation_late(&d.id, d.ended_at, &parked.id).await.unwrap());
    }
}
