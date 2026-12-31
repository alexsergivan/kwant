//! "Always allow" answers: that bot may use that tool again in that one conversation (a thread,
//! else the channel, else the direct chat) without a card, also after kwnt restarts (25e). The
//! broker keeps them in memory as its fast path and writes each one through to this table; it
//! loads the table once when it starts.
//!
//! Kept in its own table, outside exports and imports (like `approval_modes`), so a bundle can't
//! bring grants with it. A row goes when its bot, thread or channel is deleted (triggers below),
//! or when the person takes it back (`DELETE /api/kwants/:id/always-allowed`).
//!
//! lighter-approvals adds `always_allowed_risks`: bot-wide grants keyed to what a card said was
//! risky (a host, a program, an app's tool), kept and taken back the same way.
//!
//! team-always-allow adds `always_allowed_team_risks`: the same grant, pressed on a card in a team's
//! chat (or a thread of that team), for every bot in that team, also bots that join it later. A bot
//! counts as in the team while it leads it or is one of its members; the row goes with the team.
//!
//! yes-once-for-the-same-update keeps the person's standing yes to updates of one public address in
//! both of these, as kind `update` with its name in `label` (`super::standing_yes`). Those rows are
//! only listed and taken back here: they allow no tool, and the broker doesn't load them.

use super::{Database, DbError};
use chrono::{DateTime, Utc};

const CREATE_ALWAYS_ALLOWED: &str = "CREATE TABLE IF NOT EXISTS always_allowed (
    kwant_id TEXT NOT NULL,
    conversation TEXT NOT NULL,
    tool_name TEXT NOT NULL,
    created_at TIMESTAMP NOT NULL,
    PRIMARY KEY (kwant_id, conversation, tool_name)
)";

/// A deleted bot, thread or channel takes its grants with it, whichever path deleted it. Made
/// again on every start, after every step that can rebuild those tables (and drop the triggers).
const TRIGGERS: [&str; 3] = [
    "CREATE TRIGGER IF NOT EXISTS always_allowed_bot_gone AFTER DELETE ON kwants BEGIN \
        DELETE FROM always_allowed WHERE kwant_id = OLD.id; END",
    "CREATE TRIGGER IF NOT EXISTS always_allowed_thread_gone AFTER DELETE ON threads BEGIN \
        DELETE FROM always_allowed WHERE conversation = OLD.id; END",
    "CREATE TRIGGER IF NOT EXISTS always_allowed_channel_gone AFTER DELETE ON channels BEGIN \
        DELETE FROM always_allowed WHERE conversation = OLD.id; END",
];

/// lighter-approvals: a bot-wide "Always allow", keyed to what its card said was risky (see
/// `mcp::risk_key`): every chat of that bot, not one conversation. Additive; outside exports too.
const CREATE_BOT_WIDE: &str = "CREATE TABLE IF NOT EXISTS always_allowed_risks (
    kwant_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    value TEXT NOT NULL,
    tool_name TEXT NOT NULL,
    created_at TIMESTAMP NOT NULL,
    PRIMARY KEY (kwant_id, kind, value)
)";

const BOT_WIDE_TRIGGER: &str = "CREATE TRIGGER IF NOT EXISTS always_allowed_risks_bot_gone AFTER DELETE ON kwants BEGIN \
    DELETE FROM always_allowed_risks WHERE kwant_id = OLD.id; END";

/// team-always-allow: an "Always allow" pressed on a card in a team's chat, for every bot in that
/// team (its lead and members, read when a call asks, so a bot added later is covered too), keyed
/// like `always_allowed_risks`. Additive; outside exports, like the other two.
const CREATE_TEAM_WIDE: &str = "CREATE TABLE IF NOT EXISTS always_allowed_team_risks (
    team_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    value TEXT NOT NULL,
    tool_name TEXT NOT NULL,
    created_at TIMESTAMP NOT NULL,
    PRIMARY KEY (team_id, kind, value)
)";

const TEAM_WIDE_TRIGGER: &str = "CREATE TRIGGER IF NOT EXISTS always_allowed_team_risks_team_gone AFTER DELETE ON teams BEGIN \
    DELETE FROM always_allowed_team_risks WHERE team_id = OLD.id; END";

/// The teams `?1` is in, by id: it leads them or is one of their members.
pub(super) const TEAMS_OF_BOT: &str = "SELECT t.id FROM teams t WHERE t.lead_kwant_id = ?1 \
    OR EXISTS (SELECT 1 FROM json_each(CASE WHEN json_valid(t.member_kwants) THEN t.member_kwants ELSE '[]' END) m WHERE m.value = ?1)";

/// One team-wide grant, as a member bot's settings list it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct TeamWideAllowed {
    pub team_id: String,
    pub team_name: String,
    /// `host`, `program`, `app_tool` or `prod_floor`.
    pub kind: String,
    pub value: String,
    /// The tool whose card it was answered on.
    pub tool_name: String,
    pub created_at: DateTime<Utc>,
    /// Kind `update` only: what the person calls the thing.
    pub label: Option<String>,
}

/// One bot-wide grant as the bot's settings list it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct BotWideAllowed {
    /// `host`, `program` or `app_tool`.
    pub kind: String,
    pub value: String,
    /// The tool whose card it was answered on.
    pub tool_name: String,
    pub created_at: DateTime<Utc>,
    /// Kind `update` only: what the person calls the thing.
    pub label: Option<String>,
}

/// One grant as the bot's settings list it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct AlwaysAllowed {
    pub tool_name: String,
    /// The thread id, else the channel id, else the bot's id for its direct chat.
    pub conversation: String,
    /// `thread`, `channel` or `direct`; `unknown` for a conversation that no longer exists.
    pub conversation_kind: &'static str,
    /// The thread's title, `#<channel>`, or `your chat`.
    pub conversation_label: String,
    pub created_at: DateTime<Utc>,
}

impl Database {
    pub(super) async fn migrate_always_allowed(&self) -> Result<(), DbError> {
        sqlx::query(CREATE_ALWAYS_ALLOWED).execute(&self.pool).await?;
        sqlx::query(CREATE_BOT_WIDE).execute(&self.pool).await?;
        sqlx::query(CREATE_TEAM_WIDE).execute(&self.pool).await?;
        for sql in TRIGGERS.iter().chain([&BOT_WIDE_TRIGGER, &TEAM_WIDE_TRIGGER]) {
            sqlx::query(sql).execute(&self.pool).await?;
        }
        Ok(())
    }

    /// Stores a bot-wide "Always allow"; a second one for the same key keeps the first one's time.
    pub async fn save_bot_wide_allowed(&self, kwant_id: &str, kind: &str, value: &str, tool_name: &str) -> Result<(), DbError> {
        sqlx::query("INSERT OR IGNORE INTO always_allowed_risks (kwant_id, kind, value, tool_name, created_at) VALUES (?, ?, ?, ?, ?)")
            .bind(kwant_id)
            .bind(kind)
            .bind(value)
            .bind(tool_name)
            .bind(Utc::now())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Every stored bot-wide grant as (bot, kind, value), for the broker's start. Not a
    /// standing yes to updates: it lets no tool run.
    pub async fn all_bot_wide_allowed(&self) -> Result<Vec<(String, String, String)>, DbError> {
        Ok(sqlx::query_as("SELECT kwant_id, kind, value FROM always_allowed_risks WHERE kind != 'update'").fetch_all(&self.pool).await?)
    }

    /// One bot's bot-wide grants, newest first, without a standing yes that has ended.
    pub async fn list_bot_wide_allowed(&self, kwant_id: &str) -> Result<Vec<BotWideAllowed>, DbError> {
        type Row = (String, String, String, DateTime<Utc>, Option<String>);
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT kind, value, tool_name, created_at, label FROM always_allowed_risks WHERE kwant_id = ? \
             AND (kind != 'update' OR julianday(created_at) > julianday(?)) ORDER BY created_at DESC, kind, value",
        )
        .bind(kwant_id)
        .bind(super::standing_yes::ended_before(Utc::now()))
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(|(kind, value, tool_name, created_at, label)| BotWideAllowed { kind, value, tool_name, created_at, label }).collect())
    }

    /// Takes back one bot-wide grant; true when there was one.
    pub async fn delete_bot_wide_allowed(&self, kwant_id: &str, kind: &str, value: &str) -> Result<bool, DbError> {
        let done = sqlx::query("DELETE FROM always_allowed_risks WHERE kwant_id = ? AND kind = ? AND value = ?")
            .bind(kwant_id)
            .bind(kind)
            .bind(value)
            .execute(&self.pool)
            .await?;
        Ok(done.rows_affected() > 0)
    }

    /// team-always-allow: the team whose chat this is, as (id, name), when `kwant_id` (the bot that
    /// asked) is in it: a thread of a team (`threads.team_id`), or the team's own chat
    /// (`team-<name>` in the team's space). None for a direct chat, any other channel, a team that
    /// no longer exists, or a bot outside the team. `chat` is a card's stored chat: `{"thread_id"}`,
    /// `{"channel_id"}` or `{"direct_kwant_id"}`.
    pub async fn team_of_chat(&self, chat: &serde_json::Value, kwant_id: &str) -> Result<Option<(String, String)>, DbError> {
        match chat["thread_id"].as_str().or_else(|| chat["channel_id"].as_str()) {
            Some(id) => self.team_of_conversation(id, kwant_id).await,
            None => Ok(None),
        }
    }

    /// [`Self::team_of_chat`] for a conversation id (a thread's, else a channel's; a bot's id for
    /// its direct chat is neither, so None).
    pub async fn team_of_conversation(&self, conversation: &str, kwant_id: &str) -> Result<Option<(String, String)>, DbError> {
        let sql = format!("SELECT t.id, t.name FROM threads th JOIN teams t ON t.id = th.team_id WHERE th.id = ?2 AND t.id IN ({TEAMS_OF_BOT})");
        let in_thread: Option<(String, String)> = sqlx::query_as(&sql).bind(kwant_id).bind(conversation).fetch_optional(&self.pool).await?;
        if in_thread.is_some() {
            return Ok(in_thread);
        }
        let sql = format!(
            "SELECT t.id, t.name FROM channels c JOIN teams t ON t.space_id = c.space_id AND c.name = ('team-' || t.name) COLLATE NOCASE \
             WHERE c.id = ?2 AND t.id IN ({TEAMS_OF_BOT}) ORDER BY t.created_at"
        );
        let rows: Vec<(String, String)> = sqlx::query_as(&sql).bind(kwant_id).bind(conversation).fetch_all(&self.pool).await?;
        // Team names are unique in a space, ignoring case: two matches would be a damaged row, and
        // a grant for every bot is only offered when the team is certain
        Ok(match rows.len() {
            1 => rows.into_iter().next(),
            _ => None,
        })
    }

    /// Stores a team-wide "Always allow" pressed on `kwant_id`'s card; false (nothing stored) when
    /// the team no longer exists or that bot isn't in it. A second one for the same key keeps the
    /// first one's time.
    pub async fn save_team_wide_allowed(&self, team_id: &str, kwant_id: &str, kind: &str, value: &str, tool_name: &str) -> Result<bool, DbError> {
        let sql = format!(
            "INSERT OR IGNORE INTO always_allowed_team_risks (team_id, kind, value, tool_name, created_at) \
             SELECT id, ?2, ?3, ?4, ?5 FROM teams WHERE id = ?6 AND id IN ({TEAMS_OF_BOT})"
        );
        let done = sqlx::query(&sql).bind(kwant_id).bind(kind).bind(value).bind(tool_name).bind(Utc::now()).bind(team_id).execute(&self.pool).await?;
        if done.rows_affected() > 0 {
            return Ok(true);
        }
        let sql = format!("SELECT COUNT(*) FROM teams WHERE id = ?2 AND id IN ({TEAMS_OF_BOT})");
        let (there,): (i64,) = sqlx::query_as(&sql).bind(kwant_id).bind(team_id).fetch_one(&self.pool).await?;
        Ok(there > 0)
    }

    /// Whether a team the bot is in now has a team-wide grant for this key.
    pub async fn team_wide_allows(&self, kwant_id: &str, kind: &str, value: &str) -> Result<bool, DbError> {
        let sql = format!("SELECT COUNT(*) FROM always_allowed_team_risks WHERE kind = ?2 AND value = ?3 AND team_id IN ({TEAMS_OF_BOT})");
        let (n,): (i64,) = sqlx::query_as(&sql).bind(kwant_id).bind(kind).bind(value).fetch_one(&self.pool).await?;
        Ok(n > 0)
    }

    /// The team-wide grants that cover one bot (from every team it is in), newest first, without a
    /// standing yes that has ended.
    pub async fn list_team_wide_allowed(&self, kwant_id: &str) -> Result<Vec<TeamWideAllowed>, DbError> {
        let sql = format!(
            "SELECT g.team_id, t.name, g.kind, g.value, g.tool_name, g.created_at, g.label FROM always_allowed_team_risks g \
             JOIN teams t ON t.id = g.team_id WHERE g.team_id IN ({TEAMS_OF_BOT}) \
             AND (g.kind != 'update' OR julianday(g.created_at) > julianday(?2)) ORDER BY g.created_at DESC, t.name, g.kind, g.value"
        );
        type Row = (String, String, String, String, String, DateTime<Utc>, Option<String>);
        let rows: Vec<Row> = sqlx::query_as(&sql).bind(kwant_id).bind(super::standing_yes::ended_before(Utc::now())).fetch_all(&self.pool).await?;
        Ok(rows
            .into_iter()
            .map(|(team_id, team_name, kind, value, tool_name, created_at, label)| TeamWideAllowed { team_id, team_name, kind, value, tool_name, created_at, label })
            .collect())
    }

    /// Takes back one team-wide grant, for every bot in the team; true when there was one.
    pub async fn delete_team_wide_allowed(&self, team_id: &str, kind: &str, value: &str) -> Result<bool, DbError> {
        let done = sqlx::query("DELETE FROM always_allowed_team_risks WHERE team_id = ? AND kind = ? AND value = ?")
            .bind(team_id)
            .bind(kind)
            .bind(value)
            .execute(&self.pool)
            .await?;
        Ok(done.rows_affected() > 0)
    }

    /// Takes back every team-wide grant that covers this bot (the person's "take back all" for
    /// it): the bot asks again, and so do its teammates for those keys. How many there were.
    pub async fn delete_team_wide_allowed_for(&self, kwant_id: &str) -> Result<u64, DbError> {
        let sql = format!("DELETE FROM always_allowed_team_risks WHERE team_id IN ({TEAMS_OF_BOT})");
        let done = sqlx::query(&sql).bind(kwant_id).execute(&self.pool).await?;
        Ok(done.rows_affected())
    }

    /// Stores an "always allow"; a second one for the same bot, conversation and tool keeps the
    /// first one's time.
    pub async fn save_always_allowed(&self, kwant_id: &str, conversation: &str, tool_name: &str) -> Result<(), DbError> {
        sqlx::query("INSERT OR IGNORE INTO always_allowed (kwant_id, conversation, tool_name, created_at) VALUES (?, ?, ?, ?)")
            .bind(kwant_id)
            .bind(conversation)
            .bind(tool_name)
            .bind(Utc::now())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Stores an "always allow" that covers what the ones for `covered` did, and those go: one row
    /// is listed, and taking it back leaves none of them.
    pub async fn save_always_allowed_for(&self, kwant_id: &str, conversation: &str, name: &str, covered: &[&str]) -> Result<(), DbError> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("INSERT OR IGNORE INTO always_allowed (kwant_id, conversation, tool_name, created_at) VALUES (?, ?, ?, ?)")
            .bind(kwant_id)
            .bind(conversation)
            .bind(name)
            .bind(Utc::now())
            .execute(&mut *tx)
            .await?;
        for tool in covered {
            sqlx::query("DELETE FROM always_allowed WHERE kwant_id = ? AND conversation = ? AND tool_name = ?")
                .bind(kwant_id)
                .bind(conversation)
                .bind(tool)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Every stored grant as (bot, conversation, tool), for the broker's start.
    pub async fn all_always_allowed(&self) -> Result<Vec<(String, String, String)>, DbError> {
        Ok(sqlx::query_as("SELECT kwant_id, conversation, tool_name FROM always_allowed").fetch_all(&self.pool).await?)
    }

    /// One bot's grants, newest first, with where each applies in words.
    pub async fn list_always_allowed(&self, kwant_id: &str) -> Result<Vec<AlwaysAllowed>, DbError> {
        type Row = (String, String, DateTime<Utc>, Option<String>, Option<String>);
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT a.tool_name, a.conversation, a.created_at, t.title, c.name
             FROM always_allowed a
             LEFT JOIN threads t ON t.id = a.conversation
             LEFT JOIN channels c ON c.id = a.conversation
             WHERE a.kwant_id = ?
             ORDER BY a.created_at DESC, a.tool_name",
        )
        .bind(kwant_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(tool_name, conversation, created_at, thread, channel)| {
                let (conversation_kind, conversation_label) = match (thread, channel) {
                    (Some(title), _) => ("thread", title),
                    (None, Some(name)) => ("channel", format!("#{name}")),
                    (None, None) if conversation == kwant_id => ("direct", "your chat".to_string()),
                    (None, None) => ("unknown", conversation.clone()),
                };
                AlwaysAllowed { tool_name, conversation, conversation_kind, conversation_label, created_at }
            })
            .collect())
    }

    /// Takes back one grant; true when there was one.
    pub async fn delete_always_allowed(&self, kwant_id: &str, conversation: &str, tool_name: &str) -> Result<bool, DbError> {
        let done = sqlx::query("DELETE FROM always_allowed WHERE kwant_id = ? AND conversation = ? AND tool_name = ?")
            .bind(kwant_id)
            .bind(conversation)
            .bind(tool_name)
            .execute(&self.pool)
            .await?;
        Ok(done.rows_affected() > 0)
    }

    /// Takes back all of a bot's grants, in one chat and bot-wide; how many there were.
    pub async fn delete_all_always_allowed(&self, kwant_id: &str) -> Result<u64, DbError> {
        let done = sqlx::query("DELETE FROM always_allowed WHERE kwant_id = ?").bind(kwant_id).execute(&self.pool).await?;
        let wide = sqlx::query("DELETE FROM always_allowed_risks WHERE kwant_id = ?").bind(kwant_id).execute(&self.pool).await?;
        Ok(done.rows_affected() + wide.rows_affected())
    }

    /// Forgets the grants in one conversation (its thread or channel was deleted).
    pub async fn delete_always_allowed_in(&self, conversation: &str) -> Result<u64, DbError> {
        let done = sqlx::query("DELETE FROM always_allowed WHERE conversation = ?").bind(conversation).execute(&self.pool).await?;
        Ok(done.rows_affected())
    }
}
