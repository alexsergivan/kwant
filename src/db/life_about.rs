//! kwant Life onboarding "About you" (onboarding spec §2, slice G1b): what the person told kwant
//! about themselves, one row per key and space (`life_about`), mirrored into the Truth Ledger as
//! a space fact the person decided, and forgotten with every ledger row that mirror left.
//!
//! - The table is add-only. `key` is one of [`FIXED_KEYS`] or `note:<id>`; the CHECK refuses
//!   anything else, so there is no key for a phone number, an address, health details or an ID.
//! - Writing a key (in one transaction): the row, a new mirror fact (`scope = 'space'`,
//!   `source_ref = 'life_about:<row id>'`, trust and decision the person's), the old mirror's
//!   open disputes dismissed and the old mirror superseded by the new one. `birthday` also writes
//!   `life_spaces.my_birthday`; `home` may write the install's `location` setting (§2.2).
//! - Forgetting a key, "Forget my Life data" and a moved-in half copy's delete run
//!   [`PURGE_LIFE_ABOUT`]: every ledger row of the mirror goes, superseded history included.
//! - Only About you changes an About fact: the ledger's promote, expire and resolve refuse one
//!   with [`EDIT_IN_ABOUT_YOU`] (see `truth_ledger.rs`).
//!
//! The four delete guards get a Life branch ([`LIFE_TRIGGER_SQL`]); [`Database::migrate_life_about_purge`]
//! puts it in on every start, whatever text an earlier binary left (spec §2.4, "Migration").
//! Rollback: docs/mission-control.md §21.

use super::spaces::{SpaceId, DEFAULT_SPACE_ID};
use super::truth_ledger::{dismiss_dispute_in, insert_fact_tx, NewFact};
use super::{Database, DbError};
use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::{FromRow, SqliteConnection};

/// The fixed keys, in the order the `[About the person]` block lists them (review 12: notes come
/// after, so the 1 KB cap cuts notes, never the name or the city).
pub const FIXED_KEYS: [&str; 6] = ["name", "home", "travel", "work_hours", "focus", "birthday"];
/// Notes ("one small question at a time") a space may keep. No G1 UI writes them.
pub const MAX_NOTES: i64 = 20;
/// What an About fact's `source_ref` starts with. Matched with `GLOB 'life_about:*'` in SQL
/// (case-sensitive, no `_` wildcard) and [`is_about_ref`] in Rust, never with `LIKE`.
pub const SOURCE_REF_PREFIX: &str = "life_about:";
/// The code (409) of a ledger write refused because the fact is About you's.
pub const EDIT_IN_ABOUT_YOU: &str = "edit_in_about_you";

/// Whether `source_ref` is an About fact's: exactly `GLOB 'life_about:*'`.
pub fn is_about_ref(source_ref: Option<&str>) -> bool {
    source_ref.is_some_and(|r| r.starts_with(SOURCE_REF_PREFIX))
}

pub(super) const LIFE_ABOUT_TABLE: &str = "CREATE TABLE IF NOT EXISTS life_about (
    id TEXT PRIMARY KEY, space_id TEXT NOT NULL,
    key TEXT NOT NULL CHECK (key IN ('name','home','travel','birthday','work_hours','focus') OR key LIKE 'note:%'),
    value TEXT NOT NULL CHECK (length(value) BETWEEN 1 AND 200),
    statement TEXT NOT NULL CHECK (length(statement) BETWEEN 1 AND 240),
    source TEXT NOT NULL CHECK (source IN ('person')),
    fact_id TEXT,
    created_at TIMESTAMP NOT NULL, updated_at TIMESTAMP NOT NULL,
    UNIQUE (space_id, key))";

/// The four delete guards exactly as main's `migrate_truth_ledger` writes them (before G1b), so
/// [`Database::migrate_life_about_purge`] can tell main's text from a hand-edited one.
#[doc(hidden)]
pub const MAIN_TRIGGER_SQL: [(&str, &str); 4] = [
    (
        "knowledge_facts_no_delete",
        "CREATE TRIGGER IF NOT EXISTS knowledge_facts_no_delete BEFORE DELETE ON knowledge_facts \
         WHEN NOT (old.scope = 'bot' AND EXISTS (SELECT 1 FROM fact_purge_permits WHERE scope_id = old.scope_id)) BEGIN \
         SELECT RAISE(ABORT, 'facts are deleted only with their bot or import'); END",
    ),
    (
        "fact_events_no_delete",
        "CREATE TRIGGER IF NOT EXISTS fact_events_no_delete BEFORE DELETE ON fact_events \
         WHEN EXISTS (SELECT 1 FROM knowledge_facts f WHERE f.id = old.fact_id \
           AND NOT (f.scope = 'bot' AND EXISTS (SELECT 1 FROM fact_purge_permits p WHERE p.scope_id = f.scope_id))) BEGIN \
         SELECT RAISE(ABORT, 'fact_events is append-only'); END",
    ),
    (
        "fact_disputes_no_delete",
        "CREATE TRIGGER IF NOT EXISTS fact_disputes_no_delete BEFORE DELETE ON fact_disputes \
         WHEN NOT EXISTS (SELECT 1 FROM knowledge_facts f JOIN fact_purge_permits p ON p.scope_id = f.scope_id \
           WHERE f.scope = 'bot' AND f.id IN (old.fact_a, old.fact_b)) BEGIN \
         SELECT RAISE(ABORT, 'disputes are deleted only with their bot or import'); END",
    ),
    (
        "knowledge_facts_terminal",
        "CREATE TRIGGER IF NOT EXISTS knowledge_facts_terminal BEFORE UPDATE ON knowledge_facts \
         WHEN old.status = 'superseded' AND (new.status IS NOT 'superseded' OR new.statement IS NOT old.statement \
           OR new.trust IS NOT old.trust OR new.scope IS NOT old.scope OR new.decided_by IS NOT old.decided_by \
           OR (old.superseded_by IS NOT NULL AND new.superseded_by IS NOT old.superseded_by)) BEGIN \
         SELECT RAISE(ABORT, 'superseded facts are final'); END",
    ),
];

/// The same four with the Life branch (spec §2.4): a space fact whose `source_ref` is an About
/// fact's, written by the person, may be deleted while `fact_purge_permits` holds
/// `'life_about:' || space_id`; and while it is held, a superseded fact pointing at such a fact
/// may have `superseded_by` set to NULL (nothing else about it may change). The bot branches are
/// main's. `truth_ledger::triggers()` uses these texts, so a fresh database gets them too.
pub const LIFE_TRIGGER_SQL: [(&str, &str); 4] = [
    (
        "knowledge_facts_no_delete",
        "CREATE TRIGGER IF NOT EXISTS knowledge_facts_no_delete BEFORE DELETE ON knowledge_facts \
         WHEN NOT ((old.scope = 'bot' AND EXISTS (SELECT 1 FROM fact_purge_permits WHERE scope_id = old.scope_id)) \
           OR (old.scope = 'space' AND old.source_ref GLOB 'life_about:*' AND old.source_kind = 'person' AND old.trust = 'person' \
             AND EXISTS (SELECT 1 FROM fact_purge_permits p WHERE p.scope_id = 'life_about:' || old.space_id))) BEGIN \
         SELECT RAISE(ABORT, 'facts are deleted only with their bot or import'); END",
    ),
    (
        "fact_events_no_delete",
        "CREATE TRIGGER IF NOT EXISTS fact_events_no_delete BEFORE DELETE ON fact_events \
         WHEN EXISTS (SELECT 1 FROM knowledge_facts f WHERE f.id = old.fact_id \
           AND NOT ((f.scope = 'bot' AND EXISTS (SELECT 1 FROM fact_purge_permits p WHERE p.scope_id = f.scope_id)) \
             OR (f.scope = 'space' AND f.source_ref GLOB 'life_about:*' AND f.source_kind = 'person' AND f.trust = 'person' \
               AND EXISTS (SELECT 1 FROM fact_purge_permits p WHERE p.scope_id = 'life_about:' || f.space_id)))) BEGIN \
         SELECT RAISE(ABORT, 'fact_events is append-only'); END",
    ),
    (
        "fact_disputes_no_delete",
        "CREATE TRIGGER IF NOT EXISTS fact_disputes_no_delete BEFORE DELETE ON fact_disputes \
         WHEN NOT EXISTS (SELECT 1 FROM knowledge_facts f WHERE f.id IN (old.fact_a, old.fact_b) \
           AND ((f.scope = 'bot' AND EXISTS (SELECT 1 FROM fact_purge_permits p WHERE p.scope_id = f.scope_id)) \
             OR (f.scope = 'space' AND f.source_ref GLOB 'life_about:*' AND f.source_kind = 'person' AND f.trust = 'person' \
               AND EXISTS (SELECT 1 FROM fact_purge_permits p WHERE p.scope_id = 'life_about:' || f.space_id)))) BEGIN \
         SELECT RAISE(ABORT, 'disputes are deleted only with their bot or import'); END",
    ),
    (
        "knowledge_facts_terminal",
        "CREATE TRIGGER IF NOT EXISTS knowledge_facts_terminal BEFORE UPDATE ON knowledge_facts \
         WHEN old.status = 'superseded' AND (new.status IS NOT 'superseded' OR new.statement IS NOT old.statement \
           OR new.trust IS NOT old.trust OR new.scope IS NOT old.scope OR new.decided_by IS NOT old.decided_by \
           OR (old.superseded_by IS NOT NULL AND new.superseded_by IS NOT old.superseded_by \
             AND NOT (new.superseded_by IS NULL AND EXISTS (SELECT 1 FROM knowledge_facts w \
               WHERE w.id = old.superseded_by AND w.scope = 'space' AND w.source_ref GLOB 'life_about:*' \
                 AND w.source_kind = 'person' AND w.trust = 'person' \
                 AND EXISTS (SELECT 1 FROM fact_purge_permits p WHERE p.scope_id = 'life_about:' || w.space_id))))) BEGIN \
         SELECT RAISE(ABORT, 'superseded facts are final'); END",
    ),
];

/// Every ledger row of the space's About facts, inside the caller's transaction. Binds `?1` (the
/// space id) and `?2` (one exact `source_ref`, `'life_about:<row id>'`, or NULL for all of the
/// space's) to every statement, like `PURGE_BOT_FACTS`' loop; RESTORE reads neither.
pub const PURGE_LIFE_ABOUT: &[&str] = &[
    "INSERT OR IGNORE INTO fact_purge_permits (scope_id) VALUES ('life_about:' || ?1)",
    // Losers of disputes an About fact won, and an About fact's own older versions, point at it
    "UPDATE knowledge_facts SET superseded_by = NULL, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now') \
     WHERE superseded_by IN (SELECT id FROM knowledge_facts WHERE scope = 'space' AND space_id = ?1 \
       AND source_ref GLOB 'life_about:*' AND (?2 IS NULL OR source_ref = ?2) AND source_kind = 'person' AND trust = 'person')",
    "DELETE FROM fact_evidence WHERE fact_id IN (SELECT id FROM knowledge_facts WHERE scope = 'space' AND space_id = ?1 \
       AND source_ref GLOB 'life_about:*' AND (?2 IS NULL OR source_ref = ?2) AND source_kind = 'person' AND trust = 'person')",
    "DELETE FROM fact_citations WHERE fact_id IN (SELECT id FROM knowledge_facts WHERE scope = 'space' AND space_id = ?1 \
       AND source_ref GLOB 'life_about:*' AND (?2 IS NULL OR source_ref = ?2) AND source_kind = 'person' AND trust = 'person')",
    "DELETE FROM fact_citations WHERE cited_by_kind = 'fact' AND cited_by_id IN (SELECT id FROM knowledge_facts \
       WHERE scope = 'space' AND space_id = ?1 AND source_ref GLOB 'life_about:*' AND (?2 IS NULL OR source_ref = ?2) \
       AND source_kind = 'person' AND trust = 'person')",
    "DELETE FROM fact_disputes WHERE fact_a IN (SELECT id FROM knowledge_facts WHERE scope = 'space' AND space_id = ?1 \
       AND source_ref GLOB 'life_about:*' AND (?2 IS NULL OR source_ref = ?2) AND source_kind = 'person' AND trust = 'person') \
     OR fact_b IN (SELECT id FROM knowledge_facts WHERE scope = 'space' AND space_id = ?1 \
       AND source_ref GLOB 'life_about:*' AND (?2 IS NULL OR source_ref = ?2) AND source_kind = 'person' AND trust = 'person')",
    "DELETE FROM fact_events WHERE fact_id IN (SELECT id FROM knowledge_facts WHERE scope = 'space' AND space_id = ?1 \
       AND source_ref GLOB 'life_about:*' AND (?2 IS NULL OR source_ref = ?2) AND source_kind = 'person' AND trust = 'person')",
    "DELETE FROM knowledge_facts WHERE id IN (SELECT id FROM knowledge_facts WHERE scope = 'space' AND space_id = ?1 \
       AND source_ref GLOB 'life_about:*' AND (?2 IS NULL OR source_ref = ?2) AND source_kind = 'person' AND trust = 'person')",
    "DELETE FROM fact_events WHERE fact_id NOT IN (SELECT id FROM knowledge_facts)",
    // The other side of a deleted dispute goes back to where it was
    super::truth_ledger::RESTORE[0],
    super::truth_ledger::RESTORE[1],
    "DELETE FROM fact_purge_permits WHERE scope_id = 'life_about:' || ?1",
];

/// Runs [`PURGE_LIFE_ABOUT`] in the caller's transaction: `source_ref` `None` is every About
/// fact of the space.
pub(super) async fn purge_in(conn: &mut SqliteConnection, space: &str, source_ref: Option<&str>) -> Result<(), sqlx::Error> {
    for sql in PURGE_LIFE_ABOUT {
        sqlx::query(sql).bind(space).bind(source_ref).execute(&mut *conn).await?;
    }
    Ok(())
}

/// One thing the person told kwant, as `GET /api/life/about` lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, FromRow)]
pub struct AboutRow {
    pub id: String,
    #[serde(skip)]
    pub space_id: String,
    pub key: String,
    pub value: String,
    pub statement: String,
    #[serde(skip)]
    pub source: String,
    #[serde(skip)]
    pub fact_id: Option<String>,
    #[serde(skip)]
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// One key to write: its value (as stored) and the line bots see. Both are built by the server
/// (`server::life::about`), never taken from the client as they are.
#[derive(Debug, Clone)]
pub struct AboutWrite {
    pub key: String,
    pub value: String,
    pub statement: String,
}

/// What a write did to the install's `location` setting (§2.2).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AboutSaved {
    /// `location` holds another city and was left alone (no `apply_everywhere`).
    pub location_differs: Option<String>,
}

/// How [`Database::migrate_life_about_purge`] found one guard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuardFound {
    /// It wasn't there: created.
    Missing,
    /// Main's text: replaced.
    Main,
    /// Already the Life text: left as it is.
    Life,
    /// A text neither binary wrote: replaced, with a warning.
    Other,
}

/// Trigger text the way SQLite keeps it in `sqlite_master` (it drops `IF NOT EXISTS`); nothing
/// else is normalized, so a changed space or word is a different body.
fn stored(sql: &str) -> String {
    sql.replacen("CREATE TRIGGER IF NOT EXISTS", "CREATE TRIGGER", 1)
}

/// The line that makes the `location` setting key.
const LOCATION: &str = "location";

impl Database {
    /// The table, `life_spaces.wrote_location` (add-only, nullable) and the Life branch of the
    /// four delete guards. After `migrate_truth_ledger` and `migrate_life`.
    pub(super) async fn migrate_life_about(&self) -> Result<(), DbError> {
        sqlx::query(LIFE_ABOUT_TABLE).execute(&self.pool).await?;
        let has: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pragma_table_info('life_spaces') WHERE name = 'wrote_location')")
            .fetch_one(&self.pool)
            .await?;
        if !has {
            sqlx::query("ALTER TABLE life_spaces ADD COLUMN wrote_location TEXT").execute(&self.pool).await?;
        }
        self.migrate_life_about_purge().await?;
        Ok(())
    }

    /// Puts the Life branch into the four delete guards, on every start. Each guard's stored text
    /// is compared with main's ([`MAIN_TRIGGER_SQL`]) and the Life one ([`LIFE_TRIGGER_SQL`]):
    /// missing or main's is replaced (drop and create in one transaction), the Life text is left,
    /// and any other text is replaced with a warning naming the guard, so a hand-edited guard
    /// never survives silently. No settings flag: `DELETE_GUARDS_DOWN` drops two of them, and a
    /// flag would then skip the re-create.
    #[doc(hidden)]
    pub async fn migrate_life_about_purge(&self) -> Result<Vec<(&'static str, GuardFound)>, DbError> {
        let mut found = Vec::with_capacity(LIFE_TRIGGER_SQL.len());
        let mut tx = self.pool.begin().await?;
        for ((name, life), (_, main)) in LIFE_TRIGGER_SQL.iter().zip(MAIN_TRIGGER_SQL.iter()) {
            let now: Option<String> = sqlx::query_scalar("SELECT sql FROM sqlite_master WHERE type = 'trigger' AND name = ?")
                .bind(name)
                .fetch_optional(&mut *tx)
                .await?;
            let how = match now.as_deref() {
                None => GuardFound::Missing,
                Some(t) if t == stored(life) => GuardFound::Life,
                Some(t) if t == stored(main) => GuardFound::Main,
                Some(_) => GuardFound::Other,
            };
            if how != GuardFound::Life {
                if how == GuardFound::Other {
                    tracing::warn!(trigger = %name, "a Truth Ledger delete guard had a text kwant didn't write; it was replaced");
                }
                sqlx::query(&format!("DROP TRIGGER IF EXISTS {name}")).execute(&mut *tx).await?;
                sqlx::query(life).execute(&mut *tx).await?;
            }
            found.push((*name, how));
        }
        tx.commit().await?;
        Ok(found)
    }

    /// The space's About rows: the fixed keys in [`FIXED_KEYS`] order, then notes oldest first.
    pub async fn life_about(&self, space: &SpaceId) -> Result<Vec<AboutRow>, DbError> {
        Ok(sqlx::query_as::<_, AboutRow>(
            "SELECT * FROM life_about WHERE space_id = ? ORDER BY \
               CASE key WHEN 'name' THEN 0 WHEN 'home' THEN 1 WHEN 'travel' THEN 2 WHEN 'work_hours' THEN 3 \
                 WHEN 'focus' THEN 4 WHEN 'birthday' THEN 5 ELSE 6 END, created_at, rowid",
        )
        .bind(space.as_str())
        .fetch_all(&self.pool)
        .await?)
    }

    /// Writes `writes` and forgets `forgets` in one transaction (see the module docs). A `home`
    /// write sets `location` when it is blank, this is the default space or `apply_everywhere`;
    /// otherwise a different city there is answered in [`AboutSaved::location_differs`] and left.
    pub async fn life_about_put(&self, space: &SpaceId, writes: &[AboutWrite], forgets: &[&str], apply_everywhere: bool) -> Result<AboutSaved, DbError> {
        let mut saved = AboutSaved::default();
        let mut tx = self.begin_write().await?;
        for key in forgets {
            forget_in(&mut tx, space, key).await?;
        }
        if writes.iter().any(|w| w.key.starts_with("note:")) {
            let notes: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM life_about WHERE space_id = ? AND key LIKE 'note:%'")
                .bind(space.as_str())
                .fetch_one(&mut *tx)
                .await?;
            let adding = writes.iter().filter(|w| w.key.starts_with("note:")).count() as i64;
            if notes + adding > MAX_NOTES {
                tx.rollback().await?;
                return Err(DbError::Conflict(format!("a space keeps at most {MAX_NOTES} notes")));
            }
        }
        for w in writes {
            write_in(&mut tx, space, w).await?;
            match w.key.as_str() {
                "birthday" => {
                    ensure_life_space(&mut tx, space).await?;
                    sqlx::query("UPDATE life_spaces SET my_birthday = ? WHERE space_id = ?").bind(&w.value).bind(space.as_str()).execute(&mut *tx).await?;
                }
                "home" => {
                    let old = super::setting_in(&mut *tx, LOCATION).await?.unwrap_or_default();
                    let old = old.trim();
                    if old == w.value {
                        // Already this city: nothing to write, and Life didn't write it
                    } else if old.is_empty() || space.as_str() == DEFAULT_SPACE_ID || apply_everywhere {
                        sqlx::query("INSERT INTO settings (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value")
                            .bind(LOCATION)
                            .bind(&w.value)
                            .execute(&mut *tx)
                            .await?;
                        ensure_life_space(&mut tx, space).await?;
                        sqlx::query("UPDATE life_spaces SET wrote_location = ? WHERE space_id = ?").bind(&w.value).bind(space.as_str()).execute(&mut *tx).await?;
                    } else {
                        saved.location_differs = Some(old.to_string());
                    }
                }
                _ => {}
            }
        }
        tx.commit().await?;
        Ok(saved)
    }

    /// Rebuilds the ledger mirror of every About row of `space` that has none (a moved-in space:
    /// `knowledge_facts` doesn't move, so the import arrives with `fact_id` cleared).
    pub(super) async fn life_about_rebuild_in(conn: &mut SqliteConnection, space: &str) -> Result<(), sqlx::Error> {
        let rows: Vec<(String, String, String)> =
            sqlx::query_as("SELECT id, key, statement FROM life_about WHERE space_id = ? AND fact_id IS NULL ORDER BY rowid")
                .bind(space)
                .fetch_all(&mut *conn)
                .await?;
        for (id, key, statement) in rows {
            let fact = mirror_in(conn, space, &id, &key, &statement).await?;
            sqlx::query("UPDATE life_about SET fact_id = ? WHERE id = ?").bind(&fact).bind(&id).execute(&mut *conn).await?;
        }
        Ok(())
    }
}

/// The `life_spaces` row the settings live on, made with the table's defaults (Life stays off)
/// when the space never saved any.
async fn ensure_life_space(conn: &mut SqliteConnection, space: &SpaceId) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO life_spaces (id, space_id, updated_at) VALUES (?, ?, ?) ON CONFLICT(space_id) DO NOTHING")
        .bind(uuid::Uuid::new_v4().to_string())
        .bind(space.as_str())
        .bind(Utc::now())
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// A new mirror fact for row `id`: the space's, decided by the person. Its id.
async fn mirror_in(conn: &mut SqliteConnection, space: &str, id: &str, key: &str, statement: &str) -> Result<String, sqlx::Error> {
    let source_ref = format!("{SOURCE_REF_PREFIX}{id}");
    let subject = format!("about:{key}");
    insert_fact_tx(
        conn,
        &NewFact {
            space_id: space,
            scope: "space",
            scope_id: space,
            statement,
            subject: Some(&subject),
            source_kind: "person",
            source_ref: Some(&source_ref),
            author_kwant_id: None,
            trust: "person",
            decided_by_person: true,
            actor: "person",
        },
    )
    .await
}

/// Upserts one key and its mirror. Same statement and a mirror still in force: only the row's
/// time changes. Otherwise a new mirror, then the old one's open disputes dismissed and it
/// superseded by the new one (inserted first, so the foreign key holds).
async fn write_in(conn: &mut SqliteConnection, space: &SpaceId, w: &AboutWrite) -> Result<(), DbError> {
    let now = Utc::now();
    let old: Option<(String, String, Option<String>)> =
        sqlx::query_as("SELECT id, statement, fact_id FROM life_about WHERE space_id = ? AND key = ?")
            .bind(space.as_str())
            .bind(&w.key)
            .fetch_optional(&mut *conn)
            .await?;
    let id = old.as_ref().map(|(id, _, _)| id.clone()).unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let old_fact = old.as_ref().and_then(|(_, _, f)| f.clone());
    let old_live = match &old_fact {
        Some(f) => {
            let status: Option<String> = sqlx::query_scalar("SELECT status FROM knowledge_facts WHERE id = ?").bind(f).fetch_optional(&mut *conn).await?;
            status.is_some_and(|s| super::truth_ledger::live(&s))
        }
        None => false,
    };
    sqlx::query(
        "INSERT INTO life_about (id, space_id, key, value, statement, source, created_at, updated_at) VALUES (?, ?, ?, ?, ?, 'person', ?, ?) \
         ON CONFLICT(space_id, key) DO UPDATE SET value = excluded.value, statement = excluded.statement, updated_at = excluded.updated_at",
    )
    .bind(&id)
    .bind(space.as_str())
    .bind(&w.key)
    .bind(&w.value)
    .bind(&w.statement)
    .bind(now)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    if old_live && old.as_ref().is_some_and(|(_, s, _)| *s == w.statement) {
        return Ok(());
    }
    let fact = mirror_in(conn, space.as_str(), &id, &w.key, &w.statement).await?;
    if let (Some(old_fact), true) = (&old_fact, old_live) {
        let open: Vec<String> = sqlx::query_scalar("SELECT id FROM fact_disputes WHERE status = 'open' AND (fact_a = ?1 OR fact_b = ?1)")
            .bind(old_fact)
            .fetch_all(&mut *conn)
            .await?;
        for d in open {
            dismiss_dispute_in(conn, &d, "person").await?;
        }
        let at = super::truth_ledger::now();
        let done = sqlx::query(&format!(
            "UPDATE knowledge_facts SET status = 'superseded', superseded_by = ?, updated_at = ? WHERE id = ? AND status IN {}",
            super::truth_ledger::LIVE
        ))
        .bind(&fact)
        .bind(&at)
        .bind(old_fact)
        .execute(&mut *conn)
        .await?;
        if done.rows_affected() > 0 {
            sqlx::query("INSERT INTO fact_events (fact_id, kind, actor, detail, created_at) VALUES (?, 'superseded', 'person', ?, ?)")
                .bind(old_fact)
                .bind(&fact)
                .bind(&at)
                .execute(&mut *conn)
                .await?;
        }
    }
    sqlx::query("UPDATE life_about SET fact_id = ? WHERE id = ?").bind(&fact).bind(&id).execute(&mut *conn).await?;
    Ok(())
}

/// Forgets one key: the row and every ledger row of its mirror. `home` also clears `location`
/// when it still holds what Life wrote there; `birthday` clears `my_birthday` when it is this one.
async fn forget_in(conn: &mut SqliteConnection, space: &SpaceId, key: &str) -> Result<(), DbError> {
    let row: Option<(String, String)> = sqlx::query_as("SELECT id, value FROM life_about WHERE space_id = ? AND key = ?")
        .bind(space.as_str())
        .bind(key)
        .fetch_optional(&mut *conn)
        .await?;
    if key == "home" {
        clear_location_in(conn, space).await?;
    }
    let Some((id, value)) = row else { return Ok(()) };
    if key == "birthday" {
        sqlx::query("UPDATE life_spaces SET my_birthday = NULL WHERE space_id = ? AND my_birthday = ?")
            .bind(space.as_str())
            .bind(&value)
            .execute(&mut *conn)
            .await?;
    }
    sqlx::query("DELETE FROM life_about WHERE id = ?").bind(&id).execute(&mut *conn).await?;
    purge_in(conn, space.as_str(), Some(&format!("{SOURCE_REF_PREFIX}{id}"))).await?;
    Ok(())
}

/// Clears `location` only while it still equals what Life wrote (`wrote_location`); a city the
/// person or a bot set since stays. Life's record of it goes either way.
pub(super) async fn clear_location_in(conn: &mut SqliteConnection, space: &SpaceId) -> Result<(), DbError> {
    let wrote: Option<Option<String>> =
        sqlx::query_scalar("SELECT wrote_location FROM life_spaces WHERE space_id = ?").bind(space.as_str()).fetch_optional(&mut *conn).await?;
    let Some(wrote) = wrote.flatten() else { return Ok(()) };
    sqlx::query("UPDATE settings SET value = '' WHERE key = ? AND value = ?").bind(LOCATION).bind(&wrote).execute(&mut *conn).await?;
    sqlx::query("UPDATE life_spaces SET wrote_location = NULL WHERE space_id = ?").bind(space.as_str()).execute(&mut *conn).await?;
    Ok(())
}

impl Database {
    /// `DELETE /api/life/about/:key`. `false` when the space had no such key.
    pub async fn life_about_forget(&self, space: &SpaceId, key: &str) -> Result<bool, DbError> {
        let mut tx = self.begin_write().await?;
        let had: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM life_about WHERE space_id = ? AND key = ?)")
            .bind(space.as_str())
            .bind(key)
            .fetch_one(&mut *tx)
            .await?;
        forget_in(&mut tx, space, key).await?;
        tx.commit().await?;
        Ok(had)
    }
}
