//! df3a: one record per coding request a team works on (a "change"), with the Framework and stop
//! choice it started under and where each of its steps stands. Add-only: one new table with no
//! foreign key, so a later rebuild of `teams` can't drop or rewrite it.
//! [`FRAMEWORK_CHANGES_DOWN`] takes it back out.
//!
//! A change is written by `crate::server::stage_engine` only. Changing a team's Framework later
//! never touches a change already started: the change keeps the `framework_id` it started with.

use super::{Database, DbError};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Undoes [`Database::migrate_framework_changes`].
pub const FRAMEWORK_CHANGES_DOWN: &str = "DROP INDEX IF EXISTS idx_framework_changes_context; \
    DROP INDEX IF EXISTS idx_framework_changes_team; \
    DROP TABLE IF EXISTS framework_changes;";

/// Where one step of a change stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepState {
    pub id: String,
    /// "done", "now", "waiting" (the chain ended before its check passed), "skipped" or "upcoming".
    pub status: String,
    /// The step's artifact in the repo, as the Framework names it; `None` for a step with none.
    pub file_path: Option<String>,
}

/// One change, as stored.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Change {
    pub change_id: String,
    pub team_id: String,
    pub lead_bot_id: String,
    /// The team chat the request was made in (its channel id); hand-offs find the change from it.
    pub context_id: String,
    /// The person's message that started it.
    pub message_id: Option<String>,
    pub title: String,
    /// The Framework it runs: the team's at the start, or "kwant" when that one couldn't run.
    pub framework_id: String,
    /// The team's stop choice at the start. Not acted on in df3a (every gate is "lead decides").
    pub stop_mode: String,
    /// "all" or "fewer".
    pub path: String,
    /// One line on why it runs kwant default instead of the team's Framework.
    pub fallback_reason: Option<String>,
    pub steps: Vec<StepState>,
    pub branch: Option<String>,
    pub pr_number: Option<i64>,
    pub tests_passed: Option<bool>,
    pub closed_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Change {
    /// The index of the step that is "now", if any.
    pub fn now_index(&self) -> Option<usize> {
        self.steps.iter().position(|s| s.status == "now")
    }

    /// Whether every step has ended (none is "now" or "upcoming").
    pub fn finished(&self) -> bool {
        !self.steps.iter().any(|s| s.status == "now" || s.status == "upcoming")
    }
}

/// What starts a change.
#[derive(Debug, Clone)]
pub struct NewChange {
    pub team_id: String,
    pub lead_bot_id: String,
    pub context_id: String,
    pub message_id: Option<String>,
    pub title: String,
    pub framework_id: String,
    pub stop_mode: String,
    pub path: String,
    pub fallback_reason: Option<String>,
    pub steps: Vec<StepState>,
}

#[derive(sqlx::FromRow)]
struct Row {
    change_id: String,
    team_id: String,
    lead_bot_id: String,
    context_id: String,
    message_id: Option<String>,
    title: String,
    framework_id: String,
    stop_mode: String,
    path: String,
    fallback_reason: Option<String>,
    steps: String,
    branch: Option<String>,
    pr_number: Option<i64>,
    tests_passed: Option<bool>,
    closed_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

const COLUMNS: &str = "change_id, team_id, lead_bot_id, context_id, message_id, title, framework_id, stop_mode, path, \
    fallback_reason, steps, branch, pr_number, tests_passed, closed_at, created_at, updated_at";

fn from_row(r: Row) -> Change {
    Change {
        change_id: r.change_id,
        team_id: r.team_id,
        lead_bot_id: r.lead_bot_id,
        context_id: r.context_id,
        message_id: r.message_id,
        title: r.title,
        framework_id: r.framework_id,
        stop_mode: r.stop_mode,
        path: r.path,
        fallback_reason: r.fallback_reason,
        steps: serde_json::from_str(&r.steps).unwrap_or_default(),
        branch: r.branch,
        pr_number: r.pr_number,
        tests_passed: r.tests_passed,
        closed_at: r.closed_at,
        created_at: r.created_at,
        updated_at: r.updated_at,
    }
}

impl Database {
    pub(crate) async fn migrate_framework_changes(&self) -> Result<(), DbError> {
        sqlx::raw_sql(
            "CREATE TABLE IF NOT EXISTS framework_changes (
                change_id TEXT PRIMARY KEY,
                team_id TEXT NOT NULL,
                lead_bot_id TEXT NOT NULL,
                context_id TEXT NOT NULL,
                message_id TEXT,
                title TEXT NOT NULL,
                framework_id TEXT NOT NULL,
                stop_mode TEXT NOT NULL,
                path TEXT NOT NULL DEFAULT 'all' CHECK (path IN ('all', 'fewer')),
                fallback_reason TEXT,
                steps TEXT NOT NULL DEFAULT '[]',
                branch TEXT,
                pr_number INTEGER,
                tests_passed INTEGER,
                closed_at TIMESTAMP,
                created_at TIMESTAMP NOT NULL,
                updated_at TIMESTAMP NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_framework_changes_context ON framework_changes (context_id, closed_at);
            CREATE INDEX IF NOT EXISTS idx_framework_changes_team ON framework_changes (team_id, created_at);",
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Starts a change.
    pub async fn create_framework_change(&self, new: &NewChange) -> Result<Change, DbError> {
        let now = Utc::now();
        let change = Change {
            change_id: uuid::Uuid::new_v4().to_string(),
            team_id: new.team_id.clone(),
            lead_bot_id: new.lead_bot_id.clone(),
            context_id: new.context_id.clone(),
            message_id: new.message_id.clone(),
            title: new.title.clone(),
            framework_id: new.framework_id.clone(),
            stop_mode: new.stop_mode.clone(),
            path: new.path.clone(),
            fallback_reason: new.fallback_reason.clone(),
            steps: new.steps.clone(),
            branch: None,
            pr_number: None,
            tests_passed: None,
            closed_at: None,
            created_at: now,
            updated_at: now,
        };
        sqlx::query(&format!("INSERT INTO framework_changes ({COLUMNS}) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"))
            .bind(&change.change_id)
            .bind(&change.team_id)
            .bind(&change.lead_bot_id)
            .bind(&change.context_id)
            .bind(&change.message_id)
            .bind(&change.title)
            .bind(&change.framework_id)
            .bind(&change.stop_mode)
            .bind(&change.path)
            .bind(&change.fallback_reason)
            .bind(serde_json::to_string(&change.steps).unwrap_or_else(|_| "[]".into()))
            .bind(&change.branch)
            .bind(change.pr_number)
            .bind(change.tests_passed)
            .bind(change.closed_at)
            .bind(change.created_at)
            .bind(change.updated_at)
            .execute(&self.pool)
            .await?;
        Ok(change)
    }

    pub async fn framework_change(&self, change_id: &str) -> Result<Option<Change>, DbError> {
        let row: Option<Row> = sqlx::query_as(&format!("SELECT {COLUMNS} FROM framework_changes WHERE change_id = ?"))
            .bind(change_id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.map(from_row))
    }

    /// The newest change in a team chat that hasn't ended.
    pub async fn open_framework_change(&self, context_id: &str) -> Result<Option<Change>, DbError> {
        let row: Option<Row> = sqlx::query_as(&format!(
            "SELECT {COLUMNS} FROM framework_changes WHERE context_id = ? AND closed_at IS NULL ORDER BY created_at DESC, rowid DESC LIMIT 1"
        ))
        .bind(context_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(from_row))
    }

    /// A team's changes, newest first.
    pub async fn team_framework_changes(&self, team_id: &str, limit: i64) -> Result<Vec<Change>, DbError> {
        let rows: Vec<Row> = sqlx::query_as(&format!(
            "SELECT {COLUMNS} FROM framework_changes WHERE team_id = ? ORDER BY created_at DESC, rowid DESC LIMIT ?"
        ))
        .bind(team_id)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(from_row).collect())
    }

    /// Writes what moves on a change: its steps, branch, pull request, test result and end.
    /// The Framework, stop choice and path it started with are never rewritten.
    pub async fn update_framework_change(&self, c: &Change) -> Result<(), DbError> {
        sqlx::query(
            "UPDATE framework_changes SET steps = ?, branch = ?, pr_number = ?, tests_passed = ?, closed_at = ?, updated_at = ? \
             WHERE change_id = ?",
        )
        .bind(serde_json::to_string(&c.steps).unwrap_or_else(|_| "[]".into()))
        .bind(&c.branch)
        .bind(c.pr_number)
        .bind(c.tests_passed)
        .bind(c.closed_at)
        .bind(c.updated_at)
        .bind(&c.change_id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(id: &str, status: &str) -> StepState {
        StepState { id: id.into(), status: status.into(), file_path: None }
    }

    fn new_change(team: &str, context: &str) -> NewChange {
        NewChange {
            team_id: team.into(),
            lead_bot_id: "lead".into(),
            context_id: context.into(),
            message_id: Some("m1".into()),
            title: "Fix the login".into(),
            framework_id: "kwant".into(),
            stop_mode: "before_build".into(),
            path: "all".into(),
            fallback_reason: None,
            steps: vec![step("plan", "now"), step("build", "upcoming")],
        }
    }

    #[tokio::test]
    async fn a_change_is_stored_found_and_moved_on() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let c = db.create_framework_change(&new_change("t1", "ch1")).await.unwrap();
        let open = db.open_framework_change("ch1").await.unwrap().unwrap();
        assert_eq!(open, c);
        assert_eq!(open.now_index(), Some(0));
        assert!(db.open_framework_change("ch2").await.unwrap().is_none());

        let mut moved = open.clone();
        moved.steps = vec![step("plan", "done"), step("build", "done")];
        moved.branch = Some("fix-login".into());
        moved.tests_passed = Some(true);
        moved.closed_at = Some(Utc::now());
        moved.framework_id = "openspec".into(); // never rewritten
        db.update_framework_change(&moved).await.unwrap();
        let back = db.framework_change(&c.change_id).await.unwrap().unwrap();
        assert_eq!(back.steps, moved.steps);
        assert_eq!(back.branch.as_deref(), Some("fix-login"));
        assert_eq!(back.tests_passed, Some(true));
        assert_eq!(back.framework_id, "kwant", "a change keeps the Framework it started with");
        assert!(back.finished());
        assert!(db.open_framework_change("ch1").await.unwrap().is_none(), "a closed change isn't open");
        assert_eq!(db.team_framework_changes("t1", 10).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn changing_the_teams_framework_leaves_a_started_change_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let space = crate::db::spaces::SpaceId::default_space();
        let bot = crate::db::models::NewKwant {
            name: "Lead".into(),
            title: String::new(),
            persona_prompt: String::new(),
            soul: String::new(),
            avatar_sprite: String::new(),
            driver_type: "api".into(),
            preferred_model: "auto".into(),
        };
        let lead = db.create_kwant(&space, &bot).await.unwrap();
        let input = crate::db::models::NewTeam {
            name: "web".into(),
            description: None,
            icon: None,
            lead_kwant_id: lead.id.clone(),
            member_kwants: vec![lead.id],
            workspace_path: None,
            repo_url: None,
        };
        let team_id = db.create_team(&space, &input).await.unwrap().id;
        let c = db.create_framework_change(&new_change(&team_id, "ch")).await.unwrap();
        db.set_team_framework(&team_id, Some("openspec"), Some("every")).await.unwrap();
        let back = db.framework_change(&c.change_id).await.unwrap().unwrap();
        assert_eq!((back.framework_id.as_str(), back.stop_mode.as_str()), ("kwant", "before_build"));
        assert_eq!(back.steps, c.steps);
    }

    #[tokio::test]
    async fn the_down_migration_takes_the_table_out_and_up_puts_it_back() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        db.create_framework_change(&new_change("t1", "ch1")).await.unwrap();
        sqlx::raw_sql(FRAMEWORK_CHANGES_DOWN).execute(&db.pool).await.unwrap();
        let tables: Vec<(String,)> =
            sqlx::query_as("SELECT name FROM sqlite_master WHERE name LIKE '%framework_changes%'").fetch_all(&db.pool).await.unwrap();
        assert!(tables.is_empty(), "{tables:?}");
        // Teams and their Framework columns are untouched by it
        let cols: Vec<(String,)> =
            sqlx::query_as("SELECT name FROM pragma_table_info('teams') WHERE name = 'framework_id'").fetch_all(&db.pool).await.unwrap();
        assert_eq!(cols.len(), 1);
        db.migrate_framework_changes().await.unwrap();
        db.migrate_framework_changes().await.unwrap();
        assert!(db.open_framework_change("ch1").await.unwrap().is_none());
    }

    #[tokio::test]
    async fn a_second_start_keeps_the_frameworks_columns_and_new_team_rule() {
        let tmp = tempfile::tempdir().unwrap();
        drop(Database::init(tmp.path()).await.unwrap());
        let db = Database::init(tmp.path()).await.unwrap();
        let trig: Vec<(String,)> =
            sqlx::query_as("SELECT name FROM sqlite_master WHERE type = 'trigger' AND name = 'teams_framework_default'").fetch_all(&db.pool).await.unwrap();
        assert_eq!(trig.len(), 1, "migrate_frameworks runs after every step that can rebuild teams");
        let tables: Vec<(String,)> =
            sqlx::query_as("SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'framework_changes'").fetch_all(&db.pool).await.unwrap();
        assert_eq!(tables.len(), 1);
    }
}
