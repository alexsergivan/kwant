//! Work transparency slice 1: the bot's own work plan, per bot and scope (a thread, else a chat),
//! so a plan item keeps its id (`p<n>`) across turns. See [`crate::drivers::plan`].
//!
//! Add-only: one new table, written only by a running turn ([`crate::server::activity`]) and read
//! only to seed the next turn's plan. Left out of exports and space moves (an imported bundle has no
//! use for an old to-do list); a move lists it under `left_behind.tables` like any table it doesn't
//! carry. Item texts are masked and cut before they get here; no thinking text or tool arguments.
//!
//! Rollback: reverting the code leaves the table unused; `DROP TABLE bot_plan_items` removes it.

use super::{Database, DbError};
use crate::drivers::plan::{ItemStatus, PlanItem};

const CREATE_PLAN_ITEMS: &str = "CREATE TABLE IF NOT EXISTS bot_plan_items (
    id TEXT PRIMARY KEY,
    space_id TEXT NOT NULL,
    kwant_id TEXT NOT NULL,
    scope_kind TEXT NOT NULL CHECK (scope_kind IN ('thread', 'chat')),
    scope_id TEXT NOT NULL,
    n INTEGER NOT NULL,
    text TEXT NOT NULL,
    active_text TEXT,
    status TEXT NOT NULL CHECK (status IN ('pending', 'in_progress', 'completed', 'dropped')),
    turn_id TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    ended_at TEXT
)";

impl Database {
    pub(super) async fn migrate_plan_items(&self) -> Result<(), DbError> {
        for stmt in [
            CREATE_PLAN_ITEMS,
            "CREATE INDEX IF NOT EXISTS bot_plan_items_scope ON bot_plan_items (kwant_id, scope_kind, scope_id, n)",
        ] {
            sqlx::query(stmt).execute(&self.pool).await?;
        }
        Ok(())
    }

    /// The bot's plan items in this scope, by `n`.
    pub async fn list_plan_items(&self, kwant_id: &str, scope_kind: &str, scope_id: &str) -> Result<Vec<PlanItem>, DbError> {
        let rows: Vec<(i64, String, Option<String>, String, String)> = sqlx::query_as(
            "SELECT n, text, active_text, status, updated_at FROM bot_plan_items \
             WHERE kwant_id = ? AND scope_kind = ? AND scope_id = ? ORDER BY n",
        )
        .bind(kwant_id)
        .bind(scope_kind)
        .bind(scope_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .filter(|(n, ..)| *n > 0 && *n <= i64::from(u32::MAX))
            .map(|(n, text, active_text, status, updated_at)| PlanItem {
                id: format!("p{n}"),
                n: n as u32,
                text,
                active_text,
                status: ItemStatus::parse(&status).unwrap_or(ItemStatus::Pending),
                updated_at,
            })
            .collect())
    }

    /// Saves the scope's whole plan as it stands after `turn_id`'s newest list: every item upserted
    /// by its id, and the scope's rows the plan no longer holds (dropped items the cap removed)
    /// deleted. One transaction, so a reader sees the old plan or the new one.
    pub async fn save_plan_items(
        &self,
        space_id: &str,
        kwant_id: &str,
        scope_kind: &str,
        scope_id: &str,
        turn_id: &str,
        items: &[PlanItem],
    ) -> Result<(), DbError> {
        if items.is_empty() {
            return Ok(());
        }
        let mut tx = self.pool.begin().await?;
        for item in items {
            let ended = matches!(item.status, ItemStatus::Completed | ItemStatus::Dropped).then_some(item.updated_at.as_str());
            sqlx::query(
                "INSERT INTO bot_plan_items \
                 (id, space_id, kwant_id, scope_kind, scope_id, n, text, active_text, status, turn_id, created_at, updated_at, ended_at) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) \
                 ON CONFLICT(id) DO UPDATE SET text = excluded.text, active_text = excluded.active_text, \
                 status = excluded.status, turn_id = excluded.turn_id, updated_at = excluded.updated_at, \
                 ended_at = CASE WHEN excluded.ended_at IS NULL THEN NULL ELSE COALESCE(bot_plan_items.ended_at, excluded.ended_at) END",
            )
            .bind(format!("plan:{kwant_id}:{scope_kind}:{scope_id}:{}", item.n))
            .bind(space_id)
            .bind(kwant_id)
            .bind(scope_kind)
            .bind(scope_id)
            .bind(i64::from(item.n))
            .bind(item.text.as_str())
            .bind(item.active_text.as_deref())
            .bind(item.status.as_str())
            .bind(turn_id)
            .bind(item.updated_at.as_str())
            .bind(item.updated_at.as_str())
            .bind(ended)
            .execute(&mut *tx)
            .await?;
        }
        let kept = vec!["?"; items.len()].join(", ");
        let sql = format!("DELETE FROM bot_plan_items WHERE kwant_id = ? AND scope_kind = ? AND scope_id = ? AND n NOT IN ({kept})");
        let mut delete = sqlx::query(&sql).bind(kwant_id).bind(scope_kind).bind(scope_id);
        for item in items {
            delete = delete.bind(i64::from(item.n));
        }
        delete.execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::drivers::plan::{parse, Plan};
    use serde_json::json;

    /// A saved row as the tests read it back: id, n, status, turn_id, ended_at.
    type SavedRow = (String, i64, String, Option<String>, Option<String>);

    fn list(items: &[(&str, &str)]) -> crate::drivers::plan::PlanList {
        let todos: Vec<_> = items.iter().map(|(c, s)| json!({"content": c, "status": s, "activeForm": c})).collect();
        parse("TodoWrite", &json!({ "todos": todos })).unwrap()
    }

    #[tokio::test]
    async fn a_plan_round_trips_and_keeps_its_ids_in_the_next_turn() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let mut plan = Plan::default();
        plan.apply(list(&[("A", "completed"), ("B", "in_progress")]), |t| t.to_string(), "2026-12-19T10:00:00.000Z");
        db.save_plan_items("spc", "k1", "thread", "th1", "turn1", plan.items()).await.unwrap();

        let saved = db.list_plan_items("k1", "thread", "th1").await.unwrap();
        assert_eq!(saved, plan.items().to_vec());
        assert!(db.list_plan_items("k2", "thread", "th1").await.unwrap().is_empty(), "another bot's plan is its own");
        assert!(db.list_plan_items("k1", "chat", "th1").await.unwrap().is_empty());

        // the next turn: seeded, B ticked, C added, A dropped
        let mut next = Plan::default();
        next.seed(saved);
        next.apply(list(&[("B", "completed"), ("C", "pending")]), |t| t.to_string(), "2026-12-19T11:00:00.000Z");
        db.save_plan_items("spc", "k1", "thread", "th1", "turn2", next.items()).await.unwrap();
        let rows: Vec<SavedRow> =
            sqlx::query_as("SELECT id, n, status, turn_id, ended_at FROM bot_plan_items ORDER BY n").fetch_all(&db.pool).await.unwrap();
        let s = |t: &str| t.to_string();
        let want: Vec<SavedRow> = vec![
            (s("plan:k1:thread:th1:1"), 1, s("dropped"), Some(s("turn2")), Some(s("2026-12-19T10:00:00.000Z"))),
            (s("plan:k1:thread:th1:2"), 2, s("completed"), Some(s("turn2")), Some(s("2026-12-19T11:00:00.000Z"))),
            (s("plan:k1:thread:th1:3"), 3, s("pending"), Some(s("turn2")), None),
        ];
        assert_eq!(rows, want, "A was done before it was dropped: its first end time stays");
    }

    #[tokio::test]
    async fn rows_the_cap_removed_are_deleted() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let mut plan = Plan::default();
        let first: Vec<(String, &str)> = (1..=40).map(|i| (format!("old {i}"), "pending")).collect();
        let first: Vec<(&str, &str)> = first.iter().map(|(t, s)| (t.as_str(), *s)).collect();
        plan.apply(list(&first), |t| t.to_string(), "t1");
        db.save_plan_items("spc", "k", "chat", "c", "turn1", plan.items()).await.unwrap();
        let second: Vec<(String, &str)> = (1..=30).map(|i| (format!("new {i}"), "pending")).collect();
        let second: Vec<(&str, &str)> = second.iter().map(|(t, s)| (t.as_str(), *s)).collect();
        plan.apply(list(&second), |t| t.to_string(), "t2");
        db.save_plan_items("spc", "k", "chat", "c", "turn2", plan.items()).await.unwrap();
        let saved = db.list_plan_items("k", "chat", "c").await.unwrap();
        assert_eq!(saved.len(), crate::drivers::plan::MAX_ITEMS);
        assert_eq!(saved[0].n, 21, "old 1..20 made room");
    }

    /// The migration only adds; running it again keeps the rows; `DROP TABLE` rolls it back and the
    /// rest of the database is untouched; the next start makes it again.
    #[tokio::test]
    async fn the_migration_is_additive_and_drop_table_rolls_it_back() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let mut plan = Plan::default();
        plan.apply(list(&[("A", "pending")]), |t| t.to_string(), "t1");
        db.save_plan_items("spc", "k", "chat", "c", "turn1", plan.items()).await.unwrap();
        db.migrate_plan_items().await.unwrap();
        assert_eq!(db.list_plan_items("k", "chat", "c").await.unwrap().len(), 1, "a second run keeps the rows");

        let tables = |db: &Database| {
            let pool = db.pool.clone();
            async move {
                let names: Vec<(String,)> =
                    sqlx::query_as("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name").fetch_all(&pool).await.unwrap();
                names.into_iter().map(|(n,)| n).collect::<Vec<_>>()
            }
        };
        let before = tables(&db).await;
        assert!(before.contains(&"bot_plan_items".to_string()));
        sqlx::query("DROP TABLE bot_plan_items").execute(&db.pool).await.unwrap();
        let after = tables(&db).await;
        assert_eq!(after, before.iter().filter(|t| *t != "bot_plan_items").cloned().collect::<Vec<_>>());
        assert!(db.list_plan_items("k", "chat", "c").await.is_err(), "a turn reads this as no saved plan");
        drop(db);

        let db = Database::init(tmp.path()).await.unwrap();
        assert!(db.list_plan_items("k", "chat", "c").await.unwrap().is_empty());
    }
}
