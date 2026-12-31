//! a-message-sent-again-arrives-once: the id a client gave a message is saved in the message's meta,
//! so the same send is recognised after a restart too, not only while it is in memory
//! (`server::routes::send_chat_inner`).

use super::models::Message;
use super::{Database, DbError};
use chrono::{DateTime, Utc};

/// The meta key of the client's own id for a person's message (`client_message_id` of the send).
pub const CLIENT_MESSAGE_ID: &str = "client_message_id";

/// The chat a send goes to, as its message is saved: a thread, else a channel, else a bot's direct chat.
fn chat<'a>(thread: Option<&'a str>, channel: Option<&'a str>, direct: Option<&'a str>) -> Option<(&'static str, &'a str)> {
    match (thread, channel, direct) {
        (Some(t), _, _) => Some(("thread_id = ?1", t)),
        (None, Some(c), _) => Some(("channel_id = ?1 AND thread_id IS NULL", c)),
        (None, None, Some(k)) => Some(("direct_kwant_id = ?1 AND channel_id IS NULL AND thread_id IS NULL", k)),
        (None, None, None) => None,
    }
}

impl Database {
    /// The message sent into this chat since `since` with the client's id `client_id`. Reads only that
    /// chat's messages from then on, through the `(chat, created_at)` indexes.
    pub async fn message_sent_as(
        &self,
        thread: Option<&str>,
        channel: Option<&str>,
        direct: Option<&str>,
        client_id: &str,
        since: DateTime<Utc>,
    ) -> Result<Option<Message>, DbError> {
        let Some((in_chat, id)) = chat(thread, channel, direct) else { return Ok(None) };
        let sql = format!(
            "SELECT * FROM messages WHERE {in_chat} AND created_at >= ?2 AND sender_role = 'user' \
             AND CASE WHEN json_valid(meta) THEN json_extract(meta, '$.{CLIENT_MESSAGE_ID}') END = ?3 \
             ORDER BY created_at, rowid LIMIT 1"
        );
        // `created_at` is SQLite's own text, so the bound time is written the same way
        let since = since.format("%Y-%m-%d %H:%M:%S").to_string();
        Ok(sqlx::query_as::<_, Message>(&sql).bind(id).bind(since).bind(client_id).fetch_optional(&self.pool).await?)
    }

    /// Whether a bot or kwant wrote anything in the chat of `m` after it.
    pub async fn answered_since(&self, m: &Message) -> Result<bool, DbError> {
        let Some((in_chat, id)) = chat(m.thread_id.as_deref(), m.channel_id.as_deref(), m.direct_kwant_id.as_deref()) else {
            return Ok(false);
        };
        let sql = format!(
            "SELECT EXISTS (SELECT 1 FROM messages WHERE {in_chat} AND sender_role != 'user' \
             AND (created_at, rowid) > (SELECT created_at, rowid FROM messages WHERE id = ?2))"
        );
        Ok(sqlx::query_scalar(&sql).bind(id).bind(&m.id).fetch_one(&self.pool).await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::models::{MessageExtra, NewMessage};
    use chrono::Duration;
    use serde_json::json;

    async fn say(db: &Database, role: &str, thread: Option<&str>, direct: Option<&str>, client_id: Option<&str>) -> Message {
        let msg = NewMessage {
            channel_id: None,
            direct_kwant_id: direct.map(str::to_string),
            sender_role: role.into(),
            sender_id: "user".into(),
            text: "Water the plants".into(),
            reasoning_content: None,
            tool_calls: None,
            tokens_used: 0,
        };
        let meta = client_id.map(|c| json!({ CLIENT_MESSAGE_ID: c }));
        db.insert_message_with(&msg, &MessageExtra { thread_id: thread.map(str::to_string), meta }).await.unwrap()
    }

    #[tokio::test]
    async fn a_message_is_found_by_its_clients_id_in_its_own_chat_and_window() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let day_ago = Utc::now() - Duration::hours(24);
        say(&db, "user", None, Some("k1"), None).await;
        let first = say(&db, "user", None, Some("k1"), Some("cm-1")).await;
        // A bot's reply that carries the same key is no send
        say(&db, "kwant", None, Some("k2"), Some("cm-1")).await;

        let found = |direct: &'static str, id: &'static str, since| {
            let db = &db;
            async move { db.message_sent_as(None, None, Some(direct), id, since).await.unwrap().map(|m| m.id) }
        };
        assert_eq!(found("k1", "cm-1", day_ago).await, Some(first.id.clone()));
        assert_eq!(found("k1", "cm-2", day_ago).await, None, "another id");
        assert_eq!(found("k2", "cm-1", day_ago).await, None, "another chat");
        assert_eq!(db.message_sent_as(Some("k1"), None, None, "cm-1", day_ago).await.unwrap().map(|m| m.id), None, "a thread is a chat of its own");
        assert_eq!(db.message_sent_as(None, None, None, "cm-1", day_ago).await.unwrap().map(|m| m.id), None, "no chat");
        assert_eq!(found("k1", "cm-1", Utc::now() + Duration::seconds(5)).await, None, "older than the window");

        // 23 hours later it still counts, after 25 it doesn't
        for (hours, still) in [(23, true), (25, false)] {
            sqlx::query("UPDATE messages SET created_at = datetime('now', ?1) WHERE id = ?2").bind(format!("-{hours} hours")).bind(&first.id).execute(&db.pool).await.unwrap();
            assert_eq!(found("k1", "cm-1", day_ago).await.is_some(), still, "after {hours} h");
        }
    }

    #[tokio::test]
    async fn only_a_bots_or_kwants_later_message_in_that_chat_answers_one() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        say(&db, "kwant", None, Some("k1"), None).await;
        let m = say(&db, "user", None, Some("k1"), Some("cm-1")).await;
        say(&db, "user", None, Some("k1"), None).await;
        say(&db, "kwant", None, Some("k2"), None).await;
        assert!(!db.answered_since(&m).await.unwrap(), "an earlier reply, their own next message and another chat don't count");
        say(&db, "system", None, Some("k1"), None).await;
        assert!(db.answered_since(&m).await.unwrap());
    }
}
