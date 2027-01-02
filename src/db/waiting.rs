//! What a bot is waiting on the person for: an open question (its card) or a reply that ended by
//! asking the person something. Each gets at most one reminder, `due_at` after the turn ended
//! (none when reminders are off). The question closing ends it, and so does the person writing in that
//! chat, except for a card whose question is still open: its reminder then counts from their message.

use super::models::{Message, MessageExtra, NewMessage};
use super::{Database, DbError};
use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::FromRow;
use uuid::Uuid;

/// "open" (still waiting), "reminded" (its one reminder went out, still waiting) or "closed".
#[derive(Debug, Clone, Serialize, FromRow, PartialEq)]
pub struct WaitingItem {
    pub id: String,
    pub kwant_id: String,
    pub channel_id: Option<String>,
    pub direct_kwant_id: Option<String>,
    pub thread_id: Option<String>,
    /// Set when the bot asked with a question card.
    pub question_id: Option<String>,
    /// The reply or card that asked.
    pub message_id: Option<String>,
    pub question: String,
    /// When the reminder goes out; `None` when reminders were off as the turn ended.
    pub due_at: Option<DateTime<Utc>>,
    pub status: String,
    pub created_at: DateTime<Utc>,
    pub reminded_at: Option<DateTime<Utc>>,
    /// `None`: a question or a reply that asked. `"stopped"`: the bot's work stopped without
    /// finishing and `question` says what stopped, why and what resumes it (0.9.5, see
    /// `server::stopped`). Never reminded (`due_at` is `None`). `"replaced"`: a closed reply that
    /// asked, was reminded of and gave way to a different question ([`Database::add_ask`]).
    #[sqlx(default)]
    pub kind: Option<String>,
    /// Stopped items only: what Retry does, as JSON (`{"type":"approval","approval_id":…}`);
    /// `None` when the chat's own Retry (resending the person's message) resumes it.
    #[sqlx(default)]
    pub retry: Option<String>,
    /// The item asks the person to check whether a step went out ([`CHECK_FIRST`]). Not a column:
    /// only [`Database::list_waiting`] works it out, everywhere else it is `false`.
    #[sqlx(default)]
    pub check_question: bool,
    /// The tool of the step a restart cut off, as the notice of a `check_question` saved it. Not a
    /// column, only from [`Database::list_waiting`]. Never shown or sent as it is: only
    /// `tool_words::noun` reads it.
    #[sqlx(default)]
    #[serde(skip)]
    pub check_step: Option<String>,
}

impl WaitingItem {
    /// Whether it waits in that chat, matched as [`Database::close_waiting_in_chat`] matches it: a
    /// thread, else a channel's main chat, else the direct chat with a bot.
    pub fn is_in_chat(&self, channel_id: Option<&str>, direct_kwant_id: Option<&str>, thread_id: Option<&str>) -> bool {
        match (thread_id, channel_id, direct_kwant_id) {
            (Some(t), _, _) => self.thread_id.as_deref() == Some(t),
            (None, Some(c), _) => self.thread_id.is_none() && self.channel_id.as_deref() == Some(c),
            (None, None, Some(k)) => self.thread_id.is_none() && self.channel_id.is_none() && self.direct_kwant_id.as_deref() == Some(k),
            (None, None, None) => false,
        }
    }
}

/// The `kind` of an item that says a bot's work stopped.
pub const STOPPED: &str = "stopped";

/// The `kind` of a closed plain ask that a different question replaced after its reminder.
const REPLACED: &str = "replaced";

/// How a plain item from a reply's `Blocked: …` line starts (33f). Needs you lists such an item
/// as a stopped row (`away::stopped_items`), as other plain items (prose questions) are not.
pub const BLOCKED_PREFIX: &str = "Blocked: ";

/// How far back a chat's replaced questions are read, newest first.
const REPLACED_LOOKBACK: i64 = 100;

pub struct NewWaitingItem {
    pub kwant_id: String,
    pub channel_id: Option<String>,
    pub direct_kwant_id: Option<String>,
    pub thread_id: Option<String>,
    pub question_id: Option<String>,
    pub message_id: Option<String>,
    pub question: String,
    pub due_at: Option<DateTime<Utc>>,
}

/// A stopped item the person settled: its notice, when it was asked and when they settled it.
#[derive(FromRow)]
struct Settled {
    message_id: String,
    asked: DateTime<Utc>,
    closed: DateTime<Utc>,
}

/// The same bot in the same chat, matched with NULLs as "".
const SAME_CHAT: &str = "kwant_id = ? AND COALESCE(channel_id, '') = ? AND COALESCE(direct_kwant_id, '') = ? \
     AND COALESCE(thread_id, '') = ?";

/// The item asks the person to check whether a step went out: its notice in the chat says so
/// (`busy_retry::ask_person`, `routes::interrupt_running_turns`). Only the person closes it.
const CHECK_FIRST: &str = "EXISTS (SELECT 1 FROM messages m WHERE m.id = waiting_on_person.message_id AND CASE WHEN json_valid(m.meta) THEN \
     (json_extract(m.meta, '$.kind') = 'browser_busy_stopped' AND json_extract(m.meta, '$.outward') = 1) \
     OR (json_extract(m.meta, '$.kind') = 'turn_interrupted' AND json_extract(m.meta, '$.outward_step') IS NOT NULL) ELSE 0 END)";

/// The item is a question card's and the question is still open.
const OPEN_CARD: &str = "EXISTS (SELECT 1 FROM questions q WHERE q.id = waiting_on_person.question_id AND q.status = 'open')";

/// Which items wait in one chat, as SQL with the id it binds: a thread, else a channel's main chat,
/// else the direct chat with a bot.
fn in_chat<'a>(channel_id: Option<&'a str>, direct_kwant_id: Option<&'a str>, thread_id: Option<&'a str>) -> Option<(&'static str, &'a str)> {
    match (thread_id, channel_id, direct_kwant_id) {
        (Some(t), _, _) => Some(("thread_id = ?", t)),
        (None, Some(c), _) => Some(("channel_id = ? AND thread_id IS NULL", c)),
        (None, None, Some(k)) => Some(("channel_id IS NULL AND thread_id IS NULL AND direct_kwant_id = ?", k)),
        (None, None, None) => None,
    }
}

/// The tool a restart cut off, for a [`CHECK_FIRST`] item it left. NULL for any other item, and for
/// a busy browser's step.
const CHECK_STEP: &str = "(SELECT CASE WHEN json_valid(m.meta) THEN CASE json_extract(m.meta, '$.kind') WHEN 'turn_interrupted' \
     THEN CAST(json_extract(m.meta, '$.outward_step') AS TEXT) END END FROM messages m WHERE m.id = waiting_on_person.message_id)";

/// The words of a question without what changes from day to day: lower case, only letters (of any
/// language), single spaces.
fn asked_words(question: &str) -> String {
    let letters: String = question.to_lowercase().chars().filter(|c| c.is_alphabetic() || c.is_whitespace()).collect();
    letters.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether two plain asks are the same question, so a routine that asks about "Dec 23" and then
/// "Dec 24" doesn't nag. With no letter in either, the texts themselves are compared.
fn same_question(a: &str, b: &str) -> bool {
    let (wa, wb) = (asked_words(a), asked_words(b));
    if wa.is_empty() && wb.is_empty() {
        a.trim() == b.trim()
    } else {
        wa == wb
    }
}

impl Database {
    pub(super) async fn migrate_waiting(&self) -> Result<(), DbError> {
        for stmt in [
            "CREATE TABLE IF NOT EXISTS waiting_on_person (
                id TEXT PRIMARY KEY,
                kwant_id TEXT NOT NULL,
                channel_id TEXT,
                direct_kwant_id TEXT,
                thread_id TEXT,
                question_id TEXT,
                message_id TEXT,
                question TEXT NOT NULL,
                due_at TIMESTAMP,
                status TEXT NOT NULL CHECK (status IN ('open', 'reminded', 'closed')),
                created_at TIMESTAMP NOT NULL,
                reminded_at TIMESTAMP
            )",
            "CREATE INDEX IF NOT EXISTS waiting_on_person_due ON waiting_on_person (status, due_at)",
            // One entry per question, ever: a question is never reminded twice
            "CREATE UNIQUE INDEX IF NOT EXISTS waiting_on_person_question ON waiting_on_person (question_id) WHERE question_id IS NOT NULL",
        ] {
            sqlx::query(stmt).execute(&self.pool).await?;
        }
        // 0.9.5: stopped items (additive; an older kwnt reads them as plain replies)
        for (col, ty) in [("kind", "TEXT"), ("retry", "TEXT")] {
            let has: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM pragma_table_info('waiting_on_person') WHERE name = ?")
                .bind(col)
                .fetch_one(&self.pool)
                .await?;
            if has == 0 {
                sqlx::query(&format!("ALTER TABLE waiting_on_person ADD COLUMN {col} {ty}")).execute(&self.pool).await?;
            }
        }
        Ok(())
    }

    /// [`Self::add_ask`] for a question card, which never replaces anything.
    pub async fn add_waiting(&self, w: &NewWaitingItem) -> Result<Option<WaitingItem>, DbError> {
        Ok(self.add_ask(w).await?.map(|(row, _)| row))
    }

    /// Records what a bot waits for. `None` when there is nothing new: the card is already
    /// recorded, or for a plain ask, an earlier one of this bot in this chat still waits and
    /// - its reminder is still to come (it keeps its text and its time),
    /// - the person was already reminded of this same question since they last ended the wait, or
    /// - it is a `Blocked: …` line and this one isn't: its row stays in Needs you, which wouldn't
    ///   list the question in its place.
    ///
    /// A plain ask that differs from the one reminded of closes it. Returns the new item and the
    /// ones it replaced.
    pub async fn add_ask(&self, w: &NewWaitingItem) -> Result<Option<(WaitingItem, Vec<WaitingItem>)>, DbError> {
        let mut tx = self.begin_write().await?;
        let mut replaced = Vec::new();
        let known = match &w.question_id {
            Some(q) => sqlx::query("SELECT 1 FROM waiting_on_person WHERE question_id = ?").bind(q).fetch_optional(&mut *tx).await?.is_some(),
            None => {
                // The one still waiting first, then the closed ones, newest first
                let asks = sqlx::query_as::<_, WaitingItem>(&format!(
                    "SELECT * FROM waiting_on_person WHERE question_id IS NULL AND (kind IS NULL OR kind = '{REPLACED}') AND {SAME_CHAT} \
                     ORDER BY status = 'closed', created_at DESC, rowid DESC LIMIT {REPLACED_LOOKBACK}"
                ))
                .bind(&w.kwant_id)
                .bind(w.channel_id.as_deref().unwrap_or(""))
                .bind(w.direct_kwant_id.as_deref().unwrap_or(""))
                .bind(w.thread_id.as_deref().unwrap_or(""))
                .fetch_all(&mut *tx)
                .await?;
                match asks.split_first() {
                    Some((live, before)) if live.status != "closed" => {
                        // What was replaced since the person last ended the wait was reminded of too
                        let mut reminded = std::iter::once(live).chain(before.iter().take_while(|a| a.kind.as_deref() == Some(REPLACED)));
                        let known = live.status == "open"
                            || (live.question.starts_with(BLOCKED_PREFIX) && !w.question.starts_with(BLOCKED_PREFIX))
                            || reminded.any(|a| same_question(&a.question, &w.question));
                        if !known {
                            replaced = sqlx::query_as::<_, WaitingItem>("UPDATE waiting_on_person SET status = 'closed', kind = ? WHERE id = ? RETURNING *")
                                .bind(REPLACED)
                                .bind(&live.id)
                                .fetch_all(&mut *tx)
                                .await?;
                        }
                        known
                    }
                    _ => false,
                }
            }
        };
        if known {
            tx.rollback().await?;
            return Ok(None);
        }
        let row = sqlx::query_as::<_, WaitingItem>(
            "INSERT INTO waiting_on_person (id, kwant_id, channel_id, direct_kwant_id, thread_id, question_id, message_id, question, due_at, status, created_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 'open', ?) RETURNING *",
        )
        .bind(Uuid::new_v4().to_string())
        .bind(&w.kwant_id)
        .bind(&w.channel_id)
        .bind(&w.direct_kwant_id)
        .bind(&w.thread_id)
        .bind(&w.question_id)
        .bind(&w.message_id)
        .bind(&w.question)
        .bind(w.due_at)
        .bind(Utc::now())
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Some((row, replaced)))
    }

    pub async fn get_waiting(&self, id: &str) -> Result<Option<WaitingItem>, DbError> {
        Ok(sqlx::query_as::<_, WaitingItem>("SELECT * FROM waiting_on_person WHERE id = ?").bind(id).fetch_optional(&self.pool).await?)
    }

    /// Still waiting (open or reminded), oldest first, each with its `check_question`; `space` keeps
    /// that space's bots.
    pub async fn list_waiting(&self, space: Option<&super::spaces::SpaceId>) -> Result<Vec<WaitingItem>, DbError> {
        Ok(sqlx::query_as::<_, WaitingItem>(&format!(
            "SELECT *, {CHECK_FIRST} AS check_question, {CHECK_STEP} AS check_step FROM waiting_on_person WHERE status != 'closed'
               AND (?1 IS NULL OR COALESCE((SELECT k.space_id FROM kwants k WHERE k.id = waiting_on_person.kwant_id), 'spc_default') = ?1)
             ORDER BY created_at LIMIT 200"
        ))
        .bind(space.map(|s| s.as_str()))
        .fetch_all(&self.pool)
        .await?)
    }

    /// The question was answered or dismissed. Returns the items it closed (as every close
    /// below does), so the caller can say so live (`server::waiting::closed`).
    pub async fn close_waiting_for_question(&self, question_id: &str) -> Result<Vec<WaitingItem>, DbError> {
        Ok(sqlx::query_as::<_, WaitingItem>("UPDATE waiting_on_person SET status = 'closed' WHERE question_id = ? AND status != 'closed' RETURNING *")
            .bind(question_id)
            .fetch_all(&self.pool)
            .await?)
    }

    /// Everything waiting in a chat ends: a thread (`thread_id`), a channel's main chat, or the direct
    /// chat with a bot (`direct_kwant_id`, no channel).
    pub async fn close_waiting_in_chat(
        &self,
        channel_id: Option<&str>,
        direct_kwant_id: Option<&str>,
        thread_id: Option<&str>,
    ) -> Result<Vec<WaitingItem>, DbError> {
        self.close_in_chat(channel_id, direct_kwant_id, thread_id, "").await
    }

    /// [`Self::close_waiting_in_chat`] for a message the person wrote there: a card whose question is
    /// still open stays, and its reminder, if it is still to come, goes out at `due_at` instead.
    pub async fn close_waiting_after_persons_message(
        &self,
        channel_id: Option<&str>,
        direct_kwant_id: Option<&str>,
        thread_id: Option<&str>,
        due_at: Option<DateTime<Utc>>,
    ) -> Result<Vec<WaitingItem>, DbError> {
        if let (Some(due_at), Some((chat, id))) = (due_at, in_chat(channel_id, direct_kwant_id, thread_id)) {
            let sql = format!("UPDATE waiting_on_person SET due_at = ? WHERE status = 'open' AND due_at IS NOT NULL AND {chat} AND {OPEN_CARD}");
            sqlx::query(&sql).bind(due_at).bind(id).execute(&self.pool).await?;
        }
        self.close_in_chat(channel_id, direct_kwant_id, thread_id, &format!("AND NOT {OPEN_CARD}")).await
    }

    /// [`Self::close_waiting_in_chat`] for a message a bot sent there: a question card stays, as only
    /// the person answers it, and so does what asks them to check a step first.
    pub async fn close_waiting_after_bot_message(
        &self,
        channel_id: Option<&str>,
        direct_kwant_id: Option<&str>,
        thread_id: Option<&str>,
    ) -> Result<Vec<WaitingItem>, DbError> {
        self.close_in_chat(channel_id, direct_kwant_id, thread_id, &format!("AND question_id IS NULL AND NOT {CHECK_FIRST}")).await
    }

    /// The newest open question in one chat that asks the person to check a step first
    /// ([`CHECK_FIRST`]). The chat is matched as [`Self::close_in_chat`] matches it.
    pub async fn check_question_in_chat(
        &self,
        channel_id: Option<&str>,
        direct_kwant_id: Option<&str>,
        thread_id: Option<&str>,
    ) -> Result<Option<String>, DbError> {
        let Some((chat, id)) = in_chat(channel_id, direct_kwant_id, thread_id) else { return Ok(None) };
        let sql = format!(
            "SELECT question FROM waiting_on_person WHERE status != 'closed' AND {chat} AND {CHECK_FIRST} ORDER BY created_at DESC, rowid DESC LIMIT 1"
        );
        Ok(sqlx::query_scalar(&sql).bind(id).fetch_optional(&self.pool).await?)
    }

    /// The person's Retry of item `item`: saves their message and closes the item in one
    /// transaction. `None`: the item was closed already, and nothing is saved. A message that can't
    /// be saved leaves the item open. The write lock is held from the start, so of two at once the
    /// second finds the item closed. `id` is as in [`Database::insert_message_as`].
    pub async fn insert_message_closing(
        &self,
        item: &str,
        id: Option<&str>,
        input: &NewMessage,
        extra: &MessageExtra,
    ) -> Result<Option<(Message, WaitingItem)>, DbError> {
        let root = self.data_dir.join("attachments");
        let mut tx = self.begin_write().await?;
        let done = async {
            let closed = sqlx::query_as::<_, WaitingItem>("UPDATE waiting_on_person SET status = 'closed' WHERE id = ? AND status != 'closed' RETURNING *")
                .bind(item)
                .fetch_optional(&mut *tx)
                .await?;
            let Some(closed) = closed else { return Ok(None) };
            let saved = super::insert_message_core(&mut tx, id, input, extra, Some(&root)).await?;
            Ok::<_, DbError>(Some((saved, closed)))
        }
        .await;
        if matches!(done, Ok(Some(_))) {
            tx.commit().await?;
        } else if let Err(e) = tx.rollback().await {
            tracing::warn!(waiting_id = item, "couldn't roll back a Retry that wasn't sent: {e}");
        }
        done
    }

    async fn close_in_chat(
        &self,
        channel_id: Option<&str>,
        direct_kwant_id: Option<&str>,
        thread_id: Option<&str>,
        and: &str,
    ) -> Result<Vec<WaitingItem>, DbError> {
        let Some((chat, id)) = in_chat(channel_id, direct_kwant_id, thread_id) else { return Ok(Vec::new()) };
        let sql = format!("UPDATE waiting_on_person SET status = 'closed' WHERE status != 'closed' AND {chat} {and} RETURNING *");
        Ok(sqlx::query_as::<_, WaitingItem>(&sql).bind(id).fetch_all(&self.pool).await?)
    }

    /// A bot's plain "waiting on a reply" entries in one chat (no question card) end: the ask
    /// became a card, which has its own entry.
    pub async fn close_plain_waiting(
        &self,
        kwant_id: &str,
        channel_id: Option<&str>,
        direct_kwant_id: Option<&str>,
        thread_id: Option<&str>,
    ) -> Result<Vec<WaitingItem>, DbError> {
        Ok(sqlx::query_as::<_, WaitingItem>(&format!(
            "UPDATE waiting_on_person SET status = 'closed' WHERE question_id IS NULL AND kind IS NULL AND status != 'closed' AND {SAME_CHAT} RETURNING *"
        ))
        .bind(kwant_id)
        .bind(channel_id.unwrap_or(""))
        .bind(direct_kwant_id.unwrap_or(""))
        .bind(thread_id.unwrap_or(""))
        .fetch_all(&self.pool)
        .await?)
    }

    /// The plain items of `kwant_id` (a reply that asked or said `Blocked: …`; no question card,
    /// not a stop) still waiting and opened at or before `at`, oldest first
    /// (prepush-wait-closes-with-card).
    pub async fn open_plain_waiting_of(&self, kwant_id: &str, at: DateTime<Utc>) -> Result<Vec<WaitingItem>, DbError> {
        let rows = sqlx::query_as::<_, WaitingItem>(
            "SELECT * FROM waiting_on_person WHERE kwant_id = ? AND question_id IS NULL AND kind IS NULL AND status != 'closed' ORDER BY created_at",
        )
        .bind(kwant_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().filter(|w| w.created_at <= at).collect())
    }

    /// steps-honour-always-merge: a Framework change in channel `channel_id` closed. The plain
    /// items (a reply that asked; no question card, not a stop) `kwant_id` (its lead) opened in
    /// that chat, any thread of it included, from `from` (the change's start) to `to` (its close)
    /// end: they asked about a change that is over. Returns the items it closed.
    pub async fn close_plain_waiting_during(
        &self,
        kwant_id: &str,
        channel_id: &str,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<Vec<WaitingItem>, DbError> {
        let open = sqlx::query_as::<_, WaitingItem>(
            "SELECT * FROM waiting_on_person WHERE kwant_id = ? AND channel_id = ? AND question_id IS NULL AND kind IS NULL \
             AND status != 'closed' ORDER BY created_at",
        )
        .bind(kwant_id)
        .bind(channel_id)
        .fetch_all(&self.pool)
        .await?;
        let mut closed = Vec::new();
        for w in open.into_iter().filter(|w| w.created_at >= from && w.created_at <= to) {
            if let Some(row) = self.close_waiting_item(&w.id).await? {
                closed.push(row);
            }
        }
        Ok(closed)
    }

    /// Whether a question card of the bot of `w` stands in for `w` (a plain ask) in its chat: the
    /// question is open, and the card's own reminder is still to come or went out after `w` was
    /// asked. A card reminded of before that says nothing about `w`, and one without a time
    /// (reminders were off) is never reminded of. The entry of an open card can be closed: an
    /// older kwnt ended it when the person wrote in the chat.
    pub async fn card_waits_beside(&self, w: &WaitingItem) -> Result<bool, DbError> {
        Ok(sqlx::query_scalar(&format!(
            "SELECT EXISTS (SELECT 1 FROM waiting_on_person \
             WHERE ((status = 'open' AND due_at IS NOT NULL) OR (status = 'reminded' AND reminded_at >= ?)) \
             AND question_id IN (SELECT id FROM questions WHERE status = 'open') AND {SAME_CHAT})"
        ))
        .bind(w.created_at)
        .bind(&w.kwant_id)
        .bind(w.channel_id.as_deref().unwrap_or(""))
        .bind(w.direct_kwant_id.as_deref().unwrap_or(""))
        .bind(w.thread_id.as_deref().unwrap_or(""))
        .fetch_one(&self.pool)
        .await?)
    }

    /// Closes one item; `None` when it was already closed (or isn't there).
    pub async fn close_waiting_item(&self, id: &str) -> Result<Option<WaitingItem>, DbError> {
        Ok(sqlx::query_as::<_, WaitingItem>("UPDATE waiting_on_person SET status = 'closed' WHERE id = ? AND status != 'closed' RETURNING *")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?)
    }

    /// Records that a bot's work stopped in one chat: its earlier stopped item and its "waiting
    /// on a reply" item there close (this says more), and one new item opens. Never reminded. An
    /// item that asks to check a step first stays, unless the new one says the same about the same
    /// step: the words may not tell, the notices' meta does (`busy_retry::ask_person`).
    /// Returns the new item and the ones it replaced.
    #[allow(clippy::too_many_arguments)]
    pub async fn add_stopped(
        &self,
        kwant_id: &str,
        channel_id: Option<&str>,
        direct_kwant_id: Option<&str>,
        thread_id: Option<&str>,
        message_id: Option<&str>,
        line: &str,
        retry: Option<&str>,
    ) -> Result<(WaitingItem, Vec<WaitingItem>), DbError> {
        // The tool a notice is about and the mark of its step; NULL when its meta has none (a notice
        // from before the marks, or no notice)
        let of = |key: &str, id: &str| format!("(SELECT CASE WHEN json_valid(n.meta) THEN json_extract(n.meta, '$.{key}') END FROM messages n WHERE n.id = {id})");
        let same = |key: &str| format!("{} IS {}", of(key, "waiting_on_person.message_id"), of(key, "?"));
        let (same_tool, same_step) = (same("tool"), same("step"));
        let mut tx = self.begin_write().await?;
        let replaced = sqlx::query_as::<_, WaitingItem>(&format!(
            "UPDATE waiting_on_person SET status = 'closed' WHERE question_id IS NULL AND status != 'closed' AND {SAME_CHAT} \
             AND ((question = ? AND {same_tool} AND {same_step}) OR NOT {CHECK_FIRST}) RETURNING *"
        ))
        .bind(kwant_id)
        .bind(channel_id.unwrap_or(""))
        .bind(direct_kwant_id.unwrap_or(""))
        .bind(thread_id.unwrap_or(""))
        .bind(line)
        .bind(message_id)
        .bind(message_id)
        .fetch_all(&mut *tx)
        .await?;
        let row = sqlx::query_as::<_, WaitingItem>(
            "INSERT INTO waiting_on_person (id, kwant_id, channel_id, direct_kwant_id, thread_id, message_id, question, status, created_at, kind, retry) \
             VALUES (?, ?, ?, ?, ?, ?, ?, 'open', ?, ?, ?) RETURNING *",
        )
        .bind(Uuid::new_v4().to_string())
        .bind(kwant_id)
        .bind(channel_id)
        .bind(direct_kwant_id)
        .bind(thread_id)
        .bind(message_id)
        .bind(line)
        .bind(Utc::now())
        .bind(STOPPED)
        .bind(retry)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok((row, replaced))
    }

    /// The bot's work in that chat went on (a later reply finished): its stopped items there close,
    /// all but `keep` (the one that reply opened itself) and any that asks to check a step first.
    pub async fn close_stopped(
        &self,
        kwant_id: &str,
        channel_id: Option<&str>,
        direct_kwant_id: Option<&str>,
        thread_id: Option<&str>,
        keep: Option<&str>,
    ) -> Result<Vec<WaitingItem>, DbError> {
        Ok(sqlx::query_as::<_, WaitingItem>(&format!(
            "UPDATE waiting_on_person SET status = 'closed' WHERE kind = 'stopped' AND status != 'closed' AND id != ? AND {SAME_CHAT} \
             AND NOT {CHECK_FIRST} RETURNING *"
        ))
        .bind(keep.unwrap_or(""))
        .bind(kwant_id)
        .bind(channel_id.unwrap_or(""))
        .bind(direct_kwant_id.unwrap_or(""))
        .bind(thread_id.unwrap_or(""))
        .fetch_all(&self.pool)
        .await?)
    }

    /// Closes one item if it is still open; `None` when it was already closed or never existed
    /// (a second Retry or Dismiss).
    pub async fn claim_waiting(&self, id: &str) -> Result<Option<WaitingItem>, DbError> {
        Ok(sqlx::query_as::<_, WaitingItem>("UPDATE waiting_on_person SET status = 'closed' WHERE id = ? AND status != 'closed' RETURNING *")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?)
    }

    /// dismissed-check-after-a-day: when the person last settled, with Dismiss or by writing there, a
    /// stopped item of a channel's main chat that was open by `asked_by`: one that asks them to check
    /// ([`CHECK_FIRST`]), or one whose message has this meta `kind`.
    pub async fn last_settled(&self, channel_id: &str, note_kind: &str, asked_by: DateTime<Utc>) -> Result<Option<DateTime<Utc>>, DbError> {
        let rows = self.settled(channel_id, Some(note_kind)).await?;
        Ok(rows.into_iter().filter(|s| s.asked <= asked_by).map(|s| s.closed).max())
    }

    /// nudge-says-check-an-earlier-step: whether the person settled one of those items that was asked
    /// at `since` or later. With no `note_kind` only what asks them to check counts.
    pub async fn settled_since<'a>(
        &self,
        channel_id: &str,
        note_kind: impl Into<Option<&'a str>>,
        since: DateTime<Utc>,
    ) -> Result<bool, DbError> {
        Ok(self.settled(channel_id, note_kind.into()).await?.iter().any(|s| s.asked >= since))
    }

    /// nudge-counts-every-check-question: the notices in a channel's main chat that asked the person
    /// to check ([`CHECK_FIRST`]) and that they settled.
    pub async fn settled_checks(&self, channel_id: &str) -> Result<Vec<String>, DbError> {
        Ok(self.settled(channel_id, None).await?.into_iter().map(|s| s.message_id).collect())
    }

    /// The items the person settled in a channel's main chat that asked them to check, and those
    /// whose message has the meta kind `also`.
    async fn settled(&self, channel_id: &str, also: Option<&str>) -> Result<Vec<Settled>, DbError> {
        Ok(sqlx::query_as::<_, Settled>(&format!(
            "SELECT note.id AS message_id, waiting_on_person.created_at AS asked, x.closed_at AS closed FROM waiting_on_person \
             JOIN attention_closed x ON x.kind = 'waiting' AND x.ref_id = waiting_on_person.id \
             JOIN messages note ON note.id = waiting_on_person.message_id \
             WHERE waiting_on_person.channel_id = ? AND waiting_on_person.thread_id IS NULL AND waiting_on_person.kind = 'stopped' \
             AND x.reason IN (?, ?) \
             AND ({CHECK_FIRST} OR CASE WHEN json_valid(note.meta) THEN json_extract(note.meta, '$.kind') END = ?)"
        ))
        .bind(channel_id)
        .bind(super::away::CLOSED_DISMISSED)
        .bind(super::away::CLOSED_PERSON_WROTE)
        .bind(also)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Stopped items still open whose notice is `message_id` (a chain notice's Continue).
    pub async fn close_waiting_for_message(&self, message_id: &str) -> Result<Vec<WaitingItem>, DbError> {
        Ok(sqlx::query_as::<_, WaitingItem>(
            "UPDATE waiting_on_person SET status = 'closed' WHERE message_id = ? AND kind = 'stopped' AND status != 'closed' RETURNING *",
        )
        .bind(message_id)
        .fetch_all(&self.pool)
        .await?)
    }

    /// The stopped item whose Retry asks again for approval card `approval_id`.
    pub async fn close_stopped_for_approval(&self, approval_id: &str) -> Result<Vec<WaitingItem>, DbError> {
        Ok(sqlx::query_as::<_, WaitingItem>(
            "UPDATE waiting_on_person SET status = 'closed' WHERE kind = 'stopped' AND status != 'closed' \
             AND json_extract(retry, '$.approval_id') = ? RETURNING *",
        )
        .bind(approval_id)
        .fetch_all(&self.pool)
        .await?)
    }

    /// 22i: open items whose place is gone, so nobody can see or resume them: the bot was
    /// deleted, or the channel or thread they were asked in no longer exists. The caller closes
    /// them ([`Self::claim_waiting`]); `space` limits it like [`Self::list_waiting`].
    pub async fn waiting_places_gone(&self, space: Option<&super::spaces::SpaceId>) -> Result<Vec<WaitingItem>, DbError> {
        Ok(sqlx::query_as::<_, WaitingItem>(
            "SELECT * FROM waiting_on_person w WHERE w.status != 'closed'
               AND (?1 IS NULL OR COALESCE((SELECT k.space_id FROM kwants k WHERE k.id = w.kwant_id), 'spc_default') = ?1)
               AND (NOT EXISTS (SELECT 1 FROM kwants k WHERE k.id = w.kwant_id)
                    OR (w.channel_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM channels c WHERE c.id = w.channel_id))
                    OR (w.thread_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM threads t WHERE t.id = w.thread_id))
                    OR (w.channel_id IS NULL AND w.thread_id IS NULL AND w.direct_kwant_id IS NOT NULL
                        AND NOT EXISTS (SELECT 1 FROM kwants k WHERE k.id = w.direct_kwant_id)))
             ORDER BY w.created_at",
        )
        .bind(space.map(|s| s.as_str()))
        .fetch_all(&self.pool)
        .await?)
    }

    /// The entries whose reminder is due by `now`, each claimed (`open` → `reminded`) so it goes
    /// out once, whoever else is looking.
    pub async fn take_due_waiting(&self, now: DateTime<Utc>) -> Result<Vec<WaitingItem>, DbError> {
        let due = sqlx::query_as::<_, WaitingItem>(
            "SELECT * FROM waiting_on_person WHERE status = 'open' AND due_at IS NOT NULL AND due_at <= ? ORDER BY due_at",
        )
        .bind(now)
        .fetch_all(&self.pool)
        .await?;
        let mut claimed = Vec::new();
        for w in due {
            let res = sqlx::query("UPDATE waiting_on_person SET status = 'reminded', reminded_at = ? WHERE id = ? AND status = 'open'")
                .bind(now)
                .bind(&w.id)
                .execute(&self.pool)
                .await?;
            if res.rows_affected() > 0 {
                claimed.push(WaitingItem { status: "reminded".into(), reminded_at: Some(now), ..w });
            }
        }
        Ok(claimed)
    }

    pub async fn next_waiting_due(&self) -> Result<Option<DateTime<Utc>>, DbError> {
        let row: Option<(DateTime<Utc>,)> = sqlx::query_as(
            "SELECT due_at FROM waiting_on_person WHERE status = 'open' AND due_at IS NOT NULL ORDER BY due_at LIMIT 1",
        )
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|(at,)| at))
    }

    /// Reminders were switched off: what is still waiting stays listed but is never reminded.
    pub async fn clear_waiting_due(&self) -> Result<u64, DbError> {
        let res = sqlx::query("UPDATE waiting_on_person SET due_at = NULL WHERE status = 'open' AND due_at IS NOT NULL")
            .execute(&self.pool)
            .await?;
        Ok(res.rows_affected())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    fn item(kwant: &str, channel: Option<&str>, direct: Option<&str>, thread: Option<&str>, q: Option<&str>) -> NewWaitingItem {
        NewWaitingItem {
            kwant_id: kwant.into(),
            channel_id: channel.map(Into::into),
            direct_kwant_id: direct.map(Into::into),
            thread_id: thread.map(Into::into),
            question_id: q.map(Into::into),
            message_id: None,
            question: "Which one?".into(),
            due_at: Some(Utc::now() - Duration::seconds(1)),
        }
    }

    #[tokio::test]
    async fn one_entry_per_question_and_one_reminder() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        assert!(db.add_waiting(&item("k", None, Some("k"), None, Some("q1"))).await.unwrap().is_some());
        assert!(db.add_waiting(&item("k", None, Some("k"), None, Some("q1"))).await.unwrap().is_none());
        // A plain ask in the same chat while one is waiting keeps the first
        assert!(db.add_waiting(&item("k", None, Some("k"), None, None)).await.unwrap().is_some());
        assert!(db.add_waiting(&item("k", None, Some("k"), None, None)).await.unwrap().is_none());
        assert_eq!(db.take_due_waiting(Utc::now()).await.unwrap().len(), 2);
        assert!(db.take_due_waiting(Utc::now()).await.unwrap().is_empty());
        assert_eq!(db.next_waiting_due().await.unwrap(), None);
        // Reminded entries are still listed until the person writes
        assert_eq!(db.list_waiting(None).await.unwrap().len(), 2);
        assert_eq!(db.close_waiting_in_chat(None, Some("k"), None).await.unwrap().len(), 2);
        assert!(db.list_waiting(None).await.unwrap().is_empty());
        // A closed question is never recorded again
        assert!(db.add_waiting(&item("k", None, Some("k"), None, Some("q1"))).await.unwrap().is_none());
    }

    /// A bot's message answers no card, so the card's entry and its one reminder stay.
    #[tokio::test]
    async fn a_bots_message_keeps_the_entry_of_a_card() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        db.add_waiting(&item("k", Some("c1"), None, None, Some("q1"))).await.unwrap().unwrap();
        db.add_waiting(&item("k", Some("c1"), None, None, None)).await.unwrap().unwrap();
        let closed = db.close_waiting_after_bot_message(Some("c1"), None, None).await.unwrap();
        assert_eq!(closed.iter().map(|w| w.question_id.as_deref()).collect::<Vec<_>>(), [None], "the plain ask ends, as before");
        let left = db.take_due_waiting(Utc::now()).await.unwrap();
        assert_eq!(left.iter().map(|w| w.question_id.as_deref()).collect::<Vec<_>>(), [Some("q1")]);
    }

    /// The person's message ends what waits in that chat, but not a card whose question is still
    /// open: its one reminder moves. A card already reminded of stays so, one without a time gets none.
    #[tokio::test]
    async fn the_persons_message_keeps_the_entry_of_an_open_card() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let mut cards = Vec::new();
        for chat in ["c1", "c1", "c1", "c2"] {
            let place = crate::db::questions::QuestionPlace { kwant_id: "k".into(), channel_id: Some(chat.into()), ..Default::default() };
            cards.push(db.create_question(&place, "Which one?", &["a".into(), "b".into()]).await.unwrap().id);
        }
        let (now, later) = (Utc::now(), Utc::now() + Duration::hours(24));
        let add = |q: Option<&str>, chat: &str, due_at| NewWaitingItem { due_at, ..item("k", Some(chat), None, None, q) };
        db.add_waiting(&add(Some(&cards[0]), "c1", Some(now))).await.unwrap().unwrap();
        assert_eq!(db.take_due_waiting(now).await.unwrap().len(), 1, "reminded of before they wrote");
        for (i, chat, due) in [(1, "c1", Some(now)), (2, "c1", None), (3, "c2", Some(now))] {
            db.add_waiting(&add(Some(&cards[i]), chat, due)).await.unwrap().unwrap();
        }
        // No open question behind these two
        db.add_waiting(&add(None, "c1", Some(now))).await.unwrap().unwrap();
        db.add_waiting(&add(Some("gone"), "c1", Some(now))).await.unwrap().unwrap();

        let closed = db.close_waiting_after_persons_message(Some("c1"), None, None, Some(later)).await.unwrap();
        let mut ended: Vec<_> = closed.iter().map(|w| w.question_id.as_deref()).collect();
        ended.sort();
        assert_eq!(ended, [None, Some("gone")]);
        let left = db.list_waiting(None).await.unwrap();
        let of = |i: usize| left.iter().find(|w| w.question_id.as_deref() == Some(cards[i].as_str())).map(|w| (w.status.as_str(), w.due_at));
        assert_eq!([of(0), of(1), of(2), of(3)], [Some(("reminded", Some(now))), Some(("open", Some(later))), Some(("open", None)), Some(("open", Some(now)))]);

        // Reminders were switched off: nothing moves, and an archived chat closes everything
        assert!(db.close_waiting_after_persons_message(Some("c1"), None, None, None).await.unwrap().is_empty());
        assert_eq!(db.take_due_waiting(now).await.unwrap().len(), 1, "only the other chat's");
        assert_eq!(db.take_due_waiting(later).await.unwrap().len(), 1);
        assert!(db.take_due_waiting(later + Duration::days(9)).await.unwrap().is_empty(), "once");
        assert_eq!(db.close_waiting_in_chat(Some("c1"), None, None).await.unwrap().len(), 3);
    }

    #[test]
    fn the_same_question_differs_only_in_digits_marks_case_and_spaces() {
        for (a, b) in [
            ("Post the draft for Dec 23?", "Post the draft for Dec 24?"),
            ("Post the draft?", "**post**  the _draft_ ?!"),
            ("Опубликовать черновик 23?", "опубликовать черновик 24?"),
            ("12月23日の下書きを投稿しますか？", "12月24日の下書きを投稿しますか？"),
            ("1 + 1?", " 1 + 1? "),
        ] {
            assert!(same_question(a, b), "{a} / {b}");
        }
        for (a, b) in [
            ("Post the draft?", "Delete the draft?"),
            ("Опубликовать черновик?", "Удалить черновик?"),
            ("下書きを投稿しますか？", "下書きを削除しますか？"),
            ("1 + 1?", "1 + 2?"),
            ("Post it?", "12?"),
        ] {
            assert!(!same_question(a, b), "{a} / {b}");
        }
    }

    /// a-new-question-replaces-the-reminded-one: the new item and what it replaced come back from
    /// one write, and what was replaced counts as reminded of until the person writes.
    #[tokio::test]
    async fn a_different_ask_replaces_the_reminded_one_and_none_is_reminded_twice() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let ask = |q: &str| NewWaitingItem { question: q.into(), ..item("k", None, Some("k"), None, None) };
        let (a, none) = db.add_ask(&ask("Which font?")).await.unwrap().unwrap();
        assert!(none.is_empty());
        // Still to be reminded of: it stays, whatever is asked
        assert!(db.add_ask(&ask("Which color?")).await.unwrap().is_none());
        assert_eq!(db.take_due_waiting(Utc::now()).await.unwrap().len(), 1);
        let (b, replaced) = db.add_ask(&ask("Which color?")).await.unwrap().unwrap();
        assert_eq!(replaced.iter().map(|w| (w.id.as_str(), w.status.as_str())).collect::<Vec<_>>(), [(a.id.as_str(), "closed")]);
        assert_eq!(db.take_due_waiting(Utc::now()).await.unwrap().len(), 1);
        for again in ["Which color?", "Which font?", "which font 2?"] {
            assert!(db.add_ask(&ask(again)).await.unwrap().is_none(), "{again}");
        }
        assert_eq!(db.list_waiting(None).await.unwrap().iter().map(|w| w.id.as_str()).collect::<Vec<_>>(), [b.id.as_str()]);
        // The person wrote: both are questions like any other again
        db.close_waiting_in_chat(None, Some("k"), None).await.unwrap();
        for q in ["Which color?", "Which font?"] {
            assert!(db.add_ask(&ask(q)).await.unwrap().is_some(), "{q}");
            assert_eq!(db.take_due_waiting(Utc::now()).await.unwrap().len(), 1);
        }
    }

    /// a-new-question-replaces-the-reminded-one: only another `Blocked: …` line takes the place of
    /// one, and it takes the place of a question too.
    #[tokio::test]
    async fn only_another_blocked_line_replaces_a_blocked_line() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let ask = |q: &str| NewWaitingItem { question: q.into(), ..item("k", None, Some("k"), None, None) };
        let mut live = db.add_ask(&ask("Which font?")).await.unwrap().unwrap().0;
        for blocked in ["Blocked: no password. Send it.", "Blocked: the drive isn't mounted. Plug it in."] {
            assert_eq!(db.take_due_waiting(Utc::now()).await.unwrap().len(), 1);
            let (new, replaced) = db.add_ask(&ask(blocked)).await.unwrap().unwrap();
            assert_eq!(replaced.iter().map(|w| w.id.as_str()).collect::<Vec<_>>(), [live.id.as_str()], "{blocked}");
            live = new;
        }
        assert_eq!(db.take_due_waiting(Utc::now()).await.unwrap().len(), 1);
        assert!(db.add_ask(&ask("Which color?")).await.unwrap().is_none());
        assert_eq!(db.list_waiting(None).await.unwrap().iter().map(|w| w.id.as_str()).collect::<Vec<_>>(), [live.id.as_str()]);
    }

    #[tokio::test]
    async fn writing_closes_only_that_chat() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        db.add_waiting(&item("a", Some("c1"), None, None, None)).await.unwrap();
        db.add_waiting(&item("b", Some("c1"), None, Some("t1"), None)).await.unwrap();
        db.add_waiting(&item("a", None, Some("a"), None, None)).await.unwrap();
        db.add_waiting(&item("b", Some("c2"), None, None, Some("q9"))).await.unwrap();
        assert_eq!(db.close_waiting_in_chat(Some("c1"), None, None).await.unwrap().len(), 1);
        assert_eq!(db.close_waiting_in_chat(None, None, Some("t1")).await.unwrap().len(), 1);
        assert_eq!(db.close_waiting_for_question("q9").await.unwrap().len(), 1);
        let left = db.list_waiting(None).await.unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].direct_kwant_id.as_deref(), Some("a"));
        assert_eq!(db.clear_waiting_due().await.unwrap(), 1);
        assert!(db.take_due_waiting(Utc::now()).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_stopped_item_replaces_the_chats_ask_and_closes_once() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        // A "waiting on your reply" item in the chat, then the work stops there
        db.add_waiting(&item("k", None, Some("k"), None, None)).await.unwrap();
        let a = db.add_stopped("k", None, Some("k"), None, Some("m1"), "Stopped. Retry in the chat sends your message again.", None).await.unwrap().0;
        assert_eq!(a.kind.as_deref(), Some(STOPPED));
        let open = db.list_waiting(None).await.unwrap();
        assert_eq!(open.len(), 1, "the stop says more than the plain ask: {open:?}");
        // A second stop in the same chat replaces the first: one ask per chat
        let b = db.add_stopped("k", None, Some("k"), None, Some("m2"), "Again", None).await.unwrap().0;
        let open = db.list_waiting(None).await.unwrap();
        assert_eq!(open.iter().map(|w| w.id.as_str()).collect::<Vec<_>>(), vec![b.id.as_str()]);
        // Never reminded
        assert!(db.take_due_waiting(Utc::now() + Duration::days(30)).await.unwrap().is_empty());
        // A stop elsewhere is untouched; a later reply of the bot there closes only that chat's
        db.add_stopped("k", Some("c1"), None, None, None, "In the channel", None).await.unwrap();
        assert!(db.close_stopped("k", None, Some("k"), None, Some(&b.id)).await.unwrap().is_empty(), "its own reply leaves it");
        assert_eq!(db.close_stopped("k", None, Some("k"), None, None).await.unwrap().len(), 1);
        assert_eq!(db.list_waiting(None).await.unwrap().len(), 1);
        // Plain closes don't take a stopped item with them, a write does
        db.add_waiting(&item("k", Some("c1"), None, None, None)).await.unwrap();
        assert_eq!(db.close_waiting_in_chat(Some("c1"), None, None).await.unwrap().len(), 2);
        assert!(db.list_waiting(None).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_stopped_item_closes_by_its_notice_or_its_approval_once() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let cont = db.add_stopped("k", Some("c1"), None, None, Some("notice1"), "Paused", Some(r#"{"type":"continue"}"#)).await.unwrap().0;
        assert_eq!(cont.retry.as_deref(), Some(r#"{"type":"continue"}"#));
        db.add_stopped("k", Some("c2"), None, None, Some("notice2"), "Expired", Some(r#"{"type":"approval","approval_id":"ap1"}"#)).await.unwrap();
        assert_eq!(db.close_waiting_for_message("notice1").await.unwrap().len(), 1);
        assert_eq!(db.close_waiting_for_message("notice1").await.unwrap().len(), 0);
        assert_eq!(db.close_stopped_for_approval("ap2").await.unwrap().len(), 0);
        assert_eq!(db.close_stopped_for_approval("ap1").await.unwrap().len(), 1);
        assert!(db.list_waiting(None).await.unwrap().is_empty());
        let c = db.add_stopped("k", Some("c3"), None, None, None, "x", None).await.unwrap().0;
        assert!(db.claim_waiting(&c.id).await.unwrap().is_some());
        assert!(db.claim_waiting(&c.id).await.unwrap().is_none(), "a second Retry gets nothing");
    }

    /// dismissed-check-after-a-day: only the person's own answer to that kind of ask counts, in that
    /// chat, and only for what was asked by then (a later turn's ask doesn't).
    #[tokio::test]
    async fn the_last_settled_ask_is_the_persons_and_from_that_chat() {
        use crate::db::{away::CLOSED_PERSON_WROTE, models::{MessageExtra, NewMessage}};
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let mut items = Vec::new();
        for (channel, kind) in [("c1", "check"), ("c1", "other"), ("c2", "check"), ("c1", "check")] {
            let note = NewMessage {
                channel_id: Some(channel.into()),
                direct_kwant_id: None,
                sender_role: "system".into(),
                sender_id: "kwnt".into(),
                text: "Check it".into(),
                reasoning_content: None,
                tool_calls: None,
                tokens_used: 0,
            };
            let extra = MessageExtra { thread_id: None, meta: Some(serde_json::json!({ "kind": kind })) };
            let note = db.insert_message_with(&note, &extra).await.unwrap();
            // Each from another bot: a bot's new item replaces its earlier one
            let bot = format!("k{}", items.len());
            items.push(db.add_stopped(&bot, Some(channel), None, None, Some(&note.id), "Check it", None).await.unwrap().0);
        }
        let (first, last) = (&items[0], &items[3]);
        let settled = |by: DateTime<Utc>| db.last_settled("c1", "check", by);
        // Closed, but not by the person
        db.claim_waiting(&first.id).await.unwrap();
        assert_eq!(settled(Utc::now()).await.unwrap(), None);
        // Another kind of ask, and another chat
        for item in &items[1..3] {
            db.dismiss_attention(&item.id, None).await.unwrap();
        }
        assert_eq!(settled(Utc::now()).await.unwrap(), None);
        let since = |at: DateTime<Utc>| db.settled_since("c1", "check", at);
        assert!(!since(first.created_at).await.unwrap());
        db.close_attention("waiting", &first.id, None, CLOSED_PERSON_WROTE).await.unwrap();
        assert!(since(first.created_at).await.unwrap(), "writing there counts");
        assert!(!since(items[1].created_at).await.unwrap(), "asked before that");
        let wrote = settled(first.created_at).await.unwrap().expect("they wrote");
        assert!(wrote >= last.created_at);
        // Asked later: counts only for who looks from then on
        db.dismiss_attention(&last.id, None).await.unwrap();
        assert_eq!(settled(first.created_at).await.unwrap(), Some(wrote));
        assert!(settled(last.created_at).await.unwrap().is_some_and(|t| t > wrote));
        assert!(since(last.created_at).await.unwrap(), "so does Dismiss");
    }

    /// A stopped item of `bot`'s in chat "c1" whose notice has this meta.
    async fn stopped_with(db: &Database, bot: &str, meta: serde_json::Value) -> WaitingItem {
        use crate::db::models::{MessageExtra, NewMessage};
        let note = NewMessage {
            channel_id: Some("c1".into()),
            direct_kwant_id: None,
            sender_role: "system".into(),
            sender_id: "kwnt".into(),
            text: "It stopped".into(),
            reasoning_content: None,
            tool_calls: None,
            tokens_used: 0,
        };
        let note = db.insert_message_with(&note, &MessageExtra { thread_id: None, meta: Some(meta) }).await.unwrap();
        db.add_stopped(bot, Some("c1"), None, None, Some(&note.id), "It stopped", None).await.unwrap().0
    }

    /// nudge-counts-every-check-question: a check a restart asked for counts as one a busy browser
    /// did; a reply the restart cut off in a harmless step doesn't.
    #[tokio::test]
    async fn the_last_settled_check_may_be_a_restarts() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let plain = stopped_with(&db, "k1", serde_json::json!({"kind": "turn_interrupted"})).await;
        db.dismiss_attention(&plain.id, None).await.unwrap();
        assert_eq!(db.last_settled("c1", "browser_busy_stopped", Utc::now()).await.unwrap(), None);
        let check = stopped_with(&db, "k2", serde_json::json!({"kind": "turn_interrupted", "outward_step": "browser_act"})).await;
        db.dismiss_attention(&check.id, None).await.unwrap();
        assert!(db.last_settled("c1", "browser_busy_stopped", Utc::now()).await.unwrap().is_some());
        assert_eq!(db.last_settled("c2", "browser_busy_stopped", Utc::now()).await.unwrap(), None, "another chat");
    }

    /// Without a kind only what asks the person to check counts, once they settled it.
    #[tokio::test]
    async fn settled_checks_are_only_what_asked_the_person_to_check() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let mut checks = Vec::new();
        for (bot, meta, asks) in [
            ("k1", serde_json::json!({"kind": "browser_busy_stopped", "outward": false}), false),
            ("k2", serde_json::json!({"kind": "turn_interrupted"}), false),
            ("k3", serde_json::json!({"kind": "browser_busy_stopped", "outward": true}), true),
            ("k4", serde_json::json!({"kind": "turn_interrupted", "outward_step": "browser_act"}), true),
        ] {
            let item = stopped_with(&db, bot, meta).await;
            assert!(!db.settled_since("c1", None::<&str>, item.created_at).await.unwrap(), "{bot}: still open");
            db.dismiss_attention(&item.id, None).await.unwrap();
            assert_eq!(db.settled_since("c1", None::<&str>, item.created_at).await.unwrap(), asks, "{bot}");
            if asks {
                checks.push(item.message_id.unwrap());
            }
            let mut found = db.settled_checks("c1").await.unwrap();
            found.sort();
            checks.sort();
            assert_eq!(found, checks, "{bot}");
        }
        assert!(db.settled_checks("c2").await.unwrap().is_empty(), "another chat");
    }

    async fn bot(db: &Database, id: &str) {
        sqlx::query("INSERT INTO kwants (id, name, title, persona_prompt, avatar_sprite, space_id) VALUES (?, ?, 't', 'p', 'a', 'spc_default')")
            .bind(id)
            .bind(format!("Bot {id}"))
            .execute(&db.pool)
            .await
            .unwrap();
    }

    /// 22i: an item asked in a chat that no longer exists (bot, channel or thread deleted) is
    /// found so it can close, and deleting a bot closes its items itself.
    #[tokio::test]
    async fn items_whose_place_is_gone_are_found_and_a_deleted_bot_closes_its_own() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        bot(&db, "k1").await;
        bot(&db, "k2").await;
        sqlx::query("INSERT INTO channels (id, name, description, lead_kwant_id, member_kwants, routing_mode, space_id) VALUES ('c1', 'ops', '', 'k1', '[\"k1\"]', 'auto', 'spc_default')")
            .execute(&db.pool)
            .await
            .unwrap();
        let t1 = db.create_thread("k1", "Fix-it: repo #1", "chat", None, "kwant").await.unwrap();
        // Places that exist
        db.add_stopped("k1", None, Some("k1"), None, Some("m1"), "direct", None).await.unwrap();
        db.add_stopped("k1", Some("c1"), None, None, Some("m2"), "channel", None).await.unwrap();
        db.add_stopped("k1", None, None, Some(&t1.id), Some("m3"), "thread", None).await.unwrap();
        assert!(db.waiting_places_gone(None).await.unwrap().is_empty());
        // Places that don't: a channel and a thread that were deleted, a bot that never was
        db.add_stopped("k1", Some("c-gone"), None, None, Some("m4"), "gone channel", None).await.unwrap();
        db.add_stopped("k1", None, None, Some("t-gone"), Some("m5"), "gone thread", None).await.unwrap();
        db.add_stopped("k-gone", None, Some("k-gone"), None, Some("m6"), "gone bot", None).await.unwrap();
        let gone: Vec<String> = db.waiting_places_gone(None).await.unwrap().into_iter().map(|w| w.question).collect();
        assert_eq!(gone, vec!["gone channel", "gone thread", "gone bot"]);
        for w in db.waiting_places_gone(None).await.unwrap() {
            assert!(db.claim_waiting(&w.id).await.unwrap().is_some());
        }
        assert!(db.waiting_places_gone(None).await.unwrap().is_empty());
        assert_eq!(db.list_waiting(None).await.unwrap().len(), 3);
        // Deleting k1 closes its three (direct chat, channel ask, its thread) in the same transaction
        db.add_stopped("k2", None, Some("k2"), None, Some("m7"), "k2's own", None).await.unwrap();
        assert!(db.delete_kwant_and_history("k1", "k2").await.unwrap());
        let left: Vec<String> = db.list_waiting(None).await.unwrap().into_iter().map(|w| w.question).collect();
        assert_eq!(left, vec!["k2's own"]);
    }
}
