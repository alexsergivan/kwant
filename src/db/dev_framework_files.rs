//! df7b framework-files-pr: one row per "Add {Framework} files" chat the person started, so a second
//! press while that chat is open is refused and a turn today's spending stop held starts after it
//! lifts. Add-only: one new table and its index, no foreign key, so a rebuild of another table
//! can't drop it. [`DEV_FRAMEWORK_FILES_DOWN`] takes it back out.
//!
//! `repo_key` is the entry's key as the Dev mode reply shows it (`github.com/acme/web`); `turn` is
//! `started`, `spend_held` or `stopped` (the person archived the chat before a held turn started).

use super::{Database, DbError};
use sqlx::FromRow;

/// Undoes [`Database::migrate_dev_framework_files`].
pub const DEV_FRAMEWORK_FILES_DOWN: &str = "DROP INDEX IF EXISTS dev_framework_files_repo; DROP TABLE IF EXISTS dev_framework_files;";

pub const FILES_TURN_STARTED: &str = "started";
pub const FILES_TURN_SPEND_HELD: &str = "spend_held";
pub const FILES_TURN_STOPPED: &str = "stopped";

#[derive(Debug, Clone, PartialEq, FromRow)]
pub struct FilesChatRow {
    pub id: String,
    pub space_id: String,
    pub repo_key: String,
    pub framework_id: String,
    pub team_id: String,
    /// The team's lead, whose turn it is.
    pub kwant_id: String,
    pub thread_id: String,
    pub turn: String,
    /// Unix milliseconds.
    pub created_at: i64,
}

impl Database {
    pub(crate) async fn migrate_dev_framework_files(&self) -> Result<(), DbError> {
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS dev_framework_files (
                id TEXT PRIMARY KEY,
                space_id TEXT NOT NULL,
                repo_key TEXT NOT NULL,
                framework_id TEXT NOT NULL,
                team_id TEXT NOT NULL,
                kwant_id TEXT NOT NULL,
                thread_id TEXT NOT NULL,
                turn TEXT NOT NULL,
                created_at INTEGER NOT NULL
            )",
        )
        .execute(&self.pool)
        .await?;
        sqlx::query("CREATE INDEX IF NOT EXISTS dev_framework_files_repo ON dev_framework_files (space_id, repo_key, framework_id)").execute(&self.pool).await?;
        Ok(())
    }

    pub async fn add_framework_files_chat(&self, r: &FilesChatRow) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO dev_framework_files (id, space_id, repo_key, framework_id, team_id, kwant_id, thread_id, turn, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&r.id)
        .bind(&r.space_id)
        .bind(&r.repo_key)
        .bind(&r.framework_id)
        .bind(&r.team_id)
        .bind(&r.kwant_id)
        .bind(&r.thread_id)
        .bind(&r.turn)
        .bind(r.created_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Every add-files chat of `space_id`, oldest first.
    pub async fn framework_files_chats(&self, space_id: &str) -> Result<Vec<FilesChatRow>, DbError> {
        Ok(sqlx::query_as("SELECT * FROM dev_framework_files WHERE space_id = ? ORDER BY created_at, id").bind(space_id).fetch_all(&self.pool).await?)
    }

    /// Every add-files chat whose turn today's spending stop held, in any space, oldest first.
    pub async fn framework_files_held(&self) -> Result<Vec<FilesChatRow>, DbError> {
        Ok(sqlx::query_as("SELECT * FROM dev_framework_files WHERE turn = ? ORDER BY created_at, id").bind(FILES_TURN_SPEND_HELD).fetch_all(&self.pool).await?)
    }

    /// Moves row `id` from turn `from` to `to`; false when it wasn't at `from` (someone else moved it).
    pub async fn set_framework_files_turn(&self, id: &str, from: &str, to: &str) -> Result<bool, DbError> {
        Ok(sqlx::query("UPDATE dev_framework_files SET turn = ? WHERE id = ? AND turn = ?").bind(to).bind(id).bind(from).execute(&self.pool).await?.rows_affected() == 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, space: &str, turn: &str, at: i64) -> FilesChatRow {
        FilesChatRow {
            id: id.into(),
            space_id: space.into(),
            repo_key: "github.com/acme/web".into(),
            framework_id: "bmad".into(),
            team_id: "t1".into(),
            kwant_id: "k1".into(),
            thread_id: format!("th-{id}"),
            turn: turn.into(),
            created_at: at,
        }
    }

    #[tokio::test]
    async fn chats_are_per_space_turns_move_once_and_the_down_migration_takes_them_out() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        assert!(db.framework_files_chats("s1").await.unwrap().is_empty());
        db.add_framework_files_chat(&row("a", "s1", FILES_TURN_STARTED, 1)).await.unwrap();
        db.add_framework_files_chat(&row("b", "s1", FILES_TURN_SPEND_HELD, 2)).await.unwrap();
        db.add_framework_files_chat(&row("c", "s2", FILES_TURN_SPEND_HELD, 3)).await.unwrap();
        assert_eq!(db.framework_files_chats("s1").await.unwrap(), [row("a", "s1", FILES_TURN_STARTED, 1), row("b", "s1", FILES_TURN_SPEND_HELD, 2)]);
        let held: Vec<String> = db.framework_files_held().await.unwrap().into_iter().map(|r| r.id).collect();
        assert_eq!(held, ["b", "c"]);
        assert!(db.set_framework_files_turn("b", FILES_TURN_SPEND_HELD, FILES_TURN_STARTED).await.unwrap());
        assert!(!db.set_framework_files_turn("b", FILES_TURN_SPEND_HELD, FILES_TURN_STARTED).await.unwrap(), "only once");
        assert_eq!(db.framework_files_held().await.unwrap().len(), 1);

        sqlx::raw_sql(DEV_FRAMEWORK_FILES_DOWN).execute(&db.pool).await.unwrap();
        assert!(db.framework_files_chats("s1").await.is_err(), "the table is gone");
        db.migrate_dev_framework_files().await.unwrap();
        assert!(db.framework_files_chats("s1").await.unwrap().is_empty());
    }
}
