//! a-rule-in-a-team-chat-holds-for-the-team: the lasting rules the person gave a whole team in its
//! chat. One row is one rule and the one piece of the person's own message it rests on. Which words
//! may become a rule is decided in `crate::server::team_rules`; this keeps them.
//!
//! A rule holds until the person ends it, with Undo on its line in the chat or Remove in the Memory
//! tab. An ended one stays as a row, because the bots still read the message it came from and have to
//! hear that it no longer counts. Every line in the chat about a rule is known by `line_ids`, so it can
//! say what became of it. The rows go with their team. Add-only and outside exports, like "Always
//! allow": a bundle can't bring rules with it.

use super::models::{Message, MessageExtra, NewMessage};
use super::{Database, DbError};
use chrono::{DateTime, Duration, Utc};
use serde_json::{json, Value};
use sqlx::FromRow;
use uuid::Uuid;

/// Most rules a team may have at once: all of them are in every prompt, and none is ever dropped.
pub const MAX_RULES: i64 = 30;
/// Ended rules a prompt still names: the newest this many, of the last [`ENDED_DAYS`] days.
const ENDED_SHOWN: i64 = 30;
const ENDED_DAYS: i64 = 90;

const CREATE: &str = "CREATE TABLE IF NOT EXISTS team_rules (
    id TEXT PRIMARY KEY,
    team_id TEXT NOT NULL,
    rule TEXT NOT NULL,
    rule_key TEXT NOT NULL,
    said TEXT NOT NULL,
    message TEXT NOT NULL DEFAULT '',
    message_id TEXT NOT NULL,
    said_at TIMESTAMP NOT NULL,
    kwant_id TEXT NOT NULL,
    line_ids TEXT NOT NULL DEFAULT '[]',
    created_at TIMESTAMP NOT NULL,
    ended_at TIMESTAMP,
    ended_how TEXT
)";
/// The same rule holds once in a team.
const ONE_OF_EACH: &str = "CREATE UNIQUE INDEX IF NOT EXISTS team_rules_holding ON team_rules (team_id, rule_key) WHERE ended_at IS NULL";
const TEAM_GONE: &str = "CREATE TRIGGER IF NOT EXISTS team_rules_team_gone AFTER DELETE ON teams BEGIN \
    DELETE FROM team_rules WHERE team_id = OLD.id; END";

/// How the person ended a rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// Undo on its line in the chat.
    Undone,
    /// Remove in the Memory tab.
    Removed,
}

impl Ended {
    pub fn as_str(self) -> &'static str {
        match self {
            Ended::Undone => "undone",
            Ended::Removed => "removed",
        }
    }
}

#[derive(Debug, Clone, FromRow, PartialEq, Eq)]
pub struct TeamRule {
    pub id: String,
    pub team_id: String,
    /// The rule on one line, in the person's own words.
    pub rule: String,
    /// The same as it stands in their message, to find its place there.
    pub said: String,
    /// Their whole message on one line, empty when the rule is all of it: what stands around a sentence can
    /// turn it into the opposite, so the bots read both.
    pub message: String,
    pub message_id: String,
    /// When the person wrote that message: the newest rule counts.
    pub said_at: DateTime<Utc>,
    /// The bot that saved it.
    pub kwant_id: String,
    pub ended_at: Option<DateTime<Utc>>,
    pub ended_how: Option<String>,
}

const COLUMNS: &str = "id, team_id, rule, said, message, message_id, said_at, kwant_id, ended_at, ended_how";

/// A rule to save, already checked.
#[derive(Debug, Clone)]
pub struct NewRule<'a> {
    pub team_id: &'a str,
    pub rule: &'a str,
    /// The rule as it is compared with others.
    pub key: &'a str,
    pub said: &'a str,
    pub message: &'a str,
    pub message_id: &'a str,
    pub said_at: DateTime<Utc>,
    pub kwant_id: &'a str,
}

/// What [`Database::save_team_rule`] did.
#[derive(Debug)]
pub enum Saved {
    /// It holds now; its line in the chat.
    Done(Box<(TeamRule, Message)>),
    /// It stands already, from this very message: another bot answered it too. That rule.
    Already(String),
    /// The person ended a rule of this team after they wrote the message.
    TakenBack,
    /// The team has [`MAX_RULES`] rules.
    Full,
    /// The team is gone, or the same rule landed from elsewhere at this moment.
    Not,
}

impl Database {
    pub(super) async fn migrate_team_rules(&self) -> Result<(), DbError> {
        for sql in [CREATE, ONE_OF_EACH, TEAM_GONE] {
            sqlx::query(sql).execute(&self.pool).await?;
        }
        Ok(())
    }

    /// The rules that hold in this team, the newest first. A message's time has whole seconds, so of
    /// two in one second the later message counts.
    pub async fn team_rules(&self, team_id: &str) -> Result<Vec<TeamRule>, DbError> {
        let sql = format!(
            "SELECT {COLUMNS} FROM team_rules WHERE team_id = ? AND ended_at IS NULL \
             ORDER BY julianday(said_at) DESC, COALESCE((SELECT m.rowid FROM messages m WHERE m.id = message_id), 0) DESC, rowid DESC"
        );
        Ok(sqlx::query_as(&sql).bind(team_id).fetch_all(&self.pool).await?)
    }

    /// The rules the person ended lately and that don't hold again in the same words, the newest first.
    pub async fn ended_team_rules(&self, team_id: &str) -> Result<Vec<TeamRule>, DbError> {
        let sql = format!(
            "SELECT {COLUMNS} FROM team_rules e WHERE team_id = ?1 AND julianday(ended_at) > julianday(?2) \
             AND NOT EXISTS (SELECT 1 FROM team_rules h WHERE h.team_id = ?1 AND h.rule_key = e.rule_key AND (h.ended_at IS NULL OR h.rowid > e.rowid)) \
             ORDER BY julianday(ended_at) DESC, rowid DESC LIMIT ?3"
        );
        Ok(sqlx::query_as(&sql).bind(team_id).bind(Utc::now() - Duration::days(ENDED_DAYS)).bind(ENDED_SHOWN).fetch_all(&self.pool).await?)
    }

    pub async fn team_rule(&self, id: &str) -> Result<Option<TeamRule>, DbError> {
        let sql = format!("SELECT {COLUMNS} FROM team_rules WHERE id = ?");
        Ok(sqlx::query_as(&sql).bind(id).fetch_optional(&self.pool).await?)
    }

    /// Saves a rule with its line in the chat (`line`, from the rule's id), both or neither. One that
    /// holds already in the same words gets the new message and date and no second row, unless the person
    /// said it again since: what stands beside the newer one counts. `same` says whether a rule from this
    /// very message is this one. Everything is looked at inside the one write, so two bots, or a bot and
    /// the person's Undo, can't pass each other.
    pub async fn save_team_rule(
        &self, new: &NewRule<'_>, same: impl Fn(&TeamRule) -> bool, line: impl FnOnce(&str) -> (NewMessage, MessageExtra),
    ) -> Result<Saved, DbError> {
        let mut tx = self.begin_write().await?;
        // A message's time has whole seconds, so one in the same second isn't "before". A copy of the chat keeps it
        let (back,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM team_rules WHERE team_id = ?1 AND ended_at IS NOT NULL AND (message_id = ?2 OR julianday(ended_at) > julianday(?3))")
            .bind(new.team_id)
            .bind(new.message_id)
            .bind(new.said_at + Duration::seconds(1))
            .fetch_one(&mut *tx)
            .await?;
        if back > 0 {
            tx.rollback().await?;
            return Ok(Saved::TakenBack);
        }
        let from_here: Vec<TeamRule> = sqlx::query_as(&format!("SELECT {COLUMNS} FROM team_rules WHERE team_id = ? AND message_id = ? AND ended_at IS NULL"))
            .bind(new.team_id)
            .bind(new.message_id)
            .fetch_all(&mut *tx)
            .await?;
        if let Some(r) = from_here.into_iter().find(|r| same(r)) {
            tx.rollback().await?;
            return Ok(Saved::Already(r.rule));
        }
        let holds: Option<(String, String, bool)> = sqlx::query_as("SELECT id, rule, julianday(said_at) > julianday(?) FROM team_rules WHERE team_id = ? AND rule_key = ? AND ended_at IS NULL")
            .bind(new.said_at)
            .bind(new.team_id)
            .bind(new.key)
            .fetch_optional(&mut *tx)
            .await?;
        let id = match holds {
            Some((_, rule, true)) => {
                tx.rollback().await?;
                return Ok(Saved::Already(rule));
            }
            Some((id, ..)) => {
                sqlx::query("UPDATE team_rules SET said = ?, message = ?, message_id = ?, said_at = ?, kwant_id = ? WHERE id = ?")
                    .bind(new.said)
                    .bind(new.message)
                    .bind(new.message_id)
                    .bind(new.said_at)
                    .bind(new.kwant_id)
                    .bind(&id)
                    .execute(&mut *tx)
                    .await?;
                id
            }
            None => {
                let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM team_rules WHERE team_id = ? AND ended_at IS NULL").bind(new.team_id).fetch_one(&mut *tx).await?;
                if n >= MAX_RULES {
                    tx.rollback().await?;
                    return Ok(Saved::Full);
                }
                let id = Uuid::new_v4().to_string();
                let added = sqlx::query(
                    "INSERT INTO team_rules (id, team_id, rule, rule_key, said, message, message_id, said_at, kwant_id, created_at) \
                     SELECT ?1, t.id, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10 FROM teams t WHERE t.id = ?2",
                )
                .bind(&id)
                .bind(new.team_id)
                .bind(new.rule)
                .bind(new.key)
                .bind(new.said)
                .bind(new.message)
                .bind(new.message_id)
                .bind(new.said_at)
                .bind(new.kwant_id)
                .bind(Utc::now())
                .execute(&mut *tx)
                .await?;
                if added.rows_affected() == 0 {
                    tx.rollback().await?;
                    return Ok(Saved::Not);
                }
                id
            }
        };
        let (msg, extra) = line(&id);
        let saved = match super::insert_message_on(&mut tx, &msg, &extra).await {
            Ok(m) => m,
            Err(e) => {
                tx.rollback().await?;
                return Err(e);
            }
        };
        sqlx::query("UPDATE team_rules SET line_ids = json_insert(line_ids, '$[#]', ?) WHERE id = ?").bind(&saved.id).bind(&id).execute(&mut *tx).await?;
        let rule = sqlx::query_as::<_, TeamRule>(&format!("SELECT {COLUMNS} FROM team_rules WHERE id = ?")).bind(&id).fetch_one(&mut *tx).await?;
        tx.commit().await?;
        Ok(Saved::Done(Box::new((rule, saved))))
    }

    /// The person ended rule `id`: it holds no more, and each of its lines in the chat says so
    /// (`meta` keys over the line's own, and `text`). The lines that changed, oldest first; `None` when
    /// it doesn't hold (any more).
    pub async fn end_team_rule(&self, id: &str, how: Ended, text: &str) -> Result<Option<Vec<Message>>, DbError> {
        let now = Utc::now();
        let mut tx = self.begin_write().await?;
        let lines: Option<(String,)> = sqlx::query_as("UPDATE team_rules SET ended_at = ?, ended_how = ? WHERE id = ? AND ended_at IS NULL RETURNING line_ids")
            .bind(now)
            .bind(how.as_str())
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
        let Some((lines,)) = lines else {
            tx.rollback().await?;
            return Ok(None);
        };
        let change: Value = json!({"state": how.as_str(), "ended_at": now});
        let ids: Vec<(String,)> = sqlx::query_as(
            "UPDATE messages SET text = ?1, meta = json_patch(meta, ?2) \
             WHERE id IN (SELECT value FROM json_each(?3)) AND json_valid(meta) RETURNING id",
        )
        .bind(text)
        .bind(change.to_string())
        .bind(&lines)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        let lines: Vec<String> = serde_json::from_str(&lines).unwrap_or_default();
        let mut out = Vec::new();
        for id in lines.iter().filter(|l| ids.iter().any(|(id,)| id == *l)) {
            out.extend(self.get_message(id).await?);
        }
        Ok(Some(out))
    }

    /// Everyone in the team: its lead and its members.
    pub async fn bots_of_team(&self, team_id: &str) -> Result<Vec<String>, DbError> {
        let rows: Vec<(String,)> = sqlx::query_as(
            "SELECT lead_kwant_id FROM teams WHERE id = ?1 UNION SELECT m.value FROM teams t, \
             json_each(CASE WHEN json_valid(t.member_kwants) THEN t.member_kwants ELSE '[]' END) m WHERE t.id = ?1",
        )
        .bind(team_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(|(id,)| id).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn db() -> (tempfile::TempDir, Database) {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        sqlx::query("INSERT INTO kwants (id, name, title, persona_prompt, soul, avatar_sprite, driver_type, preferred_model) VALUES ('tr-finn', 'Finn', 't', 'p', '', 's', 'api', 'auto')")
            .execute(&db.pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO teams (id, name, lead_kwant_id, member_kwants) VALUES ('tr-team', 'Game Studio', 'tr-finn', '[\"tr-finn\",\"tr-wren\"]')").execute(&db.pool).await.unwrap();
        (tmp, db)
    }

    fn line(text: &str) -> impl FnOnce(&str) -> (NewMessage, MessageExtra) {
        let text = text.to_string();
        move |id| {
            let msg = NewMessage {
                channel_id: None,
                direct_kwant_id: Some("tr-finn".into()),
                sender_role: "system".into(),
                sender_id: "kwnt".into(),
                text,
                reasoning_content: None,
                tool_calls: None,
                tokens_used: 0,
            };
            (msg, MessageExtra { thread_id: None, meta: Some(json!({"kind": "team_rule", "rule_id": id, "state": "saved"})) })
        }
    }

    fn rule<'a>(words: &'a str, message: &'a str, minutes_ago: i64) -> NewRule<'a> {
        NewRule { team_id: "tr-team", rule: words, key: words, said: words, message: "", message_id: message, said_at: Utc::now() - Duration::minutes(minutes_ago), kwant_id: "tr-finn" }
    }

    async fn save(db: &Database, words: &str, message: &str, minutes_ago: i64) -> (TeamRule, Message) {
        match db.save_team_rule(&rule(words, message, minutes_ago), |_| true, line(words)).await.unwrap() {
            Saved::Done(made) => *made,
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn the_newest_said_comes_first_and_the_same_rule_is_one_row() {
        let (_tmp, db) = db().await;
        let (older, _) = save(&db, "No emojis", "m1", 30).await;
        save(&db, "Nothing goes out on Fridays", "m2", 20).await;
        let words = |rules: Vec<TeamRule>| rules.into_iter().map(|r| r.rule).collect::<Vec<_>>();
        assert_eq!(words(db.team_rules("tr-team").await.unwrap()), ["Nothing goes out on Fridays", "No emojis"]);
        let (again, _) = save(&db, "No emojis", "m3", 10).await;
        assert_eq!((again.id, again.message_id.as_str()), (older.id, "m3"));
        assert_eq!(words(db.team_rules("tr-team").await.unwrap()), ["No emojis", "Nothing goes out on Fridays"]);
        // A late bot in another chat names an older message: the newer one stays
        let late = db.save_team_rule(&rule("No emojis", "m-older", 25), |_| true, line("late")).await.unwrap();
        assert!(matches!(late, Saved::Already(r) if r == "No emojis"));
        let now = db.team_rules("tr-team").await.unwrap();
        assert_eq!((now.len(), now[0].message_id.as_str()), (2, "m3"));
    }

    #[tokio::test]
    async fn an_ended_rule_is_named_until_it_holds_again_and_every_line_says_so() {
        let (_tmp, db) = db().await;
        let (r, first) = save(&db, "No emojis", "m1", 30).await;
        let (_, second) = save(&db, "No emojis", "m2", 20).await;
        let changed = db.end_team_rule(&r.id, Ended::Undone, "Undone.").await.unwrap().unwrap();
        assert_eq!(changed.iter().map(|m| &m.id).collect::<Vec<_>>(), [&first.id, &second.id]);
        for m in &changed {
            let meta: Value = serde_json::from_str(m.meta.as_deref().unwrap()).unwrap();
            assert_eq!((m.text.as_str(), &meta["state"], &meta["rule_id"]), ("Undone.", &json!("undone"), &json!(r.id)));
            assert!(meta["ended_at"].is_string());
        }
        assert!(db.end_team_rule(&r.id, Ended::Removed, "again").await.unwrap().is_none(), "it ends once");
        assert!(db.team_rules("tr-team").await.unwrap().is_empty());
        assert_eq!(db.ended_team_rules("tr-team").await.unwrap().len(), 1);

        let (new, _) = save(&db, "No emojis", "m3", 0).await;
        assert_ne!(new.id, r.id);
        assert!(db.ended_team_rules("tr-team").await.unwrap().is_empty(), "it holds again");
        // Written before the person took one back: no rule, whatever it says. Nor the message it came from
        for (message, minutes_ago, back) in [("m-older", 5, true), ("m2", 0, true), ("m-new", 0, false)] {
            let late = db.save_team_rule(&rule("Nothing on Fridays", message, minutes_ago), |_| false, line("late")).await.unwrap();
            assert_eq!(matches!(late, Saved::TakenBack), back, "{message}");
        }
        db.end_team_rule(&new.id, Ended::Removed, "Removed.").await.unwrap().unwrap();
        let ended = db.ended_team_rules("tr-team").await.unwrap();
        assert_eq!(ended.iter().map(|e| &e.id).collect::<Vec<_>>(), [&new.id], "named once");
    }

    #[tokio::test]
    async fn the_thirty_first_rule_is_not_saved_and_no_line_is_left() {
        let (_tmp, db) = db().await;
        for i in 0..MAX_RULES {
            save(&db, &format!("Rule {i}"), &format!("m{i}"), 100 - i).await;
        }
        assert!(matches!(db.save_team_rule(&rule("One more", "m-more", 0), |_| true, line("One more")).await.unwrap(), Saved::Full));
        let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM messages WHERE text = 'One more'").fetch_one(&db.pool).await.unwrap();
        assert_eq!((n, db.team_rules("tr-team").await.unwrap().len() as i64), (0, MAX_RULES));
        // One that holds already can still be said again
        save(&db, "Rule 3", "m-again", 0).await;
    }

    #[tokio::test]
    async fn the_rules_go_with_their_team() {
        let (_tmp, db) = db().await;
        let (r, _) = save(&db, "No emojis", "m1", 0).await;
        assert_eq!(db.bots_of_team("tr-team").await.unwrap(), ["tr-finn", "tr-wren"]);
        db.delete_team("tr-team").await.unwrap();
        assert!(db.team_rule(&r.id).await.unwrap().is_none());
        assert!(matches!(db.save_team_rule(&rule("No emojis", "m2", 0), |_| true, line("x")).await.unwrap(), Saved::Not));
    }
}
