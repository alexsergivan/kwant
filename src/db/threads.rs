//! Threads (an agent's separate conversations, each with its own history) and delegations (a lead
//! handing a task to a specialist, run in a delegation thread and reported back to the lead's chat).

use super::{Database, DbError};
use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::FromRow;
use uuid::Uuid;

/// Longest thread or delegation title.
pub const MAX_TITLE_CHARS: usize = 120;
/// Longest delegated task.
pub const MAX_TASK_CHARS: usize = 8000;

/// Delegation states that are not over yet.
pub const OPEN_STATUSES: [&str; 2] = ["queued", "running"];

#[derive(Debug, Clone, Serialize, FromRow, PartialEq)]
pub struct Thread {
    pub id: String,
    pub kwant_id: String,
    pub title: String,
    /// "chat" (the user opened it) or "delegation".
    pub kind: String,
    pub team_id: Option<String>,
    /// "user" or the id of the kwant that delegated into it.
    pub created_by: String,
    pub archived: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    /// The chat this one was continued from ("Continue in a new chat from here"): a thread id
    /// or a bot's id (its main chat). `None` for every other thread.
    #[sqlx(default)]
    pub forked_from_context: Option<String>,
    /// The message there it was continued from: the newest one copied.
    #[sqlx(default)]
    pub forked_from_message_id: Option<String>,
    /// How many messages were copied into it (Iris's ask: the "Continued from … · n messages"
    /// line needs n after a reload, not only in the 201). `None` for every other thread.
    #[sqlx(default)]
    pub forked_copied: Option<i64>,
    /// Whether only the newest [`CONTINUE_MAX_MESSAGES`] were copied. `None` for every other thread.
    #[sqlx(default)]
    pub forked_truncated: Option<bool>,
}

/// Most messages "Continue in a new chat from here" copies: the newest ones, up to the pressed one.
pub const CONTINUE_MAX_MESSAGES: usize = 1000;

/// What [`Database::continue_chat`] made.
#[derive(Debug, Clone)]
pub struct Continued {
    pub thread: Thread,
    /// Messages copied into the new thread.
    pub copied: usize,
    /// The chat had more than [`CONTINUE_MAX_MESSAGES`] up to the pressed message, so only the
    /// newest ones were copied.
    pub truncated: bool,
}

/// `<title> (continued)`, at most [`MAX_TITLE_CHARS`]: the source title is cut (not the suffix),
/// and continuing a continued chat doesn't stack a second suffix.
pub fn continued_title(source: &str) -> String {
    const SUFFIX: &str = " (continued)";
    let base = clean_title(source);
    let base = base.strip_suffix(SUFFIX).unwrap_or(&base);
    let room = MAX_TITLE_CHARS - SUFFIX.chars().count();
    let base: String = if base.chars().count() > room {
        let mut b: String = base.chars().take(room - 1).collect();
        b.push('…');
        b
    } else {
        base.to_string()
    };
    format!("{base}{SUFFIX}")
}

/// What a hand-off's row says when its result message couldn't be posted in the chat it came
/// from (two failed writes in a row; see [`Database::note_delegation_result_lost`]).
pub const RESULT_LOST_NOTE: &str = "The result couldn't be shown in this chat; open the hand-off's thread to read it.";

#[derive(Debug, Clone, Serialize, FromRow, PartialEq)]
pub struct Delegation {
    pub id: String,
    pub thread_id: String,
    pub lead_kwant_id: String,
    pub specialist_kwant_id: String,
    pub origin_channel_id: Option<String>,
    pub origin_kwant_id: Option<String>,
    pub origin_thread_id: Option<String>,
    pub task: String,
    pub title: String,
    /// "queued", "running", "completed", "failed", "cancelled" or "interrupted".
    pub status: String,
    pub continue_lead: bool,
    pub depth: i64,
    pub result_message_id: Option<String>,
    pub error: Option<String>,
    pub follow_up_at: Option<DateTime<Utc>>,
    pub followed_up: bool,
    pub created_at: DateTime<Utc>,
    pub started_at: Option<DateTime<Utc>>,
    pub ended_at: Option<DateTime<Utc>>,
    /// Times a kwnt restart sent it back to the queue (at most once).
    #[sqlx(default)]
    pub retries: i64,
    /// A delegation whose result this one waits for before it starts ("@Writer, once @Analyst
    /// has the numbers, …"). Set while it is parked as `queued`; cleared when it starts,
    /// or when it is opened again after it ended without starting.
    #[sqlx(default)]
    pub after_delegation_id: Option<String>,
    /// The delegation whose result @mentioned this teammate, so this task was started from it.
    /// The lead hears both results in one batch (see `finished_batch`).
    #[sqlx(default)]
    pub relayed_from_delegation_id: Option<String>,
    /// The lead's turn that started it with the `delegate` tool, while that turn held its
    /// hand-offs' reports: the lead hears every hand-off of that turn in one batch (see
    /// `finished_batch`).
    #[sqlx(default)]
    pub lead_turn_id: Option<String>,
    /// While a usage limit holds the hand-off: when its parked retry runs (the pending
    /// "usage_limit" row in `parked_turns`; never a budget hold). Filled in by the readers the app
    /// shows ([`Database::get_delegation`], `delegation_for_thread`, `list_delegations`), so the
    /// card says "waits for the usage limit · back 16:42" instead of "is working on it".
    #[sqlx(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry_at: Option<DateTime<Utc>>,
    /// The lead's last review of the hand-off's card (`task_review`): "passed" or "sent_back".
    /// Shown on the result card it is about ([`Delegation::review_message_id`]) instead of a
    /// second lead message in the chat (review-verdict-on-card, Dec 20 2026).
    #[sqlx(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review_verdict: Option<String>,
    /// The first sentence of the lead's review note, at most [`REVIEW_NOTE_CHARS`] characters.
    #[sqlx(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review_note: Option<String>,
    /// The lead's name when it reviewed.
    #[sqlx(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review_by: Option<String>,
    /// The `delegation_result` message the review is about: a send-back runs the same hand-off
    /// again, whose next result card is reviewed in turn.
    #[sqlx(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review_message_id: Option<String>,
    #[sqlx(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reviewed_at: Option<DateTime<Utc>>,
}

/// How long a review note on a result card may be (its first sentence, clipped).
pub const REVIEW_NOTE_CHARS: usize = 160;

/// A lead's review of a hand-off, as stored on the delegation (see [`Delegation::review_verdict`]).
#[derive(Debug, Clone)]
pub struct DelegationReview {
    /// "passed" or "sent_back".
    pub verdict: String,
    pub note: String,
    pub by: String,
}

/// The delegation's columns plus its pending usage-limit retry (see `Delegation::retry_at`).
const WITH_RETRY: &str = "SELECT d.*, (SELECT p.retry_at FROM parked_turns p WHERE p.delegation_id = d.id \
     AND p.status = 'pending' AND p.reason = 'usage_limit' ORDER BY p.retry_at LIMIT 1) AS retry_at FROM delegations d";

/// A parked delegation, for a line about it in the chat it came from (see [`Database::waiting_line`]).
#[derive(Debug, FromRow)]
pub struct WaitingLine {
    #[sqlx(flatten)]
    pub delegation: Delegation,
    /// The name of the bot it is for, and of the one whose result it waits for.
    pub teammate: Option<String>,
    pub awaited: Option<String>,
}

impl Delegation {
    pub fn is_open(&self) -> bool {
        OPEN_STATUSES.contains(&self.status.as_str())
    }

    /// The chat the result goes back to: a channel, the lead's direct chat or a thread.
    pub fn origin_context(&self) -> Option<&str> {
        origin_context(&self.origin_channel_id, &self.origin_thread_id, &self.origin_kwant_id)
    }
}

fn origin_context<'a>(channel: &'a Option<String>, thread: &'a Option<String>, kwant: &'a Option<String>) -> Option<&'a str> {
    channel.as_deref().or(thread.as_deref()).or(kwant.as_deref())
}

/// What a new delegation needs; the thread is created with it.
#[derive(Debug, Clone)]
pub struct NewDelegation {
    pub lead_kwant_id: String,
    pub specialist_kwant_id: String,
    pub origin_channel_id: Option<String>,
    pub origin_kwant_id: Option<String>,
    pub origin_thread_id: Option<String>,
    pub team_id: Option<String>,
    pub task: String,
    pub title: String,
    pub continue_lead: bool,
    pub depth: i64,
    pub follow_up_at: Option<DateTime<Utc>>,
}

impl NewDelegation {
    /// As [`Delegation::origin_context`].
    pub fn origin_context(&self) -> Option<&str> {
        origin_context(&self.origin_channel_id, &self.origin_thread_id, &self.origin_kwant_id)
    }
}

/// What a new delegation is linked to. Saved with its row (see
/// [`Database::create_linked_delegation`]), so no stop or failed write can leave one that waits
/// for another looking like one that waits for nothing.
#[derive(Debug, Clone, Default)]
pub struct DelegationLinks {
    /// See [`Delegation::after_delegation_id`].
    pub after: Option<String>,
    /// See [`Delegation::relayed_from_delegation_id`].
    pub relayed_from: Option<String>,
    /// See [`Delegation::lead_turn_id`].
    pub lead_turn: Option<String>,
}

/// Title from free text: one line, at most [`MAX_TITLE_CHARS`].
pub fn clean_title(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= MAX_TITLE_CHARS {
        return line;
    }
    let mut out: String = line.chars().take(MAX_TITLE_CHARS - 1).collect();
    out.push('…');
    out
}

/// Whether the ended hand-off `p` waits for the person: its teammate has a question or a step open in
/// the hand-off's own thread. Binds one value: when a CAPTCHA step was asked at the earliest to still
/// count. Older ones are over, also when nothing could close them (see
/// [`crate::server::delegation::captchas_since`]).
///
/// question-in-the-chat-holds-the-review: or in the chat the hand-off came from ([`asked_in_chat`]).
fn waits_for_the_person() -> String {
    format!(
        "(EXISTS (SELECT 1 FROM questions q WHERE q.status = 'open' AND q.kwant_id = p.specialist_kwant_id \
         AND (q.thread_id = p.thread_id OR {})) \
         OR EXISTS (SELECT 1 FROM human_steps h WHERE h.status = 'open' AND h.kwant_id = p.specialist_kwant_id \
         AND (h.kind != 'captcha' OR h.created_at >= ?) AND (h.thread_id = p.thread_id OR {})))",
        asked_in_chat("q"),
        asked_in_chat("h"),
    )
}

/// Whether hand-off `p` waits for card `card` (a question or a step of its teammate) in the chat `p`
/// came from.
fn asked_in_chat(card: &str) -> String {
    format!(
        "(COALESCE({card}.channel_id, {card}.thread_id, {card}.direct_kwant_id, {card}.kwant_id) = {CAME_FROM} AND {})",
        asked_for_it(&format!("{card}.created_at"))
    )
}

/// The chat hand-off `p` came from, as [`Delegation::origin_context`].
const CAME_FROM: &str = "COALESCE(p.origin_channel_id, p.origin_thread_id, p.origin_kwant_id)";

/// Whether what its teammate asked in that chat at `asked_at` holds hand-off `p`: asked after `p` was
/// made and before it ended, or later while its board card is still at work (what it goes on with
/// after an answer can ask again). Not once the card is over: then nothing waits for the answer. Nor
/// later on a blocked card, which can stay so for weeks: what the bot asks by then is other work's.
/// A question carries no word of what it is for, so another one the teammate asks there in that time
/// holds it too.
fn asked_for_it(asked_at: &str) -> String {
    format!(
        "{asked_at} >= p.created_at AND CASE (SELECT t.state FROM tasks t WHERE t.source_kind = 'delegation' AND t.source_id = p.id \
         ORDER BY t.created_at DESC LIMIT 1) \
         WHEN 'verified' THEN 0 WHEN 'failed' THEN 0 WHEN 'cancelled' THEN 0 \
         WHEN 'working' THEN 1 WHEN 'needs_you' THEN 1 \
         ELSE p.ended_at IS NULL OR {asked_at} <= p.ended_at END"
    )
}

/// Open, waiting for no other delegation and not for a usage limit to reset (see
/// [`Database::left_open_delegations`]).
const LEFT_OPEN: &str = "status IN ('queued', 'running') AND after_delegation_id IS NULL AND id NOT IN \
     (SELECT delegation_id FROM parked_turns WHERE status = 'pending' AND delegation_id IS NOT NULL)";

impl Database {
    /// Additive: thread and meta columns on messages, and the two tables. An old binary never
    /// shows thread messages (they have no channel or direct chat) and ignores the rest.
    pub(super) async fn migrate_threads(&self) -> Result<(), DbError> {
        let _ = sqlx::query("ALTER TABLE messages ADD COLUMN thread_id TEXT;")
            .execute(&self.pool)
            .await;
        let _ = sqlx::query("ALTER TABLE messages ADD COLUMN meta TEXT;")
            .execute(&self.pool)
            .await;
        for stmt in [
            "CREATE INDEX IF NOT EXISTS messages_by_thread ON messages (thread_id, created_at) WHERE thread_id IS NOT NULL",
            "CREATE TABLE IF NOT EXISTS threads (
                id TEXT PRIMARY KEY,
                kwant_id TEXT NOT NULL,
                title TEXT NOT NULL,
                kind TEXT NOT NULL CHECK (kind IN ('chat', 'delegation')),
                team_id TEXT,
                created_by TEXT NOT NULL,
                archived INTEGER NOT NULL DEFAULT 0,
                created_at TIMESTAMP NOT NULL,
                updated_at TIMESTAMP NOT NULL
            )",
            "CREATE INDEX IF NOT EXISTS threads_by_kwant ON threads (kwant_id, updated_at)",
            "CREATE TABLE IF NOT EXISTS delegations (
                id TEXT PRIMARY KEY,
                thread_id TEXT NOT NULL,
                lead_kwant_id TEXT NOT NULL,
                specialist_kwant_id TEXT NOT NULL,
                origin_channel_id TEXT,
                origin_kwant_id TEXT,
                origin_thread_id TEXT,
                task TEXT NOT NULL,
                title TEXT NOT NULL,
                status TEXT NOT NULL CHECK (status IN ('queued', 'running', 'completed', 'failed', 'cancelled', 'interrupted')),
                continue_lead INTEGER NOT NULL DEFAULT 1,
                depth INTEGER NOT NULL DEFAULT 1,
                result_message_id TEXT,
                error TEXT,
                follow_up_at TIMESTAMP,
                followed_up INTEGER NOT NULL DEFAULT 0,
                created_at TIMESTAMP NOT NULL,
                started_at TIMESTAMP,
                ended_at TIMESTAMP
            )",
            "CREATE INDEX IF NOT EXISTS delegations_by_lead ON delegations (lead_kwant_id, created_at)",
            "CREATE INDEX IF NOT EXISTS delegations_by_thread ON delegations (thread_id)",
        ] {
            sqlx::query(stmt).execute(&self.pool).await?;
        }
        let _ = sqlx::query("ALTER TABLE delegations ADD COLUMN after_delegation_id TEXT;")
            .execute(&self.pool)
            .await;
        let _ = sqlx::query("ALTER TABLE delegations ADD COLUMN relayed_from_delegation_id TEXT;")
            .execute(&self.pool)
            .await;
        let _ = sqlx::query("ALTER TABLE delegations ADD COLUMN lead_turn_id TEXT;")
            .execute(&self.pool)
            .await;
        // review-verdict-on-card: the lead's review shows on the result card
        for col in ["review_verdict TEXT", "review_note TEXT", "review_by TEXT", "review_message_id TEXT", "reviewed_at TIMESTAMP"] {
            let _ = sqlx::query(&format!("ALTER TABLE delegations ADD COLUMN {col};")).execute(&self.pool).await;
        }
        // Continue in a new chat from here (0.9.10): where a chat was continued from
        let _ = sqlx::query("ALTER TABLE threads ADD COLUMN forked_from_context TEXT;")
            .execute(&self.pool)
            .await;
        let _ = sqlx::query("ALTER TABLE threads ADD COLUMN forked_from_message_id TEXT;")
            .execute(&self.pool)
            .await;
        let _ = sqlx::query("ALTER TABLE threads ADD COLUMN forked_copied INTEGER;")
            .execute(&self.pool)
            .await;
        let _ = sqlx::query("ALTER TABLE threads ADD COLUMN forked_truncated INTEGER;")
            .execute(&self.pool)
            .await;
        Ok(())
    }

    // Threads

    pub async fn create_thread(
        &self,
        kwant_id: &str,
        title: &str,
        kind: &str,
        team_id: Option<&str>,
        created_by: &str,
    ) -> Result<Thread, DbError> {
        let now = Utc::now();
        let thread = Thread {
            id: Uuid::new_v4().to_string(),
            kwant_id: kwant_id.into(),
            title: clean_title(title),
            kind: kind.into(),
            team_id: team_id.map(Into::into),
            created_by: created_by.into(),
            archived: false,
            created_at: now,
            updated_at: now,
            forked_from_context: None,
            forked_from_message_id: None,
            forked_copied: None,
            forked_truncated: None,
        };
        sqlx::query(
            "INSERT INTO threads (id, kwant_id, title, kind, team_id, created_by, archived, created_at, updated_at) \
             VALUES (?, ?, ?, ?, ?, ?, 0, ?, ?)",
        )
        .bind(&thread.id)
        .bind(&thread.kwant_id)
        .bind(&thread.title)
        .bind(&thread.kind)
        .bind(&thread.team_id)
        .bind(&thread.created_by)
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await?;
        Ok(thread)
    }

    /// "Continue in a new chat from here": a new `chat` thread for `kwant_id`, made by the person,
    /// holding a copy of every message of chat `context_id` up to and including `message_id`, in
    /// one transaction. Copies get new ids and keep their sender, text, reasoning, tool calls,
    /// tokens, meta (file cards by reference) and `created_at`, oldest first, so the order holds;
    /// a reply that quotes a copied message quotes its copy. Stored Smart Results come along.
    /// Reactions, approvals and running turns don't. Past [`CONTINUE_MAX_MESSAGES`] only the
    /// newest are copied (`truncated`). The source chat is only read.
    pub async fn continue_chat(
        &self,
        kwant_id: &str,
        title: &str,
        team_id: Option<&str>,
        context_id: &str,
        message_id: &str,
    ) -> Result<Continued, DbError> {
        let mut tx = self.pool.begin().await?;
        // Newest first, up to and including the pressed message, in the order the chat shows
        // (`list_messages`: created_at, then rowid)
        let mut rows: Vec<(String, Option<String>)> = sqlx::query_as(
            "SELECT m.id, m.reply_to_message_id FROM messages m, \
             (SELECT created_at AS at, rowid AS seq FROM messages WHERE id = ?2) cut \
             WHERE (m.channel_id = ?1 OR m.direct_kwant_id = ?1 OR m.thread_id = ?1) \
             AND (m.created_at < cut.at OR (m.created_at = cut.at AND m.rowid <= cut.seq)) \
             ORDER BY m.created_at DESC, m.rowid DESC LIMIT ?3",
        )
        .bind(context_id)
        .bind(message_id)
        .bind(CONTINUE_MAX_MESSAGES as i64 + 1)
        .fetch_all(&mut *tx)
        .await?;
        let truncated = rows.len() > CONTINUE_MAX_MESSAGES;
        rows.truncate(CONTINUE_MAX_MESSAGES);
        rows.reverse();

        let now = Utc::now();
        let thread = Thread {
            id: Uuid::new_v4().to_string(),
            kwant_id: kwant_id.into(),
            title: clean_title(title),
            kind: "chat".into(),
            team_id: team_id.map(Into::into),
            created_by: "user".into(),
            archived: false,
            created_at: now,
            updated_at: now,
            forked_from_context: Some(context_id.into()),
            forked_from_message_id: Some(message_id.into()),
            forked_copied: Some(rows.len() as i64),
            forked_truncated: Some(truncated),
        };
        sqlx::query(
            "INSERT INTO threads (id, kwant_id, title, kind, team_id, created_by, archived, created_at, updated_at, \
             forked_from_context, forked_from_message_id, forked_copied, forked_truncated) \
             VALUES (?, ?, ?, 'chat', ?, 'user', 0, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&thread.id)
        .bind(&thread.kwant_id)
        .bind(&thread.title)
        .bind(&thread.team_id)
        .bind(now)
        .bind(now)
        .bind(&thread.forked_from_context)
        .bind(&thread.forked_from_message_id)
        .bind(thread.forked_copied)
        .bind(thread.forked_truncated)
        .execute(&mut *tx)
        .await?;

        let new_ids: std::collections::HashMap<&str, String> =
            rows.iter().map(|(id, _)| (id.as_str(), Uuid::new_v4().to_string())).collect();
        for (old, reply_to) in &rows {
            let new = &new_ids[old.as_str()];
            // A quote of a message that wasn't copied keeps pointing at the original
            let reply_to = reply_to.as_deref().map(|r| new_ids.get(r).cloned().unwrap_or_else(|| r.to_string()));
            sqlx::query(
                "INSERT INTO messages (id, channel_id, direct_kwant_id, sender_role, sender_id, text, reasoning_content, \
                 tool_calls, tokens_used, created_at, thread_id, meta, reply_to_message_id) \
                 SELECT ?, NULL, NULL, sender_role, sender_id, text, reasoning_content, tool_calls, tokens_used, created_at, ?, meta, ? \
                 FROM messages WHERE id = ?",
            )
            .bind(new)
            .bind(&thread.id)
            .bind(reply_to)
            .bind(old)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "INSERT INTO message_results (message_id, version, payload) SELECT ?, version, payload FROM message_results WHERE message_id = ?",
            )
            .bind(new)
            .bind(old)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(Continued { thread, copied: rows.len(), truncated })
    }

    /// Whether message `a` comes at or before message `b` in a chat's order (created_at, then
    /// rowid). `false` when either is gone.
    pub async fn message_at_or_before(&self, a: &str, b: &str) -> Result<bool, DbError> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM messages x, messages y WHERE x.id = ? AND y.id = ? \
             AND (x.created_at < y.created_at OR (x.created_at = y.created_at AND x.rowid <= y.rowid)))",
        )
        .bind(a)
        .bind(b)
        .fetch_one(&self.pool)
        .await?)
    }

    pub async fn get_thread(&self, id: &str) -> Result<Option<Thread>, DbError> {
        Ok(sqlx::query_as::<_, Thread>("SELECT * FROM threads WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?)
    }

    /// Most recently active first.
    pub async fn list_threads(&self, kwant_id: &str, include_archived: bool, limit: i64) -> Result<Vec<Thread>, DbError> {
        Ok(sqlx::query_as::<_, Thread>(
            "SELECT * FROM threads WHERE kwant_id = ? AND (? OR archived = 0) ORDER BY updated_at DESC, rowid DESC LIMIT ?",
        )
        .bind(kwant_id)
        .bind(include_archived)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn update_thread(&self, id: &str, title: Option<&str>, archived: Option<bool>) -> Result<Option<Thread>, DbError> {
        sqlx::query(
            "UPDATE threads SET title = COALESCE(?, title), archived = COALESCE(?, archived), updated_at = ? WHERE id = ?",
        )
        .bind(title.map(clean_title))
        .bind(archived)
        .bind(Utc::now())
        .bind(id)
        .execute(&self.pool)
        .await?;
        self.get_thread(id).await
    }

    /// Sets `title` only while the thread is still called `while_title` (thread-names-itself): a
    /// rename or another message that named it first wins, so two quick sends can't flip it.
    /// `None` when nothing changed.
    pub async fn retitle_if(&self, id: &str, while_title: &str, title: &str) -> Result<Option<Thread>, DbError> {
        let done = sqlx::query("UPDATE threads SET title = ?, updated_at = ? WHERE id = ? AND title = ?")
            .bind(clean_title(title))
            .bind(Utc::now())
            .bind(id)
            .bind(while_title)
            .execute(&self.pool)
            .await?;
        if done.rows_affected() == 0 {
            return Ok(None);
        }
        self.get_thread(id).await
    }

    /// Deletes one thread and everything kwant kept from it (pa13a: a front desk guest's
    /// conversation with the bot, when the guest's data expires or the pocket goes): see
    /// [`super::deleted_chats`]. A turn that still runs in it leaves nothing either. `true` when
    /// the thread was there. A browser step still open in it is the caller's to close first
    /// (`server::desk_turns::forget_thread`).
    pub async fn delete_thread_with_messages(&self, id: &str) -> Result<bool, DbError> {
        let mut tx = self.begin_write().await?;
        match super::deleted_chats::delete_chat(&mut tx, id).await {
            Ok(was_there) => {
                tx.commit().await?;
                Ok(was_there)
            }
            Err(e) => {
                let _ = tx.rollback().await;
                Err(e)
            }
        }
    }

    /// pa13a: where `thread_id`'s messages end now (a row mark for [`Self::reply_cost_after`]).
    pub async fn thread_mark(&self, thread_id: &str) -> Result<i64, DbError> {
        Ok(sqlx::query_scalar("SELECT COALESCE(MAX(rowid), 0) FROM messages WHERE thread_id = ?").bind(thread_id).fetch_one(&self.pool).await?)
    }

    /// pa13a: what the bot's replies saved in `thread_id` after `mark` cost, summed over the
    /// replies whose engine said (`meta.usage.cost_usd`); `None` when none did. (Row order, not
    /// `created_at`, which has whole seconds only.)
    ///
    /// No `sender_id` filter: a bot's reply row carries its *name* there (not its id), and the
    /// thread (a guest's private desk chat) plus the row mark already pick out this turn's reply.
    pub async fn reply_cost_after(&self, thread_id: &str, mark: i64) -> Result<Option<f64>, DbError> {
        let cost: Option<f64> = sqlx::query_scalar(
            "SELECT SUM(CAST(json_extract(meta, '$.usage.cost_usd') AS REAL)) FROM messages \
             WHERE thread_id = ? AND rowid > ? AND sender_role = 'kwant' \
               AND meta IS NOT NULL AND json_valid(meta) AND json_type(meta, '$.usage.cost_usd') IN ('real', 'integer')",
        )
        .bind(thread_id)
        .bind(mark)
        .fetch_one(&self.pool)
        .await?;
        Ok(cost)
    }

    /// Moves the thread up the list when something happens in it.
    pub async fn touch_thread(&self, id: &str) -> Result<(), DbError> {
        sqlx::query("UPDATE threads SET updated_at = ? WHERE id = ?")
            .bind(Utc::now())
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    // Delegations

    /// [`Self::create_linked_delegation`] for one that is linked to nothing.
    pub async fn create_delegation(&self, input: &NewDelegation) -> Result<(Thread, Delegation), DbError> {
        self.create_linked_delegation(input, &DelegationLinks::default()).await
    }

    /// Creates the delegation thread and the delegation (status `queued`) with its links, all of
    /// it or nothing.
    pub async fn create_linked_delegation(
        &self,
        input: &NewDelegation,
        links: &DelegationLinks,
    ) -> Result<(Thread, Delegation), DbError> {
        let mut tx = self.pool.begin().await?;
        let now = Utc::now();
        let title = clean_title(&input.title);
        let thread = Thread {
            id: Uuid::new_v4().to_string(),
            kwant_id: input.specialist_kwant_id.clone(),
            title: title.clone(),
            kind: "delegation".into(),
            team_id: input.team_id.clone(),
            created_by: input.lead_kwant_id.clone(),
            archived: false,
            created_at: now,
            updated_at: now,
            forked_from_context: None,
            forked_from_message_id: None,
            forked_copied: None,
            forked_truncated: None,
        };
        sqlx::query(
            "INSERT INTO threads (id, kwant_id, title, kind, team_id, created_by, archived, created_at, updated_at) \
             VALUES (?, ?, ?, 'delegation', ?, ?, 0, ?, ?)",
        )
        .bind(&thread.id)
        .bind(&thread.kwant_id)
        .bind(&thread.title)
        .bind(&thread.team_id)
        .bind(&thread.created_by)
        .bind(now)
        .bind(now)
        .execute(&mut *tx)
        .await?;
        let delegation = Delegation {
            id: Uuid::new_v4().to_string(),
            thread_id: thread.id.clone(),
            lead_kwant_id: input.lead_kwant_id.clone(),
            specialist_kwant_id: input.specialist_kwant_id.clone(),
            origin_channel_id: input.origin_channel_id.clone(),
            origin_kwant_id: input.origin_kwant_id.clone(),
            origin_thread_id: input.origin_thread_id.clone(),
            task: input.task.clone(),
            title,
            status: "queued".into(),
            continue_lead: input.continue_lead,
            depth: input.depth,
            result_message_id: None,
            error: None,
            follow_up_at: input.follow_up_at,
            followed_up: false,
            created_at: now,
            started_at: None,
            ended_at: None,
            retries: 0,
            after_delegation_id: links.after.clone(),
            relayed_from_delegation_id: links.relayed_from.clone(),
            lead_turn_id: links.lead_turn.clone(),
            retry_at: None,
            review_verdict: None,
            review_note: None,
            review_by: None,
            review_message_id: None,
            reviewed_at: None,
        };
        sqlx::query(
            "INSERT INTO delegations (id, thread_id, lead_kwant_id, specialist_kwant_id, origin_channel_id, origin_kwant_id, \
             origin_thread_id, task, title, status, continue_lead, depth, follow_up_at, created_at, \
             after_delegation_id, relayed_from_delegation_id, lead_turn_id) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 'queued', ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&delegation.id)
        .bind(&delegation.thread_id)
        .bind(&delegation.lead_kwant_id)
        .bind(&delegation.specialist_kwant_id)
        .bind(&delegation.origin_channel_id)
        .bind(&delegation.origin_kwant_id)
        .bind(&delegation.origin_thread_id)
        .bind(&delegation.task)
        .bind(&delegation.title)
        .bind(delegation.continue_lead)
        .bind(delegation.depth)
        .bind(delegation.follow_up_at)
        .bind(now)
        .bind(&delegation.after_delegation_id)
        .bind(&delegation.relayed_from_delegation_id)
        .bind(&delegation.lead_turn_id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok((thread, delegation))
    }

    pub async fn get_delegation(&self, id: &str) -> Result<Option<Delegation>, DbError> {
        Ok(sqlx::query_as::<_, Delegation>(&format!("{WITH_RETRY} WHERE d.id = ?"))
            .bind(id)
            .fetch_optional(&self.pool)
            .await?)
    }

    pub async fn delegation_for_thread(&self, thread_id: &str) -> Result<Option<Delegation>, DbError> {
        Ok(sqlx::query_as::<_, Delegation>(
            &format!("{WITH_RETRY} WHERE d.thread_id = ? ORDER BY d.created_at DESC LIMIT 1"),
        )
        .bind(thread_id)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Newest first; `lead` and `status` narrow it down.
    pub async fn list_delegations(&self, lead: Option<&str>, status: Option<&str>, limit: i64) -> Result<Vec<Delegation>, DbError> {
        Ok(sqlx::query_as::<_, Delegation>(
            &format!(
                "{WITH_RETRY} WHERE (? IS NULL OR d.lead_kwant_id = ?) AND (? IS NULL OR d.status = ?) \
                 ORDER BY d.created_at DESC, d.rowid DESC LIMIT ?"
            ),
        )
        .bind(lead)
        .bind(lead)
        .bind(status)
        .bind(status)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?)
    }

    /// `lead`'s hand-offs from the channel `channel_id`, newest first. One from another chat isn't read,
    /// so a row there that can't be read is no error here.
    pub async fn list_delegations_from_channel(&self, lead: &str, channel_id: &str, limit: i64) -> Result<Vec<Delegation>, DbError> {
        Ok(sqlx::query_as::<_, Delegation>(
            "SELECT * FROM delegations WHERE lead_kwant_id = ? AND origin_channel_id = ? ORDER BY created_at DESC, rowid DESC LIMIT ?",
        )
        .bind(lead)
        .bind(channel_id)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?)
    }

    /// The same task from the same lead to the same specialist, from the same chat, since `since`,
    /// that is still open or finished with a result. One that failed, was cancelled or was
    /// interrupted doesn't count, so retrying it right away is allowed.
    #[allow(clippy::too_many_arguments)]
    pub async fn find_recent_delegation(
        &self,
        lead: &str,
        specialist: &str,
        origin_channel_id: Option<&str>,
        origin_kwant_id: Option<&str>,
        origin_thread_id: Option<&str>,
        task: &str,
        since: DateTime<Utc>,
    ) -> Result<Option<Delegation>, DbError> {
        Ok(sqlx::query_as::<_, Delegation>(
            "SELECT * FROM delegations WHERE lead_kwant_id = ? AND specialist_kwant_id = ? \
             AND origin_channel_id IS ? AND origin_kwant_id IS ? AND origin_thread_id IS ? \
             AND task = ? AND created_at >= ? AND status IN ('queued', 'running', 'completed') \
             ORDER BY created_at DESC LIMIT 1",
        )
        .bind(lead)
        .bind(specialist)
        .bind(origin_channel_id)
        .bind(origin_kwant_id)
        .bind(origin_thread_id)
        .bind(task)
        .bind(since)
        .fetch_optional(&self.pool)
        .await?)
    }

    pub async fn count_open_delegations(&self, lead: &str) -> Result<i64, DbError> {
        let (n,): (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM delegations WHERE lead_kwant_id = ? AND status IN ('queued', 'running')",
        )
        .bind(lead)
        .fetch_one(&self.pool)
        .await?;
        Ok(n)
    }

    pub async fn mark_delegation_running(&self, id: &str) -> Result<bool, DbError> {
        let res = sqlx::query("UPDATE delegations SET status = 'running', started_at = ? WHERE id = ? AND status = 'queued'")
            .bind(Utc::now())
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Ends an open delegation; `false` if it was already over (e.g. cancelled meanwhile).
    pub async fn finish_delegation(
        &self,
        id: &str,
        status: &str,
        error: Option<&str>,
        result_message_id: Option<&str>,
    ) -> Result<bool, DbError> {
        let res = sqlx::query(
            "UPDATE delegations SET status = ?, error = ?, result_message_id = COALESCE(?, result_message_id), ended_at = ? \
             WHERE id = ? AND status IN ('queued', 'running')",
        )
        .bind(status)
        .bind(error)
        .bind(result_message_id)
        .bind(Utc::now())
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(res.rows_affected() > 0)
    }

    /// How the turn after a late answer ended, on a delegation that had already ended (at
    /// `ended_at`, `None` for a row without one): its status and error only. `ended_at` stays, so
    /// its batch and its board card still know it by the same end. `false`, and nothing changes,
    /// when it was opened again since (sent back, carried on), or when it already reads
    /// `completed` and still does.
    pub async fn end_delegation_late(
        &self,
        id: &str,
        ended_at: Option<DateTime<Utc>>,
        status: &str,
        error: Option<&str>,
    ) -> Result<bool, DbError> {
        let res = sqlx::query(
            "UPDATE delegations SET status = ?1, error = ?2 WHERE id = ?3 AND ended_at IS ?4 \
             AND status NOT IN ('queued', 'running') AND NOT (status = 'completed' AND ?1 = 'completed')",
        )
        .bind(status)
        .bind(error)
        .bind(id)
        .bind(ended_at)
        .execute(&self.pool)
        .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Opens an ended delegation again (failed, cancelled or interrupted) to carry on in its
    /// thread: back to `queued`, with its restart count and end cleared (and no "still working"
    /// note for its old follow-up time). `false` if it was open or completed, or someone else
    /// reopened it first.
    ///
    /// It waits for nothing from here on: one that ended as "not started" still has its link to the
    /// hand-off it waited for, and with it that one's end would start it again or end it.
    pub async fn reopen_delegation(&self, id: &str) -> Result<bool, DbError> {
        let res = sqlx::query(
            "UPDATE delegations SET status = 'queued', error = NULL, ended_at = NULL, started_at = NULL, retries = 0, followed_up = 1, \
             after_delegation_id = NULL \
             WHERE id = ? AND status IN ('failed', 'cancelled', 'interrupted')",
        )
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Opens a completed delegation again because its lead's review sent it back.
    /// It waits for nothing, as in [`Self::reopen_delegation`].
    pub async fn reopen_reviewed_delegation(&self, id: &str) -> Result<bool, DbError> {
        let res = sqlx::query(
            "UPDATE delegations SET status = 'queued', error = NULL, result_message_id = NULL, ended_at = NULL, started_at = NULL, retries = 0, followed_up = 1, \
             after_delegation_id = NULL \
             WHERE id = ? AND status = 'completed'",
        )
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Parks a queued delegation until `after` (another delegation) ends.
    pub async fn set_delegation_after(&self, id: &str, after: &str) -> Result<(), DbError> {
        sqlx::query("UPDATE delegations SET after_delegation_id = ? WHERE id = ? AND status = 'queued'")
            .bind(after)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Marks `id` as started by the lead's turn `turn_id` (see [`Delegation::lead_turn_id`]).
    pub async fn set_delegation_lead_turn(&self, id: &str, turn_id: &str) -> Result<(), DbError> {
        sqlx::query("UPDATE delegations SET lead_turn_id = ? WHERE id = ?")
            .bind(turn_id)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// The hand-offs the lead's turn `turn_id` started with the `delegate` tool, oldest first.
    pub async fn list_delegations_for_turn(&self, turn_id: &str) -> Result<Vec<Delegation>, DbError> {
        Ok(sqlx::query_as::<_, Delegation>("SELECT * FROM delegations WHERE lead_turn_id = ? ORDER BY created_at, rowid")
            .bind(turn_id)
            .fetch_all(&self.pool)
            .await?)
    }

    /// The ended hand-offs [`Self::list_delegations_for_turn`] lists. Ids only: a row that can't be read
    /// doesn't hide the others.
    pub async fn list_ended_ids_for_turn(&self, turn_id: &str) -> Result<Vec<String>, DbError> {
        Ok(sqlx::query_scalar(
            "SELECT id FROM delegations WHERE lead_turn_id = ? AND status NOT IN ('queued', 'running') ORDER BY created_at, rowid",
        )
        .bind(turn_id)
        .fetch_all(&self.pool)
        .await?)
    }

    /// The hand-offs whose results go back to the chat `context` (see [`Delegation::origin_context`];
    /// one that names no chat goes to its lead's own), newest first; `lead` narrows it down. Only that
    /// chat's rows are read: one elsewhere that can't be read doesn't matter here.
    pub async fn list_delegations_from(&self, context: &str, lead: Option<&str>, limit: i64) -> Result<Vec<Delegation>, DbError> {
        Ok(sqlx::query_as::<_, Delegation>(&format!(
            "{WITH_RETRY} WHERE COALESCE(d.origin_channel_id, d.origin_thread_id, d.origin_kwant_id, d.lead_kwant_id) = ? \
             AND (? IS NULL OR d.lead_kwant_id = ?) ORDER BY d.created_at DESC, d.rowid DESC LIMIT ?"
        ))
        .bind(context)
        .bind(lead)
        .bind(lead)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Every parked delegation, whatever it waits for.
    pub async fn list_parked_delegations(&self) -> Result<Vec<Delegation>, DbError> {
        Ok(sqlx::query_as::<_, Delegation>(
            "SELECT * FROM delegations WHERE after_delegation_id IS NOT NULL AND status = 'queued' ORDER BY created_at",
        )
        .fetch_all(&self.pool)
        .await?)
    }

    /// The ids of the delegations parked until `after` ends, oldest first. Ids only: a row that can't be
    /// read doesn't hide the others.
    pub async fn list_dependent_ids(&self, after: &str) -> Result<Vec<String>, DbError> {
        Ok(sqlx::query_scalar("SELECT id FROM delegations WHERE after_delegation_id = ? AND status = 'queued' ORDER BY created_at, rowid")
            .bind(after)
            .fetch_all(&self.pool)
            .await?)
    }

    /// What parked delegations still wait for although it has ended or is gone: its id, and its thread
    /// unless it is gone. Without a completed one whose teammate has a question or a step open there: that
    /// waits for the person ([`waits_for_the_person`]). Reads no more than it needs, so a row that can't
    /// be read is listed too.
    pub async fn list_ended_waits(&self, captchas_since: DateTime<Utc>) -> Result<Vec<(String, Option<String>)>, DbError> {
        Ok(sqlx::query_as(&format!(
            "SELECT DISTINCT d.after_delegation_id, p.thread_id FROM delegations d LEFT JOIN delegations p ON p.id = d.after_delegation_id \
             WHERE d.status = 'queued' AND d.after_delegation_id IS NOT NULL AND (p.id IS NULL OR (p.status NOT IN ('queued', 'running') \
               AND NOT (p.status = 'completed' AND {})))",
            waits_for_the_person()
        ))
        .bind(captchas_since)
        .fetch_all(&self.pool)
        .await?)
    }

    /// The questions, then the steps, that hand-off `id`'s teammate has open for the person in the chat
    /// it came from, by id ([`asked_in_chat`]). `any`: also once its card is over.
    pub async fn waits_in_chat(&self, id: &str, captchas_since: DateTime<Utc>, any: bool) -> Result<(Vec<String>, Vec<String>), DbError> {
        let counts = |card: &str| match any {
            true => format!(
                "COALESCE({card}.channel_id, {card}.thread_id, {card}.direct_kwant_id, {card}.kwant_id) = {CAME_FROM} AND {card}.created_at >= p.created_at"
            ),
            false => asked_in_chat(card),
        };
        let questions = sqlx::query_scalar(&format!(
            "SELECT q.id FROM delegations p JOIN questions q ON q.kwant_id = p.specialist_kwant_id \
             WHERE p.id = ? AND q.status = 'open' AND {} ORDER BY q.created_at DESC",
            counts("q")
        ))
        .bind(id)
        .fetch_all(&self.pool)
        .await?;
        let steps = sqlx::query_scalar(&format!(
            "SELECT h.id FROM delegations p JOIN human_steps h ON h.kwant_id = p.specialist_kwant_id \
             WHERE p.id = ? AND h.status = 'open' AND (h.kind != 'captcha' OR h.created_at >= ?) AND {} ORDER BY h.created_at DESC",
            counts("h")
        ))
        .bind(id)
        .bind(captchas_since)
        .fetch_all(&self.pool)
        .await?;
        Ok((questions, steps))
    }

    /// The hand-offs to `kwant_id` from chat `chat` that wait, or will once they end, for what it asked
    /// the person there at `asked_at` ([`asked_for_it`]). Oldest first.
    pub async fn held_by_chat_card(&self, kwant_id: &str, chat: &str, asked_at: DateTime<Utc>) -> Result<Vec<String>, DbError> {
        Ok(sqlx::query_scalar(&format!(
            "SELECT p.id FROM delegations p WHERE p.specialist_kwant_id = ?1 AND {CAME_FROM} = ?2 \
             AND p.status IN ('queued', 'running', 'completed') AND {} ORDER BY p.created_at, p.rowid",
            asked_for_it("?3")
        ))
        .bind(kwant_id)
        .bind(chat)
        .bind(asked_at)
        .fetch_all(&self.pool)
        .await?)
    }

    /// The parked delegation `id` and the names a line about it needs. Only what such a line is made
    /// of is read (the rest of the row is left empty), so it can be written about a task whose row, or
    /// whose bots or awaited hand-off, can't be read whole. `None` when it isn't parked any more.
    pub async fn waiting_line(&self, id: &str) -> Result<Option<WaitingLine>, DbError> {
        Ok(sqlx::query_as(
            "SELECT d.id, d.thread_id, d.lead_kwant_id, d.specialist_kwant_id, d.origin_channel_id, d.origin_kwant_id, d.origin_thread_id, \
               '' AS task, d.title, d.status, 0 AS continue_lead, 0 AS depth, NULL AS result_message_id, NULL AS error, NULL AS follow_up_at, \
               1 AS followed_up, d.created_at, NULL AS started_at, NULL AS ended_at, d.after_delegation_id, s.name AS teammate, w.name AS awaited \
             FROM delegations d LEFT JOIN kwants s ON s.id = d.specialist_kwant_id \
             LEFT JOIN delegations p ON p.id = d.after_delegation_id LEFT JOIN kwants w ON w.id = p.specialist_kwant_id \
             WHERE d.id = ? AND d.status = 'queued' AND d.after_delegation_id IS NOT NULL",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Whether the chat `d` came from has a message whose meta contains `mark`.
    pub async fn origin_has_mark(&self, d: &Delegation, mark: &str) -> Result<bool, DbError> {
        let (sql, chat) = match (&d.origin_channel_id, &d.origin_thread_id) {
            (Some(c), _) => ("SELECT EXISTS (SELECT 1 FROM messages WHERE channel_id = ? AND instr(meta, ?) > 0)", Some(c)),
            (None, Some(t)) => ("SELECT EXISTS (SELECT 1 FROM messages WHERE thread_id = ? AND instr(meta, ?) > 0)", Some(t)),
            (None, None) => ("SELECT EXISTS (SELECT 1 FROM messages WHERE direct_kwant_id = ? AND instr(meta, ?) > 0)", d.origin_kwant_id.as_ref()),
        };
        Ok(sqlx::query_scalar(sql).bind(chat).bind(mark).fetch_one(&self.pool).await?)
    }

    /// Whether hand-off `id` waited for `after`, as its line in the chat says: since it was handed on, or
    /// moved behind it later (see [`Self::move_parked_delegation`]).
    pub async fn waited_for(&self, id: &str, after: &str) -> Result<bool, DbError> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM messages WHERE meta IS NOT NULL AND json_valid(meta) \
               AND json_extract(meta, '$.kind') = 'delegation_started' AND json_extract(meta, '$.delegation_id') = ? \
               AND (json_extract(meta, '$.after_delegation_id') = ? \
                 OR EXISTS (SELECT 1 FROM json_each(meta, '$.moved_behind') WHERE value = ?)))",
        )
        .bind(id)
        .bind(after)
        .bind(after)
        .fetch_one(&self.pool)
        .await?)
    }

    /// Ends a delegation that is still parked behind `after`; `false` when it isn't any more (it
    /// started, it ended, or it was opened again).
    pub async fn end_parked_delegation(&self, id: &str, after: &str, status: &str, error: &str) -> Result<bool, DbError> {
        let res = sqlx::query(
            "UPDATE delegations SET status = ?, error = ?, ended_at = ? WHERE id = ? AND status = 'queued' AND after_delegation_id = ?",
        )
        .bind(status)
        .bind(error)
        .bind(Utc::now())
        .bind(id)
        .bind(after)
        .execute(&self.pool)
        .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Unparks a delegation that waited for `after` with its final `task` (that one's result added);
    /// `false` when it doesn't wait for `after` any more (cancelled, another caller started it, or it
    /// waits for something else now).
    pub async fn unpark_delegation(&self, id: &str, after: &str, task: &str) -> Result<bool, DbError> {
        let res = sqlx::query(
            "UPDATE delegations SET task = ?, after_delegation_id = NULL WHERE id = ? AND status = 'queued' \
             AND after_delegation_id = ?",
        )
        .bind(task)
        .bind(id)
        .bind(after)
        .execute(&self.pool)
        .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Keeps `task`, with what a queued delegation waited for added; one that ended keeps its own.
    pub async fn set_delegation_task(&self, id: &str, task: &str) -> Result<(), DbError> {
        sqlx::query("UPDATE delegations SET task = ? WHERE id = ? AND status = 'queued'").bind(task).bind(id).execute(&self.pool).await?;
        Ok(())
    }

    /// Parks a delegation that waited for `after` behind `next` instead, with that one's result added to
    /// its `task`; `false` when it doesn't wait for `after` any more.
    pub async fn park_delegation_on(&self, id: &str, after: &str, task: &str, next: &str) -> Result<bool, DbError> {
        let res = sqlx::query("UPDATE delegations SET task = ?, after_delegation_id = ? WHERE id = ? AND status = 'queued' AND after_delegation_id = ?")
            .bind(task)
            .bind(next)
            .bind(id)
            .bind(after)
            .execute(&self.pool)
            .await?;
        Ok(res.rows_affected() > 0)
    }

    /// [`Self::park_delegation_on`] for one that waits for `next` instead of `after`, not after it. Its
    /// line in the chat, which says what it waited for first, notes `next` too, in the same write.
    pub async fn move_parked_delegation(&self, id: &str, after: &str, task: &str, next: &str) -> Result<bool, DbError> {
        let mut tx = self.pool.begin().await?;
        let res = sqlx::query("UPDATE delegations SET task = ?, after_delegation_id = ? WHERE id = ? AND status = 'queued' AND after_delegation_id = ?")
            .bind(task)
            .bind(next)
            .bind(id)
            .bind(after)
            .execute(&mut *tx)
            .await?;
        if res.rows_affected() == 0 {
            return Ok(false);
        }
        sqlx::query(
            "UPDATE messages SET meta = json_insert(meta, '$.moved_behind[#]', ?) WHERE meta IS NOT NULL AND json_valid(meta) \
             AND json_extract(meta, '$.kind') = 'delegation_started' AND json_extract(meta, '$.delegation_id') = ?",
        )
        .bind(next)
        .bind(id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(true)
    }

    /// The older delegations from `d`'s lead to `d`'s specialist in the same channel that were open
    /// when `d` was created, newest first. None for one from a direct chat or a thread.
    pub async fn list_own_open_at(&self, d: &Delegation) -> Result<Vec<Delegation>, DbError> {
        Ok(sqlx::query_as::<_, Delegation>(
            "SELECT * FROM delegations WHERE lead_kwant_id = ? AND specialist_kwant_id = ? AND origin_channel_id = ? AND id != ? \
             AND created_at < ? AND (status IN ('queued', 'running') OR ended_at > ?) ORDER BY created_at DESC, rowid DESC",
        )
        .bind(&d.lead_kwant_id)
        .bind(&d.specialist_kwant_id)
        .bind(&d.origin_channel_id)
        .bind(&d.id)
        .bind(d.created_at)
        .bind(d.created_at)
        .fetch_all(&self.pool)
        .await?)
    }

    /// The parked delegations from `new`'s lead and chat that wait for the person's answer to `new`'s
    /// specialist, or for a step it asked them for: what they are parked behind is an earlier hand-off to
    /// it that completed with that still open in its thread ([`waits_for_the_person`]). Oldest first,
    /// without `new` itself.
    pub async fn list_waiting_for_an_answer_to(&self, new: &Delegation, captchas_since: DateTime<Utc>) -> Result<Vec<Delegation>, DbError> {
        Ok(sqlx::query_as::<_, Delegation>(&format!(
            "SELECT d.* FROM delegations d JOIN delegations p ON p.id = d.after_delegation_id \
             WHERE d.status = 'queued' AND d.id != ? AND d.lead_kwant_id = ? \
             AND COALESCE(d.origin_channel_id, d.origin_thread_id, d.origin_kwant_id) = ? \
             AND p.id != ? AND p.specialist_kwant_id = ? AND p.status = 'completed' \
             AND {} ORDER BY d.created_at, d.rowid",
            waits_for_the_person()
        ))
        .bind(&new.id)
        .bind(&new.lead_kwant_id)
        .bind(new.origin_context())
        .bind(&new.id)
        .bind(&new.specialist_kwant_id)
        .bind(captchas_since)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Stores the lead's review of `id`, about the result card it has now (`result_message_id`).
    pub async fn set_delegation_review(&self, id: &str, review: &DelegationReview) -> Result<(), DbError> {
        sqlx::query(
            "UPDATE delegations SET review_verdict = ?, review_note = ?, review_by = ?, review_message_id = result_message_id, \
             reviewed_at = ? WHERE id = ?",
        )
        .bind(&review.verdict)
        .bind(&review.note)
        .bind(&review.by)
        .bind(Utc::now())
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn set_delegation_result_message(&self, id: &str, message_id: &str) -> Result<(), DbError> {
        sqlx::query("UPDATE delegations SET result_message_id = ? WHERE id = ?")
            .bind(message_id)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// delegation-result-lost-says-so: both tries to post `id`'s result message failed, so the
    /// hand-off says so on its own row: [`RESULT_LOST_NOTE`] in `error`, after the reason a failed
    /// one already gives. Once only (a second loss adds nothing); a re-run clears it with `error`.
    pub async fn note_delegation_result_lost(&self, id: &str) -> Result<(), DbError> {
        sqlx::query(
            "UPDATE delegations SET error = CASE WHEN TRIM(COALESCE(error, '')) = '' THEN ?1 ELSE error || ' · ' || ?1 END \
             WHERE id = ?2 AND INSTR(COALESCE(error, ''), ?1) = 0",
        )
        .bind(RESULT_LOST_NOTE)
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Open delegations whose follow-up time has passed and that got no follow-up yet; marks them.
    pub async fn take_due_follow_ups(&self, now: DateTime<Utc>) -> Result<Vec<Delegation>, DbError> {
        let due = sqlx::query_as::<_, Delegation>(
            "SELECT * FROM delegations WHERE status IN ('queued', 'running') AND followed_up = 0 \
             AND after_delegation_id IS NULL AND follow_up_at IS NOT NULL AND follow_up_at <= ? ORDER BY follow_up_at",
        )
        .bind(now)
        .fetch_all(&self.pool)
        .await?;
        for d in &due {
            sqlx::query("UPDATE delegations SET followed_up = 1 WHERE id = ?")
                .bind(&d.id)
                .execute(&self.pool)
                .await?;
        }
        Ok(due)
    }

    /// The open delegations that wait for no other one. Read before kwnt starts any work: the ones a
    /// kwnt that stopped left behind (see [`Self::restart_left_open`]).
    /// One waiting out a usage limit (a parked turn) is left alone: its retry restarts it.
    pub async fn left_open_delegations(&self) -> Result<Vec<Delegation>, DbError> {
        Ok(sqlx::query_as::<_, Delegation>(&format!("SELECT * FROM delegations WHERE {LEFT_OPEN}")).fetch_all(&self.pool).await?)
    }

    /// [`Self::restart_left_open`] for all that are open now.
    pub async fn restart_open_delegations(&self) -> Result<(Vec<Delegation>, Vec<Delegation>), DbError> {
        self.restart_left_open(self.left_open_delegations().await?).await
    }

    /// Delegations left open by a kwnt that stopped. Each is restarted once: the first time it's
    /// queued again (returned in `.0`); one cut short a second time becomes `interrupted` (`.1`).
    /// One that isn't left open any more since it was read stays as it is, in neither: the person stopped
    /// it, or it was sent back and waits out a usage limit.
    pub async fn restart_left_open(&self, left: Vec<Delegation>) -> Result<(Vec<Delegation>, Vec<Delegation>), DbError> {
        let queue = format!("UPDATE delegations SET status = 'queued', retries = retries + 1, started_at = NULL WHERE id = ? AND {LEFT_OPEN}");
        let end = format!(
            "UPDATE delegations SET status = 'interrupted', error = 'kwant stopped before the task finished', ended_at = ? WHERE id = ? AND {LEFT_OPEN}"
        );
        let (mut again, mut cut) = (Vec::new(), Vec::new());
        for d in left {
            let first = d.retries < 1;
            let update = if first { sqlx::query(&queue) } else { sqlx::query(&end).bind(Utc::now()) };
            if update.bind(&d.id).execute(&self.pool).await?.rows_affected() == 0 {
                continue;
            }
            if first { again.push(d) } else { cut.push(d) }
        }
        Ok((again, cut))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_are_one_short_line() {
        assert_eq!(clean_title("  Fix\nthe   build "), "Fix the build");
        let long = "x".repeat(300);
        let t = clean_title(&long);
        assert_eq!(t.chars().count(), MAX_TITLE_CHARS);
        assert!(t.ends_with('…'));
    }

    #[test]
    fn continued_titles_keep_the_suffix_and_never_stack_it() {
        assert_eq!(continued_title("Wifi  help"), "Wifi help (continued)");
        assert_eq!(continued_title("Wifi help (continued)"), "Wifi help (continued)");
        let t = continued_title(&"x".repeat(300));
        assert_eq!(t.chars().count(), MAX_TITLE_CHARS);
        assert!(t.ends_with("… (continued)"), "{t}");
    }

    async fn say(db: &Database, chat: &str, role: &str, text: &str, reply_to: Option<&str>) -> String {
        let msg = crate::db::models::NewMessage {
            channel_id: None,
            direct_kwant_id: Some(chat.into()),
            sender_role: role.into(),
            sender_id: if role == "user" { "user".into() } else { "Ada".into() },
            text: text.into(),
            reasoning_content: None,
            tool_calls: None,
            tokens_used: 3,
        };
        let id = db.insert_message(&msg).await.unwrap().id;
        if let Some(r) = reply_to {
            sqlx::query("UPDATE messages SET reply_to_message_id = ? WHERE id = ?").bind(r).bind(&id).execute(&db.pool).await.unwrap();
        }
        id
    }

    /// Only what the same lead gave the same bot in the same channel before, and that wasn't over yet.
    #[tokio::test]
    async fn an_older_task_counts_if_it_was_open_when_the_newer_one_came() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let task = |lead: &str, bot: &str, channel: Option<&str>| NewDelegation {
            lead_kwant_id: lead.into(),
            specialist_kwant_id: bot.into(),
            origin_channel_id: channel.map(Into::into),
            origin_kwant_id: None,
            origin_thread_id: None,
            team_id: None,
            task: "a task".into(),
            title: "A task".into(),
            continue_lead: true,
            depth: 1,
            follow_up_at: None,
        };
        let mut ids = Vec::new();
        for t in [
            task("lead", "wr", Some("c1")), // over before the new one
            task("lead", "wr", Some("c1")), // over after it
            task("lead", "wr", Some("c1")), // still open
            task("lead", "an", Some("c1")),
            task("other", "wr", Some("c1")),
            task("lead", "wr", Some("c2")),
            task("lead", "wr", None),
        ] {
            ids.push(db.create_delegation(&t).await.unwrap().1.id);
        }
        db.finish_delegation(&ids[0], "completed", None, None).await.unwrap();
        let new = db.create_delegation(&task("lead", "wr", Some("c1"))).await.unwrap().1;
        db.finish_delegation(&ids[1], "completed", None, None).await.unwrap();
        db.create_delegation(&task("lead", "wr", Some("c1"))).await.unwrap();

        let found: Vec<String> = db.list_own_open_at(&new).await.unwrap().into_iter().map(|d| d.id).collect();
        assert_eq!(found, [ids[2].clone(), ids[1].clone()], "newest first");
        let elsewhere = db.create_delegation(&task("lead", "wr", None)).await.unwrap().1;
        assert!(db.list_own_open_at(&elsewhere).await.unwrap().is_empty(), "no channel, none");
    }

    #[tokio::test]
    async fn only_what_waits_for_an_answer_to_the_same_teammate_in_the_same_chat_is_found() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let task = |lead: &str, to: &str, channel: Option<&str>| NewDelegation {
            lead_kwant_id: lead.into(),
            specialist_kwant_id: to.into(),
            origin_channel_id: channel.map(str::to_string),
            origin_kwant_id: channel.is_none().then(|| lead.to_string()),
            origin_thread_id: None,
            team_id: None,
            task: "t".into(),
            title: "T".into(),
            continue_lead: true,
            depth: 1,
            follow_up_at: None,
        };
        // Hands `an` a task that ends as `status`, asking the person something or not, and `wr` one that waits for it
        let pair = |lead: &'static str, channel: Option<&'static str>, status: &'static str, asks: bool| {
            let (db, first, second) = (&db, task(lead, "an", channel), task(lead, "wr", channel));
            async move {
                let (thread, p) = db.create_delegation(&first).await.unwrap();
                let links = DelegationLinks { after: Some(p.id.clone()), ..Default::default() };
                let d = db.create_linked_delegation(&second, &links).await.unwrap().1;
                if asks {
                    let place = crate::db::questions::QuestionPlace { kwant_id: "an".into(), thread_id: Some(thread.id), ..Default::default() };
                    db.create_question(&place, "Which one?", &[]).await.unwrap();
                }
                if status != "queued" {
                    db.finish_delegation(&p.id, status, None, None).await.unwrap();
                }
                d
            }
        };
        let one = pair("lead", Some("c1"), "completed", true).await;
        let two = pair("lead", Some("c1"), "completed", true).await;
        pair("lead", Some("c1"), "completed", false).await;
        pair("lead", Some("c1"), "failed", true).await;
        pair("lead", Some("c1"), "queued", true).await;
        pair("other", Some("c1"), "completed", true).await;
        pair("lead", Some("c2"), "completed", true).await;
        let direct = pair("lead", None, "completed", true).await;
        let over = pair("lead", Some("c1"), "completed", true).await;
        db.finish_delegation(&over.id, "cancelled", None, None).await.unwrap();

        let found = |new: Delegation| {
            let db = &db;
            async move { db.list_waiting_for_an_answer_to(&new, Utc::now()).await.unwrap().into_iter().map(|d| d.id).collect::<Vec<_>>() }
        };
        let new = db.create_delegation(&task("lead", "an", Some("c1"))).await.unwrap().1;
        assert_eq!(found(new.clone()).await, [one.id.clone(), two.id.clone()], "oldest first");
        let to_another = db.create_delegation(&task("lead", "sc", Some("c1"))).await.unwrap().1;
        assert!(found(to_another).await.is_empty(), "newer work for another teammate");
        let in_direct = db.create_delegation(&task("lead", "an", None)).await.unwrap().1;
        assert_eq!(found(in_direct).await, [direct.id], "a direct chat is a chat of its own");

        // Moved, it can't be started for what it waited for before
        let old = one.after_delegation_id.clone().unwrap();
        let line = |d: &Delegation| {
            let meta = serde_json::json!({"kind": "delegation_started", "delegation_id": d.id, "after_delegation_id": d.after_delegation_id});
            let msg = crate::db::models::NewMessage {
                channel_id: Some("c1".into()),
                direct_kwant_id: None,
                sender_role: "system".into(),
                sender_id: "kwnt".into(),
                text: "asked".into(),
                reasoning_content: None,
                tool_calls: None,
                tokens_used: 0,
            };
            let db = &db;
            async move { db.insert_message_with(&msg, &crate::db::models::MessageExtra { thread_id: None, meta: Some(meta) }).await.unwrap() }
        };
        line(&one).await;
        line(&two).await;
        assert!(db.waited_for(&one.id, &old).await.unwrap() && !db.waited_for(&one.id, &new.id).await.unwrap());
        assert!(db.move_parked_delegation(&one.id, &old, "with the old result", &new.id).await.unwrap());
        assert!(!db.move_parked_delegation(&one.id, &old, "again", "another").await.unwrap());
        assert!(!db.unpark_delegation(&one.id, &old, "started early").await.unwrap());
        let now = db.get_delegation(&one.id).await.unwrap().unwrap();
        assert_eq!((now.task.as_str(), now.after_delegation_id.as_deref()), ("with the old result", Some(new.id.as_str())));
        assert_eq!(found(new.clone()).await, std::slice::from_ref(&two.id), "and isn't moved twice");

        // It waited for each it was moved behind, and for nothing else
        let newest = db.create_delegation(&task("lead", "an", Some("c1"))).await.unwrap().1;
        assert!(db.move_parked_delegation(&one.id, &new.id, "with both", &newest.id).await.unwrap());
        for (after, waited) in [(old.as_str(), true), (new.id.as_str(), true), (newest.id.as_str(), true), ("another", false)] {
            assert_eq!(db.waited_for(&one.id, after).await.unwrap(), waited, "{after}");
        }
        assert!(!db.waited_for(&two.id, &new.id).await.unwrap(), "only the one that was moved");
        // Its own bot's older task comes first, which is no move
        assert!(db.park_delegation_on(&one.id, &newest.id, "with all", "own").await.unwrap());
        assert!(!db.waited_for(&one.id, "own").await.unwrap());
        assert!(db.unpark_delegation(&one.id, "own", "with all").await.unwrap());
    }

    #[tokio::test]
    async fn a_continued_chat_copies_up_to_the_cut_with_replies_and_results_but_not_reactions() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let first = say(&db, "k1", "user", "one", None).await;
        let second = say(&db, "k1", "kwant", "two", None).await;
        let cut = say(&db, "k1", "user", "three", Some(&second)).await;
        let quoted_before = say(&db, "k2", "user", "elsewhere", None).await;
        sqlx::query("UPDATE messages SET reply_to_message_id = ? WHERE id = ?").bind(&quoted_before).bind(&first).execute(&db.pool).await.unwrap();
        say(&db, "k1", "kwant", "four, after the cut", None).await;
        sqlx::query("INSERT INTO message_results (message_id, version, payload) VALUES (?, 1, '{\"blocks\":[]}')")
            .bind(&second)
            .execute(&db.pool)
            .await
            .unwrap();
        db.set_reaction(&second, Some("up")).await.unwrap();

        let c = db.continue_chat("k1", "Ada (continued)", None, "k1", &cut).await.unwrap();
        assert_eq!((c.copied, c.truncated), (3, false));
        assert_eq!(c.thread.kind, "chat");
        assert_eq!(c.thread.created_by, "user");
        assert_eq!(c.thread.forked_from_context.as_deref(), Some("k1"));
        assert_eq!(c.thread.forked_from_message_id.as_deref(), Some(cut.as_str()));
        // Stored, so a reload still shows "· n messages" (Iris)
        let stored = db.get_thread(&c.thread.id).await.unwrap().unwrap();
        assert_eq!((stored.forked_copied, stored.forked_truncated), (Some(c.copied as i64), Some(c.truncated)));
        assert_eq!(db.get_thread(&c.thread.id).await.unwrap().unwrap(), c.thread, "the columns read back");

        let copies = db.list_messages(&c.thread.id, 100).await.unwrap();
        assert_eq!(copies.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), ["one", "two", "three"]);
        let originals = db.list_messages("k1", 100).await.unwrap();
        for (copy, orig) in copies.iter().zip(&originals) {
            assert_ne!(copy.id, orig.id);
            assert_eq!(copy.thread_id.as_deref(), Some(c.thread.id.as_str()));
            assert!(copy.direct_kwant_id.is_none() && copy.channel_id.is_none());
            assert_eq!((&copy.sender_role, &copy.sender_id, copy.tokens_used, copy.created_at), (&orig.sender_role, &orig.sender_id, orig.tokens_used, orig.created_at));
        }
        // A quote of a copied message quotes its copy; one of a message that wasn't copied stays
        assert_eq!(copies[2].reply_to_message_id.as_deref(), Some(copies[1].id.as_str()));
        assert_eq!(copies[0].reply_to_message_id.as_deref(), Some(quoted_before.as_str()));
        let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM message_results WHERE message_id = ? AND payload = '{\"blocks\":[]}'")
            .bind(&copies[1].id)
            .fetch_one(&db.pool)
            .await
            .unwrap();
        assert_eq!(n, 1, "stored results come along");
        assert_eq!(db.get_reaction(&copies[1].id).await.unwrap(), None, "reactions don't");
        assert_eq!(db.get_reaction(&second).await.unwrap().as_deref(), Some("up"));
        // The source is untouched
        assert_eq!(originals.len(), 4);
        assert_eq!(originals.iter().filter(|m| m.thread_id.is_some()).count(), 0);

        assert!(db.message_at_or_before(&first, &cut).await.unwrap());
        assert!(db.message_at_or_before(&cut, &cut).await.unwrap());
        assert!(!db.message_at_or_before(&originals[3].id, &cut).await.unwrap());
        assert!(!db.message_at_or_before("gone", &cut).await.unwrap());
    }
}
