//! LLM profiles: several accounts per engine, which kwants are bound to and fail over between.

use super::models::*;
use super::spaces::SpaceId;
use super::{Database, DbError};
use chrono::{DateTime, Utc};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

/// Engines that have profiles.
pub const PROFILE_ENGINES: [&str; 3] = ["claude", "codex", "grok"];

/// Id of an engine's built-in profile: the CLI's own login or the Settings key, as before profiles.
pub fn system_profile_id(engine: &str) -> String {
    format!("prf_system_{engine}")
}

/// Id of an engine's This machine profile in a space. The Default space keeps the old ids.
pub fn system_profile_id_in(space: &SpaceId, engine: &str) -> String {
    if space.is_default() {
        system_profile_id(engine)
    } else {
        format!("prf_system_{engine}_{space}")
    }
}

const PROFILE_COLUMNS: &str =
    "id, engine, name, kind, home_dir, priority, enabled, is_default, created_at, space_id";

impl Database {
    /// Adds the kwant binding columns and one system profile per engine. Existing setups end up
    /// with every kwant on its engine's system profile, which runs exactly as kwnt did before.
    pub(super) async fn migrate_profiles(&self) -> Result<(), DbError> {
        let _ = sqlx::query("ALTER TABLE kwants ADD COLUMN profile_id TEXT;")
            .execute(&self.pool)
            .await;
        let _ = sqlx::query(
            "ALTER TABLE kwants ADD COLUMN profile_failover INTEGER NOT NULL DEFAULT 1;",
        )
        .execute(&self.pool)
        .await;
        // account-usage: each account's last 5-hour/weekly reading, kept apart from its failure
        for sql in [
            "ALTER TABLE llm_profile_state ADD COLUMN usage_json TEXT;",
            "ALTER TABLE llm_profile_state ADD COLUMN usage_checked_at TIMESTAMP;",
        ] {
            let _ = sqlx::query(sql).execute(&self.pool).await;
        }
        for engine in PROFILE_ENGINES {
            sqlx::query(
                "INSERT OR IGNORE INTO llm_profiles (id, engine, name, kind, home_dir, priority, enabled, is_default)
                 VALUES (?, ?, 'This machine', 'system', NULL, 0, 1,
                         NOT EXISTS (SELECT 1 FROM llm_profiles WHERE engine = ? AND is_default = 1))",
            )
            .bind(system_profile_id(engine))
            .bind(engine)
            .bind(engine)
            .execute(&self.pool)
            .await?;
        }
        Ok(())
    }

    /// The space's profiles, an engine's default first and then by priority.
    pub async fn list_profiles(&self, space: &SpaceId) -> Result<Vec<LlmProfile>, DbError> {
        let rows = sqlx::query_as::<_, LlmProfile>(&format!(
            "SELECT {PROFILE_COLUMNS} FROM llm_profiles WHERE space_id = ? ORDER BY engine, is_default DESC, priority, created_at, id"
        ))
        .bind(space.as_str())
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    pub async fn get_profile(&self, id: &str) -> Result<Option<LlmProfile>, DbError> {
        let row = sqlx::query_as::<_, LlmProfile>(&format!(
            "SELECT {PROFILE_COLUMNS} FROM llm_profiles WHERE id = ?"
        ))
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row)
    }

    /// Fails with a unique-constraint error on a duplicate name or home dir.
    pub async fn create_profile(&self, space: &SpaceId, input: &NewLlmProfile) -> Result<LlmProfile, DbError> {
        let id = format!("prf_{}", Uuid::new_v4().simple());
        let mut tx = self.pool.begin().await?;
        if input.is_default {
            sqlx::query("UPDATE llm_profiles SET is_default = 0 WHERE engine = ? AND space_id = ?")
                .bind(&input.engine)
                .bind(space.as_str())
                .execute(&mut *tx)
                .await?;
        }
        sqlx::query(
            "INSERT INTO llm_profiles (id, engine, name, kind, home_dir, priority, enabled, is_default, space_id)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(&input.engine)
        .bind(&input.name)
        .bind(&input.kind)
        .bind(&input.home_dir)
        .bind(input.priority)
        .bind(input.enabled)
        .bind(input.is_default)
        .bind(space.as_str())
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        self.get_profile(&id)
            .await?
            .ok_or(DbError::Sqlx(sqlx::Error::RowNotFound))
    }

    pub async fn update_profile(
        &self,
        id: &str,
        patch: &LlmProfilePatch,
    ) -> Result<Option<LlmProfile>, DbError> {
        let Some(existing) = self.get_profile(id).await? else {
            return Ok(None);
        };
        let mut tx = self.pool.begin().await?;
        if patch.is_default == Some(true) && !existing.is_default {
            sqlx::query("UPDATE llm_profiles SET is_default = 0 WHERE engine = ? AND space_id = ?")
                .bind(&existing.engine)
                .bind(&existing.space_id)
                .execute(&mut *tx)
                .await?;
            sqlx::query("UPDATE llm_profiles SET is_default = 1 WHERE id = ?")
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        sqlx::query("UPDATE llm_profiles SET name = ?, priority = ?, enabled = ? WHERE id = ?")
            .bind(patch.name.as_ref().unwrap_or(&existing.name))
            .bind(patch.priority.unwrap_or(existing.priority))
            .bind(patch.enabled.unwrap_or(existing.enabled))
            .bind(id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        self.get_profile(id).await
    }

    /// Deletes a profile, its key and state. Kwants bound to it go back to the engine default,
    /// and a deleted default hands that role to the space's system profile. Never touches the home dir.
    pub async fn delete_profile(&self, id: &str) -> Result<bool, DbError> {
        let Some(existing) = self.get_profile(id).await? else {
            return Ok(false);
        };
        let endpoints = self.custom_api_ready().await;
        let mut tx = self.pool.begin().await?;
        if endpoints {
            sqlx::query("DELETE FROM llm_profile_endpoints WHERE profile_id = ?")
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        for sql in [
            "DELETE FROM llm_profile_secrets WHERE profile_id = ?",
            "DELETE FROM llm_profile_state WHERE profile_id = ?",
            "UPDATE kwants SET profile_id = NULL WHERE profile_id = ?",
            "DELETE FROM llm_profiles WHERE id = ?",
        ] {
            sqlx::query(sql).bind(id).execute(&mut *tx).await?;
        }
        if existing.is_default {
            sqlx::query("UPDATE llm_profiles SET is_default = 1 WHERE id = ?")
                .bind(system_profile_id_in(&SpaceId::new(&existing.space_id), &existing.engine))
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(true)
    }

    pub async fn set_profile_key(&self, id: &str, key: &ProfileKey) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO llm_profile_secrets (profile_id, api_key, updated_at) VALUES (?, ?, CURRENT_TIMESTAMP)
             ON CONFLICT(profile_id) DO UPDATE SET api_key = excluded.api_key, updated_at = CURRENT_TIMESTAMP",
        )
        .bind(id)
        .bind(&key.0)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Removes an account's key, and with it what was known about the account behind that key: its
    /// failure and usage reading. Without a stored key nothing changes, so a sign-in keeps both.
    pub async fn delete_profile_key(&self, id: &str) -> Result<bool, DbError> {
        let mut tx = self.pool.begin().await?;
        let res = sqlx::query("DELETE FROM llm_profile_secrets WHERE profile_id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        let removed = res.rows_affected() > 0;
        if removed {
            sqlx::query("DELETE FROM llm_profile_state WHERE profile_id = ?").bind(id).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok(removed)
    }

    pub async fn get_profile_key(&self, id: &str) -> Result<Option<ProfileKey>, DbError> {
        let row: Option<(String,)> =
            sqlx::query_as("SELECT api_key FROM llm_profile_secrets WHERE profile_id = ?")
                .bind(id)
                .fetch_optional(&self.pool)
                .await?;
        Ok(row.map(|(k,)| ProfileKey(k)))
    }

    /// Ids of profiles with a stored key, without reading the keys.
    pub async fn profile_ids_with_key(&self) -> Result<HashSet<String>, DbError> {
        let rows: Vec<(String,)> = sqlx::query_as("SELECT profile_id FROM llm_profile_secrets")
            .fetch_all(&self.pool)
            .await?;
        Ok(rows.into_iter().map(|(id,)| id).collect())
    }

    /// Profiles with a recorded failure. A row that only holds a usage reading isn't one.
    pub async fn list_profile_states(&self) -> Result<HashMap<String, LlmProfileState>, DbError> {
        let rows = sqlx::query_as::<_, LlmProfileState>(
            "SELECT profile_id, limited_until, last_error FROM llm_profile_state
             WHERE limited_until IS NOT NULL OR last_error IS NOT NULL",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|s| (s.profile_id.clone(), s))
            .collect())
    }

    /// The space's enabled profiles whose last turn was refused as signed out or with a bad key,
    /// the newest refusal first.
    pub async fn lost_sign_in_ids(&self, space: &SpaceId) -> Result<Vec<String>, DbError> {
        let rows: Vec<(String,)> = sqlx::query_as(
            "SELECT p.id FROM llm_profiles p JOIN llm_profile_state s ON s.profile_id = p.id
             WHERE p.space_id = ? AND p.enabled = 1 AND s.last_error = 'auth'
             ORDER BY s.updated_at DESC, p.priority, p.id",
        )
        .bind(space.as_str())
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(|(id,)| id).collect())
    }

    /// Profiles of every space whose last turn was refused as signed out or with a bad key, the
    /// newest refusal first.
    pub async fn refused_sign_ins(&self) -> Result<Vec<String>, DbError> {
        let rows: Vec<(String,)> = sqlx::query_as(
            "SELECT p.id FROM llm_profiles p JOIN llm_profile_state s ON s.profile_id = p.id
             WHERE s.last_error = 'auth' ORDER BY s.updated_at DESC, p.priority, p.id",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(|(id,)| id).collect())
    }

    /// Every space's This machine profile of `engine`: they all run on the computer's one sign-in.
    pub async fn system_profile_ids(&self, engine: &str) -> Result<Vec<String>, DbError> {
        let rows: Vec<(String,)> = sqlx::query_as("SELECT id FROM llm_profiles WHERE kind = 'system' AND engine = ?")
            .bind(engine)
            .fetch_all(&self.pool)
            .await?;
        Ok(rows.into_iter().map(|(id,)| id).collect())
    }

    /// Whether the sign-in these profiles share is known to have worked: one of them has a usage
    /// reading, or a saved reply says it ran on one of them through `cli` (the engine's own CLI; This
    /// machine can also run on an API key, which says nothing about the sign-in). The second part
    /// reads through `messages`, so ask only when it matters.
    pub async fn sign_in_worked(&self, profile_ids: &[String], cli: &str) -> Result<bool, DbError> {
        let ids = serde_json::json!(profile_ids).to_string();
        let (read,): (bool,) = sqlx::query_as(
            "SELECT EXISTS (SELECT 1 FROM llm_profile_state
             WHERE usage_json IS NOT NULL AND profile_id IN (SELECT value FROM json_each(?)))",
        )
        .bind(&ids)
        .fetch_one(&self.pool)
        .await?;
        if read {
            return Ok(true);
        }
        let (replied,): (bool,) = sqlx::query_as(
            "SELECT EXISTS (SELECT 1 FROM messages
             WHERE sender_role = 'kwant' AND meta LIKE '%\"ran_on\"%'
               AND CASE WHEN json_valid(meta) THEN json_extract(meta, '$.ran_on.engine') = ?1
                 AND json_extract(meta, '$.ran_on.profile_id') IN (SELECT value FROM json_each(?2)) ELSE 0 END)",
        )
        .bind(cli)
        .bind(&ids)
        .fetch_one(&self.pool)
        .await?;
        Ok(replied)
    }

    /// Records why a profile failed. `limited_until` skips it in failover until then.
    pub async fn record_profile_failure(
        &self,
        id: &str,
        class: &str,
        limited_until: Option<DateTime<Utc>>,
    ) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO llm_profile_state (profile_id, limited_until, last_error, updated_at)
             VALUES (?, ?, ?, CURRENT_TIMESTAMP)
             ON CONFLICT(profile_id) DO UPDATE SET limited_until = excluded.limited_until,
                 last_error = excluded.last_error, updated_at = CURRENT_TIMESTAMP",
        )
        .bind(id)
        .bind(limited_until)
        .bind(class)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Forgets a profile's failure after it served a turn, keeping its usage reading.
    pub async fn clear_profile_failure(&self, id: &str) -> Result<(), DbError> {
        sqlx::query(
            "UPDATE llm_profile_state SET limited_until = NULL, last_error = NULL, updated_at = CURRENT_TIMESTAMP
             WHERE profile_id = ?",
        )
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Forgets that these profiles were refused as signed out or with a bad key. Another failure (a
    /// usage limit) and the usage reading stay.
    pub async fn forget_refusals(&self, ids: &[String]) -> Result<(), DbError> {
        sqlx::query(
            "UPDATE llm_profile_state SET last_error = NULL, updated_at = CURRENT_TIMESTAMP
             WHERE last_error = 'auth' AND profile_id IN (SELECT value FROM json_each(?))",
        )
        .bind(serde_json::json!(ids).to_string())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Saves a profile's latest 5-hour/weekly reading. Leaves its failure as it is.
    pub async fn record_profile_usage(
        &self,
        id: &str,
        usage: &crate::profiles::usage::AccountUsage,
    ) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO llm_profile_state (profile_id, usage_json, usage_checked_at, updated_at)
             VALUES (?, ?, ?, CURRENT_TIMESTAMP)
             ON CONFLICT(profile_id) DO UPDATE SET usage_json = excluded.usage_json,
                 usage_checked_at = excluded.usage_checked_at, updated_at = CURRENT_TIMESTAMP",
        )
        .bind(id)
        .bind(usage.to_stored())
        .bind(usage.checked_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// One profile's latest usage reading, if it has one this version can read.
    pub async fn get_profile_usage(&self, id: &str) -> Result<Option<crate::profiles::usage::AccountUsage>, DbError> {
        let row: Option<(String, DateTime<Utc>)> = sqlx::query_as(
            "SELECT usage_json, usage_checked_at FROM llm_profile_state
             WHERE profile_id = ? AND usage_json IS NOT NULL AND usage_checked_at IS NOT NULL",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.and_then(|(json, at)| crate::profiles::usage::AccountUsage::from_stored(&json, at)))
    }

    /// Each profile's latest usage reading, by profile id.
    pub async fn list_profile_usage(
        &self,
    ) -> Result<HashMap<String, crate::profiles::usage::AccountUsage>, DbError> {
        let rows: Vec<(String, String, DateTime<Utc>)> = sqlx::query_as(
            "SELECT profile_id, usage_json, usage_checked_at FROM llm_profile_state
             WHERE usage_json IS NOT NULL AND usage_checked_at IS NOT NULL",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .filter_map(|(id, json, at)| crate::profiles::usage::AccountUsage::from_stored(&json, at).map(|u| (id, u)))
            .collect())
    }

    /// Forgets a profile's failure and usage reading, after a new login or key (the account
    /// may be another one now).
    pub async fn clear_profile_state(&self, id: &str) -> Result<(), DbError> {
        sqlx::query("DELETE FROM llm_profile_state WHERE profile_id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// A kwant's profile binding: its profile (`None` = engine default) and whether it may fail over.
    pub async fn get_kwant_binding(
        &self,
        kwant_id: &str,
    ) -> Result<Option<(Option<String>, bool)>, DbError> {
        let row: Option<(Option<String>, bool)> =
            sqlx::query_as("SELECT profile_id, profile_failover FROM kwants WHERE id = ?")
                .bind(kwant_id)
                .fetch_optional(&self.pool)
                .await?;
        Ok(row)
    }

    pub async fn list_kwant_bindings(
        &self,
        space: &SpaceId,
    ) -> Result<HashMap<String, (Option<String>, bool)>, DbError> {
        let rows: Vec<(String, Option<String>, bool)> =
            sqlx::query_as("SELECT id, profile_id, profile_failover FROM kwants WHERE space_id = ?")
                .bind(space.as_str())
                .fetch_all(&self.pool)
                .await?;
        Ok(rows.into_iter().map(|(id, p, f)| (id, (p, f))).collect())
    }

    /// `profile_id`: `None` leaves it, `Some(None)` clears it. `failover`: `None` leaves it.
    /// Fails with [`DbError::OtherSpace`] for a profile outside the kwant's space.
    pub async fn set_kwant_binding(
        &self,
        kwant_id: &str,
        profile_id: Option<Option<&str>>,
        failover: Option<bool>,
    ) -> Result<(), DbError> {
        if let Some(Some(profile)) = profile_id {
            let kwant_space = self.space_of_kwant(kwant_id).await?;
            if kwant_space.is_none() || self.space_of_profile(profile).await? != kwant_space {
                return Err(DbError::OtherSpace("that account belongs to another space".into()));
            }
        }
        if let Some(profile_id) = profile_id {
            sqlx::query("UPDATE kwants SET profile_id = ? WHERE id = ?")
                .bind(profile_id)
                .bind(kwant_id)
                .execute(&self.pool)
                .await?;
        }
        if let Some(failover) = failover {
            sqlx::query("UPDATE kwants SET profile_failover = ? WHERE id = ?")
                .bind(failover)
                .bind(kwant_id)
                .execute(&self.pool)
                .await?;
        }
        Ok(())
    }

    pub async fn kwant_views(&self, space: &SpaceId) -> Result<Vec<KwantView>, DbError> {
        let kwants = self.list_kwants(space).await?;
        let mut bindings = self.list_kwant_bindings(space).await?;
        let ids: Vec<String> = kwants.iter().map(|k| k.id.clone()).collect();
        let mut scopes = self.scopes_for(&ids).await?;
        let mut views = Vec::with_capacity(kwants.len());
        for kwant in kwants {
            let (profile_id, profile_failover) = bindings.remove(&kwant.id).unwrap_or((None, true));
            let browser = self.browser_sites(&kwant.id).await?;
            let scope = scopes.remove(&kwant.id).unwrap_or_default();
            views.push(KwantView { kwant, profile_id, profile_failover, browser, covers: scope.covers, avoids: scope.avoids });
        }
        Ok(views)
    }

    pub async fn kwant_view(&self, id: &str) -> Result<Option<KwantView>, DbError> {
        let Some(kwant) = self.get_kwant(id).await? else {
            return Ok(None);
        };
        let (profile_id, profile_failover) =
            self.get_kwant_binding(id).await?.unwrap_or((None, true));
        let browser = self.browser_sites(id).await?;
        let scope = self.get_scope(id).await?;
        Ok(Some(KwantView {
            kwant,
            profile_id,
            profile_failover,
            browser,
            covers: scope.covers,
            avoids: scope.avoids,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::models::NewMessage;
    use serde_json::json;

    async fn saved(db: &Database, role: &str, meta: serde_json::Value) -> String {
        let m = NewMessage {
            channel_id: None,
            direct_kwant_id: None,
            sender_role: role.into(),
            sender_id: "Ann".into(),
            text: "hello".into(),
            reasoning_content: None,
            tool_calls: None,
            tokens_used: 0,
        };
        db.insert_message_with(&m, &crate::db::MessageExtra { meta: Some(meta), ..Default::default() }).await.unwrap().id
    }

    #[tokio::test]
    async fn a_saved_reply_shows_that_its_sign_in_worked() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let ids = ["prf_system_claude".to_string(), "prf_system_claude_spc_side".to_string()];
        let ran = |engine: &str, id: &str| json!({"ran_on": {"engine": engine, "profile_id": id}});
        // On a key, on another account, not a reply, and a meta that can't be read: none is proof
        saved(&db, "kwant", ran("anthropic_api", &ids[0])).await;
        saved(&db, "kwant", ran("claude", "prf_work")).await;
        saved(&db, "user", ran("claude", &ids[0])).await;
        let cut = saved(&db, "kwant", ran("claude", &ids[0])).await;
        sqlx::query("UPDATE messages SET meta = substr(meta, 1, length(meta) - 1) WHERE id = ?").bind(&cut).execute(&db.pool).await.unwrap();
        assert!(!db.sign_in_worked(&ids, "claude").await.unwrap());
        saved(&db, "kwant", ran("claude", &ids[1])).await;
        assert!(db.sign_in_worked(&ids, "claude").await.unwrap());
        assert!(!db.sign_in_worked(&ids[..1], "claude").await.unwrap());
        assert!(!db.sign_in_worked(&[], "claude").await.unwrap());
    }

    #[tokio::test]
    async fn a_usage_reading_shows_that_its_sign_in_worked() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let ids = [system_profile_id("claude")];
        db.record_profile_failure(&ids[0], "transient", None).await.unwrap();
        assert!(!db.sign_in_worked(&ids, "claude").await.unwrap());
        let usage = crate::profiles::usage::AccountUsage::new(Default::default(), "turn", Utc::now());
        db.record_profile_usage(&ids[0], &usage).await.unwrap();
        assert!(db.sign_in_worked(&ids, "claude").await.unwrap());
    }
}
