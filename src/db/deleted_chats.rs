//! deleted-chats-take-their-summary-along: a chat that is deleted takes everything kwant kept from
//! it. A front desk guest's chat goes when the guest's data expires or the pocket goes
//! ([`Database::delete_thread_with_messages`]), or with its bot ([`super::bot_actions`]).
//!
//! Three parts:
//! - [`forget`] deletes the rows of a guest's chat in every table that can hold its words.
//! - `deleted_chats` keeps the ids (random ones, no words) of deleted guests' chats, their turns and their
//!   cards for [`KEEP_DAYS`] days, so a turn that still runs when its chat goes leaves nothing: a
//!   row for a deleted chat is dropped as it is written ([`GUARDS`]), and a message is refused
//!   (`insert_message_core`). Only an id in this table is ever refused, so a chat that exists, or
//!   one kwant can't place, is written to as before.
//! - [`Database::clear_deleted_chat_leftovers`] removes once what earlier deletions left behind.
//!
//! What stays on purpose: counters (`model_usage`), ids (`work_ahead_runs`, `attention_closed`),
//! what the person approved into their own space (board tasks, memories, tool notes), and a
//! teammate's own thread about a hand-off, which is a chat of its own.
//!
//! Rollback: run [`DELETED_CHATS_DOWN`]. An older kwant works with the table and triggers in place.

use super::{Database, DbError};

/// Undoes the migration; the triggers go first, because they read the table.
pub const DELETED_CHATS_DOWN: &str = "DROP TRIGGER IF EXISTS deleted_chats_comes_back; \
    DROP TRIGGER IF EXISTS deleted_chats_api_contexts; DROP TRIGGER IF EXISTS deleted_chats_waiting_on_person; \
    DROP TRIGGER IF EXISTS deleted_chats_parked_turns; DROP TRIGGER IF EXISTS deleted_chats_questions; \
    DROP TRIGGER IF EXISTS deleted_chats_human_steps; DROP TRIGGER IF EXISTS deleted_chats_running_turns; \
    DROP TRIGGER IF EXISTS deleted_chats_approvals; DROP TRIGGER IF EXISTS deleted_chats_attachments; \
    DROP TRIGGER IF EXISTS deleted_chats_bot_plan_items; DROP TRIGGER IF EXISTS deleted_chats_watchdog_findings; \
    DROP TRIGGER IF EXISTS deleted_chats_zombie_cases; DROP TRIGGER IF EXISTS deleted_chats_telegram_asks; \
    DROP TRIGGER IF EXISTS deleted_chats_outsider_thread_turns; DROP TRIGGER IF EXISTS deleted_chats_bot_actions; \
    DROP TRIGGER IF EXISTS deleted_chats_bot_plans; DROP TRIGGER IF EXISTS deleted_chats_hire_proposals; \
    DROP TRIGGER IF EXISTS deleted_chats_mcp_suggestions; DROP TABLE IF EXISTS deleted_chats; \
    DELETE FROM settings WHERE key = 'deleted_chats_cleanup_v1'";

/// Why a message for a deleted chat isn't saved.
pub const CHAT_DELETED: &str = "This chat was deleted.";

/// No turn runs this long, and what waited on one went with its chat.
const KEEP_DAYS: i64 = 30;

/// Set once [`Database::clear_deleted_chat_leftovers`] has run.
const CLEANUP_DONE: &str = "deleted_chats_cleanup_v1";

const CREATE: &str = "CREATE TABLE IF NOT EXISTS deleted_chats (
    id TEXT PRIMARY KEY NOT NULL,
    deleted_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP
)";

/// Each table a turn writes a chat's words into, and which of a new row's values name the chat (or
/// its turn, or its card). The row goes again right after it is written, so the writer still gets
/// what it asked to be returned.
const GUARDS: [(&str, &str); 17] = [
    ("api_contexts", "NEW.context_id"),
    ("waiting_on_person", "NEW.thread_id"),
    ("parked_turns", "NEW.thread_id"),
    ("questions", "NEW.thread_id"),
    ("human_steps", "NEW.thread_id"),
    ("running_turns", "NEW.thread_id"),
    ("approvals", "NEW.turn_id, CASE WHEN json_valid(NEW.resume) THEN json_extract(NEW.resume, '$.thread_id') END"),
    ("attachments", "NEW.thread_id"),
    ("bot_plan_items", "NEW.scope_id"),
    ("watchdog_findings", "NEW.thread_id"),
    // A case's link is `kwant://thread/<id>` (zombie::kwant_source)
    ("zombie_cases", "CASE WHEN NEW.link LIKE 'kwant://thread/%' THEN substr(NEW.link, 16) END"),
    ("telegram_asks", "NEW.ref_id"),
    ("outsider_thread_turns", "NEW.thread_id"),
    // Made with spaces, so a database from before them doesn't have these yet
    ("bot_actions", "NEW.thread_id"),
    ("bot_plans", "NEW.thread_id"),
    ("hire_proposals", "NEW.thread_id"),
    ("mcp_suggestions", "NEW.thread_id"),
];

/// Keeps the ids a turn that still runs could write under. Before [`FORGET`], which removes what
/// they are found by. `?1` is a JSON array of thread ids here and below.
const REMEMBER: [&str; 2] = [
    "INSERT OR IGNORE INTO deleted_chats (id) SELECT value FROM json_each(?1) \
     UNION SELECT turn_id FROM outsider_thread_turns WHERE thread_id IN (SELECT value FROM json_each(?1)) \
     UNION SELECT turn_id FROM running_turns WHERE thread_id IN (SELECT value FROM json_each(?1)) \
     UNION SELECT id FROM questions WHERE thread_id IN (SELECT value FROM json_each(?1)) \
     UNION SELECT id FROM human_steps WHERE thread_id IN (SELECT value FROM json_each(?1))",
    "INSERT OR IGNORE INTO deleted_chats (id) SELECT id FROM approvals \
     WHERE turn_id IN (SELECT turn_id FROM outsider_thread_turns WHERE thread_id IN (SELECT value FROM json_each(?1))) \
        OR CASE WHEN json_valid(resume) THEN json_extract(resume, '$.thread_id') END IN (SELECT value FROM json_each(?1))",
];

/// Everything a guest's chat leaves, in order: a row goes before what it is found by. An approval
/// has no thread column, so it is found by its turn or by the chat its card is in.
const FORGET: [&str; 24] = [
    // The copies of its questions and cards on the person's own Telegram
    "DELETE FROM telegram_asks WHERE ref_id IN (SELECT id FROM questions WHERE thread_id IN (SELECT value FROM json_each(?1)) \
     UNION SELECT id FROM human_steps WHERE thread_id IN (SELECT value FROM json_each(?1)) \
     UNION SELECT id FROM approvals \
       WHERE turn_id IN (SELECT turn_id FROM outsider_thread_turns WHERE thread_id IN (SELECT value FROM json_each(?1))) \
          OR CASE WHEN json_valid(resume) THEN json_extract(resume, '$.thread_id') END IN (SELECT value FROM json_each(?1)))",
    "DELETE FROM approvals \
     WHERE turn_id IN (SELECT turn_id FROM outsider_thread_turns WHERE thread_id IN (SELECT value FROM json_each(?1))) \
        OR CASE WHEN json_valid(resume) THEN json_extract(resume, '$.thread_id') END IN (SELECT value FROM json_each(?1))",
    "DELETE FROM decision_notes WHERE message_id IN (SELECT id FROM messages WHERE thread_id IN (SELECT value FROM json_each(?1)))",
    "DELETE FROM delivery_notes WHERE message_id IN (SELECT id FROM messages WHERE thread_id IN (SELECT value FROM json_each(?1)))",
    "DELETE FROM delivery_notes WHERE context_id IN (SELECT value FROM json_each(?1))",
    "DELETE FROM message_results WHERE message_id IN (SELECT id FROM messages WHERE thread_id IN (SELECT value FROM json_each(?1)))",
    "DELETE FROM message_reactions WHERE message_id IN (SELECT id FROM messages WHERE thread_id IN (SELECT value FROM json_each(?1)))",
    "DELETE FROM attachments WHERE thread_id IN (SELECT value FROM json_each(?1))",
    "DELETE FROM messages WHERE thread_id IN (SELECT value FROM json_each(?1))",
    "DELETE FROM delegations WHERE thread_id IN (SELECT value FROM json_each(?1))",
    "DELETE FROM waiting_on_person WHERE thread_id IN (SELECT value FROM json_each(?1))",
    "DELETE FROM parked_turns WHERE thread_id IN (SELECT value FROM json_each(?1))",
    "DELETE FROM questions WHERE thread_id IN (SELECT value FROM json_each(?1))",
    "DELETE FROM human_steps WHERE thread_id IN (SELECT value FROM json_each(?1))",
    "DELETE FROM running_turns WHERE thread_id IN (SELECT value FROM json_each(?1))",
    "DELETE FROM api_contexts WHERE context_id IN (SELECT value FROM json_each(?1))",
    "DELETE FROM bot_plan_items WHERE scope_kind = 'thread' AND scope_id IN (SELECT value FROM json_each(?1))",
    "DELETE FROM watchdog_findings WHERE thread_id IN (SELECT value FROM json_each(?1))",
    "DELETE FROM zombie_cases WHERE link IN (SELECT 'kwant://thread/' || value FROM json_each(?1))",
    "DELETE FROM bot_actions WHERE thread_id IN (SELECT value FROM json_each(?1))",
    "DELETE FROM bot_plans WHERE thread_id IN (SELECT value FROM json_each(?1))",
    "DELETE FROM hire_proposals WHERE thread_id IN (SELECT value FROM json_each(?1))",
    "DELETE FROM mcp_suggestions WHERE thread_id IN (SELECT value FROM json_each(?1))",
    "DELETE FROM outsider_thread_turns WHERE thread_id IN (SELECT value FROM json_each(?1))",
];

/// The purposes of a guest's turn, which its record and its cards keep, as a JSON array.
fn guest_purposes() -> String {
    serde_json::json!([crate::server::desk_turns::PURPOSE, crate::server::santa_desk::MAKER_PURPOSE]).to_string()
}

/// Deletes a guest's chat, thread `id`, and everything kwant kept from it, on the caller's
/// transaction. A turn that still runs in it can write nothing more. `true` when it was there.
pub(super) async fn delete_chat(conn: &mut sqlx::SqliteConnection, id: &str) -> Result<bool, DbError> {
    sqlx::query("DELETE FROM deleted_chats WHERE deleted_at < datetime('now', ?)").bind(format!("-{KEEP_DAYS} days")).execute(&mut *conn).await?;
    let ids = serde_json::to_string(&[id])?;
    for sql in REMEMBER {
        sqlx::query(sql).bind(&ids).execute(&mut *conn).await?;
    }
    forget(conn, &ids).await
}

/// Deletes the threads `ids` (a JSON array) and every row of [`FORGET`]. `true` when any was there.
async fn forget(conn: &mut sqlx::SqliteConnection, ids: &str) -> Result<bool, DbError> {
    for sql in FORGET {
        sqlx::query(sql).bind(ids).execute(&mut *conn).await?;
    }
    let done = sqlx::query("DELETE FROM threads WHERE id IN (SELECT value FROM json_each(?1))").bind(ids).execute(&mut *conn).await?;
    Ok(done.rows_affected() > 0)
}

/// The part of deleting bot `kwant_id` that is about its chats, before its messages and threads go:
/// its guests' chats leave nothing, and in the person's own chats with it nothing waits any more and
/// no summary stays. The rest of what a bot's delete keeps (the space's log of bot actions) stays.
///
/// Nothing goes into `deleted_chats` here: a bot that works can't be deleted, and an outsider's chat
/// outlives its bot. The desk or the Telegram link takes another bot, and what is written there then
/// still has to be saved.
pub(super) async fn forget_bots_chats(conn: &mut sqlx::SqliteConnection, kwant_id: &str) -> Result<(), DbError> {
    let guests: Vec<String> = sqlx::query_scalar("SELECT id FROM threads WHERE kwant_id = ?1 AND created_by = ?2")
        .bind(kwant_id)
        .bind(crate::server::desk_turns::SOURCE)
        .fetch_all(&mut *conn)
        .await?;
    if !guests.is_empty() {
        forget(conn, &serde_json::to_string(&guests)?).await?;
    }
    for sql in [
        "DELETE FROM waiting_on_person WHERE kwant_id = ?1 OR direct_kwant_id = ?1 OR thread_id IN (SELECT id FROM threads WHERE kwant_id = ?1)",
        "DELETE FROM parked_turns WHERE kwant_id = ?1 OR direct_kwant_id = ?1 OR thread_id IN (SELECT id FROM threads WHERE kwant_id = ?1)",
        "DELETE FROM api_contexts WHERE kwant_id = ?1 OR context_id = ?1 OR context_id IN (SELECT id FROM threads WHERE kwant_id = ?1)",
    ] {
        sqlx::query(sql).bind(kwant_id).execute(&mut *conn).await?;
    }
    Ok(())
}

impl Database {
    /// Add-only: one table and its triggers. After every step that can rebuild a table in [`GUARDS`],
    /// which would drop its trigger.
    pub(super) async fn migrate_deleted_chats(&self) -> Result<(), DbError> {
        sqlx::query(CREATE).execute(&self.pool).await?;
        // A thread that exists is never a deleted one, whatever made it
        sqlx::query(
            "CREATE TRIGGER IF NOT EXISTS deleted_chats_comes_back AFTER INSERT ON threads BEGIN \
             DELETE FROM deleted_chats WHERE id = NEW.id; END",
        )
        .execute(&self.pool)
        .await?;
        for (table, names) in GUARDS {
            let there: Option<(i64,)> =
                sqlx::query_as("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?").bind(table).fetch_optional(&self.pool).await?;
            if there.is_none() {
                continue;
            }
            sqlx::query(&format!(
                "CREATE TRIGGER IF NOT EXISTS deleted_chats_{table} AFTER INSERT ON {table} \
                 WHEN EXISTS (SELECT 1 FROM deleted_chats WHERE id IN ({names})) BEGIN \
                 DELETE FROM {table} WHERE rowid = NEW.rowid; END"
            ))
            .execute(&self.pool)
            .await?;
        }
        Ok(())
    }

    /// What chats deleted by an older kwant left behind, removed once at a start. Safe to run
    /// again. A row goes only when its chat surely existed and is gone:
    /// - a `thread_id` that names no thread: that column is only ever written from a real one. While a
    ///   message is still kept under it, it counts as living (a guest who went on writing after their
    ///   desk's bot was deleted);
    /// - a summary whose id is no thread, channel or bot, and which either is one of those threads
    ///   or covers a message that is gone too, while the bot that wrote it is still here. Messages
    ///   go only with their thread, their bot or their whole space.
    ///
    /// Everything else stays, such as a saved prompt start without a summary: it has no words of
    /// the chat, and nothing says what its id was.
    pub(super) async fn clear_deleted_chat_leftovers(&self) -> Result<(), DbError> {
        const GONE: &str = "IS NOT NULL AND at.id <> '' AND NOT EXISTS (SELECT 1 FROM threads t WHERE t.id = at.id) \
            AND NOT EXISTS (SELECT 1 FROM messages m WHERE m.thread_id = at.id)";
        if self.get_setting(CLEANUP_DONE).await?.is_some() {
            return Ok(());
        }
        let mut tx = self.begin_write().await?;
        // A guest's, for sure: their turns are recorded, and their cards say whose turn asked
        let guests: Vec<String> = sqlx::query_scalar(&format!(
            "SELECT at.id FROM (SELECT thread_id AS id FROM outsider_thread_turns WHERE purpose IN (SELECT value FROM json_each(?1)) \
             UNION SELECT json_extract(resume, '$.thread_id') FROM approvals \
               WHERE CASE WHEN json_valid(resume) THEN json_extract(resume, '$.purpose') END IN (SELECT value FROM json_each(?1))) at \
             WHERE at.id {GONE}"
        ))
        .bind(guest_purposes())
        .fetch_all(&mut *tx)
        .await?;
        // Anyone's
        let gone: Vec<String> = sqlx::query_scalar(&format!(
            "SELECT at.id FROM (SELECT thread_id AS id FROM waiting_on_person UNION SELECT thread_id FROM parked_turns \
             UNION SELECT thread_id FROM human_steps UNION SELECT scope_id FROM bot_plan_items WHERE scope_kind = 'thread') at \
             WHERE at.id {GONE}"
        ))
        .fetch_all(&mut *tx)
        .await?;
        if !guests.is_empty() {
            forget(&mut tx, &serde_json::to_string(&guests)?).await?;
        }
        let mut rows = 0;
        let known = serde_json::to_string(&gone.iter().chain(&guests).collect::<Vec<_>>())?;
        for sql in [
            "DELETE FROM waiting_on_person WHERE thread_id IN (SELECT value FROM json_each(?1))",
            "DELETE FROM parked_turns WHERE thread_id IN (SELECT value FROM json_each(?1))",
            "DELETE FROM human_steps WHERE thread_id IN (SELECT value FROM json_each(?1))",
            "DELETE FROM bot_plan_items WHERE scope_kind = 'thread' AND scope_id IN (SELECT value FROM json_each(?1))",
            "DELETE FROM api_contexts WHERE NOT EXISTS (SELECT 1 FROM threads t WHERE t.id = api_contexts.context_id) \
               AND NOT EXISTS (SELECT 1 FROM channels c WHERE c.id = api_contexts.context_id) \
               AND NOT EXISTS (SELECT 1 FROM kwants k WHERE k.id = api_contexts.context_id) \
               AND NOT EXISTS (SELECT 1 FROM messages m WHERE m.thread_id = api_contexts.context_id) \
               AND (context_id IN (SELECT value FROM json_each(?1)) \
                 OR (summary_through IS NOT NULL AND summary_through <> '' \
                     AND EXISTS (SELECT 1 FROM kwants k WHERE k.id = api_contexts.kwant_id) \
                     AND NOT EXISTS (SELECT 1 FROM messages m WHERE m.id = api_contexts.summary_through)))",
        ] {
            rows += sqlx::query(sql).bind(&known).execute(&mut *tx).await?.rows_affected();
        }
        sqlx::query("INSERT INTO settings (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value")
            .bind(CLEANUP_DONE)
            .bind(chrono::Utc::now().to_rfc3339())
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        if rows > 0 || !guests.is_empty() {
            tracing::info!(rows, guest_chats = guests.len(), "removed what chats deleted earlier had left behind");
        }
        Ok(())
    }
}
