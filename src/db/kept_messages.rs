//! message-answered-after-sign-in: the turns of the person's messages that met a signed-out account
//! (see `crate::server::kept_messages`). They are rows of `parked_turns` with a status of their own,
//! `signed_out`, so everything that waits for a usage limit or a budget (`pending`) never sees them,
//! and neither does an older kwant. For these rows `retry_at` is the time after which it is too late.

use super::models::Message;
use super::parked::{joined, NewParkedTurn, ParkedTurn, SAME_CHAT};
use super::{Database, DbError};
use uuid::Uuid;

/// The reason of a turn that waits for a sign-in, and its status while it waits.
pub const SIGNED_OUT: &str = "signed_out";

/// Between two messages of one chat that one turn answers.
const ANOTHER: &str = "[the person's next message, sent while still signed out]";

/// The meta keys of a sign-in card: the row its message waits in, and what became of it.
pub const CARD_ROW: &str = "parked_id";
pub const CARD_STATE: &str = "parked";
/// The card's message waits: the bot answers it once an account works.
pub const WAITING: &str = "waiting";
/// The turn that answers the card's message has started.
pub const RAN: &str = "ran";
/// The meta key that says what else a waiting message waits for, besides an account that works: one
/// of the four below. No key: nothing else.
pub const CARD_HOLD: &str = "parked_for";
/// A move job holds the space.
pub const HOLD_MOVING: &str = "space_moving";
/// The space runs on another kwant now.
pub const HOLD_MOVED: &str = "space_moved";
/// The space reached its daily spending stop.
pub const HOLD_SPENDING: &str = "spend_stopped";
/// The bot reached its monthly budget.
pub const HOLD_BUDGET: &str = "bot_budget";

impl Database {
    /// Keeps a turn until an account works again. A message already kept for that bot in that chat
    /// gets this one after it, so one turn answers both, and the time starts again.
    pub async fn keep_message(&self, t: &NewParkedTurn) -> Result<ParkedTurn, DbError> {
        let mut tx = self.begin_write().await?;
        let kept: Option<(String, String)> =
            sqlx::query_as(&format!("SELECT id, prompt FROM parked_turns WHERE status = '{SIGNED_OUT}' AND {SAME_CHAT}"))
                .bind(&t.kwant_id)
                .bind(t.channel_id.as_deref().unwrap_or(""))
                .bind(t.direct_kwant_id.as_deref().unwrap_or(""))
                .bind(t.thread_id.as_deref().unwrap_or(""))
                .fetch_optional(&mut *tx)
                .await?;
        let row = match kept {
            Some((id, prompt)) => {
                sqlx::query_as::<_, ParkedTurn>("UPDATE parked_turns SET prompt = ?, retry_at = ? WHERE id = ? RETURNING *")
                    .bind(joined(&prompt, ANOTHER, &t.prompt))
                    .bind(t.retry_at)
                    .bind(id)
                    .fetch_one(&mut *tx)
                    .await?
            }
            None => {
                sqlx::query_as::<_, ParkedTurn>(&format!(
                    "INSERT INTO parked_turns (id, kwant_id, channel_id, direct_kwant_id, thread_id, depth, prompt, retry_at, status, created_at, reason) \
                     VALUES (?, ?, ?, ?, ?, ?, ?, ?, '{SIGNED_OUT}', ?, '{SIGNED_OUT}') RETURNING *"
                ))
                .bind(Uuid::new_v4().to_string())
                .bind(&t.kwant_id)
                .bind(&t.channel_id)
                .bind(&t.direct_kwant_id)
                .bind(&t.thread_id)
                .bind(t.depth)
                .bind(&t.prompt)
                .bind(t.retry_at)
                .bind(chrono::Utc::now())
                .fetch_one(&mut *tx)
                .await?
            }
        };
        tx.commit().await?;
        Ok(row)
    }

    /// The turns that wait for a sign-in, oldest first.
    pub async fn kept_messages(&self) -> Result<Vec<ParkedTurn>, DbError> {
        Ok(sqlx::query_as::<_, ParkedTurn>(&format!("SELECT * FROM parked_turns WHERE status = '{SIGNED_OUT}' ORDER BY created_at, rowid"))
            .fetch_all(&self.pool)
            .await?)
    }

    /// Takes a waiting turn to start it, as it is now: a message may have joined it since it was
    /// listed. `None` when it no longer waits, so only one taker ever gets it.
    pub async fn claim_kept_message(&self, id: &str) -> Result<Option<ParkedTurn>, DbError> {
        Ok(sqlx::query_as::<_, ParkedTurn>(&format!("UPDATE parked_turns SET status = 'running' WHERE id = ? AND status = '{SIGNED_OUT}' RETURNING *"))
            .bind(id)
            .fetch_optional(&self.pool)
            .await?)
    }

    /// Moves a kept turn from status `from` to `to`; `false` when it was no longer in `from`.
    pub async fn move_kept_message(&self, id: &str, from: &str, to: &str) -> Result<bool, DbError> {
        let res = sqlx::query("UPDATE parked_turns SET status = ? WHERE id = ? AND status = ?")
            .bind(to)
            .bind(id)
            .bind(from)
            .execute(&self.pool)
            .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Gives up a kept turn that waited too long, as it was listed; `false` when it no longer waits, or
    /// when a message joined it since: then its time started again.
    pub async fn drop_late_message(&self, p: &ParkedTurn) -> Result<bool, DbError> {
        let res = sqlx::query(&format!("UPDATE parked_turns SET status = 'dropped' WHERE id = ? AND status = '{SIGNED_OUT}' AND retry_at <= ?"))
            .bind(&p.id)
            .bind(p.retry_at)
            .execute(&self.pool)
            .await?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn kept_message_status(&self, id: &str) -> Result<Option<String>, DbError> {
        Ok(sqlx::query_scalar("SELECT status FROM parked_turns WHERE id = ?").bind(id).fetch_optional(&self.pool).await?)
    }

    /// For the start of kwant: a turn that was taken and hadn't started when kwant stopped waits
    /// again. One that had started is `done`.
    pub async fn keep_unstarted_messages(&self) -> Result<u64, DbError> {
        let res = sqlx::query(&format!("UPDATE parked_turns SET status = '{SIGNED_OUT}' WHERE status = 'running' AND reason = '{SIGNED_OUT}'"))
            .execute(&self.pool)
            .await?;
        Ok(res.rows_affected())
    }

    /// Writes on the cards of kept turn `id` what became of it (`None`: nothing answers it by
    /// itself), and returns the cards that changed. What the message waited for goes with it.
    pub async fn mark_kept_cards(&self, id: &str, state: Option<&str>) -> Result<Vec<Message>, DbError> {
        // The partial index `messages_by_meta_kind` finds them without reading every message
        Ok(sqlx::query_as::<_, Message>(&format!(
            "UPDATE messages SET meta = CASE WHEN ?1 IS NULL THEN json_remove(meta, '$.{CARD_STATE}', '$.{CARD_HOLD}') \
               ELSE json_set(json_remove(meta, '$.{CARD_HOLD}'), '$.{CARD_STATE}', ?1) END \
             WHERE meta IS NOT NULL AND json_valid(meta) AND json_extract(meta, '$.kind') IN ('setup_needed', 'turn_failed') \
             AND json_extract(meta, '$.{CARD_ROW}') = ?2 AND json_extract(meta, '$.{CARD_STATE}') IS NOT ?1 RETURNING *"
        ))
        .bind(state)
        .bind(id)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Writes on the cards of kept turn `id`, while its message waits, what else it waits for
    /// (`None`: nothing else), and returns the cards that changed.
    pub async fn hold_kept_cards(&self, id: &str, hold: Option<&str>) -> Result<Vec<Message>, DbError> {
        Ok(sqlx::query_as::<_, Message>(&format!(
            "UPDATE messages SET meta = CASE WHEN ?1 IS NULL THEN json_remove(meta, '$.{CARD_HOLD}') ELSE json_set(meta, '$.{CARD_HOLD}', ?1) END \
             WHERE meta IS NOT NULL AND json_valid(meta) AND json_extract(meta, '$.kind') IN ('setup_needed', 'turn_failed') \
             AND json_extract(meta, '$.{CARD_ROW}') = ?2 AND json_extract(meta, '$.{CARD_STATE}') = '{WAITING}' \
             AND json_extract(meta, '$.{CARD_HOLD}') IS NOT ?1 RETURNING *"
        ))
        .bind(hold)
        .bind(id)
        .fetch_all(&self.pool)
        .await?)
    }

    /// The person's side and the work-ahead messages of chat `context` since its newest card that
    /// says what became of its message, oldest first. `None` when the chat has no card of kept turn
    /// `id`.
    pub async fn since_kept_card(&self, id: &str, context: &str) -> Result<Option<Vec<Message>>, DbError> {
        const IN_CHAT: &str = "(channel_id = ?1 OR direct_kwant_id = ?1 OR thread_id = ?1)";
        const CARD: &str = "meta IS NOT NULL AND json_valid(meta) AND json_extract(meta, '$.kind') IN ('setup_needed', 'turn_failed')";
        let own: i64 = sqlx::query_scalar(&format!(
            "SELECT COUNT(*) FROM messages WHERE {IN_CHAT} AND {CARD} AND json_extract(meta, '$.{CARD_ROW}') = ?2"
        ))
        .bind(context)
        .bind(id)
        .fetch_one(&self.pool)
        .await?;
        if own == 0 {
            return Ok(None);
        }
        // Whole seconds in `created_at`: messages of one second go by their rowid, as in list_messages
        Ok(Some(
            sqlx::query_as::<_, Message>(&format!(
                "WITH card AS (SELECT created_at AS at, rowid AS seq FROM messages WHERE {IN_CHAT} AND {CARD} \
                   AND json_extract(meta, '$.{CARD_STATE}') IS NOT NULL ORDER BY created_at DESC, rowid DESC LIMIT 1) \
                 SELECT m.* FROM messages m, card WHERE (m.channel_id = ?1 OR m.direct_kwant_id = ?1 OR m.thread_id = ?1) \
                   AND (m.created_at, m.rowid) > (card.at, card.seq) \
                   AND (m.sender_role = 'user' OR (m.meta IS NOT NULL AND json_valid(m.meta) AND json_extract(m.meta, '$.kind') = 'work_ahead')) \
                 ORDER BY m.created_at, m.rowid"
            ))
            .bind(context)
            .fetch_all(&self.pool)
            .await?,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::models::{MessageExtra, NewMessage};
    use chrono::{DateTime, Duration, Utc};
    use serde_json::{json, Value};

    fn turn(chat: &str, prompt: &str, until: DateTime<Utc>) -> NewParkedTurn {
        NewParkedTurn {
            kwant_id: "ann".into(),
            channel_id: Some(chat.into()),
            direct_kwant_id: None,
            thread_id: None,
            delegation_id: None,
            depth: 0,
            prompt: prompt.into(),
            retry_at: until,
            reason: SIGNED_OUT,
        }
    }

    async fn say(db: &Database, bot: &str, role: &str, text: &str, meta: Option<Value>) -> Message {
        let msg = NewMessage {
            channel_id: None,
            direct_kwant_id: Some(bot.into()),
            sender_role: role.into(),
            sender_id: role.into(),
            text: text.into(),
            reasoning_content: None,
            tool_calls: None,
            tokens_used: 0,
        };
        db.insert_message_with(&msg, &MessageExtra { thread_id: None, meta }).await.unwrap()
    }

    fn card(id: &str) -> Option<Value> {
        Some(json!({"kind": "setup_needed", "reason": "signed_out", CARD_ROW: id, CARD_STATE: WAITING}))
    }

    #[tokio::test]
    async fn one_row_per_chat_keeps_every_message_and_is_taken_once() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let (first, later) = (Utc::now() + Duration::hours(1), Utc::now() + Duration::hours(2));
        let a = db.keep_message(&turn("c1", "blue", first)).await.unwrap();
        let b = db.keep_message(&turn("c1", "green", later)).await.unwrap();
        let other = db.keep_message(&turn("c2", "red", first)).await.unwrap();
        assert_eq!((&b.id, b.retry_at), (&a.id, later), "the same row, and its time starts again");
        assert_ne!(other.id, a.id);
        assert_eq!(b.prompt, format!("blue\n\n{ANOTHER}\n\ngreen"));
        // Nothing that waits for a limit or a budget sees them
        assert!(db.take_due_parked(later + Duration::days(9)).await.unwrap().is_empty());
        assert!(db.next_parked_due().await.unwrap().is_none());
        assert!(!db.parked_waiting_in("ann", Some("c1"), None).await.unwrap());
        assert!(db.drop_parked_for_chat("ann", Some("c1"), None, None).await.unwrap().is_empty());
        assert!(db.paused_or_holding_bots().await.unwrap().is_empty());
        assert_eq!(db.kept_messages().await.unwrap().len(), 2);

        let taken = db.claim_kept_message(&a.id).await.unwrap().expect("it waits");
        assert!(taken.prompt.ends_with("green"));
        assert!(db.claim_kept_message(&a.id).await.unwrap().is_none(), "one taker");
        // A message after that gets a row of its own
        assert_ne!(db.keep_message(&turn("c1", "white", later)).await.unwrap().id, a.id);

        // Taken but not started when kwant stopped: it waits again; a started one doesn't
        assert!(db.claim_kept_message(&other.id).await.unwrap().is_some());
        assert!(db.move_kept_message(&other.id, "running", "done").await.unwrap());
        assert_eq!(db.keep_unstarted_messages().await.unwrap(), 1);
        assert_eq!(db.kept_message_status(&a.id).await.unwrap().as_deref(), Some(SIGNED_OUT));
        assert_eq!(db.kept_message_status(&other.id).await.unwrap().as_deref(), Some("done"));
    }

    #[tokio::test]
    async fn a_limit_wait_and_a_kept_message_of_one_chat_stay_apart() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let at = Utc::now() + Duration::hours(1);
        let limit = NewParkedTurn { reason: "usage_limit", ..turn("c1", "limit", at) };
        let waits = db.park_turn(&limit).await.unwrap().expect("parked");
        let kept = db.keep_message(&turn("c1", "blue", at)).await.unwrap();
        assert_ne!(kept.id, waits.id);
        assert_eq!(kept.prompt, "blue");
        let dropped = db.drop_parked_for_chat("ann", Some("c1"), None, None).await.unwrap();
        assert_eq!(dropped.iter().map(|p| (&p.id, p.reason.as_str())).collect::<Vec<_>>(), [(&waits.id, "usage_limit")]);
        assert_eq!(db.kept_messages().await.unwrap(), [kept]);
    }

    #[tokio::test]
    async fn only_what_came_after_the_newest_card_counts() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let texts = |m: Option<Vec<Message>>| m.map(|m| m.into_iter().map(|m| m.text).collect::<Vec<_>>());
        say(&db, "ann", "user", "blue", None).await;
        assert_eq!(texts(db.since_kept_card("p1", "ann").await.unwrap()), None, "its card isn't there yet");
        say(&db, "ann", "kwant", "signed out", card("p1")).await;
        say(&db, "ann", "user", "green", None).await;
        let second = say(&db, "ann", "kwant", "signed out", card("p1")).await;
        assert_eq!(texts(db.since_kept_card("p1", "ann").await.unwrap()), Some(vec![]));
        say(&db, "ann", "kwant", "a routine's reply", None).await;
        say(&db, "ben", "user", "another chat", None).await;
        assert_eq!(texts(db.since_kept_card("p1", "ann").await.unwrap()), Some(vec![]));
        say(&db, "ann", "kwant", "done meanwhile", Some(json!({"kind": "work_ahead"}))).await;
        say(&db, "ann", "user", "red", None).await;
        assert_eq!(texts(db.since_kept_card("p1", "ann").await.unwrap()), Some(vec!["done meanwhile".into(), "red".into()]));

        let state = |m: &Message| serde_json::from_str::<Value>(m.meta.as_deref().unwrap()).unwrap()[CARD_STATE].clone();
        let ran = db.mark_kept_cards("p1", Some(RAN)).await.unwrap();
        assert_eq!(ran.iter().map(state).collect::<Vec<_>>(), [json!("ran"), json!("ran")]);
        assert_eq!(ran[1].id, second.id);
        assert!(db.mark_kept_cards("p1", Some(RAN)).await.unwrap().is_empty(), "said once");
        let plain = db.mark_kept_cards("p1", None).await.unwrap();
        assert_eq!(plain.iter().map(state).collect::<Vec<_>>(), [Value::Null, Value::Null]);
        assert!(db.mark_kept_cards("p2", Some(WAITING)).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_waiting_card_says_what_else_it_waits_for() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let said = |cards: Vec<Message>| {
            let meta = |m: &Message| serde_json::from_str::<Value>(m.meta.as_deref().unwrap()).unwrap();
            cards.iter().map(|m| (meta(m)[CARD_STATE].clone(), meta(m)[CARD_HOLD].clone())).collect::<Vec<_>>()
        };
        say(&db, "ann", "kwant", "signed out", card("p1")).await;
        say(&db, "ben", "kwant", "signed out", card("p2")).await;
        let hold = |hold| db.hold_kept_cards("p1", hold);
        assert!(hold(None).await.unwrap().is_empty(), "nothing to take off");
        assert_eq!(said(hold(Some(HOLD_SPENDING)).await.unwrap()), [(json!("waiting"), json!("spend_stopped"))]);
        assert!(hold(Some(HOLD_SPENDING)).await.unwrap().is_empty(), "said once");
        assert_eq!(said(hold(Some(HOLD_BUDGET)).await.unwrap()), [(json!("waiting"), json!("bot_budget"))]);
        assert_eq!(said(hold(None).await.unwrap()), [(json!("waiting"), Value::Null)]);

        // Answered or given up: it waits for nothing any more, and nothing writes that again
        for end in [Some(RAN), None] {
            db.mark_kept_cards("p1", Some(WAITING)).await.unwrap();
            assert_eq!(hold(Some(HOLD_MOVED)).await.unwrap().len(), 1);
            assert_eq!(said(db.mark_kept_cards("p1", end).await.unwrap()), [(json!(end), Value::Null)]);
            assert!(hold(Some(HOLD_MOVED)).await.unwrap().is_empty());
        }
    }
}
