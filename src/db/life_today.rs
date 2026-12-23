//! What the Today API reads (spec §5.1, slice S9): a Moment with everything its card shows, in a
//! few queries whatever the number of cards, and the person's pick for an unsure fact.
//! No table of its own: S1's and S7's rows only. Every query names the space.

use super::life::{bump, load_moment, new_id, LifeFact, LifeMoment, MOMENT_COLS};
use super::life_nudge::skip_ready_nudge;
use super::life_runner::{LifeReceipt, LifeStep, RECEIPT_COLS, STEP_COLS};
use super::spaces::SpaceId;
use super::{Database, DbError};
use crate::life::moments::State;
use crate::life::today::{one_line, same_value};
use chrono::{DateTime, Duration, NaiveDate, NaiveDateTime, Utc};
use sqlx::FromRow;
use std::collections::HashMap;

/// A space's Moments read for one Today, at most. Far above what a person has in 90 days.
const MAX_MOMENTS: i64 = 500;
/// A fact's value as a person may set it.
pub const FACT_VALUE_MAX: usize = 200;

/// The part of a signal a card names: where a fact came from.
#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct LifeSource {
    pub id: String,
    pub source_label: String,
    pub parsed_by: String,
    pub moment_id: Option<String>,
}

/// The newest `life_sends` row of one step, as far as a card needs it: never the payload or an
/// address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardSend {
    pub id: String,
    pub state: String,
}

/// One Moment with everything its card shows.
#[derive(Debug, Clone)]
pub struct CardRows {
    pub moment: LifeMoment,
    pub facts: Vec<LifeFact>,
    pub steps: Vec<LifeStep>,
    /// Oldest first.
    pub receipts: Vec<LifeReceipt>,
    /// This space's signals that the facts (and their conflicts) name, or that made this Moment.
    pub sources: HashMap<String, LifeSource>,
    /// By step key: the newest send of each step that has one.
    pub sends: HashMap<String, CardSend>,
}

/// What the person's pick for a fact did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FactPick {
    /// No such Moment in this space.
    Missing,
    /// The card has no such fact (or it lost its source, so the card doesn't show it).
    Unknown,
    /// The fact is a date and the new value isn't one.
    BadValue,
    /// The Moment is over for good (never, gone).
    Closed(State),
    /// It already says that, and the person already said so.
    Settled,
    /// Written, with a new version; the Moment is in this state now.
    Changed(State),
}

/// The id of the signal in a fact's `conflict` JSON (`{value, quote, signal_id}`).
pub fn conflict_of(f: &LifeFact) -> Option<(String, String, String)> {
    let v: serde_json::Value = serde_json::from_str(f.conflict.as_deref()?).ok()?;
    let s = |k: &str| v.get(k).and_then(|x| x.as_str()).filter(|x| !x.trim().is_empty()).map(str::to_string);
    Some((s("value")?, s("quote")?, s("signal_id")?))
}

fn is_date(v: &str) -> bool {
    DateTime::parse_from_rfc3339(v).is_ok()
        || NaiveDate::parse_from_str(v, "%Y-%m-%d").is_ok()
        || ["%Y-%m-%dT%H:%M:%S", "%Y-%m-%dT%H:%M", "%Y-%m-%d %H:%M"].iter().any(|f| NaiveDateTime::parse_from_str(v, f).is_ok())
}

fn json_list<'a>(ids: impl Iterator<Item = &'a str>) -> String {
    serde_json::to_string(&ids.collect::<Vec<_>>()).unwrap_or_else(|_| "[]".into())
}

impl Database {
    /// The space's Moments Today may show: not never or gone, and not long over. Times are
    /// compared coarsely here (a day of slack); the caller decides the exact edges.
    pub async fn life_today_moments(&self, space: &SpaceId, now: DateTime<Utc>) -> Result<Vec<LifeMoment>, DbError> {
        let since = now - Duration::days(2);
        Ok(sqlx::query_as::<_, LifeMoment>(&format!(
            "SELECT {MOMENT_COLS} FROM life_moments WHERE space_id = ? AND state NOT IN ('never', 'gone') \
             AND (starts_at >= ? OR ends_at >= ?) ORDER BY starts_at, id LIMIT ?"
        ))
        .bind(space.as_str())
        .bind(since)
        .bind(since)
        .bind(MAX_MOMENTS)
        .fetch_all(&self.pool)
        .await?)
    }

    /// The snoozed Moments whose time has come, each with whether it had been prepared.
    pub async fn life_due_snoozes(&self, space: &SpaceId, now: DateTime<Utc>) -> Result<Vec<(String, bool)>, DbError> {
        let rows: Vec<(String, Option<DateTime<Utc>>, bool)> = sqlx::query_as(
            "SELECT m.id, m.snooze_until, EXISTS (SELECT 1 FROM life_steps s WHERE s.moment_id = m.id AND s.space_id = m.space_id) \
             FROM life_moments m WHERE m.space_id = ? AND m.state = 'snoozed' ORDER BY m.snooze_until LIMIT ?",
        )
        .bind(space.as_str())
        .bind(MAX_MOMENTS)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().filter(|(_, until, _)| until.is_some_and(|u| u <= now)).map(|(id, _, prepped)| (id, prepped)).collect())
    }

    /// Everything the cards of `moments` show, in the same order.
    pub async fn life_card_rows(&self, space: &SpaceId, moments: Vec<LifeMoment>) -> Result<Vec<CardRows>, DbError> {
        if moments.is_empty() {
            return Ok(Vec::new());
        }
        let ids = json_list(moments.iter().map(|m| m.id.as_str()));
        let facts: Vec<LifeFact> =
            sqlx::query_as("SELECT * FROM life_facts WHERE space_id = ? AND moment_id IN (SELECT value FROM json_each(?)) ORDER BY rowid")
                .bind(space.as_str())
                .bind(&ids)
                .fetch_all(&self.pool)
                .await?;
        let steps: Vec<LifeStep> = sqlx::query_as(&format!(
            "SELECT {STEP_COLS} FROM life_steps WHERE space_id = ? AND moment_id IN (SELECT value FROM json_each(?)) ORDER BY rowid"
        ))
        .bind(space.as_str())
        .bind(&ids)
        .fetch_all(&self.pool)
        .await?;
        let receipts: Vec<LifeReceipt> = sqlx::query_as(&format!(
            "SELECT {RECEIPT_COLS} FROM life_receipts WHERE space_id = ? AND moment_id IN (SELECT value FROM json_each(?)) ORDER BY created_at, rowid"
        ))
        .bind(space.as_str())
        .bind(&ids)
        .fetch_all(&self.pool)
        .await?;
        let sends: Vec<(String, String, String, String)> = sqlx::query_as(
            "SELECT moment_id, step_key, id, state FROM life_sends WHERE space_id = ? AND moment_id IN (SELECT value FROM json_each(?)) \
             ORDER BY created_at, rowid",
        )
        .bind(space.as_str())
        .bind(&ids)
        .fetch_all(&self.pool)
        .await?;
        let conflicts: Vec<String> = facts.iter().filter_map(conflict_of).map(|(_, _, s)| s).collect();
        let named = json_list(facts.iter().map(|f| f.signal_id.as_str()).chain(conflicts.iter().map(String::as_str)));
        let sources: Vec<LifeSource> = sqlx::query_as(
            "SELECT id, source_label, parsed_by, moment_id FROM life_signals WHERE space_id = ? \
             AND (id IN (SELECT value FROM json_each(?)) OR moment_id IN (SELECT value FROM json_each(?))) ORDER BY created_at, id",
        )
        .bind(space.as_str())
        .bind(&named)
        .bind(&ids)
        .fetch_all(&self.pool)
        .await?;

        let mut out: Vec<CardRows> = moments
            .into_iter()
            .map(|moment| CardRows { moment, facts: vec![], steps: vec![], receipts: vec![], sources: HashMap::new(), sends: HashMap::new() })
            .collect();
        let at: HashMap<String, usize> = out.iter().enumerate().map(|(i, c)| (c.moment.id.clone(), i)).collect();
        let by_id: HashMap<&str, &LifeSource> = sources.iter().map(|s| (s.id.as_str(), s)).collect();
        for f in facts {
            let Some(&i) = at.get(&f.moment_id) else { continue };
            for id in std::iter::once(f.signal_id.clone()).chain(conflict_of(&f).map(|(_, _, s)| s)) {
                if let Some(s) = by_id.get(id.as_str()) {
                    out[i].sources.insert(id, (*s).clone());
                }
            }
            out[i].facts.push(f);
        }
        for s in &sources {
            if let Some(&i) = s.moment_id.as_ref().and_then(|m| at.get(m)) {
                out[i].sources.insert(s.id.clone(), s.clone());
            }
        }
        for s in steps {
            if let Some(&i) = at.get(&s.moment_id) {
                out[i].steps.push(s);
            }
        }
        for r in receipts {
            if let Some(&i) = at.get(&r.moment_id) {
                out[i].receipts.push(r);
            }
        }
        // Oldest first, so the newest row of a step is the one that stays
        for (moment, step, id, state) in sends {
            if let Some(&i) = at.get(&moment) {
                out[i].sends.insert(step, CardSend { id, state });
            }
        }
        Ok(out)
    }

    /// One Moment's card rows, or `None` when it isn't in this space.
    pub async fn life_card_row(&self, space: &SpaceId, id: &str) -> Result<Option<CardRows>, DbError> {
        let Some(m) = self.life_moment(space, id).await? else { return Ok(None) };
        Ok(self.life_card_rows(space, vec![m]).await?.pop())
    }

    /// What kwant did since `since` (the person's midnight), newest first.
    pub async fn life_receipts_since(&self, space: &SpaceId, since: DateTime<Utc>, limit: i64) -> Result<Vec<LifeReceipt>, DbError> {
        Ok(sqlx::query_as::<_, LifeReceipt>(&format!(
            "SELECT {RECEIPT_COLS} FROM life_receipts WHERE space_id = ? AND created_at >= ? ORDER BY created_at DESC, rowid DESC LIMIT ?"
        ))
        .bind(space.as_str())
        .bind(since)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?)
    }

    /// How many of the day's pings are used. A critical one (leave now) doesn't count (§5.5).
    pub async fn life_nudges_used(&self, space: &SpaceId, local_day: NaiveDate) -> Result<i64, DbError> {
        Ok(sqlx::query_scalar("SELECT COUNT(*) FROM life_nudges WHERE space_id = ? AND local_day = ? AND critical = 0")
            .bind(space.as_str())
            .bind(local_day.format("%Y-%m-%d").to_string())
            .fetch_one(&self.pool)
            .await?)
    }

    /// Whether the space has any Moment or source yet: without one, Today says hello for the first time.
    pub async fn life_has_any(&self, space: &SpaceId) -> Result<bool, DbError> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM life_moments WHERE space_id = ?) OR EXISTS (SELECT 1 FROM life_sources WHERE space_id = ?)",
        )
        .bind(space.as_str())
        .bind(space.as_str())
        .fetch_one(&self.pool)
        .await?)
    }

    /// The person says which value is right (§5.2 `PATCH …/facts`): one of the two kwant found,
    /// which keeps its own source and quote, or their own words, whose source is the person. The
    /// Moment gets a new version, so an earlier yes no longer stands. The same pick twice writes once.
    pub async fn life_fact_confirm(&self, space: &SpaceId, moment_id: &str, key: &str, value: &str) -> Result<FactPick, DbError> {
        let value = one_line(value, FACT_VALUE_MAX);
        let mut tx = self.begin_write().await?;
        let Some(m) = load_moment(&mut tx, space, moment_id).await? else {
            tx.rollback().await?;
            return Ok(FactPick::Missing);
        };
        let fact: Option<LifeFact> = sqlx::query_as(
            "SELECT * FROM life_facts WHERE space_id = ? AND moment_id = ? AND key = ? \
             AND signal_id IN (SELECT id FROM life_signals WHERE space_id = life_facts.space_id)",
        )
        .bind(space.as_str())
        .bind(moment_id)
        .bind(key)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(f) = fact else {
            tx.rollback().await?;
            return Ok(FactPick::Unknown);
        };
        let state = m.state().unwrap_or(State::Gone);
        if matches!(state, State::Never | State::Gone) {
            tx.rollback().await?;
            return Ok(FactPick::Closed(state));
        }
        let same = same_value(&f.value, &value, &m.tz);
        if same && f.confirmed && !f.uncertain {
            tx.rollback().await?;
            return Ok(FactPick::Settled);
        }
        let mut other = None;
        if let Some((v, quote, signal)) = conflict_of(&f).filter(|(v, _, _)| !same && same_value(v, &value, &m.tz)) {
            let here: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM life_signals WHERE space_id = ? AND id = ?)")
                .bind(space.as_str())
                .bind(&signal)
                .fetch_one(&mut *tx)
                .await?;
            other = here.then_some((v, quote, signal));
        }
        let (value, quote, signal) = if same {
            (f.value.clone(), f.quote.clone(), f.signal_id.clone())
        } else if let Some(o) = other {
            o
        } else {
            if is_date(&f.value) && !is_date(&value) {
                tx.rollback().await?;
                return Ok(FactPick::BadValue);
            }
            let now = crate::clock::now();
            let signal: String = sqlx::query_scalar(
                "INSERT INTO life_signals (id, space_id, source_id, source_ref, kind, fields, source_label, parsed_by, observed_at, moment_id, created_at) \
                 VALUES (?, ?, 'person', ?, 'mention', '{}', 'you', 'person', ?, ?, ?) \
                 ON CONFLICT (space_id, source_id, source_ref, kind) DO UPDATE SET observed_at = excluded.observed_at, moment_id = excluded.moment_id \
                 RETURNING id",
            )
            .bind(new_id("lsig"))
            .bind(space.as_str())
            .bind(format!("{moment_id}:{key}"))
            .bind(now)
            .bind(moment_id)
            .bind(now)
            .fetch_one(&mut *tx)
            .await?;
            (value.clone(), value, signal)
        };
        sqlx::query(
            "UPDATE life_facts SET value = ?, quote = ?, signal_id = ?, uncertain = 0, confirmed = 1, conflict = NULL WHERE id = ? AND space_id = ?",
        )
        .bind(&value)
        .bind(&quote)
        .bind(&signal)
        .bind(&f.id)
        .bind(space.as_str())
        .execute(&mut *tx)
        .await?;
        let Some(to) = bump(&mut tx, space, &m, m.starts_at, m.ends_at).await? else {
            tx.rollback().await?;
            return Ok(FactPick::Closed(state));
        };
        if to == State::Ready {
            // Their own edit is no news to them
            skip_ready_nudge(&mut tx, space, moment_id, m.version + 1).await?;
        }
        tx.commit().await?;
        Ok(FactPick::Changed(to))
    }
}
