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

use super::life::{life_accept_in, new_id, AcceptOutcome, LifeMoment, MOMENT_COLS};
use super::life_people::{person_of_moment_in, set_email_in};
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

/// What came of the person's edit ([`Database::life_send_patch`]).
#[derive(Debug, Clone)]
pub enum Patched {
    Draft(Box<LifeSendRow>),
    /// Not a draft (any more). Nothing changed.
    NotDraft,
    /// `remember`, on a Moment that isn't about a person in this space. Nothing changed.
    NoPerson,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UndoSend {
    /// `draft_id` is the new draft, or `None` when the step offers no send any more.
    Undone { draft_id: Option<String>, moment_id: String },
    /// Not held any more (the worker won, or it was never held): 409 `too_late`.
    TooLate,
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Again {
    /// A new draft (or the step's live row, which a new tap needs either way).
    Draft { id: String, state: String },
    /// The Moment is done, gone or never, or the card doesn't offer this send: 409 `state`.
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
/// The card was prepared again and its send step went away, or has nothing to send now (G1n).
pub const LINE_NOTHING: &str = "Not sent: there is nothing to send any more.";

/// A `life_steps` row `t` that still offers its send: not left out, and its last prepare didn't
/// say `nothing_to_send` ([`Database::life_send_nothing`]).
const STEP_OFFERS_SEND: &str = "t.state <> 'left_out' \
     AND COALESCE(CASE WHEN json_valid(t.result) THEN json_extract(t.result, '$.nothing_to_send') END, 0) = 0";

/// SQL that is true when the Moment has a send that ended without going out and that the card
/// still offers: a step's newest row is `failed`, `unknown` or `expired`. A `cancelled` one
/// isn't among them: its card changed or was closed, and nothing waits for it. `space` and
/// `moment` are SQL (a bind or a column), never a value.
fn not_out_sql(space: &str, moment: &str) -> String {
    format!(
        "EXISTS (SELECT 1 FROM life_sends s WHERE s.space_id = {space} AND s.moment_id = {moment} \
         AND s.state IN ('failed', 'unknown', 'expired') \
         AND s.rowid = (SELECT n.rowid FROM life_sends n WHERE n.space_id = {space} AND n.moment_id = {moment} AND n.step_key = s.step_key \
                        ORDER BY n.created_at DESC, n.rowid DESC LIMIT 1) \
         AND EXISTS (SELECT 1 FROM life_steps t WHERE t.space_id = {space} AND t.moment_id = {moment} AND t.step_key = s.step_key \
                     AND {STEP_OFFERS_SEND}))"
    )
}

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
/// `after_yes` to the step). A step that offers no send any more (dropped, left out, or prepared
/// again with nothing to send) gets no new draft: its old address and text must not come back.
/// With [`Redraft::No`] the step fails with `reason`.
/// `Ok(Some(draft))` when it was cancelled, with the new draft's id if one was made; `Ok(None)` when the row wasn't held (the worker won): nothing is written.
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
            let offered: i64 = sqlx::query_scalar(&format!(
                "SELECT COUNT(*) FROM life_steps t WHERE t.space_id = ? AND t.moment_id = ? AND t.step_key = ? AND {STEP_OFFERS_SEND}"
            ))
            .bind(&row.space_id)
            .bind(&row.moment_id)
            .bind(&row.step_key)
            .fetch_one(&mut *conn)
            .await?;
            let draft = if offered > 0 { Some(insert_draft(&mut *conn, &row.space_id, row, now).await?) } else { None };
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
            draft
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

/// Ends the step's `draft` row with `line` (0 rows is fine). A `held` or `sending` row is the
/// person's own Send tap, and is never touched here.
pub(crate) async fn end_draft_in(
    conn: &mut SqliteConnection,
    space: &str,
    moment_id: &str,
    step_key: &str,
    line: &str,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE life_sends SET state = 'cancelled', result = ?, updated_at = ? \
         WHERE space_id = ? AND moment_id = ? AND step_key = ? AND state = 'draft'",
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

    /// The card was prepared again and this send step wrote no draft: its older draft ends, so
    /// nothing the card no longer shows can be approved. Returns whether the step has any
    /// `life_sends` row; its result then says `nothing_to_send`, which the plain accept and
    /// "Try again" read.
    pub async fn life_send_nothing(&self, space: &SpaceId, moment_id: &str, step_key: &str, now: DateTime<Utc>) -> Result<bool, DbError> {
        let mut tx = self.begin_write().await?;
        end_draft_in(&mut tx, space.as_str(), moment_id, step_key, LINE_NOTHING, now).await?;
        let any = newest_in(&mut tx, space.as_str(), moment_id, step_key).await?.is_some();
        tx.commit().await?;
        Ok(any)
    }

    /// The Moment's send steps that haven't gone out: steps whose newest row isn't `sent`. Only
    /// steps the card still offers to send: one that was dropped, left out or has nothing to
    /// send now has no Send to tap, so the plain accept never waits for it.
    pub async fn life_send_unsent_steps(&self, space: &SpaceId, moment_id: &str) -> Result<Vec<String>, DbError> {
        Ok(sqlx::query_scalar(&format!(
            "SELECT s.step_key FROM life_sends s WHERE s.space_id = ?1 AND s.moment_id = ?2 AND s.state <> 'sent' \
             AND s.rowid = (SELECT n.rowid FROM life_sends n WHERE n.space_id = ?1 AND n.moment_id = ?2 AND n.step_key = s.step_key \
                            ORDER BY n.created_at DESC, n.rowid DESC LIMIT 1) \
             AND EXISTS (SELECT 1 FROM life_steps t WHERE t.space_id = ?1 AND t.moment_id = ?2 AND t.step_key = s.step_key \
                         AND {STEP_OFFERS_SEND})"
        ))
        .bind(space.as_str())
        .bind(moment_id)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Whether a send the card still offers ended without going out, so "Try again" is still
    /// the person's to tap (rev 7).
    pub async fn life_send_any_not_out(&self, space: &SpaceId, moment_id: &str) -> Result<bool, DbError> {
        Ok(sqlx::query_scalar(&format!("SELECT {}", not_out_sql("?1", "?2"))).bind(space.as_str()).bind(moment_id).fetch_one(&self.pool).await?)
    }

    /// The yes'd Moments of every space that stay open only for a send that didn't go out: no
    /// live row, and [`Self::life_send_any_not_out`]. The worker ends those that are over.
    pub async fn life_send_open_for_retry(&self) -> Result<Vec<LifeMoment>, DbError> {
        Ok(sqlx::query_as::<_, LifeMoment>(&format!(
            "SELECT {MOMENT_COLS} FROM life_moments WHERE state IN ('accepted', 'doing') \
             AND NOT EXISTS (SELECT 1 FROM life_sends l WHERE l.space_id = life_moments.space_id AND l.moment_id = life_moments.id \
                             AND l.state IN ('draft', 'held', 'sending')) \
             AND {}",
            not_out_sql("life_moments.space_id", "life_moments.id")
        ))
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
    /// fresh 24 h. With `remember`, that address also becomes the email of the person the
    /// Moment is about, in the same transaction: both are written, or neither.
    pub async fn life_send_patch(
        &self,
        space: &str,
        id: &str,
        payload: &str,
        recipients: &str,
        remember: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<Patched, DbError> {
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
            return Ok(Patched::NotDraft);
        }
        let Some(row) = get_in(&mut tx, space, id).await? else { return Ok(Patched::NotDraft) };
        if let Some(email) = remember {
            // Returning drops the transaction, so the draft's change goes too
            let Some(person) = person_of_moment_in(&mut tx, space, &row.moment_id).await? else { return Ok(Patched::NoPerson) };
            set_email_in(&mut tx, space, &person.id, email, now).await?;
        }
        tx.commit().await?;
        Ok(Patched::Draft(Box::new(row)))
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
    /// made (none when the step offers no send any more), in one `BEGIN IMMEDIATE`. The caller
    /// then runs `finish_if_settled`.
    pub async fn life_send_undo(&self, space: &SpaceId, id: &str, now: DateTime<Utc>) -> Result<UndoSend, DbError> {
        let mut tx = self.begin_write().await?;
        let Some(row) = get_in(&mut tx, space.as_str(), id).await? else { return Ok(UndoSend::Missing) };
        match cancel_held_in(&mut tx, &row, LINE_UNDONE, Redraft::Yes, now).await? {
            Some(draft_id) => {
                tx.commit().await?;
                Ok(UndoSend::Undone { draft_id, moment_id: row.moment_id })
            }
            None => Ok(UndoSend::TooLate),
        }
    }

    /// "Try again" from `failed`, `expired`, `unknown` or `cancelled`: a new draft with the same
    /// payload (a new tap is needed), and the step goes `failed → ready`. When the step already
    /// has a live row, that row comes back instead and nothing is written. The payload is copied,
    /// so a step the card doesn't offer to send (dropped, left out, being prepared, or with
    /// nothing to send now) is refused: its old address or text must not come back.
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
        let offered: i64 = sqlx::query_scalar(&format!(
            "SELECT COUNT(*) FROM life_steps t WHERE t.space_id = ? AND t.moment_id = ? AND t.step_key = ? \
             AND t.state <> 'running' AND {STEP_OFFERS_SEND}"
        ))
        .bind(sp)
        .bind(&row.moment_id)
        .bind(&row.step_key)
        .fetch_one(&mut *tx)
        .await?;
        if offered == 0 {
            return Ok(Again::State);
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

// ---- The send worker (part 2, §5.7.6) ----

/// Stale holds: a `held` row this far past its `send_at` is never sent (a stalled worker, a
/// sleeping laptop).
pub const STALE_SECS: i64 = 60;

/// Stale hold, and a `held` row at boot.
pub const LINE_STALE: &str = "Not sent: it waited too long. Tap Send again.";
/// Timeout, 5xx, network, and a `sending` row at boot: never retried.
pub const LINE_UNKNOWN: &str = "I couldn't tell if it went out. Check your Sent folder before trying again.";
/// A definite 4xx.
pub const LINE_REJECTED: &str = "Not sent: Google refused it. Check the addresses and tap Try again.";
/// The source is off, on another account, or the key was refused.
pub const LINE_RECONNECT: &str = "Not sent: reconnect your Google account and tap Send again.";
/// Calendar 403 for scope (§5.7.9): the card offers the .ics instead.
pub const LINE_SCOPE: &str = "Not added: kwant can't write to your Google Calendar. Add it from the file, or reconnect.";
/// The slug isn't in `SEND_AFTER_YES` (never expected).
pub const LINE_REFUSED: &str = "Not sent: kwant doesn't send this kind.";
/// The worker's Moment check (§5.7.6 step 3).
pub const LINE_CHANGED: &str = "This card changed, tap Send again";
/// The 10-minute draft sweep (§5.7.10).
pub const LINE_DRAFT_EXPIRED: &str = "Not sent: the draft expired.";
/// A moved space's send step (§13e S7): its rows stay behind.
pub const LINE_MOVED: &str = "Not sent: moved from your other kwant. Tap Change to make the draft here.";
/// A send that went out after the yes stopped standing (S2, Q18).
pub const LINE_WENT_OUT_CHANGED: &str = "It went out, but a detail changed after your yes. Check the card.";

/// How one send ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendEnd {
    /// 2xx: the provider's message or event id, when it gave one.
    Sent { provider_id: Option<String> },
    /// A definite no: kwant's line.
    Failed(&'static str),
    /// Maybe sent: never retried.
    Unknown,
}

impl SendEnd {
    pub fn state(&self) -> &'static str {
        match self {
            SendEnd::Sent { .. } => "sent",
            SendEnd::Failed(_) => "failed",
            SendEnd::Unknown => "unknown",
        }
    }
}

/// What the worker's claim did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Claim {
    /// `held → sending`: send exactly this row (boxed: the row is far larger than the others).
    Go(Box<LifeSendRow>),
    /// The Moment check cancelled it (nothing is sent); the caller settles the Moment.
    Cancelled { moment_id: String, redraft: Redraft },
    /// Not held, not due, or past the 60 s bound (Undo won, or the stale pass takes it).
    Lost,
}

/// A receipt's lines and where it belongs, written in the same transaction as the end.
#[derive(Debug, Clone)]
pub struct SendReceipt {
    pub action: &'static str,
    pub summary: String,
}

/// The one writer of `sending`: `held → sending` only while due and inside the 60 s bound.
async fn claim_in(conn: &mut SqliteConnection, id: &str, now: DateTime<Utc>) -> Result<bool, sqlx::Error> {
    let res = sqlx::query(
        "UPDATE life_sends SET state = 'sending', updated_at = ? WHERE id = ? AND state = 'held' AND send_at <= ? AND send_at > ?",
    )
    .bind(now)
    .bind(id)
    .bind(now)
    .bind(now - Duration::seconds(STALE_SECS))
    .execute(conn)
    .await?;
    Ok(res.rows_affected() == 1)
}

async fn receipt_in(
    conn: &mut SqliteConnection,
    row: &LifeSendRow,
    action: &str,
    summary: &str,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    // Only `{send_id, kind}`: the card reads recipients from the row while it exists (§5.7.6)
    let detail = serde_json::json!({"send_id": row.id, "kind": row.kind}).to_string();
    sqlx::query(
        "INSERT INTO life_receipts (id, space_id, moment_id, step_key, action, summary, detail, undo, created_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, 'not_undoable', ?)",
    )
    .bind(new_id("lrcpt"))
    .bind(&row.space_id)
    .bind(&row.moment_id)
    .bind(&row.step_key)
    .bind(action)
    .bind(summary)
    .bind(detail)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(())
}

/// The send step after a `sent` end: `done` from `doing`/`ready`/`pending`. When the yes was
/// cleared during the call (S2), `life_steps_ask_needs_yes` refuses `done` (that statement
/// only), and the step goes `failed` with the "went out" line; the row and receipt stay.
async fn step_sent_in(conn: &mut SqliteConnection, row: &LifeSendRow, now: DateTime<Utc>) -> Result<(), sqlx::Error> {
    let done = sqlx::query(
        "UPDATE life_steps SET state = 'done', error = NULL, updated_at = ? \
         WHERE space_id = ? AND moment_id = ? AND step_key = ? AND state IN ('pending', 'ready', 'doing')",
    )
    .bind(now)
    .bind(&row.space_id)
    .bind(&row.moment_id)
    .bind(&row.step_key)
    .execute(&mut *conn)
    .await;
    match done {
        Ok(_) => Ok(()),
        Err(sqlx::Error::Database(_)) => {
            step_failed_in(conn, &row.space_id, &row.moment_id, &row.step_key, LINE_WENT_OUT_CHANGED, now).await
        }
        Err(e) => Err(e),
    }
}

/// §13e S7, inside the move import's transaction before `COMMIT`: a moved Moment in `accepted`
/// (a mid-run Moment arrives `accepted`, `space_move::remap_row`) whose playbook has a kept send
/// step that isn't `done` arrives `ready` without its yes, and that step `failed` with
/// [`LINE_MOVED`]: its `life_sends` rows stayed on the other kwant, so there is nothing to send
/// here until a Change makes the draft. `send_keys(playbook, kind)` names the playbook's send
/// steps (life_steps has no verb column). Returns how many Moments it moved back.
pub(crate) async fn arrive_ready_mid_send_in(
    conn: &mut SqliteConnection,
    space: &str,
    send_keys: &(dyn Fn(&str, &str) -> Vec<String> + Sync),
    now: DateTime<Utc>,
) -> Result<usize, sqlx::Error> {
    let moments: Vec<(String, String, String)> =
        sqlx::query_as("SELECT id, playbook, kind FROM life_moments WHERE space_id = ? AND state = 'accepted'")
            .bind(space)
            .fetch_all(&mut *conn)
            .await?;
    let mut moved = 0;
    for (id, playbook, kind) in moments {
        let keys = send_keys(&playbook, &kind);
        if keys.is_empty() {
            continue;
        }
        let mut stuck = Vec::new();
        for key in &keys {
            let state: Option<String> = sqlx::query_scalar("SELECT state FROM life_steps WHERE space_id = ? AND moment_id = ? AND step_key = ?")
                .bind(space)
                .bind(&id)
                .bind(key)
                .fetch_optional(&mut *conn)
                .await?;
            if state.as_deref().is_some_and(|s| !matches!(s, "done" | "left_out")) {
                stuck.push(key);
            }
        }
        if stuck.is_empty() {
            continue;
        }
        sqlx::query(
            "UPDATE life_moments SET state = 'ready', state_at = ?, accepted_by = NULL, accepted_at = NULL, updated_at = ? \
             WHERE id = ? AND space_id = ? AND state = 'accepted'",
        )
        .bind(now)
        .bind(now)
        .bind(&id)
        .bind(space)
        .execute(&mut *conn)
        .await?;
        for key in stuck {
            sqlx::query(
                "UPDATE life_steps SET state = 'failed', error = ?, updated_at = ? \
                 WHERE space_id = ? AND moment_id = ? AND step_key = ? AND state NOT IN ('done', 'left_out')",
            )
            .bind(LINE_MOVED)
            .bind(now)
            .bind(space)
            .bind(&id)
            .bind(key)
            .execute(&mut *conn)
            .await?;
        }
        moved += 1;
    }
    Ok(moved)
}

impl Database {
    /// Step 1 of every tick: `held` rows past the 60 s bound go `expired` with "Tap Send
    /// again", and each one's step `failed`. No receipt: nothing went out. Returns the
    /// `(space, moment)` pairs to settle after `COMMIT`.
    pub async fn life_send_expire_stale(&self, now: DateTime<Utc>) -> Result<Vec<(String, String, String)>, DbError> {
        let mut tx = self.begin_write().await?;
        let stale: Vec<LifeSendRow> = sqlx::query_as(&format!("SELECT {COLS} FROM life_sends WHERE state = 'held' AND send_at <= ?"))
            .bind(now - Duration::seconds(STALE_SECS))
            .fetch_all(&mut *tx)
            .await?;
        let mut out = Vec::new();
        for row in stale {
            let res = sqlx::query("UPDATE life_sends SET state = 'expired', result = ?, updated_at = ? WHERE id = ? AND state = 'held'")
                .bind(LINE_STALE)
                .bind(now)
                .bind(&row.id)
                .execute(&mut *tx)
                .await?;
            if res.rows_affected() == 1 {
                step_failed_in(&mut tx, &row.space_id, &row.moment_id, &row.step_key, LINE_STALE, now).await?;
                out.push((row.space_id, row.moment_id, row.kind));
            }
        }
        tx.commit().await?;
        Ok(out)
    }

    /// `held` rows due now and inside the 60 s bound, oldest first.
    pub async fn life_sends_due(&self, now: DateTime<Utc>) -> Result<Vec<LifeSendRow>, DbError> {
        Ok(sqlx::query_as(&format!(
            "SELECT {COLS} FROM life_sends WHERE state = 'held' AND send_at <= ? AND send_at > ? ORDER BY send_at, rowid"
        ))
        .bind(now)
        .bind(now - Duration::seconds(STALE_SECS))
        .fetch_all(&self.pool)
        .await?)
    }

    /// Steps 2 and 3 (§5.7.6), in one `BEGIN IMMEDIATE`: the Moment check, then the claim.
    /// - Gone or never (or missing, snoozed, noticed) → `cancelled` with kwant's line, no new
    ///   draft, the step `failed` (S1's second wall).
    /// - A changed card (`ready`/`preparing` after a `FactChanged`, another version, or no
    ///   person's yes) → `cancelled` with "This card changed, tap Send again", a new draft (if
    ///   the step still offers a send), the step `ready`, exactly as Undo does.
    /// - `accepted`/`doing`/`done` at the approved version with the person's yes → `sending`.
    pub async fn life_send_claim(&self, space: &str, id: &str, now: DateTime<Utc>) -> Result<Claim, DbError> {
        let mut tx = self.begin_write().await?;
        let Some(row) = get_in(&mut tx, space, id).await? else { return Ok(Claim::Lost) };
        let due = row.send_at.is_some_and(|at| at <= now && at > now - Duration::seconds(STALE_SECS));
        if row.state != "held" || !due {
            return Ok(Claim::Lost);
        }
        let m: Option<(String, i64, Option<String>)> =
            sqlx::query_as("SELECT state, version, accepted_by FROM life_moments WHERE id = ? AND space_id = ?")
                .bind(&row.moment_id)
                .bind(space)
                .fetch_optional(&mut *tx)
                .await?;
        let cancel = match &m {
            None => Some((LINE_GONE, Redraft::No)),
            Some((state, version, by)) => match state.as_str() {
                "gone" => Some((LINE_GONE, Redraft::No)),
                "never" => Some((LINE_NEVER, Redraft::No)),
                "snoozed" | "noticed" => Some((LINE_CHANGED, Redraft::No)),
                "ready" | "preparing" => Some((LINE_CHANGED, Redraft::Yes)),
                _ if Some(*version) != row.moment_version || by.as_deref() != Some("person") => Some((LINE_CHANGED, Redraft::Yes)),
                _ => None,
            },
        };
        if let Some((line, redraft)) = cancel {
            let done = cancel_held_in(&mut tx, &row, line, redraft, now).await?;
            tx.commit().await?;
            return Ok(match done {
                Some(_) => Claim::Cancelled { moment_id: row.moment_id, redraft },
                None => Claim::Lost,
            });
        }
        if !claim_in(&mut tx, id, now).await? {
            return Ok(Claim::Lost);
        }
        let row = get_in(&mut tx, space, id).await?;
        tx.commit().await?;
        Ok(row.map(|r| Claim::Go(Box::new(r))).unwrap_or(Claim::Lost))
    }

    /// The end of one send, in one `BEGIN IMMEDIATE` (rev 5): `sending → sent|failed|unknown`
    /// with `result` (the provider id when sent, else kwant's line), its receipt, and the step
    /// (`done` on sent, falling back to `failed` when the yes was cleared during the call;
    /// `failed` with the line otherwise). The caller runs `finish_if_settled` after this returns.
    /// `false` when the row wasn't `sending` (nothing written).
    pub async fn life_send_finish(&self, row: &LifeSendRow, end: &SendEnd, receipt: &SendReceipt, now: DateTime<Utc>) -> Result<bool, DbError> {
        let result = match end {
            SendEnd::Sent { provider_id } => provider_id.as_deref().map(|s| s.chars().take(200).collect::<String>()),
            SendEnd::Failed(line) => Some((*line).to_string()),
            SendEnd::Unknown => Some(LINE_UNKNOWN.to_string()),
        };
        let mut tx = self.begin_write().await?;
        let res = sqlx::query("UPDATE life_sends SET state = ?, result = ?, updated_at = ? WHERE id = ? AND state = 'sending'")
            .bind(end.state())
            .bind(&result)
            .bind(now)
            .bind(&row.id)
            .execute(&mut *tx)
            .await?;
        if res.rows_affected() != 1 {
            return Ok(false);
        }
        receipt_in(&mut tx, row, receipt.action, &receipt.summary, now).await?;
        match end {
            SendEnd::Sent { .. } => step_sent_in(&mut tx, row, now).await?,
            SendEnd::Failed(line) => step_failed_in(&mut tx, &row.space_id, &row.moment_id, &row.step_key, line, now).await?,
            SendEnd::Unknown => step_failed_in(&mut tx, &row.space_id, &row.moment_id, &row.step_key, LINE_UNKNOWN, now).await?,
        }
        tx.commit().await?;
        Ok(true)
    }

    /// The restart rule (§5.7.6), run before the worker's first tick: every `held` row goes
    /// `expired` (a restart never sends on its own) and every `sending` row `unknown` with its
    /// receipt (`receipt(row)` gives its lines), each one's step `failed`. Returns the
    /// `(space, moment)` pairs touched, and every `doing` send step with no live row (S4), for
    /// the caller to settle after `COMMIT`.
    pub async fn life_send_boot_sweep(
        &self,
        receipt: &(dyn Fn(&LifeSendRow) -> SendReceipt + Sync),
        now: DateTime<Utc>,
    ) -> Result<BootSwept, DbError> {
        let mut tx = self.begin_write().await?;
        let rows: Vec<LifeSendRow> = sqlx::query_as(&format!("SELECT {COLS} FROM life_sends WHERE state IN ('held', 'sending')"))
            .fetch_all(&mut *tx)
            .await?;
        let mut out = BootSwept::default();
        for row in rows {
            let (to, line) = if row.state == "held" { ("expired", LINE_STALE) } else { ("unknown", LINE_UNKNOWN) };
            sqlx::query("UPDATE life_sends SET state = ?, result = ?, updated_at = ? WHERE id = ? AND state = ?")
                .bind(to)
                .bind(line)
                .bind(now)
                .bind(&row.id)
                .bind(&row.state)
                .execute(&mut *tx)
                .await?;
            if to == "unknown" {
                let r = receipt(&row);
                receipt_in(&mut tx, &row, r.action, &r.summary, now).await?;
            }
            step_failed_in(&mut tx, &row.space_id, &row.moment_id, &row.step_key, line, now).await?;
            out.ended.push((row.space_id, row.moment_id, row.kind, to));
        }
        out.doing = sqlx::query_as(
            "SELECT t.space_id, t.moment_id, t.step_key FROM life_steps t WHERE t.state = 'doing' \
             AND EXISTS (SELECT 1 FROM life_sends s WHERE s.space_id = t.space_id AND s.moment_id = t.moment_id AND s.step_key = t.step_key) \
             AND NOT EXISTS (SELECT 1 FROM life_sends s WHERE s.space_id = t.space_id AND s.moment_id = t.moment_id AND s.step_key = t.step_key \
                             AND s.state IN ('held', 'sending'))",
        )
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(out)
    }

    /// The 10-minute draft sweep (§5.7.3, §5.7.10): drafts past `expires_at` go `expired` with
    /// "Not sent: the draft expired.". The step fails with that line only when the card has its
    /// yes (`accepted`/`doing`, after Undo): a `ready` card's step stays `ready` with no line
    /// (S8), and the next Change drafts again. Returns the `(space, moment)` pairs to settle.
    pub async fn life_send_expire_drafts(&self, now: DateTime<Utc>) -> Result<Vec<(String, String)>, DbError> {
        let mut tx = self.begin_write().await?;
        let rows: Vec<LifeSendRow> = sqlx::query_as(&format!("SELECT {COLS} FROM life_sends WHERE state = 'draft' AND expires_at <= ?"))
            .bind(now)
            .fetch_all(&mut *tx)
            .await?;
        let mut out = Vec::new();
        for row in rows {
            let res = sqlx::query("UPDATE life_sends SET state = 'expired', result = ?, updated_at = ? WHERE id = ? AND state = 'draft'")
                .bind(LINE_DRAFT_EXPIRED)
                .bind(now)
                .bind(&row.id)
                .execute(&mut *tx)
                .await?;
            if res.rows_affected() != 1 {
                continue;
            }
            let yes: Option<String> =
                sqlx::query_scalar("SELECT state FROM life_moments WHERE id = ? AND space_id = ? AND state IN ('accepted', 'doing')")
                    .bind(&row.moment_id)
                    .bind(&row.space_id)
                    .fetch_optional(&mut *tx)
                    .await?;
            if yes.is_some() {
                step_failed_in(&mut tx, &row.space_id, &row.moment_id, &row.step_key, LINE_DRAFT_EXPIRED, now).await?;
                out.push((row.space_id, row.moment_id));
            }
        }
        tx.commit().await?;
        Ok(out)
    }

    /// Calendar 403 for scope (§5.7.9): the source's `config.can_write = false`, so the tile
    /// asks to reconnect and the card offers the .ics.
    pub async fn life_source_cannot_write(&self, space: &str, source_id: &str) -> Result<(), DbError> {
        sqlx::query("UPDATE life_sources SET config = json_set(config, '$.can_write', json('false')) WHERE id = ? AND space_id = ?")
            .bind(source_id)
            .bind(space)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

/// What the boot sweep ended, for the caller to log and settle after `COMMIT`.
#[derive(Debug, Default)]
pub struct BootSwept {
    /// `(space, moment, kind, expired|unknown)`.
    pub ended: Vec<(String, String, String, &'static str)>,
    /// `(space, moment, step)`: `doing` send steps with rows and none live (S4).
    pub doing: Vec<(String, String, String)>,
}
