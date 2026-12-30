//! deleted-chats-take-their-summary-along: a deleted front desk chat leaves none of its words in the
//! database, and no other chat loses a row. Every table is searched for a word only that chat holds.

use crate::common::words_left;
use chrono::{Duration, Utc};
use kwnt::db::api_context::{ApiContextRow, ApiSummary};
use kwnt::db::models::{MessageExtra, NewApproval, NewMessage};
use kwnt::db::parked::NewParkedTurn;
use kwnt::db::questions::QuestionPlace;
use kwnt::db::spaces::SpaceId;
use kwnt::db::waiting::NewWaitingItem;
use kwnt::db::Database;
use sqlx::SqlitePool;
use std::collections::BTreeSet;
use std::path::Path;

const GUEST: &str = "pocket-guest";

/// What a chat leaves next to its messages, one row per table. `{T}` its thread, `{K}` its bot,
/// `{I}` a part of the row ids, `{W}` the word only this chat holds.
const KEPT: [&str; 18] = [
    "INSERT INTO outsider_thread_turns (turn_id, thread_id, purpose, started_at) VALUES ('turn-{I}', '{T}', 'pocket_guest', '2026-12-27 10:00:00')",
    "INSERT INTO api_contexts (kwant_id, context_id, profile, team, notes, used_at, summary, summary_through) \
     VALUES ('{K}', '{T}', 'p', 't', 'n', '2026-12-27 10:00:00', 'they asked about {W}', 'm-{I}')",
    "INSERT INTO waiting_on_person (id, kwant_id, thread_id, question, status, created_at) VALUES ('w-{I}', '{K}', '{T}', 'Is {W} fine?', 'closed', '2026-12-27 10:00:00')",
    "INSERT INTO parked_turns (id, kwant_id, thread_id, prompt, retry_at, status, created_at, reason) \
     VALUES ('p-{I}', '{K}', '{T}', 'about {W}', '2026-12-27 10:00:00', 'dropped', '2026-12-27 10:00:00', 'usage_limit')",
    "INSERT INTO questions (id, kwant_id, thread_id, turn_id, question, choices, status, created_at) \
     VALUES ('q-{I}', '{K}', '{T}', 'turn-{I}', 'Which {W}?', '[]', 'answered', '2026-12-27 10:00:00')",
    "INSERT INTO telegram_asks (id, space_id, kind, ref_id, chat_id, text, state, created_at) \
     VALUES ('ta-{I}', 'spc_default', 'question', 'q-{I}', 7, 'Which {W}?', 'closed', '2026-12-27 10:00:00')",
    "INSERT INTO human_steps (id, kwant_id, thread_id, turn_id, kind, reason, source, status, created_at) \
     VALUES ('h-{I}', '{K}', '{T}', 'turn-{I}', 'other', 'Look up {W}', 'bot', 'done', '2026-12-27 10:00:00')",
    "INSERT INTO running_turns (turn_id, kwant_id, kwant_name, thread_id, started_at, prompt) VALUES ('turn-{I}', '{K}', 'Bot', '{T}', '2026-12-27 10:00:00', '{W} please')",
    "INSERT INTO approvals (id, turn_id, kwant_id, tool_name, parameters, status, resume) \
     VALUES ('a-{I}', 'late-{I}', '{K}', 'memory_search', '{\"query\":\"{W}\"}', 'expired', '{\"thread_id\":\"{T}\",\"purpose\":\"pocket_guest\"}')",
    "INSERT INTO attachments (id, sha256, name, mime, size, source, thread_id, created_at) VALUES ('f-{I}', 'x', '{W}.png', 'image/png', 1, 'user', '{T}', '2026-12-27 10:00:00')",
    "INSERT INTO bot_plan_items (id, space_id, kwant_id, scope_kind, scope_id, n, text, status, created_at, updated_at) \
     VALUES ('plan-{I}', 'spc_default', '{K}', 'thread', '{T}', 1, 'Find {W}', 'pending', 'now', 'now')",
    "INSERT INTO watchdog_findings (kwant_id, rule, dedupe_key, at, thread_id, evidence) VALUES ('{K}', 'secret_out', 'wd-{I}', 'now', '{T}', 'near {W}')",
    "INSERT INTO zombie_cases (id, dedupe_key, source, source_id, source_ref, kind, conv_kind, title, link, why, status, first_seen, last_seen, last_activity_at, status_changed_at) \
     VALUES ('z-{I}', 'z-{I}', 'kwant', 'kwant', 'thread', 'unanswered', 'kwant_thread', 'About {W}', 'kwant://thread/{T}', 'no reply', 'open', \
             '2026-12-27 10:00:00', '2026-12-27 10:00:00', '2026-12-27 10:00:00', '2026-12-27 10:00:00')",
    "INSERT INTO bot_actions (id, space_id, kwant_id, turn_id, thread_id, action, target_kind, summary, status, created_at) \
     VALUES ('ba-{I}', 'spc_default', '{K}', 'turn-{I}', '{T}', 'routine_create', 'routine', 'Made {W}', 'applied', '2026-12-27 10:00:00')",
    "INSERT INTO bot_plans (id, space_id, kwant_id, thread_id, summary, status, created_at) VALUES ('bp-{I}', 'spc_default', '{K}', '{T}', 'Plan {W}', 'declined', '2026-12-27 10:00:00')",
    "INSERT INTO hire_proposals (id, space_id, kwant_id, thread_id, name, role, role_key, instructions, model, tools, reason, evidence, status, created_at) \
     VALUES ('hp-{I}', 'spc_default', '{K}', '{T}', 'Bo', 'r', 'r', 'i', 'm', '[]', 'for {W}', 'e', 'denied', '2026-12-27 10:00:00')",
    "INSERT INTO mcp_suggestions (id, space_id, kwant_id, thread_id, registry_name, registry_version, title, description, reason, plan, status, created_at) \
     VALUES ('ms-{I}', 'spc_default', '{K}', '{T}', 'r-{I}', '1', 't', 'd', 'for {W}', '{}', 'dismissed', '2026-12-27 10:00:00')",
    // A counter: no words, and it stays
    "INSERT INTO model_usage (kwant_id, context_id, purpose, model, created_at) VALUES ('{K}', '{T}', 'reply', 'm', '2026-12-27 10:00:00')",
];

/// The messages of the chat, and what is found by them or by their turn.
const SAID: [&str; 7] = [
    "INSERT INTO messages (id, thread_id, sender_role, sender_id, text) VALUES ('m-{I}', '{T}', 'user', 'pocket-guest', 'I like {W}')",
    "INSERT INTO message_results (message_id, version, payload) VALUES ('m-{I}', 1, '{\"t\":\"{W}\"}')",
    "INSERT INTO message_reactions (message_id, reaction) VALUES ('m-{I}', 'up')",
    "INSERT INTO decision_notes (id, space_id, kwant_id, message_id, question, options, picked, source, created_at) \
     VALUES ('dn-{I}', 'spc_default', '{K}', 'm-{I}', 'Which {W}?', '[]', 'yes', 'answered', '2026-12-27 10:00:00')",
    "INSERT INTO delivery_notes (id, space_id, kwant_id, message_id, kind, outcome, shown, person_text, created_at) \
     VALUES ('de-{I}', 'spc_default', '{K}', 'm-{I}', 'explain', 'miss', '[]', 'show {W}', '2026-12-27 10:00:00')",
    "INSERT INTO delegations (id, thread_id, lead_kwant_id, specialist_kwant_id, task, title, status, created_at) \
     VALUES ('d-{I}', '{T}', '{K}', '{K}', 'Find {W}', 't', 'completed', '2026-12-27 10:00:00')",
    "INSERT INTO approvals (id, turn_id, kwant_id, tool_name, parameters, status) VALUES ('a2-{I}', 'turn-{I}', '{K}', 'memory_search', '{\"query\":\"{W}\"}', 'denied')",
];

async fn open(dir: &Path) -> SqlitePool {
    SqlitePool::connect(&format!("sqlite://{}", dir.join("kwnt.db").display())).await.unwrap()
}

async fn exec(pool: &SqlitePool, sql: &str) {
    sqlx::query(sql).execute(pool).await.unwrap_or_else(|e| panic!("{e}: {sql}"));
}

async fn fill(pool: &SqlitePool, rows: &[&str], bot: &str, thread: &str, i: &str, word: &str) {
    for sql in rows {
        exec(pool, &sql.replace("{T}", thread).replace("{K}", bot).replace("{I}", i).replace("{W}", word)).await;
    }
}

/// A chat with `bot` that has a row in every table that can hold its words; its thread's id.
async fn chat(db: &Database, pool: &SqlitePool, bot: &str, by: &str, i: &str, word: &str) -> String {
    let thread = db.create_thread(bot, word, "chat", None, by).await.unwrap().id;
    fill(pool, &SAID, bot, &thread, i, word).await;
    fill(pool, &KEPT, bot, &thread, i, word).await;
    thread
}

/// Every row that holds `word` anywhere, as text.
async fn rows_with(pool: &SqlitePool, word: &str) -> BTreeSet<String> {
    everything(pool).await.into_iter().filter(|row| row.contains(word)).collect()
}

/// Every row of every table but the settings, as text.
async fn everything(pool: &SqlitePool) -> BTreeSet<String> {
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name NOT LIKE '%\\_fts%' ESCAPE '\\' AND name <> 'settings'",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    let mut out = BTreeSet::new();
    for table in tables {
        let columns: Vec<String> = sqlx::query_scalar("SELECT name FROM pragma_table_info(?)").bind(&table).fetch_all(pool).await.unwrap();
        let all = columns.iter().map(|c| format!("quote(\"{c}\")")).collect::<Vec<_>>().join(" || '|' || ");
        let rows: Vec<String> = sqlx::query_scalar(&format!("SELECT '{table}: ' || {all} FROM \"{table}\"")).fetch_all(pool).await.unwrap();
        out.extend(rows);
    }
    out
}

async fn two_bots(db: &Database) -> (String, String) {
    let bots = db.list_kwants(&SpaceId::default_space()).await.unwrap();
    (bots[0].id.clone(), bots[1].id.clone())
}

/// What a turn saves at its end, in the chat it ran in.
async fn turn_ends(db: &Database, bot: &str, channel: Option<&str>, direct: Option<&str>, thread: Option<&str>, turn: &str, word: &str) {
    let context = thread.or(channel).or(direct).unwrap();
    let (channel_id, direct_kwant_id, thread_id) = (channel.map(str::to_string), direct.map(str::to_string), thread.map(str::to_string));
    let held = |reason: &'static str| NewParkedTurn {
        kwant_id: bot.into(),
        channel_id: channel_id.clone(),
        direct_kwant_id: direct_kwant_id.clone(),
        thread_id: thread_id.clone(),
        delegation_id: None,
        depth: 0,
        prompt: format!("about {word}"),
        retry_at: Utc::now() + Duration::hours(1),
        reason,
    };
    let _ = db.save_api_summary(bot, context, &ApiSummary { summary: format!("they like {word}"), through_id: "m-late".into() }).await;
    let prefix = ApiContextRow {
        kwant_id: bot.into(),
        context_id: context.into(),
        profile: "p".into(),
        team: "t".into(),
        notes: format!("{word} notes"),
        used_at: Utc::now(),
    };
    let _ = db.save_api_context(&prefix).await;
    let ask = NewWaitingItem {
        kwant_id: bot.into(),
        channel_id: channel_id.clone(),
        direct_kwant_id: direct_kwant_id.clone(),
        thread_id: thread_id.clone(),
        question_id: None,
        message_id: None,
        question: format!("Is {word} fine?"),
        due_at: None,
    };
    let _ = db.add_ask(&ask).await;
    let _ = db.park_turn(&held("usage_limit")).await;
    let _ = db.keep_message(&held("signed_out")).await;
    let place = QuestionPlace {
        kwant_id: bot.into(),
        channel_id: channel_id.clone(),
        direct_kwant_id: direct_kwant_id.clone(),
        thread_id: thread_id.clone(),
        turn_id: Some(turn.into()),
    };
    let _ = db.create_question(&place, &format!("Which {word}?"), &[]).await;
    let call = NewApproval { turn_id: turn.into(), kwant_id: bot.into(), tool_name: "memory_search".into(), parameters: serde_json::json!({ "query": word }) };
    let _ = db.save_approval(&call).await;
    let reply = NewMessage {
        channel_id,
        direct_kwant_id,
        sender_role: "kwant".into(),
        sender_id: "Bot".into(),
        text: format!("Here is {word}"),
        reasoning_content: None,
        tool_calls: None,
        tokens_used: 0,
    };
    let _ = db.insert_message_with(&reply, &MessageExtra { thread_id, meta: None }).await;
}

/// The tables [`turn_ends`] writes its word into.
const AT_THE_END: [&str; 6] = ["api_contexts", "approvals", "messages", "parked_turns", "questions", "waiting_on_person"];

fn tables_of(rows: &BTreeSet<String>) -> Vec<&str> {
    let mut tables: Vec<&str> = rows.iter().filter_map(|r| r.split(':').next()).collect();
    tables.dedup();
    tables
}

#[tokio::test]
async fn a_deleted_guest_chat_leaves_no_word_behind() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    let pool = open(tmp.path()).await;
    let (bot, _) = two_bots(&db).await;
    let thread = chat(&db, &pool, &bot, GUEST, "1", "apricot").await;
    let before = words_left(tmp.path(), "apricot").await;
    assert!(before.len() >= 23, "every table has a row of the chat: {before:?}");

    assert!(db.delete_thread_with_messages(&thread).await.unwrap());
    assert_eq!(words_left(tmp.path(), "apricot").await, Vec::<String>::new());
    let counted: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM model_usage WHERE context_id = ?").bind(&thread).fetch_one(&pool).await.unwrap();
    assert_eq!(counted, 1, "what the chat cost still counts");
    assert!(!db.delete_thread_with_messages(&thread).await.unwrap(), "a second time finds nothing");
}

/// The worst that could go wrong: a row of a chat that still exists.
#[tokio::test]
async fn every_other_chat_keeps_every_row() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    let pool = open(tmp.path()).await;
    let (bot, other) = two_bots(&db).await;
    let gone = chat(&db, &pool, &bot, GUEST, "1", "apricot").await;
    chat(&db, &pool, &bot, GUEST, "2", "walnut").await;
    chat(&db, &pool, &bot, "user", "3", "walnut").await;
    chat(&db, &pool, &other, GUEST, "4", "walnut").await;
    let channel = db.list_channels(&SpaceId::default_space()).await.unwrap()[0].id.clone();
    turn_ends(&db, &bot, Some(&channel), None, None, "t5", "walnut").await;
    turn_ends(&db, &bot, None, Some(&bot), None, "t6", "walnut").await;
    let before: BTreeSet<String> = everything(&pool).await.into_iter().filter(|r| !r.contains("apricot") && !r.contains(&gone)).collect();
    assert!(rows_with(&pool, "walnut").await.len() >= 3 * 23 + 2 * 7);

    assert!(db.delete_thread_with_messages(&gone).await.unwrap());
    let after = everything(&pool).await;
    let lost: Vec<&String> = before.iter().filter(|r| !after.contains(*r) && !r.contains("-1'")).collect();
    assert!(lost.is_empty(), "{lost:?}");
}

/// A reply that still runs when its chat goes saves its summary, its question, a prompt to run
/// again and its text afterwards.
#[tokio::test]
async fn a_turn_that_ends_after_its_chat_was_deleted_leaves_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    let pool = open(tmp.path()).await;
    let (bot, _) = two_bots(&db).await;
    let thread = chat(&db, &pool, &bot, GUEST, "1", "apricot").await;
    db.delete_thread_with_messages(&thread).await.unwrap();

    turn_ends(&db, &bot, None, None, Some(&thread), "turn-1", "apricot").await;
    fill(&pool, &KEPT, &bot, &thread, "1", "apricot").await;
    assert_eq!(words_left(tmp.path(), "apricot").await, Vec::<String>::new());

    // Nor after a restart
    let db = Database::init(tmp.path()).await.unwrap();
    turn_ends(&db, &bot, None, None, Some(&thread), "turn-1", "apricot").await;
    assert_eq!(words_left(tmp.path(), "apricot").await, Vec::<String>::new());
}

/// Only a chat kwant knows it deleted is refused: a living one, a channel, a direct chat, one it
/// can't place and one that came back are written to as ever.
#[tokio::test]
async fn a_turn_in_any_other_chat_saves_everything() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    let pool = open(tmp.path()).await;
    let (bot, _) = two_bots(&db).await;
    let gone = chat(&db, &pool, &bot, GUEST, "1", "apricot").await;
    let living = db.create_thread(&bot, "Living", "chat", None, GUEST).await.unwrap().id;
    let channel = db.list_channels(&SpaceId::default_space()).await.unwrap()[0].id.clone();
    db.delete_thread_with_messages(&gone).await.unwrap();

    turn_ends(&db, &bot, None, None, Some(&living), "t-living", "walnut").await;
    turn_ends(&db, &bot, Some(&channel), None, None, "t-channel", "hazel").await;
    turn_ends(&db, &bot, None, Some(&bot), None, "t-direct", "pecan").await;
    turn_ends(&db, &bot, None, None, Some("a-chat-kwant-never-had"), "t-unknown", "almond").await;
    exec(&pool, &format!("INSERT INTO threads (id, kwant_id, title, kind, created_by, created_at, updated_at) VALUES ('{gone}', '{bot}', 'Back', 'chat', 'user', '2026-12-28 10:00:00', '2026-12-28 10:00:00')")).await;
    turn_ends(&db, &bot, None, None, Some(&gone), "t-back", "cashew").await;
    for word in ["walnut", "hazel", "pecan", "almond", "cashew"] {
        assert_eq!(tables_of(&rows_with(&pool, word).await), AT_THE_END, "{word}");
    }
}

/// Deleting a bot: its guests' chats leave nothing, and in the person's own chats with it no
/// question, held message or summary stays. Another bot's rows do, and so does the space's log.
#[tokio::test]
async fn a_deleted_bot_takes_what_waited_in_its_chats_along() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    let pool = open(tmp.path()).await;
    let (bot, other) = two_bots(&db).await;
    let guests = chat(&db, &pool, &bot, GUEST, "1", "apricot").await;
    chat(&db, &pool, &bot, "user", "2", "hazel").await;
    turn_ends(&db, &bot, None, Some(&bot), None, "t3", "pecan").await;
    let kept = chat(&db, &pool, &other, GUEST, "4", "walnut").await;
    let before = rows_with(&pool, "walnut").await;

    assert!(db.delete_kwant_and_history(&bot, &other).await.unwrap());
    assert_eq!(words_left(tmp.path(), "apricot").await, Vec::<String>::new(), "its guest's chat");
    assert_eq!(words_left(tmp.path(), "pecan").await, Vec::<String>::new(), "its direct chat");
    let own = rows_with(&pool, "hazel").await;
    for table in ["api_contexts", "messages", "parked_turns", "waiting_on_person"] {
        assert!(!tables_of(&own).contains(&table), "{table}: {own:?}");
    }
    assert!(tables_of(&own).contains(&"bot_actions"), "the space's log stays: {own:?}");
    assert_eq!(rows_with(&pool, "walnut").await, before);
    assert!(db.get_thread(&kept).await.unwrap().is_some());
    // The desk goes on with another bot, under the same chat
    turn_ends(&db, &other, None, None, Some(&guests), "t5", "almond").await;
    assert_eq!(tables_of(&rows_with(&pool, "almond").await), AT_THE_END);
}

/// The next start of kwant as the first one that knows about leftovers.
async fn first_start(pool: &SqlitePool, dir: &Path) -> Database {
    exec(pool, "DELETE FROM settings WHERE key = 'deleted_chats_cleanup_v1'").await;
    Database::init(dir).await.unwrap()
}

#[tokio::test]
async fn a_start_removes_what_older_deletions_left_and_nothing_else() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    let pool = open(tmp.path()).await;
    let (bot, _) = two_bots(&db).await;
    let channel = db.list_channels(&SpaceId::default_space()).await.unwrap()[0].id.clone();
    // Deleted by an older kwant: a chat that left everything, and one that left only its summary
    fill(&pool, &KEPT, &bot, "11111111-gone", "1", "apricot").await;
    exec(&pool, "DELETE FROM outsider_thread_turns").await;
    let summary = |context: &str, by: &str, word: &str, through: &str| {
        format!(
            "INSERT INTO api_contexts (kwant_id, context_id, profile, team, notes, used_at, summary, summary_through) \
             VALUES ('{by}', '{context}', 'p', 't', 'n', '2026-12-27 10:00:00', '{word}', {through})"
        )
    };
    exec(&pool, &summary("22222222-gone", &bot, "apricot too", "'m-gone'")).await;
    // Everything that must stay: a guest's and the person's own chat, a channel, the direct chat...
    chat(&db, &pool, &bot, GUEST, "2", "walnut").await;
    let own = chat(&db, &pool, &bot, "user", "3", "walnut").await;
    turn_ends(&db, &bot, Some(&channel), None, None, "t4", "walnut").await;
    turn_ends(&db, &bot, None, Some(&bot), None, "t5", "walnut").await;
    // ...also when the message their summary ends at is gone...
    exec(&pool, &format!("UPDATE api_contexts SET summary_through = 'm-gone' WHERE context_id IN ('{own}', '{channel}', '{bot}')")).await;
    // ...and what nothing says enough about: no summary, a message that is still there, a bot that isn't
    exec(&pool, &summary("33333333-unknown", &bot, "walnut", "NULL")).await;
    exec(&pool, &summary("44444444-unknown", &bot, "walnut", "'m-2'")).await;
    exec(&pool, &summary("55555555-unknown", "no-such-bot", "walnut", "'m-gone'")).await;
    // ...nor a chat whose thread is gone while its messages are still there
    fill(&pool, &SAID, &bot, "66666666-goes-on", "6", "walnut").await;
    fill(&pool, &KEPT, &bot, "66666666-goes-on", "6", "walnut").await;
    let before = rows_with(&pool, "walnut").await;
    drop(db);

    let db = first_start(&pool, tmp.path()).await;
    assert_eq!(words_left(tmp.path(), "apricot").await, Vec::<String>::new());
    assert_eq!(rows_with(&pool, "walnut").await, before);
    let rows = everything(&pool).await;
    drop(db);
    let _db = first_start(&pool, tmp.path()).await;
    assert_eq!(everything(&pool).await, rows, "a second time changes nothing");
}

/// Telegram copies of a card and of a browser step ([`KEPT`] has a question's).
const COPIES: [&str; 2] = [
    "INSERT INTO telegram_asks (id, space_id, kind, ref_id, chat_id, text, state, created_at) \
     VALUES ('tc-{I}', 'spc_default', 'approval', 'a-{I}', 7, 'Search for {W}?', 'closed', '2026-12-27 10:00:00')",
    "INSERT INTO telegram_asks (id, space_id, kind, ref_id, chat_id, text, state, created_at) \
     VALUES ('ts-{I}', 'spc_default', 'alert', 'h-{I}', 7, 'Look up {W}', 'closed', '2026-12-27 10:00:00')",
];

/// The rows of [`SAID`], [`KEPT`] and [`COPIES`] in a place that isn't a thread: a direct chat
/// (`column` is `direct_kwant_id`) or a channel (`channel_id`).
async fn fill_place(pool: &SqlitePool, column: &str, place: &str, bot: &str, i: &str, word: &str) {
    for sql in SAID.iter().chain(&KEPT).chain(&COPIES) {
        if sql.contains("INTO delegations") || sql.contains("INTO outsider_thread_turns") {
            continue; // only ever about a thread
        }
        // A case about a question there has no link, only the question's id
        let sql = sql
            .replace("'kwant://thread/{T}'", "NULL")
            .replace("'z-{I}', 'z-{I}'", "'z-{I}', 'kwant:kwant:question:q-{I}'")
            .replace("'thread', '{T}'", "'chat', '{T}'")
            .replace("thread_id", column);
        fill(pool, &[sql.as_str()], bot, place, i, word).await;
    }
}

/// What a bot's delete takes everywhere, also in a channel or another bot's chat, as it did before.
const ITS_OWN_ANYWHERE: [&str; 7] =
    ["api_contexts", "approvals", "hire_proposals", "mcp_suggestions", "parked_turns", "questions", "waiting_on_person"];

/// Deleting a bot takes along every row about its direct chat and its threads, a Telegram customer's
/// too, but the space's log. No other chat loses a row about itself, and a second delete changes
/// nothing.
#[tokio::test]
async fn a_deleted_bot_leaves_nothing_in_any_of_its_chats() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    let pool = open(tmp.path()).await;
    let (bot, other) = two_bots(&db).await;
    let channel = db.list_channels(&SpaceId::default_space()).await.unwrap()[0].id.clone();
    // Its chats: direct, a thread, a Telegram customer's
    fill_place(&pool, "direct_kwant_id", &bot, &bot, "1", "apricot").await;
    let own = chat(&db, &pool, &bot, "user", "3", "hazel").await;
    fill(&pool, &COPIES, &bot, &own, "3", "hazel").await;
    let customer = chat(&db, &pool, &bot, "telegram-customer", "4", "hazel").await;
    exec(&pool, &format!("INSERT INTO telegram_customer_chats (space_id, chat_id, thread_id, kwant_id, first_name, created_at) VALUES ('spc_default', 9, '{customer}', '{bot}', 'Ann', '2026-12-27 10:00:00')")).await;
    // Chats that stay: with rows of the deleted bot...
    fill_place(&pool, "channel_id", &channel, &bot, "5", "pecan").await;
    let teammates = chat(&db, &pool, &other, "user", "6", "walnut").await;
    fill(&pool, &KEPT[1..], &bot, &teammates, "7", "pecan").await;
    // ...and of another one
    fill_place(&pool, "channel_id", &channel, &other, "8", "walnut").await;
    fill_place(&pool, "direct_kwant_id", &other, &other, "9", "walnut").await;
    chat(&db, &pool, &other, GUEST, "10", "walnut").await;
    chat(&db, &pool, &other, "telegram-customer", "11", "walnut").await;
    let walnut = rows_with(&pool, "walnut").await;
    let pecan = rows_with(&pool, "pecan").await;
    assert!(words_left(tmp.path(), "apricot").await.len() >= 20, "every table has a row of the direct chat");

    assert!(db.delete_kwant_and_history(&bot, &other).await.unwrap());
    assert_eq!(words_left(tmp.path(), "apricot").await, Vec::<String>::new(), "its direct chat");
    let left = rows_with(&pool, "hazel").await;
    assert_eq!(tables_of(&left), ["bot_actions", "bot_plans"], "its threads leave only the space's log: {left:?}");
    assert_eq!(rows_with(&pool, "walnut").await, walnut, "no other bot's chat, nor the channel, loses a row");
    let kept = rows_with(&pool, "pecan").await;
    let lost: BTreeSet<String> = pecan.difference(&kept).cloned().collect();
    assert_eq!(tables_of(&lost), ITS_OWN_ANYWHERE, "what is about it in chats that stay: {lost:?}");
    assert!(kept.is_subset(&pecan));
    let (chats,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM telegram_customer_chats").fetch_one(&pool).await.unwrap();
    assert_eq!(chats, 1, "the next bot goes on with the customer");

    let rows = everything(&pool).await;
    assert!(!db.delete_kwant_and_history(&bot, &other).await.unwrap(), "a second time finds nothing");
    assert_eq!(everything(&pool).await, rows, "and changes nothing");
}

/// The half copy a move left: the hunt for loose ends may have quoted its unanswered chat, which
/// doesn't count as using it.
#[tokio::test]
async fn a_deleted_half_copy_takes_the_cases_about_its_chats_along() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    let pool = open(tmp.path()).await;
    let new = kwnt::db::spaces::NewSpace { name: "Copy".into(), icon: "box".into(), color: None, this_machine_enabled: false };
    let space = SpaceId::new(db.create_space(&new).await.unwrap().id.to_string());
    let bot = kwnt::db::models::NewKwant {
        name: "Copied".into(),
        title: "Helper".into(),
        persona_prompt: "p".into(),
        soul: String::new(),
        avatar_sprite: "a".into(),
        driver_type: "api".into(),
        preferred_model: "auto".into(),
    };
    let bot = db.create_kwant(&space, &bot).await.unwrap().id;
    let thread = db.create_thread(&bot, "apricot", "chat", None, "user").await.unwrap().id;
    fill(&pool, &SAID[..1], &bot, &thread, "1", "apricot").await;
    db.record_move_out(&space, &db.move_counts(&space).await.unwrap(), "2026-12-27T10:00:00Z").await.unwrap();
    exec(&pool, "UPDATE space_moves SET direction = 'in'").await;
    let case = KEPT.iter().find(|sql| sql.contains("INTO zombie_cases")).unwrap();
    fill(&pool, &[case], &bot, &thread, "1", "apricot").await;
    let (first, _) = two_bots(&db).await;
    chat(&db, &pool, &first, "user", "2", "walnut").await;
    let before = rows_with(&pool, "walnut").await;

    assert!(db.delete_moved_in_space(&space).await.unwrap());
    assert_eq!(words_left(tmp.path(), "apricot").await, Vec::<String>::new());
    assert_eq!(rows_with(&pool, "walnut").await, before);
}

/// A browser step still open in a deleted bot's chat held the browser its team shares, and with
/// the step gone nobody could hand it back. One in a channel goes on holding its page.
#[tokio::test]
async fn a_deleted_bot_hands_back_the_browser_it_asked_the_person_to_use() {
    let env = crate::common::setup().await;
    let mut pages = Vec::new();
    let channel = env.state.db.list_channels(&SpaceId::default_space()).await.unwrap()[0].id.clone();
    let thread = env.state.db.create_thread(&env.a, "x", "chat", None, "user").await.unwrap().id;
    for (page, channel_id, direct, thread_id) in [
        ("team-direct", None, Some(env.a.clone()), None),
        ("team-thread", None, None, Some(thread)),
        ("team-channel", Some(channel), None, None),
    ] {
        let place = kwnt::db::human_steps::HumanStepPlace {
            kwant_id: env.a.clone(),
            channel_id,
            direct_kwant_id: direct,
            thread_id,
            turn_id: None,
            sandbox_target: Some(page.into()),
            page_key: None,
            tools: None,
        };
        env.state.db.create_human_step_with_card(&place, "other", "Look at it", None, None, "bot", |_| None).await.unwrap();
        let ctrl = kwnt::sandbox::browser::BrowserController::new(9);
        assert!(ctrl.hold_for_person().await);
        env.state.browser_controllers.lock().await.insert(page.into(), ctrl.clone());
        pages.push(ctrl);
    }

    let (s, v) = crate::common::call(&env.app, "DELETE", &format!("/api/kwants/{}", env.a), None).await;
    assert!(s.is_success(), "{s} {v}");
    let held: Vec<bool> = pages.iter().map(|c| c.is_held_for_person()).collect();
    assert_eq!(held, [false, false, true]);
}
