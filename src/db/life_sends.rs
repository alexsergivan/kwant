//! kwant Life's sends (onboarding spec §5.7.2, slice G1m): one row per draft of an email or a
//! calendar invite, from `draft` to `held` (the person's Send tap) to `sending` to an end.
//!
//! The database is its own wall, like `life_steps_ask_needs_yes`:
//! - `life_sends_one_way`: draft→held|cancelled|expired, held→sending|cancelled|expired,
//!   sending→sent|failed|unknown. Nothing else; `cancelled` and every end are terminal.
//! - `life_sends_held_needs_match`: draft→held only with `approved_hash = hash`, the same
//!   payload, an `approved_at` before `expires_at` and the Moment version the tap said yes to.
//! - `life_sends_frozen`: what goes out (`payload`, `hash`, `recipients`, `kind`, `source_id`)
//!   changes only while `draft`, and a new payload needs a new hash.
//! - `life_sends_one_live`: at most one `draft`/`held`/`sending` row per step.
//!
//! [`life_send_hold_in`] is the one writer of `held`, and only [`Database::life_send_approve`]
//! calls it, inside the same `BEGIN IMMEDIATE` transaction as the Moment's yes. Forget my Life
//! data deletes the rows; a space move leaves them behind (bound to this server's Composio
//! account, §1.2).

use super::life::{life_accept_in, new_id, AcceptOutcome};
use super::spaces::SpaceId;
use super::{Database, DbError};
use crate::life::moments::State;
use crate::life::send;
use chrono::{DateTime, Duration, Utc};
use serde_json::Value;
use sqlx::{FromRow, SqliteConnection};

const TABLES: [&str; 5] = [
    "CREATE TABLE IF NOT EXISTS life_sends ( \
       id TEXT PRIMARY KEY, space_id TEXT NOT NULL, moment_id TEXT NOT NULL, step_key TEXT NOT NULL, \
       kind TEXT NOT NULL CHECK (kind IN ('email.new','email.reply','calendar.invite')), \
       source_id TEXT, \
       payload TEXT NOT NULL CHECK (length(payload) <= 16384), \
       hash TEXT NOT NULL CHECK (length(hash) = 64), \
       recipients TEXT NOT NULL DEFAULT '[]', \
       dropped INTEGER NOT NULL DEFAULT 0, \
       state TEXT NOT NULL CHECK (state IN ('draft','held','sending','sent','failed','unknown','cancelled','expired')), \
       approved_hash TEXT, approved_at TIMESTAMP, send_at TIMESTAMP, moment_version INTEGER, result TEXT, \
       expires_at TIMESTAMP NOT NULL, created_at TIMESTAMP NOT NULL, updated_at TIMESTAMP NOT NULL)",
    // "Try again" adds rows to a step
    "CREATE INDEX IF NOT EXISTS life_sends_step ON life_sends (moment_id, step_key)",
    // One live row per step: checked by SQLite, never by a read-then-insert
    "CREATE UNIQUE INDEX IF NOT EXISTS life_sends_one_live ON life_sends (moment_id, step_key) \
     WHERE state IN ('draft','held','sending')",
    "CREATE INDEX IF NOT EXISTS life_sends_due ON life_sends (state, send_at)",
    "CREATE INDEX IF NOT EXISTS life_sends_day ON life_sends (space_id, approved_at)",
];

const TRIGGERS: [&str; 3] = [
    "CREATE TRIGGER IF NOT EXISTS life_sends_one_way BEFORE UPDATE OF state ON life_sends \
     WHEN NEW.state IS NOT OLD.state AND NOT ( \
        (OLD.state = 'draft' AND NEW.state IN ('held','cancelled','expired')) \
        OR (OLD.state = 'held' AND NEW.state IN ('sending','cancelled','expired')) \
        OR (OLD.state = 'sending' AND NEW.state IN ('sent','failed','unknown'))) \
     BEGIN SELECT RAISE(ABORT, 'a send only moves forward'); END",
    "CREATE TRIGGER IF NOT EXISTS life_sends_held_needs_match BEFORE UPDATE OF state ON life_sends \
     WHEN NEW.state = 'held' AND OLD.state = 'draft' AND NOT ( \
        NEW.approved_hash IS OLD.hash AND NEW.payload IS OLD.payload \
        AND NEW.approved_at IS NOT NULL AND NEW.moment_version IS NOT NULL \
        AND OLD.expires_at > NEW.approved_at) \
     BEGIN SELECT RAISE(ABORT, 'a send is held only for the draft the person approved'); END",
    "CREATE TRIGGER IF NOT EXISTS life_sends_frozen BEFORE UPDATE OF payload, hash, recipients, kind, source_id ON life_sends \
     WHEN (OLD.state <> 'draft' AND (NEW.payload IS NOT OLD.payload OR NEW.hash IS NOT OLD.hash \
            OR NEW.recipients IS NOT OLD.recipients OR NEW.kind IS NOT OLD.kind OR NEW.source_id IS NOT OLD.source_id)) \
        OR (NEW.payload IS NOT OLD.payload AND NEW.hash IS OLD.hash) \
     BEGIN SELECT RAISE(ABORT, 'what goes out changes only in a draft, with a new hash'); END",
];

/// A draft lives this long after its last edit.
pub const DRAFT_HOURS: i64 = 24;
/// The Undo window between the tap and the send.
pub const HOLD_SECS: i64 = 10;
/// Sends approved per day in the person's time zone (§5.7.7). No setting in v1.
pub const SENDS_PER_DAY: i64 = 20;

const COLS: &str = "id, space_id, moment_id, step_key, kind, source_id, payload, hash, recipients, dropped, state, \
     approved_hash, approved_at, send_at, moment_version, result, expires_at, created_at, updated_at";

#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct LifeSendRow {
    pub id: String,
    pub space_id: String,
    pub moment_id: String,
    pub step_key: String,
    pub kind: String,
    pub source_id: Option<String>,
    /// Canonical JSON ([`send::canonical`]).
    pub payload: String,
    pub hash: String,
    /// `[{addr, origin: people|thread|typed, new_to_you}]`.
    pub recipients: String,
    pub dropped: i64,
    pub state: String,
    pub approved_hash: Option<String>,
    pub approved_at: Option<DateTime<Utc>>,
    pub send_at: Option<DateTime<Utc>>,
    pub moment_version: Option<i64>,
    /// kwant's own line, and the provider's message id once sent; never Composio's body.
    pub result: Option<String>,
    pub expires_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl LifeSendRow {
    pub fn live(&self) -> bool {
        matches!(self.state.as_str(), "draft" | "held" | "sending")
    }
}

/// A new draft for a step.
#[derive(Debug, Clone)]
pub struct NewSend<'a> {
    pub moment_id: &'a str,
    pub step_key: &'a str,
    /// Canonical JSON from [`send::canonical`]; its kind and source are read from it.
    pub payload: &'a str,
    pub recipients: &'a str,
    pub dropped: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Drafted {
    Made(String),
    /// The step's newest row went out: nothing is drafted again.
    AlreadySent,
    /// A row is going out right now: the card shows "Sending…".
    Sending(String),
}

/// What the Send tap did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Approve {
    /// Held until `send_at`; the route then runs the card's other kept steps.
    Held { send_at: DateTime<Utc>, moment_id: String },
    Missing,
    /// Not a live draft (already approved, undone, cancelled or ended): 409 `already`.
    Already,
    /// 410 `expired`.
    Expired,
    /// The hash isn't the draft's: 409 `changed`.
    Changed,
    /// No Gmail/Calendar to send through: 409 `no_route`.
    NoRoute,
    /// The source is off, gone or on another account: 409 `reconnect`.
    Reconnect,
    /// 429 `daily_cap`.
    DailyCap,
    /// The card changed: 409 `stale`.
    Stale { current: i64 },
    /// The card isn't waiting for a yes: 409 `state`.
    State { current: i64 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UndoSend {
    Undone { draft_id: String, moment_id: String },
    /// Not held any more (the worker won, or it was never held): 409 `too_late`.
    TooLate,
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Again {
    /// A new draft (or the step's live row, which a new tap needs either way).
    Draft { id: String, state: String },
    /// The Moment is done, gone or never: 409 `state`.
    State,
    /// The step's newest row went out: 409 `already_sent`.
    AlreadySent,
    Missing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Redraft {
    /// Undo and the worker's version check: a new draft with the same payload, step back to ready.
    Yes,
    /// The card ended (gone, never, done): nothing to send, the step fails with the line.
    No,
}

pub const LINE_GONE: &str = "Not sent: this card ended.";
pub const LINE_NEVER: &str = "Not sent: you said never for this kind.";
pub const LINE_DONE: &str = "Not sent: you said you did it yourself.";
const LINE_UNDONE: &str = "Not sent: you undid it.";

async fn get_in(conn: &mut SqliteConnection, space: &str, id: &str) -> Result<Option<LifeSendRow>, sqlx::Error> {
    sqlx::query_as::<_, LifeSendRow>(&format!("SELECT {COLS} FROM life_sends WHERE id = ? AND space_id = ?"))
        .bind(id)
        .bind(space)
        .fetch_optional(conn)
        .await
}

/// The step's newest row, by when it was made.
pub(crate) async fn newest_in(conn: &mut SqliteConnection, space: &str, moment_id: &str, step_key: &str) -> Result<Option<LifeSendRow>, sqlx::Error> {
    sqlx::query_as::<_, LifeSendRow>(&format!(
        "SELECT {COLS} FROM life_sends WHERE space_id = ? AND moment_id = ? AND step_key = ? ORDER BY created_at DESC, rowid DESC LIMIT 1"
    ))
    .bind(space)
    .bind(moment_id)
    .bind(step_key)
    .fetch_optional(conn)
    .await
}

async fn insert_draft(conn: &mut SqliteConnection, space: &str, from: &LifeSendRow, now: DateTime<Utc>) -> Result<String, sqlx::Error> {
    let id = new_id("lsend");
    sqlx::query(
        "INSERT INTO life_sends (id, space_id, moment_id, step_key, kind, source_id, payload, hash, recipients, dropped, state, \
         expires_at, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 'draft', ?, ?, ?)",
    )
    .bind(&id)
    .bind(space)
    .bind(&from.moment_id)
    .bind(&from.step_key)
    .bind(&from.kind)
    .bind(&from.source_id)
    .bind(&from.payload)
    .bind(&from.hash)
    .bind(&from.recipients)
    .bind(from.dropped)
    .bind(now + Duration::hours(DRAFT_HOURS))
    .bind(now)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(id)
}

/// The send step fails with kwant's line (nothing went out, so no receipt).
async fn step_failed_in(conn: &mut SqliteConnection, space: &str, moment_id: &str, step_key: &str, line: &str, now: DateTime<Utc>) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE life_steps SET state = 'failed', error = ?, updated_at = ? \
         WHERE space_id = ? AND moment_id = ? AND step_key = ? AND state IN ('pending', 'ready', 'doing')",
    )
    .bind(line)
    .bind(now)
    .bind(space)
    .bind(moment_id)
    .bind(step_key)
    .execute(conn)
    .await?;
    Ok(())
}

/// The one writer of `held`: the draft the person approved, at the Moment version they saw,
/// goes out at `now + 10 s`. `None` when the row isn't a draft any more (nothing written).
pub(crate) async fn life_send_hold_in(
    conn: &mut SqliteConnection,
    id: &str,
    hash: &str,
    version: i64,
    now: DateTime<Utc>,
) -> Result<Option<DateTime<Utc>>, sqlx::Error> {
    let send_at = now + Duration::seconds(HOLD_SECS);
    let res = sqlx::query(
        "UPDATE life_sends SET state = 'held', approved_hash = ?, approved_at = ?, send_at = ?, moment_version = ?, updated_at = ? \
         WHERE id = ? AND state = 'draft'",
    )
    .bind(hash)
    .bind(now)
    .bind(send_at)
    .bind(version)
    .bind(now)
    .bind(id)
    .execute(conn)
    .await?;
    Ok((res.rows_affected() == 1).then_some(send_at))
}

/// Cancels a `held` row with `reason`. With [`Redraft::Yes`] a new draft with the same payload
/// is made and the step goes back from `doing` to `ready` (0 rows is fine: Undo can beat
/// `after_yes` to the step); with [`Redraft::No`] the step fails with `reason`.
/// `Ok(None)` when the row wasn't held (the worker won): nothing is written.
pub(crate) async fn cancel_held_in(
    conn: &mut SqliteConnection,
    row: &LifeSendRow,
    reason: &str,
    redraft: Redraft,
    now: DateTime<Utc>,
) -> Result<Option<Option<String>>, sqlx::Error> {
    let res = sqlx::query("UPDATE life_sends SET state = 'cancelled', result = ?, updated_at = ? WHERE id = ? AND state = 'held'")
        .bind(reason)
        .bind(now)
        .bind(&row.id)
        .execute(&mut *conn)
        .await?;
    if res.rows_affected() != 1 {
        return Ok(None);
    }
    Ok(Some(match redraft {
        Redraft::Yes => {
            let draft = insert_draft(&mut *conn, &row.space_id, row, now).await?;
            sqlx::query(
                "UPDATE life_steps SET state = 'ready', updated_at = ? \
                 WHERE space_id = ? AND moment_id = ? AND step_key = ? AND state = 'doing'",
            )
            .bind(now)
            .bind(&row.space_id)
            .bind(&row.moment_id)
            .bind(&row.step_key)
            .execute(&mut *conn)
            .await?;
            Some(draft)
        }
        Redraft::No => {
            step_failed_in(conn, &row.space_id, &row.moment_id, &row.step_key, reason, now).await?;
            None
        }
    }))
}

/// The card ended (gone, never, done): every live `draft` or `held` row of the Moment is
/// cancelled with `line`, no new draft is made, and each step fails with the same line. A row
/// already `sending` is past the point of no return and ends as any send does.
pub(crate) async fn cancel_live_in(conn: &mut SqliteConnection, space: &str, moment_id: &str, line: &str, now: DateTime<Utc>) -> Result<(), sqlx::Error> {
    let live: Vec<LifeSendRow> =
        sqlx::query_as(&format!("SELECT {COLS} FROM life_sends WHERE space_id = ? AND moment_id = ? AND state IN ('draft', 'held')"))
            .bind(space)
            .bind(moment_id)
            .fetch_all(&mut *conn)
            .await?;
    for row in live {
        if row.state == "held" {
            cancel_held_in(&mut *conn, &row, line, Redraft::No, now).await?;
            continue;
        }
        sqlx::query("UPDATE life_sends SET state = 'cancelled', result = ?, updated_at = ? WHERE id = ? AND state = 'draft'")
            .bind(line)
            .bind(now)
            .bind(&row.id)
            .execute(&mut *conn)
            .await?;
        step_failed_in(&mut *conn, space, moment_id, &row.step_key, line, now).await?;
    }
    Ok(())
}

/// [`DbError::Conflict`]'s text when Forget waits for a send (409 `sending`).
pub const SENDING: &str = "sending";

/// Whether a send of the space (of one source, with `source`) is `held` or `sending`.
pub(crate) async fn in_flight_in(conn: &mut SqliteConnection, space: &str, source: Option<&str>) -> Result<bool, sqlx::Error> {
    let n: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM life_sends WHERE space_id = ?1 AND state IN ('held', 'sending') AND (?2 IS NULL OR source_id = ?2)",
    )
    .bind(space)
    .bind(source)
    .fetch_one(conn)
    .await?;
    Ok(n > 0)
}

impl Database {
    pub(super) async fn migrate_life_sends(&self) -> Result<(), DbError> {
        for stmt in TABLES.iter().chain(TRIGGERS.iter()) {
            sqlx::query(stmt).execute(&self.pool).await?;
        }
        Ok(())
    }

    pub async fn life_send(&self, space: &str, id: &str) -> Result<Option<LifeSendRow>, DbError> {
        let mut conn = self.pool.acquire().await?;
        Ok(get_in(&mut conn, space, id).await?)
    }

    /// The step's newest row.
    pub async fn life_send_newest(&self, space: &SpaceId, moment_id: &str, step_key: &str) -> Result<Option<LifeSendRow>, DbError> {
        let mut conn = self.pool.acquire().await?;
        Ok(newest_in(&mut conn, space.as_str(), moment_id, step_key).await?)
    }

    /// The Moment's send steps that haven't gone out: steps whose newest row isn't `sent`.
    pub async fn life_send_unsent_steps(&self, space: &SpaceId, moment_id: &str) -> Result<Vec<String>, DbError> {
        Ok(sqlx::query_scalar(
            "SELECT s.step_key FROM life_sends s WHERE s.space_id = ?1 AND s.moment_id = ?2 AND s.state <> 'sent' \
             AND s.rowid = (SELECT n.rowid FROM life_sends n WHERE n.space_id = ?1 AND n.moment_id = ?2 AND n.step_key = s.step_key \
                            ORDER BY n.created_at DESC, n.rowid DESC LIMIT 1)",
        )
        .bind(space.as_str())
        .bind(moment_id)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Whether the Moment has a live (`draft`, `held` or `sending`) row.
    pub async fn life_send_any_live(&self, space: &SpaceId, moment_id: &str) -> Result<bool, DbError> {
        let n: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM life_sends WHERE space_id = ? AND moment_id = ? AND state IN ('draft', 'held', 'sending')",
        )
        .bind(space.as_str())
        .bind(moment_id)
        .fetch_one(&self.pool)
        .await?;
        Ok(n > 0)
    }

    /// "Check your Sent folder first": the step's newest ended row other than `row` (sent,
    /// failed, unknown or expired; cancelled, draft and held rows are skipped) is `unknown`.
    pub async fn life_send_check_sent_first(&self, row: &LifeSendRow) -> Result<bool, DbError> {
        let state: Option<String> = sqlx::query_scalar(
            "SELECT state FROM life_sends WHERE space_id = ? AND moment_id = ? AND step_key = ? AND id <> ? \
             AND state IN ('sent', 'failed', 'unknown', 'expired') ORDER BY created_at DESC, rowid DESC LIMIT 1",
        )
        .bind(&row.space_id)
        .bind(&row.moment_id)
        .bind(&row.step_key)
        .bind(&row.id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(state.as_deref() == Some("unknown"))
    }

    /// A new draft for a step (§5.7.10, in this order, in one `BEGIN IMMEDIATE`): nothing when
    /// the step's newest row went out; a live draft or held row is replaced; nothing while one is
    /// sending. The payload must be canonical; its kind and source are the row's.
    pub async fn life_send_draft(&self, space: &SpaceId, new: &NewSend<'_>, now: DateTime<Utc>) -> Result<Drafted, DbError> {
        let p: send::Payload = serde_json::from_str(new.payload)?;
        let mut tx = self.begin_write().await?;
        let sp = space.as_str();
        if newest_in(&mut tx, sp, new.moment_id, new.step_key).await?.is_some_and(|r| r.state == "sent") {
            return Ok(Drafted::AlreadySent);
        }
        sqlx::query(
            "UPDATE life_sends SET state = 'cancelled', result = 'Replaced by a new draft', updated_at = ? \
             WHERE space_id = ? AND moment_id = ? AND step_key = ? AND state IN ('draft', 'held')",
        )
        .bind(now)
        .bind(sp)
        .bind(new.moment_id)
        .bind(new.step_key)
        .execute(&mut *tx)
        .await?;
        let sending: Option<String> =
            sqlx::query_scalar("SELECT id FROM life_sends WHERE space_id = ? AND moment_id = ? AND step_key = ? AND state = 'sending'")
                .bind(sp)
                .bind(new.moment_id)
                .bind(new.step_key)
                .fetch_optional(&mut *tx)
                .await?;
        if let Some(id) = sending {
            tx.commit().await?;
            return Ok(Drafted::Sending(id));
        }
        let from = LifeSendRow {
            id: String::new(),
            space_id: sp.to_string(),
            moment_id: new.moment_id.to_string(),
            step_key: new.step_key.to_string(),
            kind: p.kind.clone(),
            source_id: p.source_id.clone(),
            payload: new.payload.to_string(),
            hash: send::hash(new.payload),
            recipients: new.recipients.to_string(),
            dropped: new.dropped,
            state: "draft".into(),
            approved_hash: None,
            approved_at: None,
            send_at: None,
            moment_version: None,
            result: None,
            expires_at: now,
            created_at: now,
            updated_at: now,
        };
        let id = insert_draft(&mut tx, sp, &from, now).await?;
        tx.commit().await?;
        Ok(Drafted::Made(id))
    }

    /// The person's edit of a draft: the new canonical payload, its hash and recipients, and a
    /// fresh 24 h. `None` when the row isn't a draft (nothing changes).
    pub async fn life_send_patch(&self, space: &str, id: &str, payload: &str, recipients: &str, now: DateTime<Utc>) -> Result<Option<LifeSendRow>, DbError> {
        let mut tx = self.begin_write().await?;
        let res = sqlx::query(
            "UPDATE life_sends SET payload = ?, hash = ?, recipients = ?, expires_at = ?, updated_at = ? \
             WHERE id = ? AND space_id = ? AND state = 'draft'",
        )
        .bind(payload)
        .bind(send::hash(payload))
        .bind(recipients)
        .bind(now + Duration::hours(DRAFT_HOURS))
        .bind(now)
        .bind(id)
        .bind(space)
        .execute(&mut *tx)
        .await?;
        if res.rows_affected() != 1 {
            return Ok(None);
        }
        let row = get_in(&mut tx, space, id).await?;
        tx.commit().await?;
        Ok(row)
    }

    /// The Send tap (§5.7.5): the card's yes and the hold, in one `BEGIN IMMEDIATE`
    /// transaction, so two taps at 19 sends can't both count 19. Each refusal rolls back.
    pub async fn life_send_approve(
        &self,
        space: &SpaceId,
        id: &str,
        hash: &str,
        version: i64,
        day_start: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> Result<Approve, DbError> {
        let sp = space.as_str();
        let mut tx = self.begin_write().await?;
        // 1. Only a live draft that hasn't run out
        let Some(row) = get_in(&mut tx, sp, id).await? else { return Ok(Approve::Missing) };
        if row.state != "draft" {
            return Ok(Approve::Already);
        }
        if row.expires_at <= now {
            return Ok(Approve::Expired);
        }
        // 2. Exactly the draft the card showed
        if hash != row.hash || send::hash(&row.payload) != row.hash {
            return Ok(Approve::Changed);
        }
        // 3. A route on the same account, and the day's cap
        let Some(source_id) = row.source_id.as_deref() else { return Ok(Approve::NoRoute) };
        let payload: send::Payload = serde_json::from_str(&row.payload)?;
        let source: Option<(String, String, bool)> = sqlx::query_as("SELECT kind, config, enabled FROM life_sources WHERE id = ? AND space_id = ?")
            .bind(source_id)
            .bind(sp)
            .fetch_optional(&mut *tx)
            .await?;
        let want = send::SendKind::parse(&row.kind).map(|k| k.source_kind().as_str());
        let route_ok = source.is_some_and(|(kind, config, enabled)| {
            let account = serde_json::from_str::<Value>(&config).ok().and_then(|c| c.get("account_id").and_then(Value::as_str).map(str::to_string));
            enabled && Some(kind.as_str()) == want && account.is_some() && account == payload.account_id
        });
        if !route_ok {
            return Ok(Approve::Reconnect);
        }
        let today: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM life_sends WHERE space_id = ? AND approved_at >= ? AND state IN ('held', 'sending', 'sent', 'unknown')",
        )
        .bind(sp)
        .bind(day_start)
        .fetch_one(&mut *tx)
        .await?;
        if today >= SENDS_PER_DAY {
            return Ok(Approve::DailyCap);
        }
        // 4. The card's yes, in this transaction
        // A tap after Undo or a Change finds the yes already given (`accepted`/`doing`): the
        // same yes. A done, gone or never card sends nothing.
        match life_accept_in(&mut tx, space, &row.moment_id, version).await? {
            AcceptOutcome::Accepted | AcceptOutcome::Refused(State::Accepted | State::Doing) => {}
            AcceptOutcome::Stale { current } => return Ok(Approve::Stale { current }),
            AcceptOutcome::Missing => return Ok(Approve::Missing),
            AcceptOutcome::Refused(_) => return Ok(Approve::State { current: version }),
        }
        // 5. The hold
        let Some(send_at) = life_send_hold_in(&mut tx, id, &row.hash, version, now).await? else { return Ok(Approve::Already) };
        tx.commit().await?;
        Ok(Approve::Held { send_at, moment_id: row.moment_id })
    }

    /// Undo inside the 10 s: the held row is cancelled and a new draft with the same payload is
    /// made, in one `BEGIN IMMEDIATE`. The caller then runs `finish_if_settled`.
    pub async fn life_send_undo(&self, space: &SpaceId, id: &str, now: DateTime<Utc>) -> Result<UndoSend, DbError> {
        let mut tx = self.begin_write().await?;
        let Some(row) = get_in(&mut tx, space.as_str(), id).await? else { return Ok(UndoSend::Missing) };
        match cancel_held_in(&mut tx, &row, LINE_UNDONE, Redraft::Yes, now).await? {
            Some(Some(draft_id)) => {
                tx.commit().await?;
                Ok(UndoSend::Undone { draft_id, moment_id: row.moment_id })
            }
            _ => Ok(UndoSend::TooLate),
        }
    }

    /// "Try again" from `failed`, `expired`, `unknown` or `cancelled`: a new draft with the same
    /// payload (a new tap is needed), and the step goes `failed → ready`. When the step already
    /// has a live row, that row comes back instead and nothing is written.
    pub async fn life_send_again(&self, space: &SpaceId, id: &str, now: DateTime<Utc>) -> Result<Again, DbError> {
        let sp = space.as_str();
        let mut tx = self.begin_write().await?;
        let Some(row) = get_in(&mut tx, sp, id).await? else { return Ok(Again::Missing) };
        let moment: Option<String> = sqlx::query_scalar("SELECT state FROM life_moments WHERE id = ? AND space_id = ?")
            .bind(&row.moment_id)
            .bind(sp)
            .fetch_optional(&mut *tx)
            .await?;
        if matches!(moment.as_deref(), None | Some("done" | "gone" | "never")) {
            return Ok(Again::State);
        }
        let newest = newest_in(&mut tx, sp, &row.moment_id, &row.step_key).await?;
        if newest.as_ref().is_some_and(|n| n.state == "sent") || row.state == "sent" {
            return Ok(Again::AlreadySent);
        }
        if let Some(live) = newest.filter(LifeSendRow::live) {
            return Ok(Again::Draft { id: live.id, state: live.state });
        }
        let made = match insert_draft(&mut tx, sp, &row, now).await {
            Ok(id) => id,
            Err(sqlx::Error::Database(e)) if e.is_unique_violation() => {
                drop(tx);
                return self.live_of(sp, &row).await;
            }
            Err(e) => return Err(e.into()),
        };
        sqlx::query(
            "UPDATE life_steps SET state = 'ready', error = NULL, updated_at = ? \
             WHERE space_id = ? AND moment_id = ? AND step_key = ? AND state = 'failed'",
        )
        .bind(now)
        .bind(sp)
        .bind(&row.moment_id)
        .bind(&row.step_key)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Again::Draft { id: made, state: "draft".into() })
    }

    async fn live_of(&self, space: &str, row: &LifeSendRow) -> Result<Again, DbError> {
        let live: Option<(String, String)> = sqlx::query_as(
            "SELECT id, state FROM life_sends WHERE space_id = ? AND moment_id = ? AND step_key = ? AND state IN ('draft', 'held', 'sending')",
        )
        .bind(space)
        .bind(&row.moment_id)
        .bind(&row.step_key)
        .fetch_optional(&self.pool)
        .await?;
        Ok(live.map(|(id, state)| Again::Draft { id, state }).unwrap_or(Again::Missing))
    }

    /// Whether a send of the space (of one source, with `source`) is held or going out:
    /// Forget my Life data and Disconnect and forget wait for it (409 `sending`).
    pub async fn life_sends_in_flight(&self, space: &str, source: Option<&str>) -> Result<bool, DbError> {
        let mut conn = self.pool.acquire().await?;
        Ok(in_flight_in(&mut conn, space, source).await?)
    }
}
