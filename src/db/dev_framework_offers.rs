//! df7 framework-detect: the repo + Framework offers the person dismissed ("Keep kwant default"),
//! per space, so the line isn't shown again. Add-only: one new table with no foreign key, so a
//! rebuild of another table can't drop it. [`DEV_FRAMEWORK_OFFERS_DOWN`] takes it back out.
//!
//! `repo_key` is the offer's key as the Dev mode reply shows it (`github.com/acme/web`,
//! `local:<team>`); `framework_id` is stored as given (the route checks it against the offers).

use super::{Database, DbError};

/// Undoes [`Database::migrate_dev_framework_offers`].
pub const DEV_FRAMEWORK_OFFERS_DOWN: &str = "DROP TABLE IF EXISTS dev_framework_dismissals;";

impl Database {
    pub(crate) async fn migrate_dev_framework_offers(&self) -> Result<(), DbError> {
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS dev_framework_dismissals (
                space_id TEXT NOT NULL,
                repo_key TEXT NOT NULL,
                framework_id TEXT NOT NULL,
                dismissed_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
                PRIMARY KEY (space_id, repo_key, framework_id)
            )",
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Keeps `repo_key` + `framework_id` from being offered again in `space_id`. Twice is once.
    pub async fn dismiss_framework_offer(&self, space_id: &str, repo_key: &str, framework_id: &str) -> Result<(), DbError> {
        sqlx::query("INSERT OR IGNORE INTO dev_framework_dismissals (space_id, repo_key, framework_id) VALUES (?, ?, ?)")
            .bind(space_id)
            .bind(repo_key)
            .bind(framework_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// `(repo_key, framework_id)` of every dismissal in `space_id`, oldest first.
    pub async fn dismissed_framework_offers(&self, space_id: &str) -> Result<Vec<(String, String)>, DbError> {
        Ok(sqlx::query_as("SELECT repo_key, framework_id FROM dev_framework_dismissals WHERE space_id = ? ORDER BY dismissed_at, repo_key, framework_id")
            .bind(space_id)
            .fetch_all(&self.pool)
            .await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn dismissals_are_per_space_and_the_down_migration_takes_them_out() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        assert!(db.dismissed_framework_offers("s1").await.unwrap().is_empty());
        db.dismiss_framework_offer("s1", "github.com/acme/web", "bmad").await.unwrap();
        db.dismiss_framework_offer("s1", "github.com/acme/web", "bmad").await.unwrap();
        db.dismiss_framework_offer("s2", "local:notes", "bmad").await.unwrap();
        assert_eq!(db.dismissed_framework_offers("s1").await.unwrap(), [("github.com/acme/web".to_string(), "bmad".to_string())]);
        assert_eq!(db.dismissed_framework_offers("s2").await.unwrap(), [("local:notes".to_string(), "bmad".to_string())]);

        sqlx::raw_sql(DEV_FRAMEWORK_OFFERS_DOWN).execute(&db.pool).await.unwrap();
        assert!(db.dismissed_framework_offers("s1").await.is_err(), "the table is gone");
        db.migrate_dev_framework_offers().await.unwrap();
        assert!(db.dismissed_framework_offers("s1").await.unwrap().is_empty());
    }
}
