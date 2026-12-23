//! kwant Life onboarding G1d (onboarding spec §3): the person's People list. Name, relation, a
//! birthday as `MM-DD` (no year), and an email **only when the person types it**: an import
//! (a .vcf upload, later Gmail's contacts) keeps only name + birthday and never writes `email`.
//! No phone or postal address is ever stored. The space's `people` source turns each birthday
//! into a signal ([`crate::life::people`]).

use super::life::new_id;
use super::{Database, DbError};
use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::{FromRow, SqliteConnection};
use std::collections::HashSet;

const TABLES: [&str; 2] = [
    "CREATE TABLE IF NOT EXISTS life_people ( \
       id TEXT PRIMARY KEY, space_id TEXT NOT NULL, \
       name TEXT NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 60), \
       relation TEXT CHECK (relation IS NULL OR length(relation) <= 40), \
       birthday TEXT CHECK (birthday IS NULL OR birthday GLOB '[0-1][0-9]-[0-3][0-9]'), \
       email TEXT CHECK (email IS NULL OR (length(email) BETWEEN 3 AND 254 AND instr(email,'@') > 1 \
                         AND email NOT GLOB '*[ ,;<>' || char(10) || char(13) || ']*')), \
       origin TEXT NOT NULL CHECK (origin IN ('person','contacts')), \
       origin_source_id TEXT, \
       origin_ref TEXT, \
       created_at TIMESTAMP NOT NULL, updated_at TIMESTAMP NOT NULL, \
       UNIQUE (space_id, origin_source_id, origin_ref))",
    "CREATE INDEX IF NOT EXISTS life_people_space ON life_people (space_id, name)",
];

/// At most this many people per space (the next one is refused with `too_many`).
pub const MAX_PEOPLE: i64 = 200;

#[derive(Debug, Clone, FromRow, PartialEq, Eq, Serialize)]
pub struct LifePerson {
    pub id: String,
    #[serde(skip)]
    pub space_id: String,
    pub name: String,
    pub relation: Option<String>,
    /// `MM-DD`.
    pub birthday: Option<String>,
    /// Only ever typed by the person.
    pub email: Option<String>,
    /// `person` (typed) or `contacts` (imported).
    pub origin: String,
    #[serde(skip)]
    pub origin_source_id: Option<String>,
    #[serde(skip)]
    pub origin_ref: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// What the person typed for a new person (already checked by [`crate::life::people`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewPerson {
    pub name: String,
    pub relation: Option<String>,
    pub birthday: Option<String>,
    pub email: Option<String>,
}

/// A change: `None` keeps the column, `Some(None)` clears it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PersonChange {
    pub name: Option<String>,
    pub relation: Option<Option<String>>,
    pub birthday: Option<Option<String>>,
    pub email: Option<Option<String>>,
}

/// One contact from an import: name + birthday, and its stable id at the source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedPerson {
    pub name: String,
    pub birthday: String,
    pub origin_ref: String,
}

/// Why a write didn't happen.
#[derive(Debug, PartialEq, Eq)]
pub enum PeopleRefused {
    /// The space already has [`MAX_PEOPLE`].
    TooMany,
}

const COLS: &str = "id, space_id, name, relation, birthday, email, origin, origin_source_id, origin_ref, created_at, updated_at";

/// [`Database::life_person_of_moment`] inside a transaction.
pub(super) async fn person_of_moment_in(conn: &mut SqliteConnection, space: &str, moment_id: &str) -> Result<Option<LifePerson>, sqlx::Error> {
    let cols = COLS.split(", ").map(|c| format!("p.{c}")).collect::<Vec<_>>().join(", ");
    sqlx::query_as::<_, LifePerson>(&format!(
        "SELECT {cols} FROM life_signals s JOIN life_people p ON p.space_id = s.space_id \
         AND substr(s.strong_key, 1, length('people:' || p.id || '#')) = 'people:' || p.id || '#' \
         WHERE s.space_id = ? AND s.moment_id = ? ORDER BY s.created_at DESC, s.rowid DESC LIMIT 1"
    ))
    .bind(space)
    .bind(moment_id)
    .fetch_optional(conn)
    .await
}

/// The email the person typed on a send draft and asked to keep. The caller checked it
/// ([`crate::life::people::check_email`]).
pub(super) async fn set_email_in(conn: &mut SqliteConnection, space: &str, id: &str, email: &str, now: DateTime<Utc>) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE life_people SET email = ?, updated_at = ? WHERE space_id = ? AND id = ?")
        .bind(email)
        .bind(now)
        .bind(space)
        .bind(id)
        .execute(conn)
        .await?;
    Ok(())
}

impl Database {
    pub(super) async fn migrate_life_people(&self) -> Result<(), DbError> {
        for stmt in TABLES {
            sqlx::query(stmt).execute(&self.pool).await?;
        }
        Ok(())
    }

    /// The space's people, by name.
    pub async fn life_people(&self, space: &str) -> Result<Vec<LifePerson>, DbError> {
        Ok(sqlx::query_as::<_, LifePerson>(&format!("SELECT {COLS} FROM life_people WHERE space_id = ? ORDER BY name COLLATE NOCASE, id"))
            .bind(space)
            .fetch_all(&self.pool)
            .await?)
    }

    pub async fn life_person(&self, space: &str, id: &str) -> Result<Option<LifePerson>, DbError> {
        Ok(sqlx::query_as::<_, LifePerson>(&format!("SELECT {COLS} FROM life_people WHERE space_id = ? AND id = ?"))
            .bind(space)
            .bind(id)
            .fetch_optional(&self.pool)
            .await?)
    }

    /// The person a birthday Moment is about: the one whose People birthday signal
    /// (`people:<id>#<year>`) made it, newest first (G1n: the wish's `to: person.email`).
    pub async fn life_person_of_moment(&self, space: &str, moment_id: &str) -> Result<Option<LifePerson>, DbError> {
        Ok(person_of_moment_in(&mut *self.pool.acquire().await?, space, moment_id).await?)
    }

    /// A person the person typed. The cap is checked in the same write lock as the insert.
    pub async fn life_person_add(&self, space: &str, p: &NewPerson) -> Result<Result<LifePerson, PeopleRefused>, DbError> {
        let now = crate::clock::now();
        let id = new_id("lpp");
        let mut tx = self.begin_write().await?;
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM life_people WHERE space_id = ?").bind(space).fetch_one(&mut *tx).await?;
        if n >= MAX_PEOPLE {
            tx.rollback().await?;
            return Ok(Err(PeopleRefused::TooMany));
        }
        sqlx::query(
            "INSERT INTO life_people (id, space_id, name, relation, birthday, email, origin, origin_source_id, origin_ref, created_at, updated_at) \
             VALUES (?, ?, ?, ?, ?, ?, 'person', NULL, NULL, ?, ?)",
        )
        .bind(&id)
        .bind(space)
        .bind(&p.name)
        .bind(&p.relation)
        .bind(&p.birthday)
        .bind(&p.email)
        .bind(now)
        .bind(now)
        .execute(&mut *tx)
        .await?;
        let row = sqlx::query_as::<_, LifePerson>(&format!("SELECT {COLS} FROM life_people WHERE id = ?")).bind(&id).fetch_one(&mut *tx).await?;
        tx.commit().await?;
        Ok(Ok(row))
    }

    /// Changes the named columns only.
    pub async fn life_person_update(&self, space: &str, id: &str, c: &PersonChange) -> Result<Option<LifePerson>, DbError> {
        let now = crate::clock::now();
        let mut tx = self.begin_write().await?;
        let Some(old) = sqlx::query_as::<_, LifePerson>(&format!("SELECT {COLS} FROM life_people WHERE space_id = ? AND id = ?"))
            .bind(space)
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
        else {
            tx.rollback().await?;
            return Ok(None);
        };
        let name = c.name.clone().unwrap_or(old.name);
        let relation = c.relation.clone().unwrap_or(old.relation);
        let birthday = c.birthday.clone().unwrap_or(old.birthday);
        let email = c.email.clone().unwrap_or(old.email);
        sqlx::query("UPDATE life_people SET name = ?, relation = ?, birthday = ?, email = ?, updated_at = ? WHERE space_id = ? AND id = ?")
            .bind(&name)
            .bind(&relation)
            .bind(&birthday)
            .bind(&email)
            .bind(now)
            .bind(space)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        let row = sqlx::query_as::<_, LifePerson>(&format!("SELECT {COLS} FROM life_people WHERE id = ?")).bind(id).fetch_one(&mut *tx).await?;
        tx.commit().await?;
        Ok(Some(row))
    }

    pub async fn life_person_delete(&self, space: &str, id: &str) -> Result<bool, DbError> {
        Ok(sqlx::query("DELETE FROM life_people WHERE space_id = ? AND id = ?").bind(space).bind(id).execute(&self.pool).await?.rows_affected() > 0)
    }

    /// Imported contacts from `source_id`, upserted by `(source, origin_ref)`: only name and
    /// birthday are written, so a typed relation or email stays. New rows stop at the cap; someone
    /// already imported is updated wherever they come in `people`. `(imported, new people over the cap)`.
    ///
    /// G1h F1 ("nothing lands after a forget"): the same `BEGIN IMMEDIATE` transaction first
    /// checks `source_id` is still a row of this space. Forget and source delete remove that row
    /// in their own transaction, so either the import commits first (and Forget deletes what it
    /// wrote) or it finds no source, writes nothing and answers [`DbError::Conflict`] with
    /// [`super::life::SOURCE_GONE`] ([`super::life::source_gone`]).
    pub async fn life_people_import(&self, space: &str, source_id: &str, people: &[ImportedPerson]) -> Result<(usize, usize), DbError> {
        let now = crate::clock::now();
        let mut tx = self.begin_write().await?;
        let there: Option<i64> =
            sqlx::query_scalar("SELECT 1 FROM life_sources WHERE id = ? AND space_id = ?").bind(source_id).bind(space).fetch_optional(&mut *tx).await?;
        if there.is_none() {
            tx.rollback().await?;
            return Err(DbError::Conflict(super::life::SOURCE_GONE.into()));
        }
        let mut n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM life_people WHERE space_id = ?").bind(space).fetch_one(&mut *tx).await?;
        // Read once: a file may bring thousands of people, and only the ones listed need an update
        let mut listed: HashSet<String> =
            sqlx::query_scalar("SELECT origin_ref FROM life_people WHERE space_id = ? AND origin_source_id = ? AND origin_ref IS NOT NULL")
                .bind(space)
                .bind(source_id)
                .fetch_all(&mut *tx)
                .await?
                .into_iter()
                .collect();
        let (mut imported, mut over_cap) = (0, 0);
        for p in people {
            if listed.contains(&p.origin_ref) {
                sqlx::query(
                    "UPDATE life_people SET name = ?, birthday = ?, updated_at = ? \
                     WHERE space_id = ? AND origin_source_id = ? AND origin_ref = ?",
                )
                .bind(&p.name)
                .bind(&p.birthday)
                .bind(now)
                .bind(space)
                .bind(source_id)
                .bind(&p.origin_ref)
                .execute(&mut *tx)
                .await?;
                imported += 1;
                continue;
            }
            if n >= MAX_PEOPLE {
                over_cap += 1;
                continue;
            }
            sqlx::query(
                "INSERT INTO life_people (id, space_id, name, relation, birthday, email, origin, origin_source_id, origin_ref, created_at, updated_at) \
                 VALUES (?, ?, ?, NULL, ?, NULL, 'contacts', ?, ?, ?, ?)",
            )
            .bind(new_id("lpp"))
            .bind(space)
            .bind(&p.name)
            .bind(&p.birthday)
            .bind(source_id)
            .bind(&p.origin_ref)
            .bind(now)
            .bind(now)
            .execute(&mut *tx)
            .await?;
            listed.insert(p.origin_ref.clone());
            n += 1;
            imported += 1;
        }
        tx.commit().await?;
        Ok((imported, over_cap))
    }

    /// Removes the contacts `source_id` brought: what turning its contacts off does. How many went.
    pub async fn life_people_drop_contacts(&self, space: &str, source_id: &str) -> Result<u64, DbError> {
        Ok(sqlx::query("DELETE FROM life_people WHERE space_id = ? AND origin_source_id = ? AND origin = 'contacts'")
            .bind(space)
            .bind(source_id)
            .execute(&self.pool)
            .await?
            .rows_affected())
    }

    /// The live Moments (not gone, never or done; starting on or after `from`) whose every
    /// signal is one of `source_id`'s with a strong key not in `live`: what a people sync
    /// withdraws. Their ids, oldest first.
    pub async fn life_people_withdrawn(&self, space: &str, source_id: &str, live: &[String], from: DateTime<Utc>) -> Result<Vec<String>, DbError> {
        let rows: Vec<(String, String, Option<String>)> = sqlx::query_as(
            "SELECT m.id, s.source_id, s.strong_key FROM life_moments m JOIN life_signals s ON s.moment_id = m.id AND s.space_id = m.space_id \
             WHERE m.space_id = ? AND m.state NOT IN ('gone', 'never', 'done') AND m.starts_at >= ? \
               AND m.id IN (SELECT moment_id FROM life_signals WHERE space_id = ? AND source_id = ? AND moment_id IS NOT NULL) \
             ORDER BY m.created_at, m.id",
        )
        .bind(space)
        .bind(from)
        .bind(space)
        .bind(source_id)
        .fetch_all(&self.pool)
        .await?;
        let mut out: Vec<String> = Vec::new();
        let mut kept: Vec<String> = Vec::new();
        for (moment, src, key) in rows {
            let withdrawn = src == source_id && key.as_ref().is_some_and(|k| !live.contains(k));
            if !withdrawn {
                kept.push(moment.clone());
            }
            if !out.contains(&moment) {
                out.push(moment);
            }
        }
        out.retain(|m| !kept.contains(m));
        Ok(out)
    }

    /// A withdrawn signal of `source_id` lets go of its key, so the same person and birthday
    /// typed again make a fresh Moment instead of finding the gone one.
    pub async fn life_people_retire_signals(&self, space: &str, source_id: &str, moment_id: &str) -> Result<u64, DbError> {
        Ok(sqlx::query(
            "UPDATE life_signals SET strong_key = NULL, source_ref = source_ref || '~withdrawn~' || id \
             WHERE space_id = ? AND source_id = ? AND moment_id = ? AND strong_key IS NOT NULL",
        )
        .bind(space)
        .bind(source_id)
        .bind(moment_id)
        .execute(&self.pool)
        .await?
        .rows_affected())
    }
}
