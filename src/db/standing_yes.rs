//! yes-once-for-the-same-update: what is stored about a question that asks to update something
//! already public, and the person's standing yes to its next updates.
//!
//! - On `questions`: what the bot said it updates (`update_name`, `update_address`, `update_yes`,
//!   `update_tests`), where that counts (`update_scope`: a [`Who`]), what became of it
//!   (`standing`, below) and whose standing yes it made or used (`standing_by`: a [`Who`]).
//! - The standing yes is a row of kind [`KIND`] in the two "Always allow" tables
//!   (`super::always_allowed`), with the thing's name in `label`. It allows no tool: the broker
//!   never loads it, and only `crate::server::standing_yes` reads it to answer a question.
//!
//! `standing` is [`YES`] (the person tapped the bot's own yes in kwant), [`GIVEN`] (they tapped
//! "Yes, and don't ask again"), [`USED`] (kwant answered from the standing yes), [`ASIDE`] (asked
//! in a turn that never counts) or `NULL` (anything else). All columns may be empty, so an older
//! kwant starts on the same database.

use super::always_allowed::TEAMS_OF_BOT;
use super::models::{Message, MessageExtra, NewMessage};
use super::questions::{Question, QuestionPlace, QuestionReason};
use super::{Database, DbError};
use chrono::{DateTime, Duration, Utc};
use sqlx::FromRow;
use uuid::Uuid;

/// The kind of a standing yes in the "Always allow" tables. Not one of `risk_key::KINDS`: those
/// let a tool run.
pub const KIND: &str = "update";
/// The tool whose card it was given on.
const TOOL: &str = "ask_user";

pub const YES: &str = "yes";
pub const GIVEN: &str = "given";
pub const USED: &str = "used";
pub const ASIDE: &str = "aside";

/// Most times kwant answers for one address in 24 hours; the next question gets its card.
pub const MAX_USES: i64 = 5;
/// How long a standing yes holds after the tap; then the person is asked again.
pub const LASTS_DAYS: i64 = 30;
/// How long after a yes an approval card counts as having come with that update.
const CARD_WINDOW_MINUTES: i64 = 60;
/// Most closed questions read to count the yeses in a row.
const COUNTED: i64 = 100;

/// Whom a standing yes covers: every bot in a team, or one bot in all its chats.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Who {
    Team(String),
    Bot(String),
}

impl Who {
    /// As `questions.update_scope` and `questions.standing_by` keep it.
    pub fn key(&self) -> String {
        match self {
            Who::Team(id) => format!("team:{id}"),
            Who::Bot(id) => format!("bot:{id}"),
        }
    }

    pub fn is_team(&self) -> bool {
        matches!(self, Who::Team(_))
    }
}

/// What a question says it updates, as saved with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewUpdate {
    pub name: String,
    /// Cleaned (`crate::server::standing_yes::clean_address`).
    pub address: String,
    pub yes_choice: i64,
    pub tests: String,
    /// Where its answer counts; `None` when that couldn't be read.
    pub scope: Option<Who>,
    /// Asked in a turn whose answers never count.
    pub aside: bool,
}

/// The same, read back.
#[derive(Debug, Clone, FromRow, PartialEq, Eq)]
pub struct AskedUpdate {
    pub update_name: String,
    pub update_address: String,
    pub update_yes: i64,
    pub update_tests: String,
    pub update_scope: Option<String>,
    pub standing: Option<String>,
}

/// A standing yes that covers a bot now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StandingYes {
    pub who: Who,
    /// The team's or the bot's name.
    pub covers: String,
    /// What the person allowed updates of, in the words of the card they tapped.
    pub name: String,
    pub address: String,
    pub since: DateTime<Utc>,
}

impl StandingYes {
    /// When it ends by itself.
    pub fn until(&self) -> DateTime<Utc> {
        ends(self.since)
    }
}

/// When a standing yes given at `since` ends by itself.
pub fn ends(since: DateTime<Utc>) -> DateTime<Utc> {
    since + Duration::days(LASTS_DAYS)
}

/// A standing yes given before this has ended.
pub(super) fn ended_before(now: DateTime<Utc>) -> DateTime<Utc> {
    now - Duration::days(LASTS_DAYS)
}

/// The bot's own yes choice, tapped by the person in kwant.
#[derive(Debug, Clone)]
pub struct Tap {
    /// With "don't ask again": the standing yes to save, and what the card shows of it.
    pub given: Option<(StandingYes, serde_json::Value)>,
}

impl Database {
    pub(super) async fn migrate_standing_yes(&self) -> Result<(), DbError> {
        // Each fails harmlessly once its column exists
        for col in ["update_name TEXT", "update_address TEXT", "update_yes INTEGER", "update_tests TEXT", "update_scope TEXT", "standing TEXT", "standing_by TEXT"] {
            let _ = sqlx::query(&format!("ALTER TABLE questions ADD COLUMN {col}")).execute(&self.pool).await;
        }
        for table in ["always_allowed_risks", "always_allowed_team_risks"] {
            let _ = sqlx::query(&format!("ALTER TABLE {table} ADD COLUMN label TEXT")).execute(&self.pool).await;
        }
        sqlx::query("CREATE INDEX IF NOT EXISTS questions_by_update ON questions (update_address) WHERE update_address IS NOT NULL").execute(&self.pool).await?;
        Ok(())
    }

    /// What question `id` said it updates; `None` for any other question.
    pub async fn asked_update(&self, id: &str) -> Result<Option<AskedUpdate>, DbError> {
        Ok(sqlx::query_as(
            "SELECT update_name, update_address, update_yes, update_tests, update_scope, standing FROM questions \
             WHERE id = ? AND update_address IS NOT NULL",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Whether kwant answered question `id` from a standing yes, and not the person.
    pub async fn answered_by_kwant(&self, id: &str) -> Result<bool, DbError> {
        Ok(self.asked_update(id).await?.is_some_and(|u| u.standing.as_deref() == Some(USED)))
    }

    /// The standing yes to updates of `address` that covers `kwant_id` now: its team's (any team
    /// it is in at this moment), else its own. One that ended covers nobody.
    pub async fn standing_yes_for(&self, kwant_id: &str, address: &str) -> Result<Option<StandingYes>, DbError> {
        type Row = (String, String, String, Option<String>, DateTime<Utc>);
        let sql = format!(
            "SELECT 'team' AS scope, g.team_id AS who, t.name AS covers, g.label AS label, g.created_at AS created_at \
             FROM always_allowed_team_risks g JOIN teams t ON t.id = g.team_id \
             WHERE g.kind = ?3 AND g.value = ?2 AND julianday(g.created_at) > julianday(?4) AND g.team_id IN ({TEAMS_OF_BOT}) \
             UNION ALL \
             SELECT 'bot', g.kwant_id, k.name, g.label, g.created_at FROM always_allowed_risks g JOIN kwants k ON k.id = g.kwant_id \
             WHERE g.kind = ?3 AND g.value = ?2 AND julianday(g.created_at) > julianday(?4) AND g.kwant_id = ?1 \
             ORDER BY scope DESC, created_at LIMIT 1"
        );
        let row: Option<Row> = sqlx::query_as(&sql).bind(kwant_id).bind(address).bind(KIND).bind(ended_before(Utc::now())).fetch_optional(&self.pool).await?;
        Ok(row.map(|(scope, id, covers, label, since)| StandingYes {
            who: if scope == "team" { Who::Team(id) } else { Who::Bot(id) },
            covers,
            name: label.unwrap_or_else(|| address.to_string()),
            address: address.to_string(),
            since,
        }))
    }

    /// When the person said each of the yeses in a row to updates of `address` in `scope`, newest
    /// first: the closed questions from the newest back, up to the first that isn't a tapped yes.
    pub async fn yeses_in_a_row(&self, scope: &Who, address: &str) -> Result<Vec<DateTime<Utc>>, DbError> {
        let rows: Vec<(Option<String>, Option<DateTime<Utc>>)> = sqlx::query_as(
            "SELECT standing, answered_at FROM questions WHERE update_address = ? AND update_scope = ? AND status != 'open' \
             ORDER BY julianday(COALESCE(answered_at, created_at)) DESC, rowid DESC LIMIT ?",
        )
        .bind(address)
        .bind(scope.key())
        .bind(COUNTED)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map_while(|(standing, at)| at.filter(|_| standing.as_deref() == Some(YES))).collect())
    }

    /// Whether a bot of `scope` had an approval card the person answered (Allow once or No) in the
    /// hour after `yes`: then "don't ask again" wouldn't be true.
    pub async fn card_came_after(&self, scope: &Who, yes: DateTime<Utc>) -> Result<bool, DbError> {
        let (bots, id) = match scope {
            Who::Bot(id) => ("SELECT ?1", id),
            Who::Team(id) => (
                "SELECT lead_kwant_id FROM teams WHERE id = ?1 UNION SELECT m.value FROM teams t, \
                 json_each(CASE WHEN json_valid(t.member_kwants) THEN t.member_kwants ELSE '[]' END) m WHERE t.id = ?1",
                id,
            ),
        };
        let sql = format!(
            "SELECT COUNT(*) FROM approvals WHERE status IN ('allowed_once', 'denied') AND kwant_id IN ({bots}) \
             AND julianday(created_at) >= julianday(?2) AND julianday(created_at) <= julianday(?3)"
        );
        // `created_at` is in whole seconds: one in the yes's own second counts
        let (n,): (i64,) = sqlx::query_as(&sql)
            .bind(id)
            .bind(yes - Duration::seconds(1))
            .bind(yes + Duration::minutes(CARD_WINDOW_MINUTES))
            .fetch_one(&self.pool)
            .await?;
        Ok(n > 0)
    }

    /// How kwant's own checks (not a review, not the person's) on the tasks `kwant_id` works on
    /// stand, of those that failed or didn't finish: `outcome_checks.status`. One that hasn't been
    /// started says nothing yet.
    pub async fn own_checks_not_passed(&self, kwant_id: &str, turn_id: Option<&str>) -> Result<Vec<String>, DbError> {
        let kinds = super::missions::KWANT_CHECK_KINDS.map(|k| format!("'{k}'")).join(", ");
        let sql = format!(
            "SELECT DISTINCT c.status FROM outcome_checks c JOIN agent_claims a ON a.task_id = c.task_id \
             WHERE a.kwant_id = ?1 AND (a.released_at IS NULL OR (?2 IS NOT NULL AND a.turn_id = ?2)) \
             AND c.kind IN ({kinds}) AND c.status IN ('failed', 'error', 'running', 'waiting')"
        );
        let rows: Vec<(String,)> = sqlx::query_as(&sql).bind(kwant_id).bind(turn_id).fetch_all(&self.pool).await?;
        Ok(rows.into_iter().map(|(s,)| s).collect())
    }

    /// How often kwant answered from this standing yes in the last 24 hours.
    pub async fn standing_yes_uses(&self, yes: &StandingYes, now: DateTime<Utc>) -> Result<i64, DbError> {
        let (n,): (i64,) = sqlx::query_as(&format!("SELECT {USES}"))
            .bind(yes.who.key())
            .bind(&yes.address)
            .bind(now - Duration::hours(24))
            .fetch_one(&self.pool)
            .await?;
        Ok(n)
    }

    /// Saves a question kwant answers from standing yes `yes`, answered from the start, with the
    /// chat's line about it (`line`, from the question's id), in one transaction. `None`, and
    /// nothing saved, when at this moment the standing yes no longer covers the bot, has ended or was
    /// used [`MAX_USES`] times in 24 hours. All of it is judged by the INSERT itself, so of two bots
    /// asking at once only one gets the last use.
    pub async fn create_used_question(
        &self,
        place: &QuestionPlace,
        (question, choices): (&str, &[String]),
        reason: QuestionReason<'_>,
        update: &NewUpdate,
        yes: &StandingYes,
        line: impl FnOnce(&str) -> (NewMessage, MessageExtra),
    ) -> Result<Option<(Question, Message)>, DbError> {
        let Some(answer) = usize::try_from(update.yes_choice).ok().and_then(|i| choices.get(i)) else { return Ok(None) };
        let (id, now) = (Uuid::new_v4().to_string(), Utc::now());
        let still = match &yes.who {
            Who::Team(_) => format!("SELECT 1 FROM always_allowed_team_risks WHERE kind = '{KIND}' AND value = ?2 AND julianday(created_at) > julianday(?20) AND 'team:' || team_id = ?1 AND team_id IN ({})", TEAMS_OF_BOT.replace("?1", "?4")),
            Who::Bot(_) => format!("SELECT 1 FROM always_allowed_risks WHERE kind = '{KIND}' AND value = ?2 AND julianday(created_at) > julianday(?20) AND 'bot:' || kwant_id = ?1 AND kwant_id = ?4"),
        };
        let sql = format!(
            "INSERT INTO questions (id, kwant_id, channel_id, direct_kwant_id, thread_id, turn_id, question, choices, why_you, checked, status, answer, \
             created_at, answered_at, update_name, update_address, update_yes, update_tests, update_scope, standing, standing_by) \
             SELECT ?5, ?4, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, 'answered', ?14, ?15, ?15, ?16, ?2, ?17, ?18, ?19, '{USED}', ?1 \
             WHERE EXISTS ({still}) AND {USES} < {MAX_USES}"
        );
        let mut tx = self.pool.begin().await?;
        let added = sqlx::query(&sql)
            .bind(yes.who.key())
            .bind(&update.address)
            .bind(now - Duration::hours(24))
            .bind(&place.kwant_id)
            .bind(&id)
            .bind(&place.channel_id)
            .bind(&place.direct_kwant_id)
            .bind(&place.thread_id)
            .bind(&place.turn_id)
            .bind(question)
            .bind(serde_json::to_string(choices).unwrap_or_else(|_| "[]".into()))
            .bind(reason.why_you)
            .bind(reason.checked)
            .bind(answer)
            .bind(now)
            .bind(&update.name)
            .bind(update.yes_choice)
            .bind(&update.tests)
            .bind(update.scope.as_ref().map(Who::key))
            .bind(ended_before(now))
            .execute(&mut *tx)
            .await?;
        if added.rows_affected() == 0 {
            return Ok(None);
        }
        let (msg, extra) = line(&id);
        let saved = super::insert_message_on(&mut tx, &msg, &extra).await?;
        sqlx::query("UPDATE questions SET message_id = ? WHERE id = ?").bind(&saved.id).bind(&id).execute(&mut *tx).await?;
        let q = sqlx::query_as::<_, Question>("SELECT * FROM questions WHERE id = ?").bind(&id).fetch_one(&mut *tx).await?;
        tx.commit().await?;
        Ok(Some((q, saved)))
    }

    /// Closes open question `id` with the bot's own yes choice `answer`, which the person tapped,
    /// and saves the standing yes that came with the tap in the same transaction: both or neither.
    /// False when nothing was saved: it wasn't open any more, or the standing yes can't be kept
    /// (the bot is no longer in that team).
    pub async fn close_question_tapped(&self, id: &str, answer: &str, tap: &Tap) -> Result<bool, DbError> {
        let now = Utc::now();
        let mark = if tap.given.is_some() { GIVEN } else { YES };
        let mut tx = self.pool.begin().await?;
        // One asked in a turn that never counts stays so, and can't carry a standing yes
        let closed = sqlx::query(
            "UPDATE questions SET status = 'answered', answer = ?1, answered_at = ?2, closed_reason = NULL, standing = COALESCE(standing, ?3), standing_by = ?4 \
             WHERE id = ?5 AND status = 'open' AND (?4 IS NULL OR standing IS NULL)",
        )
        .bind(answer)
        .bind(now)
        .bind(mark)
        .bind(tap.given.as_ref().map(|(yes, _)| yes.who.key()))
        .bind(id)
        .execute(&mut *tx)
        .await?;
        if closed.rows_affected() == 0 {
            return Ok(false);
        }
        if let Some((yes, card)) = &tap.given {
            let (sql, who) = match &yes.who {
                Who::Team(team) => (
                    format!(
                        "INSERT INTO always_allowed_team_risks (team_id, kind, value, tool_name, created_at, label) \
                         SELECT t.id, ?3, ?4, ?5, ?6, ?7 FROM teams t WHERE t.id = ?2 AND t.id IN ({}) \
                         ON CONFLICT (team_id, kind, value) {RENEW}",
                        TEAMS_OF_BOT.replace("?1", "(SELECT kwant_id FROM questions WHERE id = ?1)")
                    ),
                    team,
                ),
                Who::Bot(bot) => (
                    format!(
                        "INSERT INTO always_allowed_risks (kwant_id, kind, value, tool_name, created_at, label) \
                         SELECT k.id, ?3, ?4, ?5, ?6, ?7 FROM kwants k WHERE k.id = ?2 AND k.id = (SELECT kwant_id FROM questions WHERE id = ?1) \
                         ON CONFLICT (kwant_id, kind, value) {RENEW}"
                    ),
                    bot,
                ),
            };
            let saved = sqlx::query(&sql).bind(id).bind(who).bind(KIND).bind(&yes.address).bind(TOOL).bind(yes.since).bind(&yes.name).bind(ended_before(yes.since)).execute(&mut *tx).await?;
            // Not saved: someone else's yes for it just landed, or the bot left the team. Dropping
            // the transaction leaves the question open
            if saved.rows_affected() == 0 {
                return Ok(false);
            }
            sqlx::query(
                "UPDATE messages SET meta = json_set(meta, '$.standing', json(?1)) \
                 WHERE id = (SELECT message_id FROM questions WHERE id = ?2) AND json_valid(meta)",
            )
            .bind(card.to_string())
            .bind(id)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(true)
    }

    /// Whether `kwant_id` asked a question that made or used `who`'s standing yes to `address`: its
    /// line in the chat can take it back, also after the bot left the team.
    pub async fn has_line_of(&self, kwant_id: &str, who: &Who, address: &str) -> Result<bool, DbError> {
        let (n,): (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM questions WHERE kwant_id = ? AND update_address = ? AND standing_by = ? AND standing IN ('given', 'used')",
        )
        .bind(kwant_id)
        .bind(address)
        .bind(who.key())
        .fetch_one(&self.pool)
        .await?;
        Ok(n > 0)
    }

    /// `who`'s standing yes to `address` was taken back: every line and closed card about it says
    /// so from now on. The messages that changed, oldest first.
    pub async fn mark_taken_back(&self, who: &Who, address: &str) -> Result<Vec<Message>, DbError> {
        let ids: Vec<(String,)> = sqlx::query_as(
            "UPDATE messages SET meta = json_set(meta, '$.standing.taken_back', json('true')) \
             WHERE id IN (SELECT message_id FROM questions WHERE update_address = ?1 AND standing_by = ?2 AND standing IN ('given', 'used')) \
             AND json_valid(meta) AND json_extract(meta, '$.standing.taken_back') = 0 RETURNING id",
        )
        .bind(address)
        .bind(who.key())
        .fetch_all(&self.pool)
        .await?;
        let mut out = Vec::new();
        for (id,) in ids {
            out.extend(self.get_message(&id).await?);
        }
        out.sort_by_key(|m| m.created_at);
        Ok(out)
    }
}

/// A new standing yes takes the place of one that has ended (before `?8`), never of one that holds.
const RENEW: &str = "DO UPDATE SET created_at = excluded.created_at, label = excluded.label, tool_name = excluded.tool_name \
    WHERE julianday(created_at) <= julianday(?8)";

/// How often the standing yes of `?1` ([`Who::key`]) to address `?2` was used since `?3`.
const USES: &str = "(SELECT COUNT(*) FROM questions WHERE standing = 'used' AND standing_by = ?1 AND update_address = ?2 AND julianday(created_at) > julianday(?3))";

/// Saves what question `id` says it updates, in the transaction that makes the question.
pub(super) async fn save_update(conn: &mut sqlx::SqliteConnection, id: &str, update: &NewUpdate) -> Result<(), DbError> {
    sqlx::query("UPDATE questions SET update_name = ?, update_address = ?, update_yes = ?, update_tests = ?, update_scope = ?, standing = ? WHERE id = ?")
        .bind(&update.name)
        .bind(&update.address)
        .bind(update.yes_choice)
        .bind(&update.tests)
        .bind(update.scope.as_ref().map(Who::key))
        .bind(update.aside.then_some(ASIDE))
        .bind(id)
        .execute(conn)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const GAME: &str = "skyharbor.example";

    async fn db() -> (tempfile::TempDir, Database) {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        for (id, name) in [("ys-finn", "Finn"), ("ys-wren", "Wren"), ("ys-poppy", "Poppy")] {
            sqlx::query("INSERT INTO kwants (id, name, title, persona_prompt, soul, avatar_sprite, driver_type, preferred_model) VALUES (?, ?, 't', 'p', '', 's', 'api', 'auto')")
                .bind(id)
                .bind(name)
                .execute(&db.pool)
                .await
                .unwrap();
        }
        sqlx::query("INSERT INTO teams (id, name, lead_kwant_id, member_kwants) VALUES ('ys-team', 'Game Studio', 'ys-finn', '[\"ys-finn\",\"ys-wren\"]')").execute(&db.pool).await.unwrap();
        (tmp, db)
    }

    fn team() -> Who {
        Who::Team("ys-team".into())
    }

    fn update(scope: Who) -> NewUpdate {
        NewUpdate { name: "Sky Harbor".into(), address: GAME.into(), yes_choice: 0, tests: "passed".into(), scope: Some(scope), aside: false }
    }

    fn standing(who: Who) -> StandingYes {
        StandingYes { who, covers: "Game Studio".into(), name: "Sky Harbor".into(), address: GAME.into(), since: Utc::now() }
    }

    fn choices() -> Vec<String> {
        vec!["Yes, update it".into(), "Not yet".into()]
    }

    fn message(meta: serde_json::Value) -> (NewMessage, MessageExtra) {
        let msg = NewMessage {
            channel_id: None,
            direct_kwant_id: Some("ys-finn".into()),
            sender_role: "system".into(),
            sender_id: "kwnt".into(),
            text: "line".into(),
            reasoning_content: None,
            tool_calls: None,
            tokens_used: 0,
        };
        (msg, MessageExtra { thread_id: None, meta: Some(meta) })
    }

    async fn ask(db: &Database, bot: &str, update: &NewUpdate) -> String {
        let place = QuestionPlace { kwant_id: bot.into(), direct_kwant_id: Some(bot.into()), ..Default::default() };
        let reason = QuestionReason { why_you: Some("outside"), checked: Some("x") };
        let card = |_: &Question| Some(message(json!({"kind": "ask_user", "offer": {}})));
        db.create_question_on_update(&place, "Update it?", &choices(), reason, Some(update), card).await.unwrap().0.id
    }

    async fn yes(db: &Database, bot: &str) {
        let q = ask(db, bot, &update(team())).await;
        assert!(db.close_question_tapped(&q, "Yes, update it", &Tap { given: None }).await.unwrap());
    }

    async fn give(db: &Database, bot: &str, who: Who) -> bool {
        let q = ask(db, bot, &update(team())).await;
        let tap = Tap { given: Some((standing(who), json!({"id": "row", "taken_back": false}))) };
        let saved = db.close_question_tapped(&q, "Yes, update it", &tap).await.unwrap();
        assert_eq!(db.get_question(&q).await.unwrap().unwrap().status, if saved { "answered" } else { "open" }, "both or neither");
        saved
    }

    async fn used(db: &Database, bot: &str, who: Who) -> Option<Question> {
        let place = QuestionPlace { kwant_id: bot.into(), direct_kwant_id: Some(bot.into()), ..Default::default() };
        let line = |id: &str| message(json!({"kind": "standing_yes_used", "question_id": id, "standing": {"taken_back": false}}));
        let reason = QuestionReason { why_you: Some("outside"), checked: None };
        db.create_used_question(&place, ("Update it?", &choices()), reason, &update(team()), &standing(who), line).await.unwrap().map(|(q, _)| q)
    }

    async fn count(db: &Database) -> usize {
        db.yeses_in_a_row(&team(), GAME).await.unwrap().len()
    }

    #[tokio::test]
    async fn only_tapped_yeses_in_a_row_count() {
        let (_tmp, db) = db().await;
        yes(&db, "ys-finn").await;
        yes(&db, "ys-wren").await;
        assert_eq!(count(&db).await, 2, "two bots of one team");
        let open = ask(&db, "ys-finn", &update(team())).await;
        assert_eq!(count(&db).await, 2, "an open question says nothing yet");
        // Another address, and the same address elsewhere
        let other = NewUpdate { address: "skyharbor.example/blog".into(), ..update(team()) };
        ask(&db, "ys-finn", &other).await;
        assert!(db.yeses_in_a_row(&team(), &other.address).await.unwrap().is_empty());
        assert!(db.yeses_in_a_row(&Who::Bot("ys-finn".into()), GAME).await.unwrap().is_empty());
        // The same words typed, sent from Telegram or sorted by a bot: closed without a tap
        assert!(db.close_question(&open, "answered", Some("Yes, update it")).await.unwrap());
        assert_eq!(count(&db).await, 0);
        yes(&db, "ys-finn").await;
        assert_eq!(count(&db).await, 1, "counted from there");
        let skipped = ask(&db, "ys-finn", &update(team())).await;
        assert!(db.close_question(&skipped, "cancelled", None).await.unwrap());
        assert_eq!(count(&db).await, 0, "skipped");
        // Asked in a turn that never counts: not even a tap on it does
        yes(&db, "ys-finn").await;
        let aside = ask(&db, "ys-finn", &NewUpdate { aside: true, ..update(team()) }).await;
        let given = Tap { given: Some((standing(team()), json!({}))) };
        assert!(!db.close_question_tapped(&aside, "Yes, update it", &given).await.unwrap(), "and it can't carry a standing yes");
        assert!(db.close_question_tapped(&aside, "Yes, update it", &Tap { given: None }).await.unwrap());
        assert_eq!(count(&db).await, 0);
    }

    #[tokio::test]
    async fn a_standing_yes_covers_who_is_in_the_team_now() {
        let (_tmp, db) = db().await;
        assert!(give(&db, "ys-finn", team()).await);
        assert_eq!(count(&db).await, 0, "the count starts again after it");
        for (bot, covered) in [("ys-finn", true), ("ys-wren", true), ("ys-poppy", false)] {
            assert_eq!(db.standing_yes_for(bot, GAME).await.unwrap().is_some(), covered, "{bot}");
            assert_eq!(used(&db, bot, team()).await.is_some(), covered, "{bot}");
        }
        let got = db.standing_yes_for("ys-wren", GAME).await.unwrap().unwrap();
        assert_eq!((got.who, got.covers.as_str(), got.name.as_str()), (team(), "Game Studio", "Sky Harbor"));
        assert!(db.standing_yes_for("ys-finn", "skyharbor.example/blog").await.unwrap().is_none());
        // Poppy joins, Wren leaves
        sqlx::query("UPDATE teams SET member_kwants = '[\"ys-finn\",\"ys-poppy\"]' WHERE id = 'ys-team'").execute(&db.pool).await.unwrap();
        assert!(used(&db, "ys-poppy", team()).await.is_some());
        assert!(db.standing_yes_for("ys-wren", GAME).await.unwrap().is_none());
        assert!(used(&db, "ys-wren", team()).await.is_none(), "checked again when it is saved");
        assert!(db.has_line_of("ys-wren", &team(), GAME).await.unwrap(), "but its line can still take it back");
        // It lets no tool run: the broker doesn't even read it
        assert!(give(&db, "ys-poppy", Who::Bot("ys-poppy".into())).await);
        assert!(db.all_bot_wide_allowed().await.unwrap().is_empty());
        assert_eq!(db.list_bot_wide_allowed("ys-poppy").await.unwrap()[0].label.as_deref(), Some("Sky Harbor"));
        assert_eq!(db.standing_yes_for("ys-poppy", GAME).await.unwrap().unwrap().who, team(), "the team's comes first");
    }

    #[tokio::test]
    async fn the_answer_and_the_standing_yes_are_saved_together_or_not_at_all() {
        let (_tmp, db) = db().await;
        assert!(!give(&db, "ys-poppy", team()).await, "a bot outside the team");
        assert!(!give(&db, "ys-finn", Who::Bot("ys-wren".into())).await, "for another bot");
        assert!(!give(&db, "ys-finn", Who::Team("gone".into())).await);
        assert!(give(&db, "ys-finn", team()).await);
        assert!(!give(&db, "ys-wren", team()).await, "there is one already");
        assert_eq!(db.list_team_wide_allowed("ys-finn").await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_used_question_is_never_open_and_five_a_day_is_the_most() {
        let (_tmp, db) = db().await;
        assert!(used(&db, "ys-finn", team()).await.is_none(), "no standing yes, nothing saved");
        assert!(give(&db, "ys-finn", team()).await);
        let q = used(&db, "ys-finn", team()).await.unwrap();
        assert_eq!((q.status.as_str(), q.answer.as_deref(), q.why_you.as_deref()), ("answered", Some("Yes, update it"), Some("outside")));
        assert!(q.answered_at.is_some() && q.message_id.is_some() && q.answered_via.is_none());
        for _ in 1..MAX_USES {
            assert!(used(&db, "ys-wren", team()).await.is_some());
        }
        let yes = db.standing_yes_for("ys-finn", GAME).await.unwrap().unwrap();
        assert_eq!(db.standing_yes_uses(&yes, Utc::now()).await.unwrap(), 5, "the team's bots share the five");
        assert!(used(&db, "ys-finn", team()).await.is_none(), "the 6th");
        sqlx::query("UPDATE questions SET created_at = ? WHERE id = ?").bind(Utc::now() - Duration::hours(25)).bind(&q.id).execute(&db.pool).await.unwrap();
        assert!(used(&db, "ys-finn", team()).await.is_some(), "a day later one is free again");
        assert!(db.list_questions(Some("open"), None, None).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn two_bots_at_once_cant_both_take_the_last_use() {
        let (_tmp, db) = db().await;
        assert!(give(&db, "ys-finn", team()).await);
        for _ in 1..MAX_USES {
            assert!(used(&db, "ys-finn", team()).await.is_some());
        }
        let ask = |bot: &'static str| {
            let db = db.clone();
            tokio::spawn(async move { used(&db, bot, team()).await.is_some() })
        };
        let all = [ask("ys-finn"), ask("ys-wren"), ask("ys-finn"), ask("ys-wren")];
        let mut went = 0;
        for one in all {
            went += usize::from(one.await.unwrap());
        }
        assert_eq!(went, 1);
    }

    #[tokio::test]
    async fn it_ends_thirty_days_after_the_tap_and_can_be_given_again() {
        let (_tmp, db) = db().await;
        for (who, table, bot) in [(team(), "always_allowed_team_risks", "ys-wren"), (Who::Bot("ys-poppy".into()), "always_allowed_risks", "ys-poppy")] {
            let asker = if who.is_team() { "ys-finn" } else { bot };
            assert!(give(&db, asker, who.clone()).await);
            let given = |ago: Duration| {
                let (pool, sql) = (db.pool.clone(), format!("UPDATE {table} SET created_at = ?"));
                async move { sqlx::query(&sql).bind(Utc::now() - ago).execute(&pool).await.unwrap() }
            };
            given(Duration::days(30) - Duration::minutes(1)).await;
            assert!(db.standing_yes_for(bot, GAME).await.unwrap().is_some());
            assert!(used(&db, bot, who.clone()).await.is_some(), "the last minute");
            given(Duration::days(30) + Duration::seconds(1)).await;
            assert!(db.standing_yes_for(bot, GAME).await.unwrap().is_none());
            assert!(used(&db, bot, who.clone()).await.is_none(), "judged again when it is saved");
            assert!(db.list_team_wide_allowed(bot).await.unwrap().is_empty() && db.list_bot_wide_allowed(bot).await.unwrap().is_empty(), "nor listed");
            // The row is still there, and a new tap starts 30 new days
            assert!(give(&db, asker, who.clone()).await);
            let again = db.standing_yes_for(bot, GAME).await.unwrap().unwrap();
            assert!(again.until() > Utc::now() + Duration::days(29));
            assert!(!give(&db, asker, who.clone()).await, "one that holds is never replaced");
            sqlx::query(&format!("DELETE FROM {table}")).execute(&db.pool).await.unwrap();
        }
    }

    #[tokio::test]
    async fn taking_it_back_shows_on_every_line_and_starts_the_count_at_zero() {
        let (_tmp, db) = db().await;
        yes(&db, "ys-finn").await;
        yes(&db, "ys-finn").await;
        assert!(give(&db, "ys-finn", team()).await);
        used(&db, "ys-wren", team()).await.unwrap();
        assert!(db.delete_team_wide_allowed("ys-team", KIND, GAME).await.unwrap());
        assert!(db.mark_taken_back(&Who::Bot("ys-finn".into()), GAME).await.unwrap().is_empty(), "not another's");
        let changed = db.mark_taken_back(&team(), GAME).await.unwrap();
        assert_eq!(changed.len(), 2, "the closed card and the line");
        for m in &changed {
            let meta: serde_json::Value = serde_json::from_str(m.meta.as_deref().unwrap()).unwrap();
            assert_eq!(meta["standing"]["taken_back"], true, "{meta}");
        }
        assert!(db.mark_taken_back(&team(), GAME).await.unwrap().is_empty(), "once");
        assert!(used(&db, "ys-finn", team()).await.is_none());
        assert_eq!(count(&db).await, 0);
        yes(&db, "ys-finn").await;
        assert_eq!(count(&db).await, 1);
    }

    #[tokio::test]
    async fn an_approval_card_the_person_answered_in_the_hour_after_counts() {
        let (_tmp, db) = db().await;
        let yes = Utc::now() - Duration::hours(3);
        let add = |id: &'static str, bot: &'static str, status: &'static str, after: i64| {
            let (pool, at) = (db.pool.clone(), (yes + Duration::minutes(after)).format("%Y-%m-%d %H:%M:%S").to_string());
            async move {
                sqlx::query("INSERT INTO approvals (id, turn_id, kwant_id, tool_name, parameters, status, created_at) VALUES (?, 't', ?, 'Bash', '{}', ?, ?)")
                    .bind(id)
                    .bind(bot)
                    .bind(status)
                    .bind(at)
                    .execute(&pool)
                    .await
                    .unwrap();
            }
        };
        add("1", "ys-finn", "auto_allowed", 5).await;
        add("2", "ys-finn", "allowed_once", 61).await;
        add("3", "ys-finn", "allowed_once", -5).await;
        add("4", "ys-poppy", "denied", 5).await;
        assert!(!db.card_came_after(&team(), yes).await.unwrap(), "ran by itself, too late, before, another bot");
        assert!(db.card_came_after(&Who::Bot("ys-poppy".into()), yes).await.unwrap());
        add("5", "ys-wren", "allowed_once", 40).await;
        assert!(db.card_came_after(&team(), yes).await.unwrap(), "a teammate's");
        assert!(!db.card_came_after(&Who::Bot("ys-finn".into()), yes).await.unwrap());
    }

    /// The two tables write their times differently ("2026-12-28 21:25:54" and
    /// "2026-12-28T21:25:54+00:00"): as text, no card of the same day would ever be found.
    #[tokio::test]
    async fn an_approval_is_found_after_a_yes_as_each_table_saves_its_time() {
        let (_tmp, db) = db().await;
        yes(&db, "ys-finn").await;
        sqlx::query("INSERT INTO approvals (id, turn_id, kwant_id, tool_name, parameters, status) VALUES ('a', 't', 'ys-finn', 'Bash', '{}', 'denied')").execute(&db.pool).await.unwrap();
        let (at,): (String,) = sqlx::query_as("SELECT CAST(created_at AS TEXT) FROM approvals").fetch_one(&db.pool).await.unwrap();
        let (yes,): (String,) = sqlx::query_as("SELECT CAST(answered_at AS TEXT) FROM questions").fetch_one(&db.pool).await.unwrap();
        assert!(at.contains(' ') && yes.contains('T'), "{at} {yes}");
        let yeses = db.yeses_in_a_row(&team(), GAME).await.unwrap();
        assert!(db.card_came_after(&team(), yeses[0]).await.unwrap());
    }

    #[tokio::test]
    async fn only_kwants_own_checks_that_failed_or_didnt_finish_are_told() {
        let (_tmp, db) = db().await;
        let mut c = db.pool.acquire().await.unwrap();
        sqlx::query("PRAGMA foreign_keys = OFF").execute(&mut *c).await.unwrap();
        for (task, bot, turn, released) in [("t1", "ys-finn", "now", None), ("t2", "ys-finn", "old", Some(1i64)), ("t3", "ys-wren", "w", None)] {
            sqlx::query("INSERT INTO agent_claims (id, task_id, kwant_id, turn_id, claimed_at, expires_at, released_at) VALUES (?1, ?1, ?2, ?3, 0, 0, ?4)")
                .bind(task)
                .bind(bot)
                .bind(turn)
                .bind(released)
                .execute(&mut *c)
                .await
                .unwrap();
        }
        for (id, task, kind, status) in [
            ("a", "t1", "command", "passed"),
            ("b", "t1", "command", "pending"),
            ("c", "t1", "peer_review", "failed"),
            ("d", "t1", "person", "waiting"),
            ("e", "t2", "command", "failed"),
            ("f", "t3", "command", "failed"),
        ] {
            sqlx::query("INSERT INTO outcome_checks (id, task_id, kind, spec, status, requested_by, created_at) VALUES (?, ?, ?, '{}', ?, 'x', ?)")
                .bind(id)
                .bind(task)
                .bind(kind)
                .bind(status)
                .bind(Utc::now())
                .execute(&mut *c)
                .await
                .unwrap();
        }
        assert!(db.own_checks_not_passed("ys-finn", Some("now")).await.unwrap().is_empty());
        assert_eq!(db.own_checks_not_passed("ys-finn", Some("old")).await.unwrap(), ["failed"], "the task of that turn");
        sqlx::query("UPDATE outcome_checks SET status = 'error' WHERE id = 'b'").execute(&mut *c).await.unwrap();
        assert_eq!(db.own_checks_not_passed("ys-finn", Some("now")).await.unwrap(), ["error"]);
    }
}
