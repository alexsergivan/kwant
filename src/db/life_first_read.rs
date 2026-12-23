//! What kwant Life's first read (onboarding spec §6, slice G1h) reads and writes besides the sync
//! itself: `life_onboarding.first_read_at`, and the "About you" and people rows when the slices
//! that make them (G1b `life_about`, G1d `life_people`) are in. Before those land, or on a box
//! whose tables are missing, the reads answer empty rather than fail the preview.

use super::spaces::SpaceId;
use super::{Database, DbError};
use chrono::{DateTime, Utc};

/// One "About you" line the person told kwant (§2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AboutLine {
    pub key: String,
    pub statement: String,
}

/// One person with a birthday (`MM-DD`, never a year).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonBirthday {
    pub name: String,
    pub birthday: String,
}

impl Database {
    /// Notes that `space`'s first read ran: only on a row that exists, so a read that outlives
    /// Forget my Life data can't start Get to know you over. Whether a row was there.
    pub async fn life_first_read_ran(&self, space: &SpaceId, at: DateTime<Utc>) -> Result<bool, DbError> {
        let n = sqlx::query("UPDATE life_onboarding SET first_read_at = ?, updated_at = ? WHERE space_id = ?")
            .bind(at)
            .bind(at)
            .bind(space.as_str())
            .execute(&self.pool)
            .await?
            .rows_affected();
        Ok(n == 1)
    }

    /// The space's `focus` answer (`trips`, `birthdays`, `appointments`, `bills`, `everything`),
    /// or `None` (not answered, or no `life_about` table yet).
    pub async fn life_first_read_focus(&self, space: &SpaceId) -> Option<String> {
        sqlx::query_scalar::<_, String>("SELECT value FROM life_about WHERE space_id = ? AND key = 'focus'")
            .bind(space.as_str())
            .fetch_optional(&self.pool)
            .await
            .ok()
            .flatten()
    }

    /// The space's "About you" lines in the §2 order (notes last), or none.
    pub async fn life_first_read_about(&self, space: &SpaceId) -> Vec<AboutLine> {
        sqlx::query_as::<_, (String, String)>(
            "SELECT key, statement FROM life_about WHERE space_id = ? ORDER BY \
             CASE key WHEN 'name' THEN 0 WHEN 'home' THEN 1 WHEN 'travel' THEN 2 WHEN 'work_hours' THEN 3 \
             WHEN 'focus' THEN 4 WHEN 'birthday' THEN 5 ELSE 6 END, created_at, key",
        )
        .bind(space.as_str())
        .fetch_all(&self.pool)
        .await
        .map(|rows| rows.into_iter().map(|(key, statement)| AboutLine { key, statement }).collect())
        .unwrap_or_default()
    }

    /// How many people the space has, and those with a birthday, or none.
    pub async fn life_first_read_people(&self, space: &SpaceId) -> (i64, Vec<PersonBirthday>) {
        let count = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM life_people WHERE space_id = ?")
            .bind(space.as_str())
            .fetch_one(&self.pool)
            .await
            .unwrap_or(0);
        let born = sqlx::query_as::<_, (String, String)>(
            "SELECT name, birthday FROM life_people WHERE space_id = ? AND birthday IS NOT NULL ORDER BY name, id",
        )
        .bind(space.as_str())
        .fetch_all(&self.pool)
        .await
        .map(|rows| rows.into_iter().map(|(name, birthday)| PersonBirthday { name, birthday }).collect())
        .unwrap_or_default();
        (count, born)
    }
}
