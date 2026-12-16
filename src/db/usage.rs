//! One row per model API call an API-key bot makes: what it was for and the tokens it used, so
//! the person can see per bot what caching, summaries and tools save (see `crate::drivers::api`).

use super::{Database, DbError};
use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::FromRow;

/// Why a call was made.
pub const PURPOSE_REPLY: &str = "reply";
/// A follow-up call that hands the model its tool results.
pub const PURPOSE_TOOL_ROUND: &str = "tool_round";
/// Summarising older messages (see `crate::drivers::api`).
pub const PURPOSE_SUMMARY: &str = "summary";

/// A call to record. Token fields are 0 when the provider sent no counts (`reported` false).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NewUsage {
    pub kwant_id: String,
    pub context_id: String,
    pub purpose: &'static str,
    pub model: String,
    /// Input tokens not read from or written to the cache.
    pub fresh_input: i64,
    pub cache_read: i64,
    pub cache_write: i64,
    pub output: i64,
    pub reported: bool,
    /// Size of the request's tool schemas, system prompt and messages, in characters of JSON.
    pub tools_chars: i64,
    pub system_chars: i64,
    pub messages_chars: i64,
    /// What the provider said the call cost; `None` when it didn't say.
    pub cost_usd: Option<f64>,
    /// How long the model took for this call (or, for a CLI turn, its time in model calls), in
    /// ms; `None` when not measured. Feeds the model catalog's speed ([`Database::model_speeds`]).
    pub duration_ms: Option<i64>,
}

/// Rows a model's speed is worked out from: its newest calls with at least this many output
/// tokens (shorter replies are mostly latency, not speed).
pub const SPEED_MIN_OUTPUT: i64 = 32;
/// At most this many of a model's newest calls count.
pub const SPEED_SAMPLE: usize = 200;

/// A model's median output speed over the person's own measured calls.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ModelSpeed {
    pub model: String,
    /// Median output tokens per second.
    pub tokens_per_s: f64,
    /// How many calls the median is over.
    pub runs: usize,
}

/// The median of `values` (sorted here); `None` when empty.
pub fn median(mut values: Vec<f64>) -> Option<f64> {
    values.retain(|v| v.is_finite());
    if values.is_empty() {
        return None;
    }
    values.sort_by(|a, b| a.total_cmp(b));
    let mid = values.len() / 2;
    Some(if values.len().is_multiple_of(2) { (values[mid - 1] + values[mid]) / 2.0 } else { values[mid] })
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct UsageRow {
    pub id: i64,
    pub context_id: String,
    pub purpose: String,
    pub model: String,
    pub fresh_input_tokens: i64,
    pub cache_read_tokens: i64,
    pub cache_write_tokens: i64,
    pub output_tokens: i64,
    pub reported: bool,
    pub tools_chars: i64,
    pub system_chars: i64,
    pub messages_chars: i64,
    pub cost_usd: Option<f64>,
    pub created_at: DateTime<Utc>,
}

/// Sums over a set of calls.
#[derive(Debug, Clone, Default, Serialize, FromRow, PartialEq)]
pub struct UsageTotals {
    pub calls: i64,
    pub fresh_input_tokens: i64,
    pub cache_read_tokens: i64,
    pub cache_write_tokens: i64,
    pub output_tokens: i64,
    pub tools_chars: i64,
    pub system_chars: i64,
    pub messages_chars: i64,
    /// Summed over the calls that reported a cost; `None` when none did.
    pub cost_usd: Option<f64>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct PurposeTotals {
    pub purpose: String,
    #[sqlx(flatten)]
    #[serde(flatten)]
    pub totals: UsageTotals,
}

const SUMS: &str = "COUNT(*) AS calls, COALESCE(SUM(fresh_input), 0) AS fresh_input_tokens, \
    COALESCE(SUM(cache_read), 0) AS cache_read_tokens, COALESCE(SUM(cache_write), 0) AS cache_write_tokens, \
    COALESCE(SUM(output), 0) AS output_tokens, COALESCE(SUM(tools_chars), 0) AS tools_chars, \
    COALESCE(SUM(system_chars), 0) AS system_chars, COALESCE(SUM(messages_chars), 0) AS messages_chars, \
    SUM(cost_usd) AS cost_usd";

/// One bot's calls on one day (UTC), for Settings → Usage.
#[derive(Debug, Clone, Serialize, FromRow, PartialEq)]
pub struct DailyUsage {
    /// `YYYY-MM-DD`, UTC.
    pub day: String,
    pub kwant_id: String,
    /// None once the bot is deleted.
    pub kwant_name: Option<String>,
    #[sqlx(flatten)]
    #[serde(flatten)]
    pub totals: UsageTotals,
}

/// One model's calls over a window, for Settings → Usage "By model".
#[derive(Debug, Clone, Serialize, FromRow, PartialEq)]
pub struct ModelTotals {
    /// The model id the call reported, e.g. `claude-opus-5-5`.
    pub model: String,
    #[sqlx(flatten)]
    #[serde(flatten)]
    pub totals: UsageTotals,
}

impl Database {
    pub(super) async fn migrate_usage(&self) -> Result<(), DbError> {
        for stmt in [
            "CREATE TABLE IF NOT EXISTS model_usage (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                kwant_id TEXT NOT NULL,
                context_id TEXT NOT NULL,
                purpose TEXT NOT NULL,
                model TEXT NOT NULL,
                fresh_input INTEGER NOT NULL DEFAULT 0,
                cache_read INTEGER NOT NULL DEFAULT 0,
                cache_write INTEGER NOT NULL DEFAULT 0,
                output INTEGER NOT NULL DEFAULT 0,
                reported INTEGER NOT NULL DEFAULT 0,
                tools_chars INTEGER NOT NULL DEFAULT 0,
                system_chars INTEGER NOT NULL DEFAULT 0,
                messages_chars INTEGER NOT NULL DEFAULT 0,
                created_at TIMESTAMP NOT NULL
            )",
            "CREATE INDEX IF NOT EXISTS model_usage_kwant ON model_usage (kwant_id, created_at)",
        ] {
            sqlx::query(stmt).execute(&self.pool).await?;
        }
        // Added later; fails harmlessly when the column is already there
        let _ = sqlx::query("ALTER TABLE model_usage ADD COLUMN cost_usd REAL").execute(&self.pool).await;
        let _ = sqlx::query("ALTER TABLE model_usage ADD COLUMN duration_ms INTEGER").execute(&self.pool).await;
        Ok(())
    }

    pub async fn record_usage(&self, u: &NewUsage) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO model_usage (kwant_id, context_id, purpose, model, fresh_input, cache_read, cache_write, output, \
             reported, tools_chars, system_chars, messages_chars, cost_usd, duration_ms, created_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&u.kwant_id)
        .bind(&u.context_id)
        .bind(u.purpose)
        .bind(&u.model)
        .bind(u.fresh_input)
        .bind(u.cache_read)
        .bind(u.cache_write)
        .bind(u.output)
        .bind(u.reported)
        .bind(u.tools_chars)
        .bind(u.system_chars)
        .bind(u.messages_chars)
        .bind(u.cost_usd)
        .bind(u.duration_ms.filter(|ms| *ms > 0))
        .bind(Utc::now())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// A bot's newest calls first, at most `limit`.
    pub async fn recent_usage(&self, kwant_id: &str, limit: i64) -> Result<Vec<UsageRow>, DbError> {
        Ok(sqlx::query_as(
            "SELECT id, context_id, purpose, model, fresh_input AS fresh_input_tokens, cache_read AS cache_read_tokens, \
             cache_write AS cache_write_tokens, output AS output_tokens, reported, tools_chars, system_chars, messages_chars, cost_usd, created_at \
             FROM model_usage WHERE kwant_id = ? ORDER BY id DESC LIMIT ?",
        )
        .bind(kwant_id)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?)
    }

    /// A bot's totals since `since` (all time when `None`), overall and per purpose.
    pub async fn usage_totals(
        &self,
        kwant_id: &str,
        since: Option<DateTime<Utc>>,
    ) -> Result<(UsageTotals, Vec<PurposeTotals>), DbError> {
        let since = since.unwrap_or(DateTime::<Utc>::MIN_UTC);
        let all = sqlx::query_as(&format!("SELECT {SUMS} FROM model_usage WHERE kwant_id = ? AND created_at >= ?"))
            .bind(kwant_id)
            .bind(since)
            .fetch_one(&self.pool)
            .await?;
        let by_purpose = sqlx::query_as(&format!(
            "SELECT purpose, {SUMS} FROM model_usage WHERE kwant_id = ? AND created_at >= ? GROUP BY purpose ORDER BY purpose"
        ))
        .bind(kwant_id)
        .bind(since)
        .fetch_all(&self.pool)
        .await?;
        Ok((all, by_purpose))
    }

    /// Every bot's totals per UTC day since `since`, newest day first.
    pub async fn daily_usage(&self, since: DateTime<Utc>) -> Result<Vec<DailyUsage>, DbError> {
        Ok(sqlx::query_as(&format!(
            "SELECT substr(created_at, 1, 10) AS day, kwant_id, \
             (SELECT name FROM kwants WHERE kwants.id = model_usage.kwant_id) AS kwant_name, {SUMS} \
             FROM model_usage WHERE created_at >= ? GROUP BY day, kwant_id ORDER BY day DESC, kwant_id"
        ))
        .bind(since)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Every bot's totals per model since `since`: highest cost first, then most fresh tokens.
    pub async fn usage_by_model(&self, since: DateTime<Utc>) -> Result<Vec<ModelTotals>, DbError> {
        Ok(sqlx::query_as(&format!(
            "SELECT model, {SUMS} FROM model_usage WHERE created_at >= ? GROUP BY model \
             ORDER BY COALESCE(SUM(cost_usd), -1) DESC, SUM(fresh_input) + SUM(cache_write) + SUM(output) DESC, model"
        ))
        .bind(since)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Each model's median output speed over its newest [`SPEED_SAMPLE`] measured calls with at
    /// least [`SPEED_MIN_OUTPUT`] output tokens: output tokens over the whole call's time, so
    /// time to the first token counts. `key` names the model a recorded id belongs to (the
    /// model catalog's `speed_key`: `opus` and `claude-opus-5-5` are one model). A model with
    /// no measured call isn't listed.
    pub async fn model_speeds(&self, key: impl Fn(&str) -> String) -> Result<Vec<ModelSpeed>, DbError> {
        let rows: Vec<(String, i64, i64)> = sqlx::query_as(
            "SELECT model, output, duration_ms FROM model_usage \
             WHERE duration_ms > 0 AND output >= ? ORDER BY id DESC LIMIT 20000",
        )
        .bind(SPEED_MIN_OUTPUT)
        .fetch_all(&self.pool)
        .await?;
        let mut by_model: std::collections::BTreeMap<String, Vec<f64>> = Default::default();
        for (model, output, ms) in rows {
            let runs = by_model.entry(key(&model)).or_default();
            if runs.len() < SPEED_SAMPLE {
                runs.push(output as f64 * 1000.0 / ms as f64);
            }
        }
        Ok(by_model
            .into_iter()
            .filter_map(|(model, runs)| {
                let n = runs.len();
                median(runs).map(|tps| ModelSpeed { model, tokens_per_s: (tps * 10.0).round() / 10.0, runs: n })
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn usage_is_summed_per_bot_and_purpose() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let call = |kwant: &str, purpose, fresh, read| NewUsage {
            kwant_id: kwant.into(),
            context_id: "c".into(),
            purpose,
            model: "claude-opus-5-5".into(),
            fresh_input: fresh,
            cache_read: read,
            cache_write: 10,
            output: 5,
            reported: true,
            tools_chars: 100,
            system_chars: 200,
            messages_chars: 300,
            cost_usd: None,
            duration_ms: None,
        };
        db.record_usage(&call("k1", PURPOSE_REPLY, 50, 1000)).await.unwrap();
        db.record_usage(&call("k1", PURPOSE_TOOL_ROUND, 20, 1200)).await.unwrap();
        db.record_usage(&call("k1", PURPOSE_REPLY, 30, 0)).await.unwrap();
        db.record_usage(&call("k2", PURPOSE_REPLY, 999, 999)).await.unwrap();

        let (all, by) = db.usage_totals("k1", None).await.unwrap();
        assert_eq!((all.calls, all.fresh_input_tokens, all.cache_read_tokens, all.cache_write_tokens, all.output_tokens), (3, 100, 2200, 30, 15));
        assert_eq!(all.tools_chars, 300);
        let reply = by.iter().find(|p| p.purpose == PURPOSE_REPLY).unwrap();
        assert_eq!((reply.totals.calls, reply.totals.fresh_input_tokens), (2, 80));
        assert_eq!(by.len(), 2);

        let recent = db.recent_usage("k1", 2).await.unwrap();
        assert_eq!(recent.len(), 2);
        assert_eq!((recent[0].fresh_input_tokens, recent[1].purpose.as_str()), (30, PURPOSE_TOOL_ROUND), "newest first");

        let later = Utc::now() + chrono::Duration::minutes(1);
        assert_eq!(db.usage_totals("k1", Some(later)).await.unwrap().0, UsageTotals::default());
        assert_eq!(db.usage_totals("nobody", None).await.unwrap().0.calls, 0);
    }

    #[tokio::test]
    async fn usage_is_summed_per_model_over_the_window() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let call = |model: &str, output, cost_usd| NewUsage {
            kwant_id: "k1".into(),
            context_id: "c".into(),
            purpose: PURPOSE_REPLY,
            model: model.into(),
            fresh_input: 10,
            output,
            reported: true,
            cost_usd,
            ..Default::default()
        };
        db.record_usage(&call("gpt-5", 5000, None)).await.unwrap();
        db.record_usage(&call("claude-opus-5-5", 100, Some(0.25))).await.unwrap();
        db.record_usage(&call("claude-opus-5-5", 200, Some(0.5))).await.unwrap();
        db.record_usage(&call("claude-haiku-5-5", 50, Some(0.01))).await.unwrap();
        // Two days back: inside a 7-day window, outside one that starts today.
        sqlx::query("UPDATE model_usage SET created_at = ? WHERE model = 'claude-haiku-5-5'")
            .bind(Utc::now() - chrono::Duration::days(2))
            .execute(&db.pool)
            .await
            .unwrap();

        let week = db.usage_by_model(Utc::now() - chrono::Duration::days(7)).await.unwrap();
        let got: Vec<_> = week.iter().map(|m| (m.model.as_str(), m.totals.calls, m.totals.output_tokens, m.totals.cost_usd)).collect();
        assert_eq!(
            got,
            vec![
                ("claude-opus-5-5", 2, 300, Some(0.75)),
                ("claude-haiku-5-5", 1, 50, Some(0.01)),
                ("gpt-5", 1, 5000, None),
            ],
            "highest cost first, models without a cost last"
        );

        let today = db.usage_by_model(Utc::now() - chrono::Duration::hours(1)).await.unwrap();
        assert_eq!(today.iter().map(|m| m.model.as_str()).collect::<Vec<_>>(), vec!["claude-opus-5-5", "gpt-5"]);
        // The per-day rows still cover both days.
        assert_eq!(db.daily_usage(Utc::now() - chrono::Duration::days(7)).await.unwrap().len(), 2);
        assert!(db.usage_by_model(Utc::now() + chrono::Duration::minutes(1)).await.unwrap().is_empty());
    }

    #[test]
    fn median_is_the_middle_value_or_the_mean_of_the_two_middle_ones() {
        assert_eq!(median(vec![]), None);
        assert_eq!(median(vec![f64::NAN]), None);
        assert_eq!(median(vec![3.0, 1.0, 2.0]), Some(2.0));
        assert_eq!(median(vec![4.0, 1.0, 2.0, 3.0]), Some(2.5));
    }

    #[tokio::test]
    async fn speed_is_the_median_of_measured_calls_with_enough_output() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let call = |model: &str, output, duration_ms| NewUsage {
            kwant_id: "k1".into(),
            context_id: "c".into(),
            purpose: PURPOSE_REPLY,
            model: model.into(),
            output,
            reported: true,
            duration_ms,
            ..Default::default()
        };
        // 100, 50 and 200 tok/s: median 100
        db.record_usage(&call("m1", 1000, Some(10_000))).await.unwrap();
        db.record_usage(&call("m1", 500, Some(10_000))).await.unwrap();
        db.record_usage(&call("m1", 2000, Some(10_000))).await.unwrap();
        // Not counted: unmeasured, too short, or a zero duration (stored as unmeasured)
        db.record_usage(&call("m1", 5000, None)).await.unwrap();
        db.record_usage(&call("m1", SPEED_MIN_OUTPUT - 1, Some(1))).await.unwrap();
        db.record_usage(&call("m1", 5000, Some(0))).await.unwrap();
        // A model never measured isn't listed
        db.record_usage(&call("m2", 5000, None)).await.unwrap();

        let speeds = db.model_speeds(|m| m.to_string()).await.unwrap();
        assert_eq!(speeds, vec![ModelSpeed { model: "m1".into(), tokens_per_s: 100.0, runs: 3 }]);
        // Ids that name one model count together, under the key.
        db.record_usage(&call("m1-alias", 4000, Some(10_000))).await.unwrap();
        let merged = db.model_speeds(|m| m.trim_end_matches("-alias").to_string()).await.unwrap();
        assert_eq!(merged, vec![ModelSpeed { model: "m1".into(), tokens_per_s: 150.0, runs: 4 }]);
        let stored: Option<i64> = sqlx::query_scalar("SELECT duration_ms FROM model_usage WHERE output = 5000 AND model = 'm1' ORDER BY id DESC LIMIT 1")
            .fetch_one(&db.pool)
            .await
            .unwrap();
        assert_eq!(stored, None, "a zero duration is stored as not measured");
    }
}
