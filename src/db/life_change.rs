//! What the person typed under Change on a card (spec §5.2, life-card-takes-a-change). The words
//! are a signal of their own, kept with the card they were typed on: a new version of that card,
//! never a second one. No table of its own: S1's rows only. Every query names the space.

use super::life::{bump, load_moment, new_id, SignalField};
use super::life_nudge::skip_ready_nudge;
use super::life_runner::drafts_reopen_in;
use super::spaces::SpaceId;
use super::{Database, DbError};
use crate::life::moments::{next, Event, State};
use chrono::{DateTime, Utc};
use std::collections::BTreeMap;

/// The one field of a change's signal. `uncertain`: its details (a day, a place) aren't read yet.
const SAID: &str = "said";

/// Where a change's words come from, as "Why?" says it.
pub const LABEL: &str = "you";

/// One change the person typed on a card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeWords {
    pub signal_id: String,
    pub text: String,
    /// Its details have been read.
    pub read: bool,
    pub observed_at: DateTime<Utc>,
    /// The card's version these words made.
    pub version: i64,
}

/// What [`Database::life_change_say`] did. Only `Taken` wrote anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Changed {
    /// The words are kept and the card is being prepared, at this version.
    Taken { version: i64 },
    /// The same words again while the card is still being prepared with them.
    Settled,
    Missing,
    Stale { current: i64 },
    /// Done, gone or never.
    Closed(State),
    /// Not prepared yet, or put away for later.
    NotReady(State),
    /// A send of this card is held or on its way, and none of the two below.
    SendLive,
    /// A send of this card went out.
    Sent,
    /// Nobody can say whether a send of this card went out, and none surely did.
    SendUnknown,
}

/// What the words say about the card itself, already checked ([`crate::life::change::details`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeDetails {
    /// By the name the card reads them by.
    pub facts: Vec<(String, SignalField)>,
    pub starts_at: DateTime<Utc>,
    pub ends_at: Option<DateTime<Utc>>,
}

fn said(text: &str, unread: bool) -> Result<String, DbError> {
    let field = SignalField { value: text.to_string(), quote: text.to_string(), uncertain: unread };
    Ok(serde_json::to_string(&BTreeMap::from([(SAID.to_string(), field)]))?)
}

async fn changes_in(conn: &mut sqlx::SqliteConnection, space: &SpaceId, moment_id: &str) -> Result<Vec<ChangeWords>, sqlx::Error> {
    let rows: Vec<(String, String, String, DateTime<Utc>)> = sqlx::query_as(
        "SELECT id, source_ref, fields, observed_at FROM life_signals \
         WHERE space_id = ? AND moment_id = ? AND source_id = 'person' AND source_ref LIKE 'change:%' ORDER BY rowid",
    )
    .bind(space.as_str())
    .bind(moment_id)
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|(signal_id, source_ref, fields, observed_at)| {
            let field = serde_json::from_str::<BTreeMap<String, SignalField>>(&fields).ok()?.remove(SAID)?;
            let version = source_ref.rsplit(':').next()?.parse().ok()?;
            Some(ChangeWords { signal_id, text: field.value, read: !field.uncertain, observed_at, version })
        })
        .collect())
}

impl Database {
    /// The person's words for one card, and the card back to `preparing`, in one transaction: a
    /// new version, so an earlier yes no longer stands. A card with a send held, on its way or
    /// gone out is left alone, and so is one that is closed or not prepared yet.
    pub async fn life_change_say(&self, space: &SpaceId, moment_id: &str, words: &str, version: Option<i64>) -> Result<Changed, DbError> {
        let mut tx = self.begin_write().await?;
        let Some(m) = load_moment(&mut tx, space, moment_id).await? else { return Ok(Changed::Missing) };
        let state = m.state().unwrap_or(State::Gone);
        match state {
            State::Never | State::Gone | State::Done => return Ok(Changed::Closed(state)),
            State::Noticed | State::Snoozed => return Ok(Changed::NotReady(state)),
            State::Preparing | State::Ready | State::Accepted | State::Doing => {}
        }
        let sends: Vec<String> = sqlx::query_scalar(
            "SELECT DISTINCT state FROM life_sends WHERE space_id = ? AND moment_id = ? AND state IN ('held', 'sending', 'sent', 'unknown')",
        )
        .bind(space.as_str())
        .bind(moment_id)
        .fetch_all(&mut *tx)
        .await?;
        // What is final comes first: with one of those, taking a held one back doesn't help
        let any = |state: &str| sends.iter().any(|s| s == state);
        if any("sent") {
            return Ok(Changed::Sent);
        }
        if any("unknown") {
            return Ok(Changed::SendUnknown);
        }
        if !sends.is_empty() {
            return Ok(Changed::SendLive);
        }
        // A second press of the same words, before the stale check: the first press made the version
        if state == State::Preparing && changes_in(&mut tx, space, moment_id).await?.last().is_some_and(|c| c.text == words) {
            return Ok(Changed::Settled);
        }
        if version.is_some_and(|v| v != m.version) {
            return Ok(Changed::Stale { current: m.version });
        }
        let now = crate::clock::now();
        let new = m.version + 1;
        sqlx::query(
            "INSERT INTO life_signals (id, space_id, source_id, source_ref, kind, fields, source_label, parsed_by, observed_at, moment_id, created_at) \
             VALUES (?, ?, 'person', ?, 'mention', ?, ?, 'person', ?, ?, ?)",
        )
        .bind(new_id("lsig"))
        .bind(space.as_str())
        .bind(format!("change:{moment_id}:{new}"))
        .bind(said(words, true)?)
        .bind(LABEL)
        .bind(now)
        .bind(moment_id)
        .bind(now)
        .execute(&mut *tx)
        .await?;
        let Some(to) = bump(&mut tx, space, &m, m.starts_at, m.ends_at).await? else { return Ok(Changed::Closed(state)) };
        drafts_reopen_in(&mut tx, space, moment_id, now).await?;
        if to != State::Preparing {
            let Ok(preparing) = next(to, &Event::Change) else { return Ok(Changed::Closed(state)) };
            sqlx::query("UPDATE life_moments SET state = ?, state_at = ?, updated_at = ? WHERE id = ? AND space_id = ? AND version = ?")
                .bind(preparing.as_str())
                .bind(now)
                .bind(now)
                .bind(moment_id)
                .bind(space.as_str())
                .bind(new)
                .execute(&mut *tx)
                .await?;
        }
        // Their own change is no news to them
        skip_ready_nudge(&mut tx, space, moment_id, new).await?;
        tx.commit().await?;
        Ok(Changed::Taken { version: new })
    }

    /// Everything the person typed under Change on this card, oldest first.
    pub async fn life_changes(&self, space: &SpaceId, moment_id: &str) -> Result<Vec<ChangeWords>, DbError> {
        let mut conn = self.pool.acquire().await?;
        Ok(changes_in(&mut conn, space, moment_id).await?)
    }

    /// The words' details were read: they are the person's own, so they are confirmed facts of
    /// this card, with the change as their source. Details that change the card make a new
    /// version. False, and nothing written, when the card isn't being prepared any more.
    pub async fn life_change_read(&self, space: &SpaceId, moment_id: &str, change: &ChangeWords, details: Option<&ChangeDetails>) -> Result<bool, DbError> {
        let mut tx = self.begin_write().await?;
        let Some(m) = load_moment(&mut tx, space, moment_id).await?.filter(|m| m.state() == Some(State::Preparing)) else { return Ok(false) };
        let marked = sqlx::query("UPDATE life_signals SET fields = ? WHERE id = ? AND space_id = ? AND moment_id = ?")
            .bind(said(&change.text, false)?)
            .bind(&change.signal_id)
            .bind(space.as_str())
            .bind(moment_id)
            .execute(&mut *tx)
            .await?;
        if marked.rows_affected() != 1 {
            return Ok(false); // forgotten meanwhile
        }
        if let Some(d) = details {
            for (key, f) in &d.facts {
                sqlx::query(
                    "INSERT INTO life_facts (id, space_id, moment_id, key, value, signal_id, quote, uncertain, confirmed) \
                     VALUES (?, ?, ?, ?, ?, ?, ?, 0, 1) \
                     ON CONFLICT (moment_id, key) DO UPDATE SET value = excluded.value, signal_id = excluded.signal_id, \
                     quote = excluded.quote, uncertain = 0, confirmed = 1, conflict = NULL",
                )
                .bind(new_id("lfact"))
                .bind(space.as_str())
                .bind(moment_id)
                .bind(key)
                .bind(&f.value)
                .bind(&change.signal_id)
                .bind(&f.quote)
                .execute(&mut *tx)
                .await?;
            }
            if bump(&mut tx, space, &m, d.starts_at, d.ends_at).await?.is_none() {
                return Ok(false);
            }
            // Still the version these words made
            sqlx::query("UPDATE life_signals SET source_ref = ? WHERE id = ? AND space_id = ?")
                .bind(format!("change:{moment_id}:{}", m.version + 1))
                .bind(&change.signal_id)
                .bind(space.as_str())
                .execute(&mut *tx)
                .await?;
            skip_ready_nudge(&mut tx, space, moment_id, m.version + 1).await?;
        }
        tx.commit().await?;
        Ok(true)
    }

    /// `preparing` → `ready`, only while the card is still at the version its steps were made
    /// for: words or a detail that came in at the last moment get their own pass.
    pub async fn life_settle_at(&self, space: &SpaceId, moment_id: &str, version: i64) -> Result<bool, DbError> {
        let Ok(to) = next(State::Preparing, &Event::StepsSettled) else { return Ok(false) };
        let now = crate::clock::now();
        let done = sqlx::query(
            "UPDATE life_moments SET state = ?, state_at = ?, updated_at = ? WHERE id = ? AND space_id = ? AND version = ? AND state = 'preparing'",
        )
        .bind(to.as_str())
        .bind(now)
        .bind(now)
        .bind(moment_id)
        .bind(space.as_str())
        .bind(version)
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected() == 1)
    }
}
