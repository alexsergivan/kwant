//! Questions an agent asked the user mid-turn (`ask_user`): a question, 2–5 choices, and always a
//! free-text answer. A question is `open` until answered, dismissed or its turn is stopped.

use super::models::{Message, MessageExtra, NewMessage};
use super::{Database, DbError};
use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::FromRow;
use uuid::Uuid;

pub const MAX_QUESTION_CHARS: usize = 500;
pub const MAX_CHOICE_CHARS: usize = 80;
pub const MIN_CHOICES: usize = 2;
pub const MAX_CHOICES: usize = 5;
pub const MAX_ANSWER_CHARS: usize = 2000;
/// Most open questions per agent; an agent can't flood the user.
pub const MAX_OPEN_PER_KWANT: i64 = 10;

/// "open", "answered" or "cancelled" (dismissed by the user or its turn was stopped).
pub const QUESTION_STATUSES: [&str; 3] = ["open", "answered", "cancelled"];

#[derive(Debug, Clone, Serialize, FromRow, PartialEq)]
pub struct Question {
    pub id: String,
    pub kwant_id: String,
    pub channel_id: Option<String>,
    pub direct_kwant_id: Option<String>,
    pub thread_id: Option<String>,
    /// The turn that asked; it may have ended since (a late answer starts a new turn).
    pub turn_id: Option<String>,
    pub question: String,
    /// JSON array of strings.
    #[serde(serialize_with = "as_json")]
    pub choices: String,
    pub status: String,
    pub answer: Option<String>,
    /// The chat message that shows the question.
    pub message_id: Option<String>,
    pub created_at: DateTime<Utc>,
    pub answered_at: Option<DateTime<Utc>>,
    /// Why the bot couldn't decide this itself (see `crate::server::questions::WHY_YOU`); `None` on
    /// older questions.
    #[sqlx(default)]
    pub why_you: Option<String>,
    /// What the bot checked before asking.
    #[sqlx(default)]
    pub checked: Option<String>,
    /// Where it was answered: "telegram", or `None` (kwant).
    #[sqlx(default)]
    pub answered_via: Option<String>,
    /// Why kwant closed it when the person didn't: "channel_archived", or `None` (answered,
    /// skipped, its turn stopped, or closed before this was kept).
    #[sqlx(default)]
    pub closed_reason: Option<String>,
}

fn as_json<S: serde::Serializer>(raw: &str, s: S) -> Result<S::Ok, S::Error> {
    let v: serde_json::Value = serde_json::from_str(raw).unwrap_or(serde_json::Value::Array(Vec::new()));
    v.serialize(s)
}

impl Question {
    pub fn choice_list(&self) -> Vec<String> {
        serde_json::from_str(&self.choices).unwrap_or_default()
    }

    /// The chat id the question was asked in: channel, thread or the direct chat's kwant.
    pub fn context_id(&self) -> String {
        self.channel_id
            .clone()
            .or_else(|| self.thread_id.clone())
            .or_else(|| self.direct_kwant_id.clone())
            .unwrap_or_else(|| self.kwant_id.clone())
    }
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum QuestionError {
    #[error("{0}")]
    Invalid(String),
    #[error("you already have {MAX_OPEN_PER_KWANT} unanswered questions; wait for answers first")]
    TooManyOpen,
    #[error("database error")]
    Db,
}

impl From<DbError> for QuestionError {
    fn from(_: DbError) -> Self {
        QuestionError::Db
    }
}

impl From<sqlx::Error> for QuestionError {
    fn from(_: sqlx::Error) -> Self {
        QuestionError::Db
    }
}

/// A question and its choices, checked and trimmed.
pub fn clean_question(question: &str, choices: &[String]) -> Result<(String, Vec<String>), QuestionError> {
    let q = question.trim();
    if q.is_empty() {
        return Err(QuestionError::Invalid("question is required".into()));
    }
    if q.chars().count() > MAX_QUESTION_CHARS {
        return Err(QuestionError::Invalid(format!("question is longer than {MAX_QUESTION_CHARS} characters")));
    }
    let mut out: Vec<String> = Vec::new();
    for c in choices {
        let c = c.split_whitespace().collect::<Vec<_>>().join(" ");
        if c.is_empty() {
            return Err(QuestionError::Invalid("choices can't be empty".into()));
        }
        if c.chars().count() > MAX_CHOICE_CHARS {
            return Err(QuestionError::Invalid(format!("a choice is longer than {MAX_CHOICE_CHARS} characters")));
        }
        if out.iter().any(|o| o.eq_ignore_ascii_case(&c)) {
            return Err(QuestionError::Invalid("choices must differ".into()));
        }
        out.push(c);
    }
    if !(MIN_CHOICES..=MAX_CHOICES).contains(&out.len()) {
        return Err(QuestionError::Invalid(format!("give {MIN_CHOICES} to {MAX_CHOICES} choices")));
    }
    Ok((q.to_string(), out))
}

/// Why the bot asked (`why_you`) and what it checked first, saved with the question so no
/// reader ever sees an open question without them.
#[derive(Debug, Clone, Copy, Default)]
pub struct QuestionReason<'a> {
    pub why_you: Option<&'a str>,
    pub checked: Option<&'a str>,
}

/// `true` in the meta of the person's saved answer while the turn it starts is still to come. That turn is
/// only in memory until it begins, so this is all a restart finds of it (see [`Database::answers_due`]).
pub const TURN_DUE: &str = "turn_due";

/// Where a question is asked.
#[derive(Debug, Clone, Default)]
pub struct QuestionPlace {
    pub kwant_id: String,
    pub channel_id: Option<String>,
    pub direct_kwant_id: Option<String>,
    pub thread_id: Option<String>,
    pub turn_id: Option<String>,
}

impl Database {
    pub(super) async fn migrate_questions(&self) -> Result<(), DbError> {
        for stmt in [
            "CREATE TABLE IF NOT EXISTS questions (
                id TEXT PRIMARY KEY,
                kwant_id TEXT NOT NULL,
                channel_id TEXT,
                direct_kwant_id TEXT,
                thread_id TEXT,
                turn_id TEXT,
                question TEXT NOT NULL,
                choices TEXT NOT NULL,
                status TEXT NOT NULL CHECK (status IN ('open', 'answered', 'cancelled')),
                answer TEXT,
                message_id TEXT,
                created_at TIMESTAMP NOT NULL,
                answered_at TIMESTAMP
            )",
            "CREATE INDEX IF NOT EXISTS questions_by_status ON questions (status, kwant_id)",
        ] {
            sqlx::query(stmt).execute(&self.pool).await?;
        }
        // Added later; fails harmlessly once the columns exist
        for col in ["why_you", "checked", "closed_reason"] {
            let _ = sqlx::query(&format!("ALTER TABLE questions ADD COLUMN {col} TEXT")).execute(&self.pool).await;
        }
        // routine-answered-later: the routine run a question was left open on (see
        // [`Self::link_questions_to_run`]). Here, not on `routine_runs`: that table is rebuilt
        // when its CHECKs widen, and a rebuild keeps only the columns it names
        let _ = sqlx::query("ALTER TABLE questions ADD COLUMN routine_run_id TEXT").execute(&self.pool).await;
        sqlx::query("CREATE INDEX IF NOT EXISTS questions_by_routine_run ON questions (routine_run_id) WHERE routine_run_id IS NOT NULL")
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// routine-answered-later: questions `ids` were still open when routine run `run_id` ended
    /// waiting on them (`needs_you`, the question error). Answering one of them later is what
    /// `answered_later` on the run reads; dismissing it changes nothing.
    pub async fn link_questions_to_run(&self, ids: &[String], run_id: &str) -> Result<(), DbError> {
        for id in ids {
            sqlx::query("UPDATE questions SET routine_run_id = ? WHERE id = ?").bind(run_id).bind(id).execute(&self.pool).await?;
        }
        Ok(())
    }

    pub async fn create_question(
        &self,
        place: &QuestionPlace,
        question: &str,
        choices: &[String],
    ) -> Result<Question, QuestionError> {
        let (q, _) = self.create_question_with_card(place, question, choices, QuestionReason::default(), |_| None).await?;
        Ok(q)
    }

    /// Saves a question together with the chat message that shows it (built by `card` from the
    /// new question), in one transaction: nobody can see the question before its card exists.
    pub async fn create_question_with_card(
        &self,
        place: &QuestionPlace,
        question: &str,
        choices: &[String],
        reason: QuestionReason<'_>,
        card: impl FnOnce(&Question) -> Option<(NewMessage, MessageExtra)>,
    ) -> Result<(Question, Option<Message>), QuestionError> {
        self.create_question_on_update(place, question, choices, reason, None, card).await
    }

    /// [`Self::create_question_with_card`], also saving what the question says it updates
    /// (yes-once-for-the-same-update).
    pub async fn create_question_on_update(
        &self,
        place: &QuestionPlace,
        question: &str,
        choices: &[String],
        reason: QuestionReason<'_>,
        update: Option<&super::standing_yes::NewUpdate>,
        card: impl FnOnce(&Question) -> Option<(NewMessage, MessageExtra)>,
    ) -> Result<(Question, Option<Message>), QuestionError> {
        // The first statement writes, so the transaction takes SQLite's write lock up front
        // (waiting on busy_timeout) instead of failing to upgrade a read lock under load
        let mut tx = self.pool.begin().await?;
        let id = Uuid::new_v4().to_string();
        let inserted = sqlx::query(
            "INSERT INTO questions (id, kwant_id, channel_id, direct_kwant_id, thread_id, turn_id, question, choices, why_you, checked, status, created_at)
             SELECT ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 'open', ?
             WHERE (SELECT COUNT(*) FROM questions WHERE kwant_id = ? AND status = 'open') < ?",
        )
        .bind(&id)
        .bind(&place.kwant_id)
        .bind(&place.channel_id)
        .bind(&place.direct_kwant_id)
        .bind(&place.thread_id)
        .bind(&place.turn_id)
        .bind(question)
        .bind(serde_json::to_string(choices).unwrap_or_else(|_| "[]".into()))
        .bind(reason.why_you)
        .bind(reason.checked)
        .bind(Utc::now())
        .bind(&place.kwant_id)
        .bind(MAX_OPEN_PER_KWANT)
        .execute(&mut *tx)
        .await?;
        if inserted.rows_affected() == 0 {
            return Err(QuestionError::TooManyOpen);
        }
        if let Some(update) = update {
            super::standing_yes::save_update(&mut tx, &id, update).await?;
        }
        let get = "SELECT * FROM questions WHERE id = ?";
        let mut q = sqlx::query_as::<_, Question>(get).bind(&id).fetch_one(&mut *tx).await?;
        let mut message = None;
        if let Some((msg, extra)) = card(&q) {
            let saved = super::insert_message_on(&mut tx, &msg, &extra).await?;
            sqlx::query("UPDATE questions SET message_id = ? WHERE id = ?").bind(&saved.id).bind(&id).execute(&mut *tx).await?;
            q = sqlx::query_as::<_, Question>(get).bind(&id).fetch_one(&mut *tx).await?;
            message = Some(saved);
        }
        tx.commit().await?;
        Ok((q, message))
    }

    /// Whether a question that turn asked is still open (the turn waits for its answer).
    pub async fn turn_has_open_question(&self, turn_id: &str) -> Result<bool, DbError> {
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM questions WHERE turn_id = ?1 AND status = 'open'")
            .bind(turn_id)
            .fetch_one(&self.pool)
            .await?;
        Ok(n > 0)
    }

    /// `kwant_id`'s answered questions about something that reaches outside (`why_you`), asked by
    /// turn `turn_id` or the one with id `late`, oldest answer first.
    pub async fn answered_outside(&self, kwant_id: &str, turn_id: &str, late: Option<&str>) -> Result<Vec<Question>, DbError> {
        Ok(sqlx::query_as::<_, Question>(
            "SELECT * FROM questions
             WHERE status = 'answered' AND kwant_id = ?1 AND why_you = 'outside' AND (turn_id = ?2 OR id = ?3)
             ORDER BY answered_at",
        )
        .bind(kwant_id)
        .bind(turn_id)
        .bind(late)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn get_question(&self, id: &str) -> Result<Option<Question>, DbError> {
        Ok(sqlx::query_as::<_, Question>("SELECT * FROM questions WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?)
    }

    /// Questions, newest first: by status and/or chat (channel, thread or direct-chat kwant id).
    /// Newest first, at most 100; `space` keeps the questions of that space's kwants (all when `None`).
    pub async fn list_questions(
        &self,
        status: Option<&str>,
        context_id: Option<&str>,
        space: Option<&super::spaces::SpaceId>,
    ) -> Result<Vec<Question>, DbError> {
        Ok(sqlx::query_as::<_, Question>(
            "SELECT * FROM questions
             WHERE (?1 IS NULL OR status = ?1)
               AND (?2 IS NULL OR channel_id = ?2 OR thread_id = ?2 OR direct_kwant_id = ?2)
               AND (?3 IS NULL OR COALESCE((SELECT k.space_id FROM kwants k WHERE k.id = questions.kwant_id), 'spc_default') = ?3)
             ORDER BY created_at DESC LIMIT 100",
        )
        .bind(status)
        .bind(context_id)
        .bind(space.map(|s| s.as_str()))
        .fetch_all(&self.pool)
        .await?)
    }

    /// The open questions `kwant_id` asked at or before `at`, oldest first
    /// (prepush-wait-closes-with-card: what a settled pre-push card of that bot may close).
    pub async fn open_questions_of(&self, kwant_id: &str, at: DateTime<Utc>) -> Result<Vec<Question>, DbError> {
        let rows = sqlx::query_as::<_, Question>("SELECT * FROM questions WHERE status = 'open' AND kwant_id = ? ORDER BY created_at")
            .bind(kwant_id)
            .fetch_all(&self.pool)
            .await?;
        Ok(rows.into_iter().filter(|q| q.created_at <= at).collect())
    }

    /// The question of `kwant_id` in the thread `thread_id` that was answered last: its id, its text and
    /// when. Only what is said about it is read, so another column that can't be read is no error here.
    pub async fn last_answered_in(&self, thread_id: &str, kwant_id: &str) -> Result<Option<(String, String, DateTime<Utc>)>, DbError> {
        Ok(sqlx::query_as(
            "SELECT id, question, answered_at FROM questions
             WHERE thread_id = ? AND kwant_id = ? AND status = 'answered' AND answered_at IS NOT NULL
             ORDER BY answered_at DESC LIMIT 1",
        )
        .bind(thread_id)
        .bind(kwant_id)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// The name of the bot that asked, also when the rest of its row can't be read. `None` when the bot
    /// is gone.
    pub async fn asker_name(&self, kwant_id: &str) -> Result<Option<String>, DbError> {
        Ok(sqlx::query_scalar("SELECT name FROM kwants WHERE id = ?").bind(kwant_id).fetch_optional(&self.pool).await?)
    }

    /// Closes an open question; `false` when it wasn't open any more (someone else closed it).
    pub async fn close_question(&self, id: &str, status: &str, answer: Option<&str>) -> Result<bool, DbError> {
        self.close_question_because(id, status, answer, None).await
    }

    /// [`Self::close_question`], saving why kwant closed it (`closed_reason`) in the same write.
    pub async fn close_question_because(&self, id: &str, status: &str, answer: Option<&str>, reason: Option<&str>) -> Result<bool, DbError> {
        let done = sqlx::query(
            "UPDATE questions SET status = ?, answer = ?, answered_at = ?, closed_reason = ? WHERE id = ? AND status = 'open'",
        )
        .bind(status)
        .bind(answer)
        .bind(Utc::now())
        .bind(reason)
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected() == 1)
    }

    /// The questions whose answer was saved with [`TURN_DUE`] and whose turn hasn't begun, oldest first.
    pub async fn answers_due(&self) -> Result<Vec<String>, DbError> {
        Ok(sqlx::query_scalar(
            "SELECT json_extract(meta, '$.question_id') FROM messages
             WHERE meta IS NOT NULL AND json_valid(meta) AND json_extract(meta, '$.kind') = 'question_answer'
               AND json_extract(meta, '$.turn_due') = 1 AND json_extract(meta, '$.question_id') IS NOT NULL
             ORDER BY created_at, rowid",
        )
        .fetch_all(&self.pool)
        .await?)
    }

    /// The turn with the answer to `question_id` begins, or it never will and that was said: takes
    /// [`TURN_DUE`] off the answer. `false` when it wasn't there (any more).
    pub async fn settle_answer(&self, question_id: &str) -> Result<bool, DbError> {
        let done = sqlx::query(
            "UPDATE messages SET meta = json_remove(meta, '$.turn_due')
             WHERE meta IS NOT NULL AND json_valid(meta) AND json_extract(meta, '$.kind') = 'question_answer'
               AND json_extract(meta, '$.turn_due') = 1 AND json_extract(meta, '$.question_id') = ?",
        )
        .bind(question_id)
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected() > 0)
    }

    /// Replaces a message's `meta` JSON (a question card showing its new status).
    pub async fn set_message_meta(&self, message_id: &str, meta: &serde_json::Value) -> Result<(), DbError> {
        sqlx::query("UPDATE messages SET meta = ? WHERE id = ?")
            .bind(meta.to_string())
            .bind(message_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Merges `patch` into a pause notice's `meta` if nobody carried the notice on yet and its last
    /// try is still number `tries` (see [`crate::server::budget`]). One write, so of two at the same
    /// moment one gets `true`.
    pub async fn claim_pause(&self, message_id: &str, tries: Option<i64>, patch: &serde_json::Value) -> Result<bool, DbError> {
        let done = sqlx::query(
            "UPDATE messages SET meta = json_patch(meta, ?) \
             WHERE id = ? AND COALESCE(json_extract(meta, '$.resumed'), 0) = 0 AND json_extract(meta, '$.tries') IS ?",
        )
        .bind(patch.to_string())
        .bind(message_id)
        .bind(tries)
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected() == 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn questions_are_checked() {
        assert!(clean_question("Which?", &s(&["a", "b"])).is_ok());
        assert!(clean_question(" ", &s(&["a", "b"])).is_err());
        assert!(clean_question("Which?", &s(&["a"])).is_err());
        assert!(clean_question("Which?", &s(&["a", "b", "c", "d", "e", "f"])).is_err());
        assert!(clean_question("Which?", &s(&["a", "A"])).is_err());
        assert!(clean_question("Which?", &s(&["a", ""])).is_err());
        assert!(clean_question(&"q".repeat(501), &s(&["a", "b"])).is_err());
        assert!(clean_question("Which?", &s(&["a", &"b".repeat(81)])).is_err());
        let (_, c) = clean_question("Which?", &s(&["  one\n two ", "b"])).unwrap();
        assert_eq!(c[0], "one two");
    }

    #[tokio::test]
    async fn closing_is_once_only() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let place = QuestionPlace { kwant_id: "k".into(), direct_kwant_id: Some("k".into()), ..Default::default() };
        let q = db.create_question(&place, "Which?", &s(&["a", "b"])).await.unwrap();
        assert_eq!(q.choice_list(), s(&["a", "b"]));
        assert_eq!(q.context_id(), "k");
        assert!(db.close_question(&q.id, "answered", Some("a")).await.unwrap());
        assert!(!db.close_question(&q.id, "cancelled", None).await.unwrap());
        assert_eq!(db.get_question(&q.id).await.unwrap().unwrap().answer.as_deref(), Some("a"));
        for _ in 0..MAX_OPEN_PER_KWANT {
            db.create_question(&place, "Which?", &s(&["a", "b"])).await.unwrap();
        }
        assert_eq!(db.create_question(&place, "Which?", &s(&["a", "b"])).await, Err(QuestionError::TooManyOpen));
    }

    /// A question of bot `kwant` in turn `turn`, answered when `answer` is given: its id.
    async fn asked(db: &Database, kwant: &str, turn: &str, why: &str, answer: Option<&str>) -> String {
        let place = QuestionPlace { kwant_id: kwant.into(), direct_kwant_id: Some(kwant.into()), turn_id: Some(turn.into()), ..Default::default() };
        let reason = QuestionReason { why_you: Some(why), checked: None };
        let (q, _) = db.create_question_with_card(&place, "Publish it?", &s(&["Yes", "Not yet"]), reason, |_| None).await.unwrap();
        if let Some(a) = answer {
            assert!(db.close_question(&q.id, "answered", Some(a)).await.unwrap());
        }
        q.id
    }

    async fn ids(db: &Database, turn: &str, late: Option<&str>) -> Vec<String> {
        db.answered_outside("k", turn, late).await.unwrap().into_iter().map(|q| q.id).collect()
    }

    /// Only the bot's answered `outside` questions of that turn, or the one a late answer names.
    #[tokio::test]
    async fn answered_outside_is_this_turns_answers() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let first = asked(&db, "k", "t1", "outside", Some("Yes")).await;
        let second = asked(&db, "k", "t1", "outside", Some("Not yet")).await;
        asked(&db, "k", "t1", "money", Some("Yes")).await;
        let open = asked(&db, "k", "t1", "outside", None).await;
        asked(&db, "other", "t1", "outside", Some("Yes")).await;
        let late = asked(&db, "k", "t0", "outside", Some("Yes")).await;
        assert_eq!(ids(&db, "t1", None).await, [first, second]);
        assert_eq!(ids(&db, "t2", None).await, Vec::<String>::new());
        assert_eq!(ids(&db, "t2", Some(&late)).await, std::slice::from_ref(&late));
        assert_eq!(ids(&db, "t2", Some(&open)).await, Vec::<String>::new());
    }
}
