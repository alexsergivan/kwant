//! df3a: one record per coding request a team works on (a "change"), with the Framework and stop
//! choice it started under and where each of its steps stands. Add-only: one new table with no
//! foreign key, so a later rebuild of `teams` can't drop or rewrite it.
//! [`FRAMEWORK_CHANGES_DOWN`] takes it back out.
//!
//! df3b adds two nullable columns, `gate` (the person's approval a step waits for) and
//! `gate_note` (what the person asked to change); [`FRAMEWORK_CHANGES_GATE_DOWN`] drops them.
//!
//! df6c adds one nullable column, `path_by` (who set the change's path, see [`Change::path_by`]);
//! [`FRAMEWORK_CHANGES_PATH_BY_DOWN`] drops it. A row without it reads as [`PATH_BY_PERSON`].
//!
//! framework-runs-itself adds one nullable column, `drive` (JSON, see [`DriveState`]): how often
//! kwnt nudged the step that is "now", whether the change is stuck, and the review rounds;
//! [`FRAMEWORK_CHANGES_DRIVE_DOWN`] drops it. A row without it reads as a fresh [`DriveState`].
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

/// Undoes df3b's two gate columns (SQLite 3.35+ `DROP COLUMN`); the rest of the table stays.
pub const FRAMEWORK_CHANGES_GATE_DOWN: &str = "ALTER TABLE framework_changes DROP COLUMN gate; \
    ALTER TABLE framework_changes DROP COLUMN gate_note;";

/// Undoes df6c's `path_by` column; the rest of the table stays.
pub const FRAMEWORK_CHANGES_PATH_BY_DOWN: &str = "ALTER TABLE framework_changes DROP COLUMN path_by;";

/// Undoes framework-runs-itself's `drive` column; the rest of the table stays.
pub const FRAMEWORK_CHANGES_DRIVE_DOWN: &str = "ALTER TABLE framework_changes DROP COLUMN drive;";

/// framework-runs-itself: how kwnt keeps a change going by itself. The watchdog nudges the step
/// that is "now" when nothing runs, marks the change stuck after its last nudge, and the review
/// loop counts its rounds here. Stored as JSON in the `drive` column, so it survives a restart.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DriveState {
    /// The step the nudges below count for; a different step "now" starts the count again.
    pub step_id: Option<String>,
    /// Nudges given to that step.
    pub nudges: u32,
    pub last_nudge_at: Option<DateTime<Utc>>,
    /// The step's failed turn already had its one quick retry.
    pub retried: bool,
    /// Set when the step stayed "now" after its last nudge: the change shows as Stuck.
    pub stuck_at: Option<DateTime<Utc>>,
    /// One plain line naming the step and why it is stuck.
    pub stuck_line: Option<String>,
    /// Review rounds that sent Build back with findings.
    pub review_rounds: u32,
    /// The last review's findings, for the Build step's next round.
    pub findings: Option<String>,
    /// How many of them were critical, how many important, and how many the review counted without a
    /// level (Spec Kit's tasks). All 0 when it gave no number, or the change was saved before kwnt kept this.
    pub critical: u32,
    pub important: u32,
    pub other: u32,
    /// The rounds were used up with nothing critical open, in `never`: the Build got its one last
    /// fix, which no review follows. Set once per change.
    pub last_fix: bool,
    /// The rounds were used up and the person sent the Build back once more: their note, "" without one.
    pub fix_asked: Option<String>,
    /// The rounds were used up and the person went on with the findings open.
    pub left_open: bool,
}

impl DriveState {
    /// What a different step "now" starts with: the watchdog's count is over, the review's part stays.
    pub fn for_next_step(&mut self) -> DriveState {
        DriveState { step_id: None, nudges: 0, last_nudge_at: None, retried: false, stuck_at: None, stuck_line: None, ..std::mem::take(self) }
    }
}

/// df6c, [`Change::path_by`]: the path was set when the change started (the person picked it on
/// the composer, or the Framework has one path). Also what a row from before df6c reads as.
pub const PATH_BY_PERSON: &str = "person";
/// df6c: the person left the path to the lead ("Lead picks"); the change runs "all" until the
/// lead's first reply says `Path: Fewer steps` or `Path: All steps`.
pub const PATH_BY_LEAD: &str = "lead";
/// df6c: the lead had its say (its first reply, with or without a `Path:` line) or a step moved
/// first; the path never changes again.
pub const PATH_BY_LEAD_PICKED: &str = "lead_picked";

/// df3b: the person's approval a step waits for. While it is set, that step is "waiting" and the
/// steps after it don't start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gate {
    /// The step that waits: the step's bot finished it, and the person approves it or asks for changes.
    pub step_id: String,
    /// The Needs-you card (an open question) that asks the person; `None` until it is asked.
    pub question_id: Option<String>,
    pub asked_at: DateTime<Utc>,
}

/// Where one step of a change stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepState {
    pub id: String,
    /// "done", "now", "waiting" (the chain ended before its check passed), "skipped" or "upcoming".
    pub status: String,
    /// The step's artifact in the repo, as the Framework names it; `None` for a step with none.
    pub file_path: Option<String>,
    /// When a finished step, or a review that sent the work back, made it "now". `None` for the first
    /// step, and for one that moved before kwnt kept this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<DateTime<Utc>>,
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
    /// The team's stop choice at the start ("every", "before_build" or "never"); df3b's gates
    /// read this, never the team's current choice.
    pub stop_mode: String,
    /// "all" or "fewer".
    pub path: String,
    /// df6c: who set `path`: [`PATH_BY_PERSON`], [`PATH_BY_LEAD`] (the lead still picks) or
    /// [`PATH_BY_LEAD_PICKED`].
    pub path_by: String,
    /// One line on why it runs kwant default instead of the team's Framework.
    pub fallback_reason: Option<String>,
    pub steps: Vec<StepState>,
    pub branch: Option<String>,
    pub pr_number: Option<i64>,
    pub tests_passed: Option<bool>,
    pub closed_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    /// df3b: the approval a step waits for, if any.
    pub gate: Option<Gate>,
    /// df3b: what the person asked to change at the last gate, for the step's bot; cleared when
    /// the step is approved.
    pub gate_note: Option<String>,
    /// framework-runs-itself: nudges, stuck and review rounds.
    pub drive: DriveState,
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
    /// df6c: [`PATH_BY_PERSON`] or [`PATH_BY_LEAD`].
    pub path_by: String,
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
    gate: Option<String>,
    gate_note: Option<String>,
    path_by: Option<String>,
    drive: Option<String>,
}

const COLUMNS: &str = "change_id, team_id, lead_bot_id, context_id, message_id, title, framework_id, stop_mode, path, \
    fallback_reason, steps, branch, pr_number, tests_passed, closed_at, created_at, updated_at, gate, gate_note, path_by, drive";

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
        path_by: r.path_by.unwrap_or_else(|| PATH_BY_PERSON.into()),
        fallback_reason: r.fallback_reason,
        steps: serde_json::from_str(&r.steps).unwrap_or_default(),
        branch: r.branch,
        pr_number: r.pr_number,
        tests_passed: r.tests_passed,
        closed_at: r.closed_at,
        created_at: r.created_at,
        updated_at: r.updated_at,
        gate: r.gate.as_deref().and_then(|g| serde_json::from_str(g).ok()),
        gate_note: r.gate_note,
        drive: r.drive.as_deref().and_then(|d| serde_json::from_str(d).ok()).unwrap_or_default(),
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
        // df3b: two nullable columns, added once (a df3a database has the table without them)
        // df6c: `path_by`, the same way; framework-runs-itself: `drive`
        for col in ["gate", "gate_note", "path_by", "drive"] {
            let have: Option<(String,)> = sqlx::query_as("SELECT name FROM pragma_table_info('framework_changes') WHERE name = ?")
                .bind(col)
                .fetch_optional(&self.pool)
                .await?;
            if have.is_none() {
                sqlx::raw_sql(&format!("ALTER TABLE framework_changes ADD COLUMN {col} TEXT")).execute(&self.pool).await?;
            }
        }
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
            path_by: new.path_by.clone(),
            fallback_reason: new.fallback_reason.clone(),
            steps: new.steps.clone(),
            branch: None,
            pr_number: None,
            tests_passed: None,
            closed_at: None,
            created_at: now,
            updated_at: now,
            gate: None,
            gate_note: None,
            drive: DriveState::default(),
        };
        sqlx::query(&format!("INSERT INTO framework_changes ({COLUMNS}) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"))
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
            .bind(gate_json(&change.gate))
            .bind(&change.gate_note)
            .bind(&change.path_by)
            .bind(drive_json(&change.drive))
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

    /// Writes what moves on a change: its steps, branch, pull request, test result, gate and end,
    /// and (df6c) its path and who set it, which only the lead's pick moves. The Framework and
    /// stop choice it started with are never rewritten.
    pub async fn update_framework_change(&self, c: &Change) -> Result<(), DbError> {
        sqlx::query(
            "UPDATE framework_changes SET steps = ?, branch = ?, pr_number = ?, tests_passed = ?, closed_at = ?, updated_at = ?, \
             gate = ?, gate_note = ?, path = ?, path_by = ?, drive = ? WHERE change_id = ?",
        )
        .bind(serde_json::to_string(&c.steps).unwrap_or_else(|_| "[]".into()))
        .bind(&c.branch)
        .bind(c.pr_number)
        .bind(c.tests_passed)
        .bind(c.closed_at)
        .bind(c.updated_at)
        .bind(gate_json(&c.gate))
        .bind(&c.gate_note)
        .bind(&c.path)
        .bind(&c.path_by)
        .bind(drive_json(&c.drive))
        .bind(&c.change_id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// df3b: the open changes of a team that have a branch (Dev mode fills their pull request).
    pub async fn open_framework_changes_with_branch(&self, team_id: &str) -> Result<Vec<Change>, DbError> {
        let rows: Vec<Row> = sqlx::query_as(&format!(
            "SELECT {COLUMNS} FROM framework_changes WHERE team_id = ? AND closed_at IS NULL AND branch IS NOT NULL"
        ))
        .bind(team_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(from_row).collect())
    }

    /// framework-runs-itself: every change that hasn't ended, oldest first (the watchdog's list).
    pub async fn open_framework_changes(&self, limit: i64) -> Result<Vec<Change>, DbError> {
        let rows: Vec<Row> = sqlx::query_as(&format!(
            "SELECT {COLUMNS} FROM framework_changes WHERE closed_at IS NULL ORDER BY created_at ASC, rowid ASC LIMIT ?"
        ))
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(from_row).collect())
    }

    /// framework-runs-itself: writes only a change's drive state. `updated_at` stays, so a nudge
    /// doesn't count as the change being touched.
    pub async fn set_framework_change_drive(&self, change_id: &str, drive: &DriveState) -> Result<(), DbError> {
        sqlx::query("UPDATE framework_changes SET drive = ? WHERE change_id = ?").bind(drive_json(drive)).bind(change_id).execute(&self.pool).await?;
        Ok(())
    }

    /// df3b: records the open pull request of a change's branch (`None` once there is none).
    pub async fn set_framework_change_pr(&self, change_id: &str, pr_number: Option<i64>) -> Result<(), DbError> {
        sqlx::query("UPDATE framework_changes SET pr_number = ? WHERE change_id = ?").bind(pr_number).bind(change_id).execute(&self.pool).await?;
        Ok(())
    }
}

fn gate_json(gate: &Option<Gate>) -> Option<String> {
    gate.as_ref().and_then(|g| serde_json::to_string(g).ok())
}

/// A fresh drive state is stored as NULL, so an untouched row looks like one from before the column.
fn drive_json(drive: &DriveState) -> Option<String> {
    if *drive == DriveState::default() {
        return None;
    }
    serde_json::to_string(drive).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(id: &str, status: &str) -> StepState {
        StepState { id: id.into(), status: status.into(), file_path: None, since: None }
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
            path_by: PATH_BY_PERSON.into(),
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

    /// df3b: the gate columns are added to a df3a table, nullable, kept by a second start, written
    /// and read back, and their down migration drops only them.
    #[tokio::test]
    async fn the_gate_columns_are_added_to_an_older_table_and_taken_back_out() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        // A df3a database: the table without the gate columns, with a change in it
        sqlx::raw_sql(FRAMEWORK_CHANGES_GATE_DOWN).execute(&db.pool).await.unwrap();
        sqlx::query(
            "INSERT INTO framework_changes (change_id, team_id, lead_bot_id, context_id, title, framework_id, stop_mode, steps, created_at, updated_at) \
             VALUES ('old', 't1', 'lead', 'ch9', 'Old', 'kwant', 'before_build', '[]', '2026-11-30T10:00:00Z', '2026-11-30T10:00:00Z')",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        let cols = |db: &Database| {
            let pool = db.pool.clone();
            async move {
                let rows: Vec<(String, i64)> =
                    sqlx::query_as("SELECT name, \"notnull\" FROM pragma_table_info('framework_changes') WHERE name IN ('gate', 'gate_note')")
                        .fetch_all(&pool)
                        .await
                        .unwrap();
                rows
            }
        };
        assert!(cols(&db).await.is_empty());
        db.migrate_framework_changes().await.unwrap();
        db.migrate_framework_changes().await.unwrap();
        let got = cols(&db).await;
        assert_eq!(got.len(), 2, "{got:?}");
        assert!(got.iter().all(|(_, notnull)| *notnull == 0), "nullable: {got:?}");
        let old = db.framework_change("old").await.unwrap().unwrap();
        assert_eq!((old.gate, old.gate_note), (None, None), "an older change has no gate");

        let mut c = db.create_framework_change(&new_change("t1", "ch1")).await.unwrap();
        c.steps[0].status = "waiting".into();
        c.gate = Some(Gate { step_id: "plan".into(), question_id: Some("q1".into()), asked_at: Utc::now() });
        c.gate_note = Some("Use the new API".into());
        db.update_framework_change(&c).await.unwrap();
        let back = db.framework_change(&c.change_id).await.unwrap().unwrap();
        assert_eq!(back.gate.as_ref().map(|g| g.step_id.as_str()), Some("plan"));
        assert_eq!(back.gate.as_ref().and_then(|g| g.question_id.as_deref()), Some("q1"));
        assert_eq!(back.gate_note.as_deref(), Some("Use the new API"));

        sqlx::raw_sql(FRAMEWORK_CHANGES_GATE_DOWN).execute(&db.pool).await.unwrap();
        assert!(cols(&db).await.is_empty());
        let n: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM framework_changes").fetch_one(&db.pool).await.unwrap();
        assert_eq!(n.0, 2, "the down migration keeps the changes");
    }

    /// df6c: `path_by` is added to an older table, nullable; a row from before it reads as
    /// "person"; the lead's pick (path and who set it) is written and read back; its down migration
    /// drops only it.
    #[tokio::test]
    async fn the_path_by_column_is_added_to_an_older_table_and_the_leads_pick_is_kept() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        sqlx::raw_sql(FRAMEWORK_CHANGES_PATH_BY_DOWN).execute(&db.pool).await.unwrap();
        sqlx::query(
            "INSERT INTO framework_changes (change_id, team_id, lead_bot_id, context_id, title, framework_id, stop_mode, steps, created_at, updated_at) \
             VALUES ('old', 't1', 'lead', 'ch9', 'Old', 'bmad', 'before_build', '[]', '2026-12-01T10:00:00Z', '2026-12-01T10:00:00Z')",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        let col = |db: &Database| {
            let pool = db.pool.clone();
            async move {
                let rows: Vec<(String, i64)> =
                    sqlx::query_as("SELECT name, \"notnull\" FROM pragma_table_info('framework_changes') WHERE name = 'path_by'").fetch_all(&pool).await.unwrap();
                rows
            }
        };
        assert!(col(&db).await.is_empty());
        db.migrate_framework_changes().await.unwrap();
        db.migrate_framework_changes().await.unwrap();
        assert_eq!(col(&db).await, [("path_by".to_string(), 0)], "added once, nullable");
        let old = db.framework_change("old").await.unwrap().unwrap();
        assert_eq!((old.path.as_str(), old.path_by.as_str()), ("all", PATH_BY_PERSON), "an older change reads as the person's path");

        let mut new = new_change("t1", "ch1");
        new.framework_id = "bmad".into();
        new.path_by = PATH_BY_LEAD.into();
        let mut c = db.create_framework_change(&new).await.unwrap();
        assert_eq!(db.framework_change(&c.change_id).await.unwrap().unwrap().path_by, PATH_BY_LEAD);
        c.path = "fewer".into();
        c.path_by = PATH_BY_LEAD_PICKED.into();
        c.steps = vec![step("build", "now")];
        db.update_framework_change(&c).await.unwrap();
        let back = db.framework_change(&c.change_id).await.unwrap().unwrap();
        assert_eq!((back.path.as_str(), back.path_by.as_str()), ("fewer", PATH_BY_LEAD_PICKED));
        assert_eq!(back.steps, c.steps);
        // The CHECK still holds: no third path
        c.path = "some".into();
        assert!(db.update_framework_change(&c).await.is_err());

        sqlx::raw_sql(FRAMEWORK_CHANGES_PATH_BY_DOWN).execute(&db.pool).await.unwrap();
        assert!(col(&db).await.is_empty());
        let n: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM framework_changes").fetch_one(&db.pool).await.unwrap();
        assert_eq!(n.0, 2, "the down migration keeps the changes");
        let gate: Vec<(String,)> =
            sqlx::query_as("SELECT name FROM pragma_table_info('framework_changes') WHERE name IN ('gate', 'gate_note')").fetch_all(&db.pool).await.unwrap();
        assert_eq!(gate.len(), 2, "df3b's columns stay");
    }

    /// framework-runs-itself: `drive` is added to an older table, nullable; an older row reads as a
    /// fresh drive state; a nudge count written alone keeps `updated_at`; its down migration drops
    /// only it.
    #[tokio::test]
    async fn the_drive_column_is_added_to_an_older_table_and_survives_a_restart() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        sqlx::raw_sql(FRAMEWORK_CHANGES_DRIVE_DOWN).execute(&db.pool).await.unwrap();
        sqlx::query(
            "INSERT INTO framework_changes (change_id, team_id, lead_bot_id, context_id, title, framework_id, stop_mode, steps, created_at, updated_at) \
             VALUES ('old', 't1', 'lead', 'ch9', 'Old', 'superpowers', 'never', '[]', '2026-12-16T09:58:00Z', '2026-12-16T09:58:00Z')",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        let col = |db: &Database| {
            let pool = db.pool.clone();
            async move {
                let rows: Vec<(String, i64)> =
                    sqlx::query_as("SELECT name, \"notnull\" FROM pragma_table_info('framework_changes') WHERE name = 'drive'").fetch_all(&pool).await.unwrap();
                rows
            }
        };
        assert!(col(&db).await.is_empty());
        db.migrate_framework_changes().await.unwrap();
        db.migrate_framework_changes().await.unwrap();
        assert_eq!(col(&db).await, [("drive".to_string(), 0)], "added once, nullable");
        assert_eq!(db.framework_change("old").await.unwrap().unwrap().drive, DriveState::default());

        let c = db.create_framework_change(&new_change("t1", "ch1")).await.unwrap();
        let drive = DriveState { step_id: Some("plan".into()), nudges: 2, last_nudge_at: Some(Utc::now()), review_rounds: 1, ..Default::default() };
        db.set_framework_change_drive(&c.change_id, &drive).await.unwrap();
        drop(db);
        let db = Database::init(tmp.path()).await.unwrap();
        let back = db.framework_change(&c.change_id).await.unwrap().unwrap();
        assert_eq!(back.drive.nudges, 2, "read back after a restart");
        assert_eq!((back.drive.step_id.as_deref(), back.drive.review_rounds), (Some("plan"), 1));
        assert_eq!(back.drive.last_nudge_at.map(|t| t.timestamp_millis()), drive.last_nudge_at.map(|t| t.timestamp_millis()));
        assert_eq!(back.updated_at.timestamp_millis(), c.updated_at.timestamp_millis(), "a nudge doesn't touch the change");
        assert_eq!(db.open_framework_changes(10).await.unwrap().len(), 2);

        sqlx::raw_sql(FRAMEWORK_CHANGES_DRIVE_DOWN).execute(&db.pool).await.unwrap();
        assert!(col(&db).await.is_empty());
        let n: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM framework_changes").fetch_one(&db.pool).await.unwrap();
        assert_eq!(n.0, 2, "the down migration keeps the changes");
    }

    #[tokio::test]
    async fn dev_mode_fills_a_changes_pull_request() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let mut c = db.create_framework_change(&new_change("t1", "ch1")).await.unwrap();
        assert!(db.open_framework_changes_with_branch("t1").await.unwrap().is_empty(), "no branch yet");
        c.branch = Some("fix-login".into());
        db.update_framework_change(&c).await.unwrap();
        let open = db.open_framework_changes_with_branch("t1").await.unwrap();
        assert_eq!(open.len(), 1);
        db.set_framework_change_pr(&c.change_id, Some(42)).await.unwrap();
        assert_eq!(db.framework_change(&c.change_id).await.unwrap().unwrap().pr_number, Some(42));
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
