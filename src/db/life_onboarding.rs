//! kwant Life's "Get to know you" state, one row per space (onboarding spec §1.1, slice G1a).
//! Add-only: a new table, no foreign key; older binaries ignore it. No row means never started.
//!
//! [`Database::life_onboarding_change`] applies a checked change in one `BEGIN IMMEDIATE`
//! transaction, and when the person leaves hello it turns Life on in that same transaction (every
//! other Life setting kept), so one tap on "Let's go" is both.

use super::spaces::SpaceId;
use super::{Database, DbError};
use crate::life::onboarding::{self, Applied, OnboardingState, Refused, SourceSeen, Step};
use chrono::{DateTime, Utc};
use sqlx::FromRow;
use std::sync::atomic::Ordering;

const TABLES: [&str; 1] = ["CREATE TABLE IF NOT EXISTS life_onboarding ( \
       space_id TEXT PRIMARY KEY, \
       step TEXT NOT NULL CHECK (step IN ('hello','you','people','apps','nudge','found','done')), \
       skipped TEXT NOT NULL DEFAULT '[]', \
       skipped_tiles TEXT NOT NULL DEFAULT '[]', \
       later_at TIMESTAMP, \
       first_read_at TIMESTAMP, \
       started_at TIMESTAMP NOT NULL, \
       done_at TIMESTAMP, \
       updated_at TIMESTAMP NOT NULL)"];

#[derive(FromRow)]
struct Row {
    step: String,
    skipped: String,
    skipped_tiles: String,
    later_at: Option<DateTime<Utc>>,
    first_read_at: Option<DateTime<Utc>>,
    started_at: DateTime<Utc>,
    done_at: Option<DateTime<Utc>>,
}

const COLS: &str = "step, skipped, skipped_tiles, later_at, first_read_at, started_at, done_at";

/// A JSON array of strings; anything else reads as empty.
fn names(json: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(json).unwrap_or_default()
}

impl From<Row> for OnboardingState {
    fn from(r: Row) -> Self {
        let mut skipped: Vec<Step> = names(&r.skipped).iter().filter_map(|s| Step::parse(s)).collect();
        skipped.sort();
        skipped.dedup();
        let mut skipped_tiles = Vec::new();
        for t in names(&r.skipped_tiles) {
            if !skipped_tiles.contains(&t) {
                skipped_tiles.push(t);
            }
        }
        OnboardingState {
            step: Step::parse(&r.step).unwrap_or(Step::Hello),
            skipped,
            skipped_tiles,
            later_at: r.later_at,
            first_read_at: r.first_read_at,
            started_at: Some(r.started_at),
            done_at: r.done_at,
        }
    }
}

/// What a change did: the saved state, and whether it turned Life on (it was off before).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Changed {
    pub state: OnboardingState,
    pub turned_life_on: bool,
}

impl Database {
    pub(super) async fn migrate_life_onboarding(&self) -> Result<(), DbError> {
        for stmt in TABLES {
            sqlx::query(stmt).execute(&self.pool).await?;
        }
        Ok(())
    }

    /// The space's onboarding, or the default (hello, never started) when it has no row.
    pub async fn life_onboarding(&self, space: &SpaceId) -> Result<OnboardingState, DbError> {
        let row = sqlx::query_as::<_, Row>(&format!("SELECT {COLS} FROM life_onboarding WHERE space_id = ?"))
            .bind(space.as_str())
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.map(OnboardingState::from).unwrap_or_default())
    }

    /// The space's sources as the tiles need them (no config, never a secret).
    pub async fn life_onboarding_sources(&self, space: &SpaceId) -> Result<Vec<SourceSeen>, DbError> {
        let rows: Vec<(String, String, String, bool)> =
            sqlx::query_as("SELECT id, kind, label, COALESCE(last_status, '') = 'reconnect' FROM life_sources WHERE space_id = ? ORDER BY created_at, id")
                .bind(space.as_str())
                .fetch_all(&self.pool)
                .await?;
        Ok(rows.into_iter().map(|(id, kind, label, waiting)| SourceSeen { id, kind, label, waiting }).collect())
    }

    /// Reads the row, applies `change` (the route checked the body) and saves it, all in one
    /// write transaction. Leaving hello turns Life on in that transaction with every other Life
    /// setting kept. `Ok(Err(_))` is a refusal: nothing was saved.
    pub async fn life_onboarding_change(
        &self,
        space: &SpaceId,
        change: &onboarding::Change,
        now: DateTime<Utc>,
    ) -> Result<Result<Changed, Refused>, DbError> {
        // Every Life settings writer holds this, so the settings read below can't go stale
        let _writes = self.life_on.writes.lock().await;
        let mut tx = self.begin_write().await?;
        let row = sqlx::query_as::<_, Row>(&format!("SELECT {COLS} FROM life_onboarding WHERE space_id = ?"))
            .bind(space.as_str())
            .fetch_optional(&mut *tx)
            .await?;
        let before = row.map(OnboardingState::from).unwrap_or_default();
        let Applied { state, leaves_hello } = match onboarding::apply(&before, change, now) {
            Ok(a) => a,
            Err(refused) => {
                tx.rollback().await?;
                return Ok(Err(refused));
            }
        };
        let mut turned_life_on = false;
        let written: Result<(), DbError> = async {
            if leaves_hello {
                let mut settings = self.life_settings(space).await?;
                turned_life_on = !settings.on;
                settings.on = true;
                // Before the row, so the loop never misses a space that was just turned on
                self.life_on.on.store(true, Ordering::SeqCst);
                self.write_life_settings_in(&mut tx, space, &settings, &[]).await?;
            }
            let skipped: Vec<&str> = state.skipped.iter().map(|s| s.as_str()).collect();
            sqlx::query(
                "INSERT INTO life_onboarding (space_id, step, skipped, skipped_tiles, later_at, first_read_at, started_at, done_at, updated_at) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?) \
                 ON CONFLICT(space_id) DO UPDATE SET step = excluded.step, skipped = excluded.skipped, \
                   skipped_tiles = excluded.skipped_tiles, later_at = excluded.later_at, done_at = excluded.done_at, \
                   updated_at = excluded.updated_at",
            )
            .bind(space.as_str())
            .bind(state.step.as_str())
            .bind(serde_json::to_string(&skipped).unwrap_or_else(|_| "[]".into()))
            .bind(serde_json::to_string(&state.skipped_tiles).unwrap_or_else(|_| "[]".into()))
            .bind(state.later_at)
            .bind(state.first_read_at)
            .bind(state.started_at.unwrap_or(now))
            .bind(state.done_at)
            .bind(now)
            .execute(&mut *tx)
            .await?;
            Ok(())
        }
        .await;
        let done = match written {
            Ok(()) => tx.commit().await.map_err(DbError::from),
            Err(e) => {
                let _ = tx.rollback().await;
                Err(e)
            }
        };
        if leaves_hello {
            self.refresh_life_on().await;
        }
        done?;
        Ok(Ok(Changed { state, turned_life_on }))
    }
}
