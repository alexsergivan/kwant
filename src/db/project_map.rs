//! 0.10.9 project-map-server: one project map per (space, repo key), as the version-1 JSON of
//! project-map design.md "The map JSON shape". Add-only: one new table with no foreign key.
//! [`DEV_PROJECT_MAPS_DOWN`] takes it back out.
//!
//! `map` is the stored drawing: a placeholder with no parts from the first press until the first
//! save lands (contract decision 2). `stale` is what the map's own `stale` field shows:
//! `{"kind":"drawing","by_bot_id":…,"since":…}` while a drawing runs, `{"kind":"draw_failed","why":…}`
//! when one ended without a map, else null. `draw_id` names the drawing that holds the row, so
//! only that drawing can save or fail it.

use super::{Database, DbError};
use chrono::{DateTime, Utc};

/// Undoes [`Database::migrate_project_maps`].
pub const DEV_PROJECT_MAPS_DOWN: &str = "DROP TABLE IF EXISTS dev_project_maps;";

/// Undoes [`Database::migrate_linked_folders`] (project-map-linked B2a).
pub const DEV_LINKED_FOLDERS_DOWN: &str = "DROP TABLE IF EXISTS dev_linked_folders;";

/// Turning Dev mode off for a space deletes its rows here too.
pub const PROJECT_MAP_TABLES: [&str; 2] = ["dev_project_maps", "dev_linked_folders"];

/// project-map-linked (B2a): a local folder the person linked to a Dev project. `id` names it in
/// the map (`project.folders[].id`, a part's `folder_id`), unique per project; `path` is the
/// canonical folder, unique per project too. `added_by` is always `person` (only the person's own
/// press adds one).
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct LinkedFolderRow {
    pub space_id: String,
    pub repo_key: String,
    pub id: String,
    pub path: String,
    pub added_at: DateTime<Utc>,
    pub added_by: String,
}

/// A project map row.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct ProjectMapRow {
    pub space_id: String,
    pub repo_key: String,
    /// The map JSON, as saved.
    pub map: Option<String>,
    /// The `stale` JSON, or none.
    pub stale: Option<String>,
    pub draw_id: Option<String>,
    pub drawing_since: Option<DateTime<Utc>>,
    pub updated_at: DateTime<Utc>,
}

/// `stale` while `by_bot_id` draws, since `since`.
pub fn stale_drawing(by_bot_id: &str, since: DateTime<Utc>) -> String {
    serde_json::json!({"kind": "drawing", "by_bot_id": by_bot_id, "since": since.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)}).to_string()
}

impl Database {
    pub(crate) async fn migrate_project_maps(&self) -> Result<(), DbError> {
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS dev_project_maps (
                space_id TEXT NOT NULL,
                repo_key TEXT NOT NULL,
                map TEXT,
                stale TEXT,
                draw_id TEXT,
                drawing_since TIMESTAMP,
                updated_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
                PRIMARY KEY (space_id, repo_key)
            )",
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// project-map-linked (B2a): the linked-folder list. Add-only, no foreign key, like the maps.
    pub(crate) async fn migrate_linked_folders(&self) -> Result<(), DbError> {
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS dev_linked_folders (
                space_id TEXT NOT NULL,
                repo_key TEXT NOT NULL,
                id TEXT NOT NULL,
                path TEXT NOT NULL,
                added_at TIMESTAMP NOT NULL,
                added_by TEXT NOT NULL,
                PRIMARY KEY (space_id, repo_key, id),
                UNIQUE (space_id, repo_key, path)
            )",
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// The folders linked to `repo_key` in `space_id`, oldest first.
    pub async fn linked_folders(&self, space_id: &str, repo_key: &str) -> Result<Vec<LinkedFolderRow>, DbError> {
        Ok(sqlx::query_as("SELECT * FROM dev_linked_folders WHERE space_id = ? AND repo_key = ? ORDER BY added_at, id")
            .bind(space_id)
            .bind(repo_key)
            .fetch_all(&self.pool)
            .await?)
    }

    /// Every folder linked to any project of `space_id`, oldest first.
    pub async fn linked_folders_of_space(&self, space_id: &str) -> Result<Vec<LinkedFolderRow>, DbError> {
        Ok(sqlx::query_as("SELECT * FROM dev_linked_folders WHERE space_id = ? ORDER BY added_at, id")
            .bind(space_id)
            .fetch_all(&self.pool)
            .await?)
    }

    /// Links `path` as `id`. `false` when the project already has that id or that path.
    pub async fn add_linked_folder(&self, row: &LinkedFolderRow) -> Result<bool, DbError> {
        let done = sqlx::query(
            "INSERT INTO dev_linked_folders (space_id, repo_key, id, path, added_at, added_by) VALUES (?, ?, ?, ?, ?, ?)
             ON CONFLICT DO NOTHING",
        )
        .bind(&row.space_id)
        .bind(&row.repo_key)
        .bind(&row.id)
        .bind(&row.path)
        .bind(row.added_at)
        .bind(&row.added_by)
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected() == 1)
    }

    /// Unlinks folder `id`. `false` when it wasn't linked.
    pub async fn remove_linked_folder(&self, space_id: &str, repo_key: &str, id: &str) -> Result<bool, DbError> {
        let done = sqlx::query("DELETE FROM dev_linked_folders WHERE space_id = ? AND repo_key = ? AND id = ?")
            .bind(space_id)
            .bind(repo_key)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(done.rows_affected() == 1)
    }

    /// The map row of `repo_key` in `space_id`, if one was ever drawn or started.
    pub async fn project_map(&self, space_id: &str, repo_key: &str) -> Result<Option<ProjectMapRow>, DbError> {
        Ok(sqlx::query_as("SELECT * FROM dev_project_maps WHERE space_id = ? AND repo_key = ?")
            .bind(space_id)
            .bind(repo_key)
            .fetch_optional(&self.pool)
            .await?)
    }

    /// Starts drawing `repo_key` as `draw_id`: `stale` becomes `stale` (drawing), and `placeholder`
    /// is stored when no map is (a stored map is kept as it is). `false` when another drawing holds
    /// the row and started after `retake_before` (a second press does nothing); one that started
    /// earlier is taken over, since its turn can't still be running.
    #[allow(clippy::too_many_arguments)]
    pub async fn claim_project_map_draw(&self, space_id: &str, repo_key: &str, draw_id: &str, stale: &str, placeholder: &str, now: DateTime<Utc>, retake_before: DateTime<Utc>) -> Result<bool, DbError> {
        let done = sqlx::query(
            "INSERT INTO dev_project_maps (space_id, repo_key, map, stale, draw_id, drawing_since, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT (space_id, repo_key) DO UPDATE SET
                map = COALESCE(dev_project_maps.map, excluded.map), stale = excluded.stale, draw_id = excluded.draw_id,
                drawing_since = excluded.drawing_since, updated_at = excluded.updated_at
             WHERE dev_project_maps.draw_id IS NULL OR dev_project_maps.drawing_since IS NULL OR dev_project_maps.drawing_since < ?",
        )
        .bind(space_id)
        .bind(repo_key)
        .bind(placeholder)
        .bind(stale)
        .bind(draw_id)
        .bind(now)
        .bind(now)
        .bind(retake_before)
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected() == 1)
    }

    /// Saves the map `draw_id` drew and ends the drawing. `false` when that drawing no longer
    /// holds the row (taken over, or already ended).
    pub async fn save_project_map(&self, space_id: &str, repo_key: &str, draw_id: &str, map: &str, now: DateTime<Utc>) -> Result<bool, DbError> {
        let done = sqlx::query(
            "UPDATE dev_project_maps SET map = ?, stale = NULL, draw_id = NULL, drawing_since = NULL, updated_at = ?
             WHERE space_id = ? AND repo_key = ? AND draw_id = ?",
        )
        .bind(map)
        .bind(now)
        .bind(space_id)
        .bind(repo_key)
        .bind(draw_id)
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected() == 1)
    }

    /// Ends drawing `draw_id` without a map: `stale` becomes `{"kind":"draw_failed","why":…}`.
    /// The map drawn before, if any, stays. `false` when that drawing no longer holds the row.
    pub async fn fail_project_map_draw(&self, space_id: &str, repo_key: &str, draw_id: &str, why: &str, now: DateTime<Utc>) -> Result<bool, DbError> {
        let stale = serde_json::json!({"kind": "draw_failed", "why": why}).to_string();
        let done = sqlx::query(
            "UPDATE dev_project_maps SET stale = ?, draw_id = NULL, drawing_since = NULL, updated_at = ?
             WHERE space_id = ? AND repo_key = ? AND draw_id = ?",
        )
        .bind(stale)
        .bind(now)
        .bind(space_id)
        .bind(repo_key)
        .bind(draw_id)
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected() == 1)
    }

    /// project-map-cards: writes `map` in place of `old`, the map text read just before (an
    /// automatic update on landing, or its Undo). `false` when the stored map changed in between
    /// (another update, a save): the caller reads again. The drawing state is left as it is.
    pub async fn swap_project_map(&self, space_id: &str, repo_key: &str, old: &str, map: &str, now: DateTime<Utc>) -> Result<bool, DbError> {
        let done = sqlx::query("UPDATE dev_project_maps SET map = ?, updated_at = ? WHERE space_id = ? AND repo_key = ? AND map = ?")
            .bind(map)
            .bind(now)
            .bind(space_id)
            .bind(repo_key)
            .bind(old)
            .execute(&self.pool)
            .await?;
        Ok(done.rows_affected() == 1)
    }

    /// project-map-cards: an automatic update couldn't be applied; `stale` becomes `stale`
    /// (`{"kind":"update_failed",…}`), unless a drawing runs: its `drawing` stays, since the
    /// drawing will show the change. `false` when nothing was written.
    pub async fn fail_project_map_update(&self, space_id: &str, repo_key: &str, stale: &str, now: DateTime<Utc>) -> Result<bool, DbError> {
        let done = sqlx::query("UPDATE dev_project_maps SET stale = ?, updated_at = ? WHERE space_id = ? AND repo_key = ? AND draw_id IS NULL")
            .bind(stale)
            .bind(now)
            .bind(space_id)
            .bind(repo_key)
            .execute(&self.pool)
            .await?;
        Ok(done.rows_affected() == 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    #[tokio::test]
    async fn a_drawing_claims_saves_or_fails_once_and_the_down_migration_takes_the_table_out() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let t0 = Utc::now();
        let before = t0 - Duration::minutes(20);
        assert!(db.project_map("s1", "github.com/a/b").await.unwrap().is_none());

        let drawing = stale_drawing("ada", t0);
        assert!(db.claim_project_map_draw("s1", "github.com/a/b", "d1", &drawing, r#"{"parts":[]}"#, t0, before).await.unwrap());
        assert!(!db.claim_project_map_draw("s1", "github.com/a/b", "d2", &stale_drawing("ben", t0), "{}", t0, before).await.unwrap(), "a second press does nothing");
        let row = db.project_map("s1", "github.com/a/b").await.unwrap().unwrap();
        let stale: serde_json::Value = serde_json::from_str(row.stale.as_deref().unwrap()).unwrap();
        assert_eq!((stale["kind"].as_str(), stale["by_bot_id"].as_str()), (Some("drawing"), Some("ada")));
        assert_eq!(row.draw_id.as_deref(), Some("d1"));
        assert_eq!(row.map.as_deref(), Some(r#"{"parts":[]}"#), "the first press stores the placeholder");

        assert!(!db.save_project_map("s1", "github.com/a/b", "d2", "{}", t0).await.unwrap(), "only the drawing that holds the row saves");
        assert!(db.save_project_map("s1", "github.com/a/b", "d1", r#"{"version":1}"#, t0).await.unwrap());
        let row = db.project_map("s1", "github.com/a/b").await.unwrap().unwrap();
        assert_eq!((row.map.as_deref(), row.stale, row.draw_id), (Some(r#"{"version":1}"#), None, None));

        // A redraw that fails keeps the old map and says why
        assert!(db.claim_project_map_draw("s1", "github.com/a/b", "d3", &drawing, r#"{"parts":[]}"#, t0, before).await.unwrap());
        assert_eq!(db.project_map("s1", "github.com/a/b").await.unwrap().unwrap().map.as_deref(), Some(r#"{"version":1}"#), "a redraw keeps the stored map");
        assert!(db.fail_project_map_draw("s1", "github.com/a/b", "d3", "No map was saved.", t0).await.unwrap());
        assert!(!db.fail_project_map_draw("s1", "github.com/a/b", "d3", "again", t0).await.unwrap());
        let row = db.project_map("s1", "github.com/a/b").await.unwrap().unwrap();
        assert_eq!(row.map.as_deref(), Some(r#"{"version":1}"#));
        let stale: serde_json::Value = serde_json::from_str(row.stale.as_deref().unwrap()).unwrap();
        assert_eq!(stale, serde_json::json!({"kind": "draw_failed", "why": "No map was saved."}));

        // A drawing whose turn can't still be running is taken over
        assert!(db.claim_project_map_draw("s1", "github.com/a/b", "d4", &drawing, "{}", before - Duration::minutes(1), before - Duration::minutes(30)).await.unwrap());
        assert!(db.claim_project_map_draw("s1", "github.com/a/b", "d5", &drawing, "{}", t0, before).await.unwrap());
        // Per space
        assert!(db.claim_project_map_draw("s2", "github.com/a/b", "d6", &drawing, "{}", t0, before).await.unwrap());

        // project-map-cards: an update swaps only the map it read; a failed one marks stale
        // unless a drawing runs
        let held = db.project_map("s1", "github.com/a/b").await.unwrap().unwrap().map.unwrap();
        assert!(db.save_project_map("s1", "github.com/a/b", "d5", r#"{"version":1,"n":1}"#, t0).await.unwrap());
        assert!(!db.swap_project_map("s1", "github.com/a/b", &held, r#"{"n":2}"#, t0).await.unwrap(), "the map changed since it was read");
        assert!(db.swap_project_map("s1", "github.com/a/b", r#"{"version":1,"n":1}"#, r#"{"version":1,"n":2}"#, t0).await.unwrap());
        let failed = r#"{"kind":"update_failed","change_id":"pr_9","why":"x"}"#;
        assert!(db.fail_project_map_update("s1", "github.com/a/b", failed, t0).await.unwrap());
        assert_eq!(db.project_map("s1", "github.com/a/b").await.unwrap().unwrap().stale.as_deref(), Some(failed));
        assert!(db.claim_project_map_draw("s1", "github.com/a/b", "d7", &drawing, "{}", t0, before).await.unwrap());
        assert!(!db.fail_project_map_update("s1", "github.com/a/b", failed, t0).await.unwrap(), "a running drawing keeps its stale");
        let row = db.project_map("s1", "github.com/a/b").await.unwrap().unwrap();
        assert_eq!((row.map.as_deref(), row.stale.as_deref()), (Some(r#"{"version":1,"n":2}"#), Some(drawing.as_str())));

        sqlx::raw_sql(DEV_PROJECT_MAPS_DOWN).execute(&db.pool).await.unwrap();
        assert!(db.project_map("s1", "github.com/a/b").await.is_err(), "the table is gone");
        db.migrate_project_maps().await.unwrap();
        assert!(db.project_map("s1", "github.com/a/b").await.unwrap().is_none());
    }

    #[tokio::test]
    async fn linked_folders_add_once_per_id_and_path_remove_and_the_down_migration_takes_the_table_out() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let row = |id: &str, path: &str| LinkedFolderRow {
            space_id: "s1".into(),
            repo_key: "k".into(),
            id: id.into(),
            path: path.into(),
            added_at: Utc::now(),
            added_by: "person".into(),
        };
        assert!(db.add_linked_folder(&row("core", "/w/core")).await.unwrap());
        assert!(!db.add_linked_folder(&row("core", "/w/other")).await.unwrap(), "same id");
        assert!(!db.add_linked_folder(&row("core-2", "/w/core")).await.unwrap(), "same path");
        assert!(db.add_linked_folder(&LinkedFolderRow { repo_key: "k2".into(), ..row("core", "/w/core") }).await.unwrap(), "per project");
        let list = db.linked_folders("s1", "k").await.unwrap();
        assert_eq!(list.iter().map(|r| (r.id.as_str(), r.path.as_str())).collect::<Vec<_>>(), [("core", "/w/core")]);
        assert_eq!(db.linked_folders_of_space("s1").await.unwrap().len(), 2);
        assert!(db.remove_linked_folder("s1", "k", "core").await.unwrap());
        assert!(!db.remove_linked_folder("s1", "k", "core").await.unwrap());
        assert!(db.linked_folders("s1", "k").await.unwrap().is_empty());

        sqlx::raw_sql(DEV_LINKED_FOLDERS_DOWN).execute(&db.pool).await.unwrap();
        assert!(db.linked_folders("s1", "k").await.is_err(), "the table is gone");
        db.migrate_linked_folders().await.unwrap();
        assert!(db.linked_folders("s1", "k").await.unwrap().is_empty());
    }
}
