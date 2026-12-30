//! deleted-chats-take-their-summary-along: a chat that is deleted takes everything kwant kept from
//! it. A front desk guest's chat goes when the guest's data expires or the pocket goes
//! ([`Database::delete_thread_with_messages`]), or with its bot ([`super::bot_actions`]). A bot's other
//! chats, its direct chat and its threads, go the same way when it is deleted ([`forget_bots_chats`]).
//!
//! Three parts:
//! - [`forget`] deletes the rows of a chat in every table that can hold its words.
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

/// The chat an approval's card is in, from its row's `resume`. The index [`APPROVAL_INDEXES`] makes on
/// it is used only by a statement with exactly this expression, so it is written once. SQLite works
/// it out at every save of an approval: `json_valid` comes first, or a broken `resume` would be an
/// error there and the approval wouldn't be saved.
macro_rules! card_chat {
    ($resume:literal) => {
        concat!("CASE WHEN json_valid(", $resume, ") THEN json_extract(", $resume, ", '$.thread_id') END")
    };
}

/// The approvals of the chats `?1`: found by their turn or by the chat their card is in. Both sides
/// of the OR need their index, or SQLite reads every approval ever saved.
macro_rules! chats_approvals {
    () => {
        concat!(
            "approvals WHERE turn_id IN (SELECT turn_id FROM outsider_thread_turns WHERE thread_id IN (SELECT value FROM json_each(?1))) \
             OR ",
            card_chat!("resume"),
            " IN (SELECT value FROM json_each(?1))"
        )
    };
}

/// A row of one of the chats `?1`, in a table with both columns. A chat is a thread, or a bot's
/// direct chat, which has the bot's id. A row names one place, so one of a direct chat has no thread.
macro_rules! in_chats {
    () => {
        "(thread_id IN (SELECT value FROM json_each(?1)) OR (thread_id IS NULL AND direct_kwant_id IN (SELECT value FROM json_each(?1))))"
    };
}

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
    DROP INDEX IF EXISTS approvals_by_turn; DROP INDEX IF EXISTS approvals_by_card_chat; \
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

/// Approvals are never tidied up, and a deletion holds the one write lock: without these it reads
/// all of them three times (`chats_approvals!`). No `WHERE resume IS NOT NULL` on the second:
/// SQLite then doesn't use it for that statement. In this order: the first reads whole rows, one
/// after the other, and the second then finds them in memory. The other way round a big database's
/// first start takes several times as long, as `turn_id` alone means skipping through the file.
const APPROVAL_INDEXES: [&str; 2] = [
    concat!("CREATE INDEX IF NOT EXISTS approvals_by_card_chat ON approvals (", card_chat!("resume"), ")"),
    "CREATE INDEX IF NOT EXISTS approvals_by_turn ON approvals (turn_id)",
];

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
    ("approvals", concat!("NEW.turn_id, ", card_chat!("NEW.resume"))),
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
    concat!("INSERT OR IGNORE INTO deleted_chats (id) SELECT id FROM ", chats_approvals!()),
];

/// Everything a chat leaves, in order: a row goes before what it is found by. An approval has no
/// thread column, so it is found by its turn or by the chat its card is in. `?1` is a JSON array of
/// chats ([`in_chats`]): thread ids, and for a direct chat its bot's id.
const FORGET: [&str; 22] = [
    // The copies of its questions and cards on the person's own Telegram
    concat!(
        "DELETE FROM telegram_asks WHERE ref_id IN (SELECT id FROM questions WHERE ",
        in_chats!(),
        " UNION SELECT id FROM human_steps WHERE ",
        in_chats!(),
        " UNION SELECT id FROM ",
        chats_approvals!(),
        ")"
    ),
    concat!("DELETE FROM ", chats_approvals!()),
    // A case about a question asked in a direct chat has no link, only the question's id in its key
    // (zombie::kwant_source)
    concat!(
        "DELETE FROM zombie_cases WHERE link IN (SELECT 'kwant://thread/' || value FROM json_each(?1)) \
         OR dedupe_key IN (SELECT 'kwant:kwant:question:' || id FROM questions WHERE ",
        in_chats!(),
        ")"
    ),
    concat!("DELETE FROM decision_notes WHERE message_id IN (SELECT id FROM messages WHERE ", in_chats!(), ")"),
    concat!("DELETE FROM delivery_notes WHERE message_id IN (SELECT id FROM messages WHERE ", in_chats!(), ")"),
    "DELETE FROM delivery_notes WHERE context_id IN (SELECT value FROM json_each(?1))",
    concat!("DELETE FROM message_results WHERE message_id IN (SELECT id FROM messages WHERE ", in_chats!(), ")"),
    concat!("DELETE FROM message_reactions WHERE message_id IN (SELECT id FROM messages WHERE ", in_chats!(), ")"),
    concat!("DELETE FROM attachments WHERE ", in_chats!()),
    concat!("DELETE FROM messages WHERE ", in_chats!()),
    "DELETE FROM delegations WHERE thread_id IN (SELECT value FROM json_each(?1))",
    concat!("DELETE FROM waiting_on_person WHERE ", in_chats!()),
    concat!("DELETE FROM parked_turns WHERE ", in_chats!()),
    concat!("DELETE FROM questions WHERE ", in_chats!()),
    concat!("DELETE FROM human_steps WHERE ", in_chats!()),
    concat!("DELETE FROM running_turns WHERE ", in_chats!()),
    "DELETE FROM api_contexts WHERE context_id IN (SELECT value FROM json_each(?1))",
    "DELETE FROM bot_plan_items WHERE scope_id IN (SELECT value FROM json_each(?1))",
    concat!("DELETE FROM watchdog_findings WHERE ", in_chats!()),
    concat!("DELETE FROM hire_proposals WHERE ", in_chats!()),
    concat!("DELETE FROM mcp_suggestions WHERE ", in_chats!()),
    "DELETE FROM outsider_thread_turns WHERE thread_id IN (SELECT value FROM json_each(?1))",
];

/// The space's log of what bots changed. It goes with a guest's chat, whose words it can hold, and
/// stays when a bot is deleted.
const FORGET_LOG: [&str; 2] = [
    "DELETE FROM bot_actions WHERE thread_id IN (SELECT value FROM json_each(?1))",
    "DELETE FROM bot_plans WHERE thread_id IN (SELECT value FROM json_each(?1))",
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
    forget_guests(conn, &ids).await
}

/// [`forget`] for guests' chats: the space's log about them goes too.
async fn forget_guests(conn: &mut sqlx::SqliteConnection, ids: &str) -> Result<bool, DbError> {
    for sql in FORGET_LOG {
        sqlx::query(sql).bind(ids).execute(&mut *conn).await?;
    }
    forget(conn, ids).await
}

/// Deletes every row of [`FORGET`] of the chats `ids` (a JSON array), and their threads. `true` when
/// a thread was there.
async fn forget(conn: &mut sqlx::SqliteConnection, ids: &str) -> Result<bool, DbError> {
    for sql in FORGET {
        sqlx::query(sql).bind(ids).execute(&mut *conn).await?;
    }
    let done = sqlx::query("DELETE FROM threads WHERE id IN (SELECT value FROM json_each(?1))").bind(ids).execute(&mut *conn).await?;
    Ok(done.rows_affected() > 0)
}

/// The part of deleting bot `kwant_id` that is about its chats: its direct chat and its threads leave
/// nothing. Only the space's log of bot actions stays, except about its guests' chats. Rows about
/// the bot in a channel or in another bot's chat stay with that chat; there only what waits, and its
/// summaries, go.
///
/// Nothing goes into `deleted_chats` here: a bot that works can't be deleted, and a front desk
/// guest's chat outlives its bot. The desk takes another bot, and what is written there then still
/// has to be saved. (A Telegram customer gets a new thread with the next bot.)
pub(super) async fn forget_bots_chats(conn: &mut sqlx::SqliteConnection, kwant_id: &str) -> Result<(), DbError> {
    let threads: Vec<(String, String)> =
        sqlx::query_as("SELECT id, created_by FROM threads WHERE kwant_id = ?1").bind(kwant_id).fetch_all(&mut *conn).await?;
    let guests: Vec<&str> = threads.iter().filter(|(_, by)| by == crate::server::desk_turns::SOURCE).map(|(id, _)| id.as_str()).collect();
    if !guests.is_empty() {
        forget_guests(conn, &serde_json::to_string(&guests)?).await?;
    }
    // Before the approvals go: the Telegram copies of cards in the direct chat, which `FORGET` can't
    // tell (it finds a card by its thread only)
    sqlx::query(
        "DELETE FROM telegram_asks WHERE kind = 'approval' AND ref_id IN (SELECT id FROM approvals WHERE kwant_id = ?1 \
         AND CASE WHEN json_valid(resume) THEN json_extract(resume, '$.direct_kwant_id') END = ?1)",
    )
    .bind(kwant_id)
    .execute(&mut *conn)
    .await?;
    let chats: Vec<&str> = threads.iter().map(|(id, _)| id.as_str()).chain([kwant_id]).collect();
    forget(conn, &serde_json::to_string(&chats)?).await?;
    for sql in [
        "DELETE FROM waiting_on_person WHERE kwant_id = ?1 OR direct_kwant_id = ?1",
        "DELETE FROM parked_turns WHERE kwant_id = ?1 OR direct_kwant_id = ?1",
        "DELETE FROM api_contexts WHERE kwant_id = ?1",
    ] {
        sqlx::query(sql).bind(kwant_id).execute(&mut *conn).await?;
    }
    Ok(())
}

impl Database {
    /// Add-only: one table, its triggers and two indexes. After every step that can rebuild a table in
    /// [`GUARDS`], which would drop its trigger.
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
        // Only for speed, so never a reason not to start (a full disk): the next start tries again
        for sql in APPROVAL_INDEXES {
            if let Err(e) = sqlx::query(sql).execute(&self.pool).await {
                tracing::warn!(error = %e, "couldn't make an index on approvals; deleting a guest's chat is slower until the next start");
            }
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
            forget_guests(&mut tx, &serde_json::to_string(&guests)?).await?;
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

#[cfg(test)]
mod tests {
    use super::*;

    async fn fresh() -> (tempfile::TempDir, Database) {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        (tmp, db)
    }

    /// On one connection and prepared anew each time: an EXPLAIN isn't told when an index went.
    async fn plan(conn: &mut sqlx::SqliteConnection, sql: &str) -> Vec<String> {
        let sql = format!("EXPLAIN QUERY PLAN {sql}");
        let rows: Vec<(i64, i64, i64, String)> = sqlx::query_as(&sql).bind(r#"["t"]"#).persistent(false).fetch_all(conn).await.unwrap();
        rows.into_iter().map(|r| r.3).collect()
    }

    #[tokio::test]
    async fn a_deletion_never_reads_every_approval() {
        let (_tmp, db) = fresh().await;
        let mut conn = db.pool.acquire().await.unwrap();
        let about: Vec<&str> = REMEMBER.into_iter().chain(FORGET).filter(|sql| sql.contains("approvals")).collect();
        assert_eq!(about.len(), 3, "{about:?}");
        for sql in about {
            let steps = plan(&mut conn, sql).await;
            assert!(!steps.iter().any(|s| s.starts_with("SCAN approvals")), "reads all approvals: {sql}\n{steps:?}");
            for index in ["approvals_by_turn", "approvals_by_card_chat"] {
                assert!(steps.iter().any(|s| s.starts_with(&format!("SEARCH approvals USING INDEX {index} "))), "{index} isn't used: {sql}\n{steps:?}");
            }
        }
        // The check itself: without one of the two, SQLite reads them all
        sqlx::query("DROP INDEX approvals_by_turn").execute(&mut *conn).await.unwrap();
        let steps = plan(&mut conn, FORGET[1]).await;
        assert!(steps.iter().any(|s| s.starts_with("SCAN approvals")), "{steps:?}");
    }

    /// `resume` as nothing kwant writes: the index is worked out at every save, and none may fail.
    #[tokio::test]
    async fn a_broken_card_place_stops_no_save_no_index_and_no_deletion() {
        let (tmp, db) = fresh().await;
        let deep = format!("'{}{}'", "[".repeat(5000), "]".repeat(5000));
        let broken = [
            "NULL", "''", "' '", "'not json'", "'{\"thread_id\":\"t'", "5", "1.5", "'5'", "'null'", "'[]'", "'{\"thread_id\":null}'",
            "'{\"thread_id\":{\"a\":1}}'", "'{thread_id:1}'", "x''", "x'00ff'", "x'fcffffffff'", "x'2c13'", "CAST(x'ff7b' AS TEXT)",
            deep.as_str(),
        ];
        let save = |id: String, value: &str| {
            format!("INSERT INTO approvals (id, turn_id, kwant_id, tool_name, parameters, resume) VALUES ('{id}', 'u-{id}', 'k', 'shell', '{{}}', {value})")
        };
        for (n, value) in broken.iter().enumerate() {
            sqlx::query(&save(format!("new-{n}"), value)).execute(&db.pool).await.unwrap_or_else(|e| panic!("saving {value:.40}: {e}"));
            sqlx::query(&save(format!("later-{n}"), "NULL")).execute(&db.pool).await.unwrap();
            let parked = format!("UPDATE approvals SET status = 'waiting', resume = {value} WHERE id = 'later-{n}'");
            sqlx::query(&parked).execute(&db.pool).await.unwrap_or_else(|e| panic!("parking {value:.40}: {e}"));
        }
        // A database from before the indexes gets them at its next start, whatever it holds
        for index in ["approvals_by_turn", "approvals_by_card_chat"] {
            sqlx::query(&format!("DROP INDEX {index}")).execute(&db.pool).await.unwrap();
        }
        drop(db);
        let db = Database::init(tmp.path()).await.unwrap();
        let made: Vec<String> =
            sqlx::query_scalar("SELECT name FROM sqlite_master WHERE type = 'index' AND tbl_name = 'approvals' AND sql IS NOT NULL ORDER BY name")
                .fetch_all(&db.pool)
                .await
                .unwrap();
        assert_eq!(made, ["approvals_by_card_chat", "approvals_by_turn"]);

        // Only the deleted chat's own approval goes
        let bot = db.list_kwants(&crate::db::spaces::SpaceId::default_space()).await.unwrap()[0].id.clone();
        let chat = db.create_thread(&bot, "x", "chat", None, crate::server::desk_turns::SOURCE).await.unwrap().id;
        sqlx::query(&save("its".into(), &format!("'{{\"thread_id\":\"{chat}\"}}'"))).execute(&db.pool).await.unwrap();
        assert!(db.delete_thread_with_messages(&chat).await.unwrap());
        let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM approvals").fetch_one(&db.pool).await.unwrap();
        assert_eq!(left, 2 * broken.len() as i64);
        let its: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM approvals WHERE id = 'its'").fetch_one(&db.pool).await.unwrap();
        assert_eq!(its, 0);
    }
}
