//! What an MCP server said about itself the last time kwnt connected to it (26f): its
//! `serverInfo.name`. Home Assistant's (`home-assistant`) makes its locks, doors and alarms
//! always ask ([`crate::mcp::home_floor`]). Kept beside `mcp_servers` rather than in it, so an
//! older kwnt reading the servers table is untouched; it goes with its server, and when the
//! server's entry changes ([`crate::mcp::entry_hash`]).

use super::{models::*, Database, DbError};
use crate::mcp::{entry_hash, EntryHash};
use chrono::Utc;

const CREATE_MCP_SERVER_FACTS: &str = "CREATE TABLE IF NOT EXISTS mcp_server_facts (
    server_id TEXT PRIMARY KEY,
    reported_name TEXT,
    seen_at TIMESTAMP NOT NULL
)";

/// A deleted server takes its facts with it, whichever path deleted it.
const SERVER_GONE: &str = "CREATE TRIGGER IF NOT EXISTS mcp_server_facts_server_gone AFTER DELETE ON mcp_servers BEGIN \
    DELETE FROM mcp_server_facts WHERE server_id = OLD.id; END";

const SAVE: &str = "INSERT INTO mcp_server_facts (server_id, reported_name, seen_at) VALUES (?, ?, ?) \
    ON CONFLICT(server_id) DO UPDATE SET reported_name = excluded.reported_name, seen_at = excluded.seen_at";

/// A stored server's entry with what is stored about it, read together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryFacts {
    pub entry: EntryHash,
    /// As [`Database::mcp_reported_name`] gives it.
    pub reported: Option<Option<String>>,
}

impl Database {
    pub(super) async fn migrate_mcp_server_facts(&self) -> Result<(), DbError> {
        sqlx::query(CREATE_MCP_SERVER_FACTS).execute(&self.pool).await?;
        sqlx::query(SERVER_GONE).execute(&self.pool).await?;
        Ok(())
    }

    /// Stores what server `server_id`, reached at `entry`, said its name is (`None`: it sent
    /// none), unless its row is another entry by now. Whether it was stored.
    pub async fn save_mcp_reported_name_at(&self, server_id: &str, entry: &EntryHash, reported_name: Option<&str>) -> Result<bool, DbError> {
        let mut tx = self.begin_write().await?;
        let row: Option<McpServerRow> =
            sqlx::query_as("SELECT * FROM mcp_servers WHERE id = ?").bind(server_id).fetch_optional(&mut *tx).await?;
        if row.map(|r| entry_hash(&McpServer::from_row(r))).as_ref() != Some(entry) {
            tx.rollback().await?;
            return Ok(false);
        }
        sqlx::query(SAVE).bind(server_id).bind(reported_name).bind(Utc::now()).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(true)
    }

    /// Server `server_id`'s entry as it is stored now, and what is stored about it; `None` when
    /// the server is gone.
    pub async fn mcp_entry_facts(&self, server_id: &str) -> Result<Option<EntryFacts>, DbError> {
        let mut tx = self.pool.begin().await?;
        let row: Option<McpServerRow> =
            sqlx::query_as("SELECT * FROM mcp_servers WHERE id = ?").bind(server_id).fetch_optional(&mut *tx).await?;
        let fact: Option<(Option<String>,)> = sqlx::query_as("SELECT reported_name FROM mcp_server_facts WHERE server_id = ?")
            .bind(server_id)
            .fetch_optional(&mut *tx)
            .await?;
        tx.rollback().await?;
        Ok(row.map(|r| EntryFacts { entry: entry_hash(&McpServer::from_row(r)), reported: fact.map(|(name,)| name) }))
    }

    /// Tests only: stores a name whatever the server's entry is. kwnt itself uses
    /// [`Database::save_mcp_reported_name_at`].
    #[doc(hidden)]
    pub async fn save_mcp_reported_name(&self, server_id: &str, reported_name: Option<&str>) -> Result<(), DbError> {
        sqlx::query(SAVE).bind(server_id).bind(reported_name).bind(Utc::now()).execute(&self.pool).await?;
        Ok(())
    }

    /// What server `server_id` last said its name is: `None` when kwnt never stored it,
    /// `Some(None)` when the server sent none.
    pub async fn mcp_reported_name(&self, server_id: &str) -> Result<Option<Option<String>>, DbError> {
        let row: Option<(Option<String>,)> = sqlx::query_as("SELECT reported_name FROM mcp_server_facts WHERE server_id = ?")
            .bind(server_id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.map(|(name,)| name))
    }

    /// Forgets what server `server_id` said about itself. An edit that changes its entry does this
    /// itself ([`Database::update_mcp_server`]).
    pub async fn forget_mcp_server_facts(&self, server_id: &str) -> Result<(), DbError> {
        sqlx::query("DELETE FROM mcp_server_facts WHERE server_id = ?").bind(server_id).execute(&self.pool).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::spaces::SpaceId;

    fn house() -> McpServer {
        McpServer {
            id: String::new(),
            name: "house".into(),
            transport: "http".into(),
            command: None,
            args: vec![],
            url: Some("http://homeassistant.lan:8123/api/mcp".into()),
            env: Default::default(),
            headers: Default::default(),
            enabled: true,
            timeout_secs: 10,
            created_at: None,
        }
    }

    #[tokio::test]
    async fn a_name_is_stored_and_read_with_the_entry_it_was_heard_at() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let mut server = db.create_mcp_server(&SpaceId::default_space(), &house()).await.unwrap();
        let old = entry_hash(&server);
        assert_eq!(db.mcp_entry_facts(&server.id).await.unwrap(), Some(EntryFacts { entry: old, reported: None }));
        assert!(db.save_mcp_reported_name_at(&server.id, &old, Some("kwnt-echo")).await.unwrap());
        // Another name for the server is the same entry
        server.name = "villa".into();
        db.update_mcp_server(&server).await.unwrap();
        let kept = Some(Some("kwnt-echo".to_string()));
        assert_eq!(db.mcp_entry_facts(&server.id).await.unwrap(), Some(EntryFacts { entry: old, reported: kept }));
        // Its environment is part of the entry
        server.env.insert("HOUSE".into(), "http://two.lan/mcp".into());
        db.update_mcp_server(&server).await.unwrap();
        let new = entry_hash(&server);
        assert_ne!(old, new);
        assert!(!db.save_mcp_reported_name_at(&server.id, &old, Some("kwnt-echo")).await.unwrap(), "heard at the old entry");
        assert_eq!(db.mcp_entry_facts(&server.id).await.unwrap(), Some(EntryFacts { entry: new, reported: None }));
        assert!(db.save_mcp_reported_name_at(&server.id, &new, None).await.unwrap());
        assert_eq!(db.mcp_entry_facts(&server.id).await.unwrap(), Some(EntryFacts { entry: new, reported: Some(None) }));
        db.delete_mcp_server(&server.id).await.unwrap();
        assert!(!db.save_mcp_reported_name_at(&server.id, &new, None).await.unwrap(), "gone");
        assert_eq!(db.mcp_entry_facts(&server.id).await.unwrap(), None);
    }

    #[tokio::test]
    async fn facts_are_stored_replaced_and_go_with_their_server() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let id = db.create_mcp_server(&SpaceId::default_space(), &house()).await.unwrap().id;
        assert_eq!(db.mcp_reported_name(&id).await.unwrap(), None);
        db.save_mcp_reported_name(&id, Some("home-assistant")).await.unwrap();
        assert_eq!(db.mcp_reported_name(&id).await.unwrap(), Some(Some("home-assistant".into())));
        db.save_mcp_reported_name(&id, None).await.unwrap();
        assert_eq!(db.mcp_reported_name(&id).await.unwrap(), Some(None));
        db.save_mcp_reported_name(&id, Some("home-assistant")).await.unwrap();
        db.forget_mcp_server_facts(&id).await.unwrap();
        assert_eq!(db.mcp_reported_name(&id).await.unwrap(), None);
        db.save_mcp_reported_name(&id, Some("home-assistant")).await.unwrap();
        assert!(db.delete_mcp_server(&id).await.unwrap());
        assert_eq!(db.mcp_reported_name(&id).await.unwrap(), None, "goes with its server");
    }
}
