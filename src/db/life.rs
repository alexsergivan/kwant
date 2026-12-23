//! kwant Life tables (spec autonomy/kwant-life/spec.md §1.2 with §13.3/§13.5c, Lin review R5b.1):
//! signals, Moments and their facts, steps, receipts, nudges and per-kind preferences.
//!
//! Nothing here reads the per-space Life switch or is reached by a route yet: Life stays off.
//! `life_geo_cache` belongs to the geo slice (S8), not here.
//!
//! The person's yes is guarded twice. SQLite refuses `accepted`/`doing` without it (the
//! triggers below), and [`Database::life_accept`] is the only code that writes it; a source-grep
//! test (`tests/life_moments_test.rs`) keeps it that way.

use super::spaces::SpaceId;
use super::{Database, DbError};
use crate::life::moments::{self, next, Event, MomentKind, Refused, SignalKind, State};
use chrono::{DateTime, Datelike, Duration, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, SqliteConnection};
use std::collections::BTreeMap;

/// The `settings` key set once `life_sources` has the onboarding kinds (G1c, onboarding spec §4).
pub const SOURCES_KINDS_V2: &str = "life_sources_kinds_v2";

const TABLES: [&str; 9] = [
    // §9 switch and per-space settings. Off by default.
    "CREATE TABLE IF NOT EXISTS life_spaces ( \
       id TEXT PRIMARY KEY, space_id TEXT NOT NULL UNIQUE, on_ INTEGER NOT NULL DEFAULT 0, \
       quiet_max INTEGER NOT NULL DEFAULT 3, \
       quiet_from TEXT NOT NULL DEFAULT '22:00', quiet_to TEXT NOT NULL DEFAULT '07:00', \
       geo_on INTEGER NOT NULL DEFAULT 1, prep_bot TEXT, updated_at TIMESTAMP NOT NULL)",
    "CREATE TABLE IF NOT EXISTS life_sources ( \
       id TEXT PRIMARY KEY, space_id TEXT NOT NULL, \
       kind TEXT NOT NULL CHECK (kind IN ('ics','vcard','mailbox','bot_email','composio_gmail','composio_calendar', \
         'composio_notion','composio_outlook_mail','composio_outlook_calendar','notion_token','people','letters','chat')), \
       label TEXT NOT NULL, config TEXT NOT NULL, \
       enabled INTEGER NOT NULL DEFAULT 1, etag TEXT, last_sync_at TIMESTAMP, \
       last_status TEXT, last_error TEXT, created_at TIMESTAMP NOT NULL)",
    // One source fact bundle. A re-sync of the same item updates its row (the UNIQUE key)
    "CREATE TABLE IF NOT EXISTS life_signals ( \
       id TEXT PRIMARY KEY, space_id TEXT NOT NULL, source_id TEXT NOT NULL, \
       source_ref TEXT NOT NULL, kind TEXT NOT NULL, strong_key TEXT, fields TEXT NOT NULL, \
       source_label TEXT NOT NULL, \
       parsed_by TEXT NOT NULL CHECK (parsed_by IN ('jsonld','ics','vcard','letter','model','person')), \
       observed_at TIMESTAMP NOT NULL, moment_id TEXT, created_at TIMESTAMP NOT NULL, \
       UNIQUE (space_id, source_id, source_ref, kind))",
    "CREATE TABLE IF NOT EXISTS life_moments ( \
       id TEXT PRIMARY KEY, space_id TEXT NOT NULL, \
       kind TEXT NOT NULL CHECK (kind IN ('trip','birthday_mine','birthday_theirs','appointment','renewal','return_by','parked')), \
       dedupe_key TEXT NOT NULL, title TEXT NOT NULL, \
       starts_at TIMESTAMP NOT NULL, ends_at TIMESTAMP, tz TEXT NOT NULL, \
       state TEXT NOT NULL DEFAULT 'noticed' \
         CHECK (state IN ('noticed','preparing','ready','accepted','doing','done','snoozed','never','gone')), \
       state_at TIMESTAMP NOT NULL, snooze_until TIMESTAMP, act_by TIMESTAMP, \
       playbook TEXT NOT NULL, playbook_version INTEGER NOT NULL, \
       version INTEGER NOT NULL DEFAULT 1, accepted_at TIMESTAMP, accepted_by TEXT, \
       changed INTEGER NOT NULL DEFAULT 0, prep_bot TEXT, \
       mission_id TEXT, created_at TIMESTAMP NOT NULL, updated_at TIMESTAMP NOT NULL, \
       UNIQUE (space_id, dedupe_key))",
    // What a card may show: no source, no row. `conflict` holds the other source's
    // {value, quote, signal_id} while the fact is uncertain.
    "CREATE TABLE IF NOT EXISTS life_facts ( \
       id TEXT PRIMARY KEY, space_id TEXT NOT NULL, moment_id TEXT NOT NULL, key TEXT NOT NULL, \
       value TEXT NOT NULL, signal_id TEXT NOT NULL, \
       quote TEXT NOT NULL CHECK (length(trim(quote)) > 0), \
       uncertain INTEGER NOT NULL, confirmed INTEGER NOT NULL, conflict TEXT, \
       UNIQUE (moment_id, key))",
    "CREATE TABLE IF NOT EXISTS life_steps ( \
       id TEXT PRIMARY KEY, space_id TEXT NOT NULL, moment_id TEXT NOT NULL, step_key TEXT NOT NULL, \
       mode TEXT NOT NULL CHECK (mode IN ('auto','ask')), \
       state TEXT NOT NULL CHECK (state IN ('pending','running','ready','failed','left_out','doing','done','undone')), \
       result TEXT, error TEXT, task_id TEXT, updated_at TIMESTAMP NOT NULL, \
       UNIQUE (moment_id, step_key))",
    "CREATE TABLE IF NOT EXISTS life_receipts ( \
       id TEXT PRIMARY KEY, space_id TEXT NOT NULL, moment_id TEXT NOT NULL, step_key TEXT NOT NULL, \
       action TEXT NOT NULL, summary TEXT NOT NULL, detail TEXT NOT NULL, \
       undo TEXT NOT NULL CHECK (undo IN ('undoable','undone','not_undoable')), \
       created_at TIMESTAMP NOT NULL)",
    "CREATE TABLE IF NOT EXISTS life_kind_prefs ( \
       id TEXT PRIMARY KEY, space_id TEXT NOT NULL, kind TEXT NOT NULL, \
       never INTEGER NOT NULL DEFAULT 0, not_now_30d INTEGER NOT NULL DEFAULT 0, \
       push_off INTEGER NOT NULL DEFAULT 0, UNIQUE (space_id, kind))",
    "CREATE TABLE IF NOT EXISTS life_nudges ( \
       id TEXT PRIMARY KEY, space_id TEXT NOT NULL, moment_id TEXT NOT NULL, \
       reason TEXT NOT NULL, critical INTEGER NOT NULL, local_day TEXT NOT NULL, sent_at TIMESTAMP NOT NULL)",
];

const INDEXES: [&str; 7] = [
    "CREATE INDEX IF NOT EXISTS idx_life_signals_strong ON life_signals(space_id, strong_key)",
    "CREATE INDEX IF NOT EXISTS idx_life_signals_moment ON life_signals(moment_id)",
    "CREATE INDEX IF NOT EXISTS idx_life_moments_kind ON life_moments(space_id, kind, starts_at)",
    "CREATE INDEX IF NOT EXISTS idx_life_steps_moment ON life_steps(space_id, moment_id)",
    "CREATE INDEX IF NOT EXISTS idx_life_facts_space ON life_facts(space_id, moment_id)",
    "CREATE INDEX IF NOT EXISTS idx_life_receipts_space ON life_receipts(space_id, created_at)",
    "CREATE INDEX IF NOT EXISTS idx_life_nudges_day ON life_nudges(space_id, local_day)",
];

/// The yes is the person's alone (R5b.1). No bot, routine or source can write it, and a stale
/// yes can't survive a fact change.
const TRIGGERS: [&str; 8] = [
    // Nothing starts as doing; a moment starts as accepted only with the person's yes (/parked)
    "CREATE TRIGGER IF NOT EXISTS life_moments_insert_needs_person BEFORE INSERT ON life_moments \
     WHEN NEW.state = 'doing' OR (NEW.state = 'accepted' AND NEW.accepted_by IS NOT 'person') \
     BEGIN SELECT RAISE(ABORT, 'a moment is accepted only by the person'); END",
    "CREATE TRIGGER IF NOT EXISTS life_moments_accept_needs_person BEFORE UPDATE OF state, accepted_by ON life_moments \
     WHEN NEW.state IN ('accepted', 'doing') AND NEW.accepted_by IS NOT 'person' \
     BEGIN SELECT RAISE(ABORT, 'a moment is accepted only by the person'); END",
    // Doing comes only after accepted, never straight from ready
    "CREATE TRIGGER IF NOT EXISTS life_moments_doing_after_accepted BEFORE UPDATE OF state ON life_moments \
     WHEN NEW.state = 'doing' AND OLD.state NOT IN ('accepted', 'doing') \
     BEGIN SELECT RAISE(ABORT, 'a moment is done only after the yes'); END",
    // A version bump clears the yes in the same statement
    "CREATE TRIGGER IF NOT EXISTS life_moments_bump_clears_yes BEFORE UPDATE OF version ON life_moments \
     WHEN NEW.version > OLD.version AND (NEW.accepted_by IS NOT NULL OR NEW.accepted_at IS NOT NULL) \
     BEGIN SELECT RAISE(ABORT, 'a changed moment needs a new yes'); END",
    // An ask step runs only after its moment's yes
    "CREATE TRIGGER IF NOT EXISTS life_steps_insert_ask_needs_yes BEFORE INSERT ON life_steps \
     WHEN NEW.mode = 'ask' AND NEW.state IN ('doing', 'done') AND NOT EXISTS ( \
        SELECT 1 FROM life_moments m WHERE m.id = NEW.moment_id AND m.space_id = NEW.space_id \
        AND m.accepted_by IS 'person') \
     BEGIN SELECT RAISE(ABORT, 'an ask step runs only after the yes'); END",
    "CREATE TRIGGER IF NOT EXISTS life_steps_ask_needs_yes BEFORE UPDATE OF state ON life_steps \
     WHEN NEW.mode = 'ask' AND NEW.state IN ('doing', 'done') AND NOT EXISTS ( \
        SELECT 1 FROM life_moments m WHERE m.id = NEW.moment_id AND m.space_id = NEW.space_id \
        AND m.accepted_by IS 'person') \
     BEGIN SELECT RAISE(ABORT, 'an ask step runs only after the yes'); END",
    // A step's mode is the playbook's: an ask step can't be turned into an auto one
    "CREATE TRIGGER IF NOT EXISTS life_steps_mode_fixed BEFORE UPDATE OF mode ON life_steps \
     WHEN NEW.mode IS NOT OLD.mode \
     BEGIN SELECT RAISE(ABORT, 'a step keeps its mode'); END",
    // What the person left out stays out
    "CREATE TRIGGER IF NOT EXISTS life_steps_left_out_stays BEFORE UPDATE OF state ON life_steps \
     WHEN OLD.state = 'left_out' AND NEW.state IS NOT 'left_out' \
     BEGIN SELECT RAISE(ABORT, 'a left out step stays left out'); END",
];

/// Moments are deleted this long after they end (§1.2 Retention).
pub const MOMENT_KEEP_DAYS: i64 = 30;
/// Receipts are kept this long.
pub const RECEIPT_KEEP_DAYS: i64 = 180;

/// One field a reader found, with the exact text it came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignalField {
    pub value: String,
    /// The source text. A field with no quote never becomes a fact.
    pub quote: String,
    pub uncertain: bool,
}

/// What the reader thinks the signal is about: becomes the Moment's title and dates.
#[derive(Debug, Clone)]
pub struct MomentHint {
    pub title: String,
    pub starts_at: DateTime<Utc>,
    pub ends_at: Option<DateTime<Utc>>,
    /// IANA zone of the place.
    pub tz: String,
    /// Trip: the destination city. Appointment: the location. Birthday: the name.
    /// Renewal: the service. Return: the shop.
    pub subject: Option<String>,
    /// Overrides the kind the signal maps to (`birthday_mine` from Settings).
    pub kind: Option<MomentKind>,
}

/// One item a source gave, already parsed (S3/S4/S5 build these).
#[derive(Debug, Clone)]
pub struct NewSignal {
    pub source_id: String,
    /// ICS UID[+RECURRENCE-ID], Message-ID, case id or chat message id.
    pub source_ref: String,
    pub kind: SignalKind,
    /// reservationNumber, UID, contact uid, order number or case id.
    pub strong_key: Option<String>,
    pub fields: BTreeMap<String, SignalField>,
    /// "your TAP Air Portugal email".
    pub source_label: String,
    /// jsonld, ics, vcard, letter, model or person.
    pub parsed_by: String,
    pub observed_at: DateTime<Utc>,
    pub moment: MomentHint,
}

/// What a source's write answers when its source row is gone (deleted, or Forget my Life data)
/// mid-sync: nothing was written, and the sync stops.
pub const SOURCE_GONE: &str = "this Life source is gone";

/// Whether `e` says the source is gone: [`SOURCE_GONE`] (G1d's People import) or
/// [`DbError::Gone`] (the guarded ingest and [`super::life_sources::source_alive`]).
pub fn source_gone(e: &DbError) -> bool {
    matches!(e, DbError::Gone) || matches!(e, DbError::Conflict(m) if m == SOURCE_GONE)
}

/// What [`Database::life_ingest_signal`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ingested {
    pub signal_id: String,
    /// `None`: the signal is kept but made no Moment (a mention, a kind set to Never, a cancel
    /// for nothing kwant knows).
    pub moment_id: Option<String>,
    /// A new Moment was made.
    pub created: bool,
    /// The Moment's version after this signal.
    pub version: Option<i64>,
    /// An existing Moment changed (a new version, or gone).
    pub changed: bool,
}

#[derive(Debug, Clone, FromRow)]
pub struct LifeMoment {
    pub id: String,
    pub space_id: String,
    pub kind: String,
    pub dedupe_key: String,
    pub title: String,
    pub starts_at: DateTime<Utc>,
    pub ends_at: Option<DateTime<Utc>>,
    pub tz: String,
    pub state: String,
    pub state_at: DateTime<Utc>,
    pub snooze_until: Option<DateTime<Utc>>,
    pub act_by: Option<DateTime<Utc>>,
    pub playbook: String,
    pub playbook_version: i64,
    pub version: i64,
    pub accepted_at: Option<DateTime<Utc>>,
    /// Who said yes: only ever the person.
    pub accepted_by: Option<String>,
    /// A fact changed after a yes: the card shows "What changed".
    pub changed: bool,
    pub prep_bot: Option<String>,
    pub mission_id: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl LifeMoment {
    pub fn state(&self) -> Option<State> {
        State::parse(&self.state)
    }
}

pub(super) const MOMENT_COLS: &str = "id, space_id, kind, dedupe_key, title, starts_at, ends_at, tz, state, state_at, \
     snooze_until, act_by, playbook, playbook_version, version, accepted_at, accepted_by, changed, prep_bot, \
     mission_id, created_at, updated_at";

#[derive(Debug, Clone, FromRow)]
pub struct LifeFact {
    pub id: String,
    pub space_id: String,
    pub moment_id: String,
    pub key: String,
    pub value: String,
    pub signal_id: String,
    pub quote: String,
    pub uncertain: bool,
    pub confirmed: bool,
    /// JSON `{value, quote, signal_id}` of the source that disagrees.
    pub conflict: Option<String>,
}

/// What [`Database::life_accept`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AcceptOutcome {
    Accepted,
    /// The card is out of date (409 `{current_version}`).
    Stale { current: i64 },
    /// Only a ready Moment can be accepted.
    Refused(State),
    /// No such Moment in this space.
    Missing,
}

/// What [`Database::life_prune`] deleted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Pruned {
    pub moments: u64,
    pub receipts: u64,
}

pub(super) fn new_id(prefix: &str) -> String {
    format!("{prefix}_{}", uuid::Uuid::new_v4().simple())
}

/// A cancel signal, or a source item marked cancelled (ICS `STATUS:CANCELLED`).
fn is_cancel(signal: &NewSignal) -> bool {
    cancels(signal.kind.as_str(), &signal.fields)
}

pub(super) fn cancels(kind: &str, fields: &BTreeMap<String, SignalField>) -> bool {
    kind == SignalKind::Cancel.as_str() || fields.iter().any(|(k, f)| k.ends_with("status") && f.value.to_lowercase().contains("cancel"))
}

/// The Moment's kind key (§1.4, §13.3).
fn dedupe_key(kind: MomentKind, signal: &NewSignal) -> String {
    let hint = &signal.moment;
    let subject = hint.subject.as_deref().unwrap_or(&hint.title);
    let field = |k: &str| signal.fields.get(k).map(|f| f.value.as_str());
    match kind {
        MomentKind::Trip => moments::trip_key(subject, hint.starts_at.date_naive()),
        MomentKind::BirthdayMine | MomentKind::BirthdayTheirs => {
            moments::birthday_key(signal.strong_key.as_deref().unwrap_or(subject), hint.starts_at.year())
        }
        MomentKind::Appointment => {
            moments::appointment_key(signal.strong_key.as_deref(), hint.starts_at, hint.subject.as_deref().unwrap_or(""))
        }
        MomentKind::Renewal => moments::renewal_key(field("sub.service").unwrap_or(subject), hint.starts_at.date_naive()),
        MomentKind::ReturnBy => moments::return_key(
            field("order.shop").unwrap_or(subject),
            field("order.number").or(signal.strong_key.as_deref()).or(field("order.item")).unwrap_or(&hint.title),
        ),
        MomentKind::Parked => moments::parked_key(signal.observed_at),
    }
}

pub(super) async fn load_moment(conn: &mut SqliteConnection, space: &SpaceId, id: &str) -> Result<Option<LifeMoment>, sqlx::Error> {
    sqlx::query_as::<_, LifeMoment>(&format!("SELECT {MOMENT_COLS} FROM life_moments WHERE id = ? AND space_id = ?"))
        .bind(id)
        .bind(space.as_str())
        .fetch_optional(conn)
        .await
}

/// The yes itself, on a connection the caller holds: [`Database::life_accept`] on its own, and
/// the Send tap (`life_send_approve`) inside the `BEGIN IMMEDIATE` that also holds the send, so
/// a refused hold leaves no yes behind.
pub(crate) async fn life_accept_in(conn: &mut SqliteConnection, space: &SpaceId, id: &str, version: i64) -> Result<AcceptOutcome, sqlx::Error> {
    let now = crate::clock::now();
    let Some(m) = load_moment(conn, space, id).await? else { return Ok(AcceptOutcome::Missing) };
    if m.version != version {
        return Ok(AcceptOutcome::Stale { current: m.version });
    }
    let state = m.state().unwrap_or(State::Gone);
    if next(state, &Event::Accept).is_err() {
        return Ok(AcceptOutcome::Refused(state));
    }
    let res = sqlx::query(
        "UPDATE life_moments SET state = 'accepted', accepted_by = 'person', accepted_at = ?, state_at = ?, updated_at = ?, changed = 0 WHERE id = ? AND space_id = ? AND version = ? AND state = 'ready'",
    )
    .bind(now)
    .bind(now)
    .bind(now)
    .bind(id)
    .bind(space.as_str())
    .bind(version)
    .execute(&mut *conn)
    .await?;
    if res.rows_affected() == 1 {
        return Ok(AcceptOutcome::Accepted);
    }
    // It moved between the read and the write
    Ok(match load_moment(conn, space, id).await? {
        None => AcceptOutcome::Missing,
        Some(m) if m.version != version => AcceptOutcome::Stale { current: m.version },
        Some(m) => AcceptOutcome::Refused(m.state().unwrap_or(State::Gone)),
    })
}

/// The Moment this signal belongs to, if there is one (§1.4 order: strong key, then kind key).
async fn find_moment(
    conn: &mut SqliteConnection,
    space: &SpaceId,
    signal_id: &str,
    signal: &NewSignal,
    kind: Option<MomentKind>,
) -> Result<Option<LifeMoment>, sqlx::Error> {
    if let Some(strong) = signal.strong_key.as_deref().filter(|k| !k.trim().is_empty()) {
        let held: Option<String> = sqlx::query_scalar(
            "SELECT moment_id FROM life_signals WHERE space_id = ? AND strong_key = ? AND id != ? \
             AND moment_id IS NOT NULL ORDER BY created_at LIMIT 1",
        )
        .bind(space.as_str())
        .bind(strong)
        .bind(signal_id)
        .fetch_optional(&mut *conn)
        .await?;
        if let Some(id) = held {
            if let Some(m) = load_moment(conn, space, &id).await? {
                return Ok(Some(m));
            }
        }
    }
    let Some(kind) = kind else { return Ok(None) };
    let hint = &signal.moment;
    match kind {
        MomentKind::Trip => {
            let city = hint.subject.as_deref().unwrap_or(&hint.title);
            let trips = sqlx::query_as::<_, LifeMoment>(&format!(
                "SELECT {MOMENT_COLS} FROM life_moments WHERE space_id = ? AND kind = 'trip' \
                 AND substr(dedupe_key, 1, ?) = ? AND state NOT IN ('gone', 'never') ORDER BY created_at"
            ))
            .bind(space.as_str())
            .bind(moments::trip_prefix(city).chars().count() as i64)
            .bind(moments::trip_prefix(city))
            .fetch_all(&mut *conn)
            .await?;
            let (start, end) = (hint.starts_at, hint.ends_at.unwrap_or(hint.starts_at));
            Ok(trips.into_iter().find(|t| {
                let from = t.starts_at - Duration::days(1);
                let to = t.ends_at.unwrap_or(t.starts_at) + Duration::days(1);
                start <= to && end >= from
            }))
        }
        // A new "I parked here" is always its own Moment
        MomentKind::Parked => Ok(None),
        _ => {
            sqlx::query_as::<_, LifeMoment>(&format!(
                "SELECT {MOMENT_COLS} FROM life_moments WHERE space_id = ? AND dedupe_key = ? \
                 AND state NOT IN ('gone', 'never')"
            ))
            .bind(space.as_str())
            .bind(dedupe_key(kind, signal))
            .fetch_optional(conn)
            .await
        }
    }
}

/// The signal's quoted fields onto the Moment (§1.4 rule 3). Returns whether any fact changed,
/// and whether this signal replaced a fact (it is the newer word on this Moment).
async fn apply_facts(
    conn: &mut SqliteConnection,
    space: &SpaceId,
    moment_id: &str,
    signal_id: &str,
    signal: &NewSignal,
) -> Result<(bool, bool), DbError> {
    let mut changed = false;
    let mut replaced = false;
    for (key, field) in &signal.fields {
        if field.quote.trim().is_empty() {
            continue; // no source, no fact
        }
        let existing = sqlx::query_as::<_, LifeFact>(
            "SELECT id, space_id, moment_id, key, value, signal_id, quote, uncertain, confirmed, conflict \
             FROM life_facts WHERE space_id = ? AND moment_id = ? AND key = ?",
        )
        .bind(space.as_str())
        .bind(moment_id)
        .bind(key)
        .fetch_optional(&mut *conn)
        .await?;
        let Some(fact) = existing else {
            sqlx::query(
                "INSERT INTO life_facts (id, space_id, moment_id, key, value, signal_id, quote, uncertain, confirmed) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, 0)",
            )
            .bind(new_id("lfact"))
            .bind(space.as_str())
            .bind(moment_id)
            .bind(key)
            .bind(&field.value)
            .bind(signal_id)
            .bind(&field.quote)
            .bind(field.uncertain)
            .execute(&mut *conn)
            .await?;
            changed = true;
            continue;
        };
        if fact.value == field.value {
            continue;
        }
        // The same source item re-read, or a newer notice under the same strong key, wins
        let wins = if fact.signal_id == signal_id {
            Some(true)
        } else {
            let source: Option<(Option<String>, DateTime<Utc>)> =
                sqlx::query_as("SELECT strong_key, observed_at FROM life_signals WHERE id = ? AND space_id = ?")
                    .bind(&fact.signal_id)
                    .bind(space.as_str())
                    .fetch_optional(&mut *conn)
                    .await?;
            match (source, signal.strong_key.as_deref()) {
                (Some((Some(theirs), observed)), Some(ours)) if theirs == ours => Some(signal.observed_at >= observed),
                _ => None,
            }
        };
        match wins {
            Some(true) => {
                sqlx::query(
                    "UPDATE life_facts SET value = ?, signal_id = ?, quote = ?, uncertain = ?, confirmed = 0, \
                     conflict = NULL WHERE id = ? AND space_id = ?",
                )
                .bind(&field.value)
                .bind(signal_id)
                .bind(&field.quote)
                .bind(field.uncertain)
                .bind(&fact.id)
                .bind(space.as_str())
                .execute(&mut *conn)
                .await?;
                changed = true;
                replaced = true;
            }
            // An older notice of the same booking: the newer value stays
            Some(false) => {}
            // Two sources disagree: the card asks
            None => {
                let conflict = serde_json::json!({"value": field.value, "quote": field.quote, "signal_id": signal_id}).to_string();
                if fact.conflict.as_deref() == Some(conflict.as_str()) {
                    continue;
                }
                sqlx::query("UPDATE life_facts SET uncertain = 1, confirmed = 0, conflict = ? WHERE id = ? AND space_id = ?")
                    .bind(conflict)
                    .bind(&fact.id)
                    .bind(space.as_str())
                    .execute(&mut *conn)
                    .await?;
                changed = true;
            }
        }
    }
    Ok((changed, replaced))
}

/// A fact changed: a new version, the yes cleared in the same statement, and after a yes the
/// Moment goes back to ready with "What changed" (§1.3).
pub(super) async fn bump(
    conn: &mut SqliteConnection,
    space: &SpaceId,
    m: &LifeMoment,
    starts_at: DateTime<Utc>,
    ends_at: Option<DateTime<Utc>>,
) -> Result<Option<State>, DbError> {
    let Some(from) = m.state() else { return Ok(None) };
    let Ok(to) = next(from, &Event::FactChanged) else { return Ok(None) };
    let now = crate::clock::now();
    let res = sqlx::query(
        "UPDATE life_moments SET version = version + 1, accepted_by = NULL, accepted_at = NULL, \
         state = ?, state_at = CASE WHEN state = ? THEN state_at ELSE ? END, \
         changed = CASE WHEN ? THEN 1 ELSE changed END, starts_at = ?, ends_at = ?, updated_at = ? \
         WHERE id = ? AND space_id = ? AND version = ?",
    )
    .bind(to.as_str())
    .bind(to.as_str())
    .bind(now)
    .bind(from.after_yes())
    .bind(starts_at)
    .bind(ends_at)
    .bind(now)
    .bind(&m.id)
    .bind(space.as_str())
    .bind(m.version)
    .execute(conn)
    .await?;
    Ok((res.rows_affected() == 1).then_some(to))
}

impl Database {
    pub(super) async fn migrate_life(&self) -> Result<(), DbError> {
        for stmt in TABLES.iter().chain(INDEXES.iter()).chain(TRIGGERS.iter()) {
            sqlx::query(stmt).execute(&self.pool).await?;
        }
        self.migrate_life_sources_kinds_v2().await
    }

    /// Life onboarding G1c (onboarding spec §4): `life_sources`' kind CHECK takes the new kinds.
    /// SQLite can't change a CHECK, so the table is rebuilt once, in one transaction, under the
    /// [`SOURCES_KINDS_V2`] marker. Rows are copied by an explicit column list (and their rowid,
    /// so a move still reads them in the order they were added), never `SELECT *`, so a column
    /// added later can't land in the wrong place. The table has no index, trigger or foreign key
    /// to carry over. A fresh install already has the new CHECK (`TABLES`) and only gets the
    /// marker.
    ///
    /// Going back is safe: an older kwant keeps this table (`IF NOT EXISTS`), never adds the new
    /// kinds, lists only the kinds it knows as due, and its sync skips any other kind.
    async fn migrate_life_sources_kinds_v2(&self) -> Result<(), DbError> {
        if self.get_setting(SOURCES_KINDS_V2).await?.is_some() {
            return Ok(());
        }
        let mut tx = self.begin_write().await?;
        let sql: Option<(String,)> =
            sqlx::query_as("SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'life_sources'").fetch_optional(&mut *tx).await?;
        if !sql.is_some_and(|(q,)| q.contains("'notion_token'")) {
            sqlx::query(&TABLES[1].replace("IF NOT EXISTS life_sources", "life_sources_v2")).execute(&mut *tx).await?;
            sqlx::query(
                "INSERT INTO life_sources_v2 (rowid, id, space_id, kind, label, config, enabled, etag, last_sync_at, last_status, \
                 last_error, created_at) \
                 SELECT rowid, id, space_id, kind, label, config, enabled, etag, last_sync_at, last_status, last_error, created_at \
                 FROM life_sources ORDER BY rowid",
            )
            .execute(&mut *tx)
            .await?;
            sqlx::query("DROP TABLE life_sources").execute(&mut *tx).await?;
            sqlx::query("ALTER TABLE life_sources_v2 RENAME TO life_sources").execute(&mut *tx).await?;
        }
        sqlx::query("INSERT OR REPLACE INTO settings (key, value) VALUES (?, ?)").bind(SOURCES_KINDS_V2).bind("1").execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn life_moment(&self, space: &SpaceId, id: &str) -> Result<Option<LifeMoment>, DbError> {
        let mut conn = self.pool.acquire().await?;
        Ok(load_moment(&mut conn, space, id).await?)
    }

    pub async fn life_facts(&self, space: &SpaceId, moment_id: &str) -> Result<Vec<LifeFact>, DbError> {
        Ok(sqlx::query_as::<_, LifeFact>(
            "SELECT id, space_id, moment_id, key, value, signal_id, quote, uncertain, confirmed, conflict \
             FROM life_facts WHERE space_id = ? AND moment_id = ? ORDER BY key",
        )
        .bind(space.as_str())
        .bind(moment_id)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Store one signal and attach it to its Moment (§1.4): the same item re-read changes
    /// nothing, a known strong key or kind key joins the Moment it already has, new facts make a
    /// new version, a cancel makes it gone, and otherwise a new Moment starts as noticed (unless
    /// the person said Never for its kind).
    pub async fn life_ingest_signal(&self, space: &SpaceId, signal: NewSignal) -> Result<Ingested, DbError> {
        self.ingest_signal(space, signal, false).await
    }

    /// [`Self::life_ingest_signal`] for a sync: inside the same transaction the signal's source
    /// must still be one of the space's (onboarding spec §6). A sync that outlived its source
    /// gets [`DbError::Gone`] and writes nothing.
    pub async fn life_ingest_signal_from_source(&self, space: &SpaceId, signal: NewSignal) -> Result<Ingested, DbError> {
        self.ingest_signal(space, signal, true).await
    }

    /// The same guarded ingest as [`Self::life_ingest_signal_from_source`], under G1h's name
    /// (G1n merge: G1h and G1e/G1f each added this guard; one body serves both). A source that is
    /// gone answers [`DbError::Gone`], which [`source_gone`] also recognises.
    pub async fn life_ingest_from_source(&self, space: &SpaceId, signal: NewSignal) -> Result<Ingested, DbError> {
        self.ingest_signal(space, signal, true).await
    }

    async fn ingest_signal(&self, space: &SpaceId, signal: NewSignal, guard: bool) -> Result<Ingested, DbError> {
        let fields = serde_json::to_string(&signal.fields)?;
        let now = crate::clock::now();
        let mut tx = self.begin_write().await?;
        if guard {
            super::life_sources::source_alive(&mut tx, space.as_str(), &signal.source_id).await?;
        }

        let existing: Option<(String, String, Option<String>, Option<String>)> = sqlx::query_as(
            "SELECT id, fields, strong_key, moment_id FROM life_signals \
             WHERE space_id = ? AND source_id = ? AND source_ref = ? AND kind = ?",
        )
        .bind(space.as_str())
        .bind(&signal.source_id)
        .bind(&signal.source_ref)
        .bind(signal.kind.as_str())
        .fetch_optional(&mut *tx)
        .await?;

        let (signal_id, linked) = match existing {
            Some((id, old_fields, old_strong, moment_id)) if old_fields == fields && old_strong == signal.strong_key => {
                // A re-sync: nothing new
                let version = match &moment_id {
                    Some(m) => load_moment(&mut tx, space, m).await?.map(|m| m.version),
                    None => None,
                };
                tx.commit().await?;
                return Ok(Ingested { signal_id: id, moment_id, created: false, version, changed: false });
            }
            Some((id, _, _, moment_id)) => {
                sqlx::query(
                    "UPDATE life_signals SET fields = ?, strong_key = ?, source_label = ?, parsed_by = ?, observed_at = ? \
                     WHERE id = ? AND space_id = ?",
                )
                .bind(&fields)
                .bind(&signal.strong_key)
                .bind(&signal.source_label)
                .bind(&signal.parsed_by)
                .bind(signal.observed_at)
                .bind(&id)
                .bind(space.as_str())
                .execute(&mut *tx)
                .await?;
                (id, moment_id)
            }
            None => {
                let id = new_id("lsig");
                sqlx::query(
                    "INSERT INTO life_signals (id, space_id, source_id, source_ref, kind, strong_key, fields, \
                     source_label, parsed_by, observed_at, moment_id, created_at) \
                     VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, NULL, ?)",
                )
                .bind(&id)
                .bind(space.as_str())
                .bind(&signal.source_id)
                .bind(&signal.source_ref)
                .bind(signal.kind.as_str())
                .bind(&signal.strong_key)
                .bind(&fields)
                .bind(&signal.source_label)
                .bind(&signal.parsed_by)
                .bind(signal.observed_at)
                .bind(now)
                .execute(&mut *tx)
                .await?;
                (id, None)
            }
        };

        let kind = signal.moment.kind.or(signal.kind.moment_kind());
        let found = match &linked {
            Some(id) => load_moment(&mut tx, space, id).await?,
            None => None,
        };
        let found = match found {
            Some(m) => Some(m),
            None => find_moment(&mut tx, space, &signal_id, &signal, kind).await?,
        };

        let link = |moment_id: String| {
            sqlx::query("UPDATE life_signals SET moment_id = ? WHERE id = ? AND space_id = ?")
                .bind(moment_id)
                .bind(signal_id.clone())
                .bind(space.as_str())
        };

        let Some(m) = found else {
            // No Moment yet: a cancel or a kind with no Moment stays a signal
            let Some(kind) = kind.filter(|_| !is_cancel(&signal)) else {
                tx.commit().await?;
                return Ok(Ingested { signal_id, moment_id: None, created: false, version: None, changed: false });
            };
            let never: Option<bool> = sqlx::query_scalar("SELECT never FROM life_kind_prefs WHERE space_id = ? AND kind = ?")
                .bind(space.as_str())
                .bind(kind.as_str())
                .fetch_optional(&mut *tx)
                .await?;
            if never == Some(true) {
                tx.commit().await?;
                return Ok(Ingested { signal_id, moment_id: None, created: false, version: None, changed: false });
            }
            let id = new_id("lmom");
            let mut key = dedupe_key(kind, &signal);
            let taken: Option<i64> = sqlx::query_scalar("SELECT 1 FROM life_moments WHERE space_id = ? AND dedupe_key = ?")
                .bind(space.as_str())
                .bind(&key)
                .fetch_optional(&mut *tx)
                .await?;
            if taken.is_some() {
                // A gone or never Moment holds the key: this one is new
                key = format!("{key}:{id}");
            }
            sqlx::query(
                "INSERT INTO life_moments (id, space_id, kind, dedupe_key, title, starts_at, ends_at, tz, state, \
                 state_at, playbook, playbook_version, version, created_at, updated_at) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, 'noticed', ?, ?, 1, 1, ?, ?)",
            )
            .bind(&id)
            .bind(space.as_str())
            .bind(kind.as_str())
            .bind(&key)
            .bind(&signal.moment.title)
            .bind(signal.moment.starts_at)
            .bind(signal.moment.ends_at)
            .bind(&signal.moment.tz)
            .bind(now)
            .bind(kind.as_str())
            .bind(now)
            .bind(now)
            .execute(&mut *tx)
            .await?;
            link(id.clone()).execute(&mut *tx).await?;
            apply_facts(&mut tx, space, &id, &signal_id, &signal).await?;
            tx.commit().await?;
            return Ok(Ingested { signal_id, moment_id: Some(id), created: true, version: Some(1), changed: false });
        };

        link(m.id.clone()).execute(&mut *tx).await?;
        let state = m.state();
        if matches!(state, Some(State::Gone | State::Never) | None) {
            tx.commit().await?;
            return Ok(Ingested { signal_id, moment_id: Some(m.id), created: false, version: Some(m.version), changed: false });
        }
        if let Some(Ok(to)) = state.filter(|_| is_cancel(&signal)).map(|s| next(s, &Event::Cancelled)) {
            sqlx::query("UPDATE life_moments SET state = ?, state_at = ?, updated_at = ? WHERE id = ? AND space_id = ?")
                .bind(to.as_str())
                .bind(now)
                .bind(now)
                .bind(&m.id)
                .bind(space.as_str())
                .execute(&mut *tx)
                .await?;
            super::life_sends::cancel_live_in(&mut tx, space.as_str(), &m.id, super::life_sends::LINE_GONE, now).await?;
            tx.commit().await?;
            return Ok(Ingested { signal_id, moment_id: Some(m.id), created: false, version: Some(m.version), changed: true });
        }

        let (changed, replaced) = apply_facts(&mut tx, space, &m.id, &signal_id, &signal).await?;
        let hint = &signal.moment;
        let (starts_at, ends_at) = if m.kind == MomentKind::Trip.as_str() {
            // A trip spans every booking in it
            let ends = match (m.ends_at, hint.ends_at) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            };
            (m.starts_at.min(hint.starts_at), ends)
        } else if replaced {
            (hint.starts_at, hint.ends_at)
        } else {
            (m.starts_at, m.ends_at)
        };
        let moved = starts_at != m.starts_at || ends_at != m.ends_at;
        let mut version = m.version;
        if changed || (moved && replaced) {
            if bump(&mut tx, space, &m, starts_at, ends_at).await?.is_some() {
                version += 1;
            }
        } else if moved {
            sqlx::query("UPDATE life_moments SET starts_at = ?, ends_at = ?, updated_at = ? WHERE id = ? AND space_id = ?")
                .bind(starts_at)
                .bind(ends_at)
                .bind(now)
                .bind(&m.id)
                .bind(space.as_str())
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(Ingested { signal_id, moment_id: Some(m.id), created: false, version: Some(version), changed: version != m.version })
    }

    /// The person's Looks good, at the version their card showed. The only writer of the yes
    /// (with [`life_accept_in`], which the Send tap runs inside its own transaction).
    pub async fn life_accept(&self, space: &SpaceId, id: &str, version: i64) -> Result<AcceptOutcome, DbError> {
        let mut conn = self.pool.acquire().await?;
        Ok(life_accept_in(&mut conn, space, id, version).await?)
    }

    /// Every move but the yes: the runner's (lead reached, steps settled, after-yes started and
    /// finished), the clock's (snooze ended, ended), the source's (fact changed, cancelled) and
    /// the person's other answers (Change, Not now, Never for this kind, Done).
    /// `Event::Accept` is refused: [`Database::life_accept`] is the only way to say yes.
    pub async fn life_apply(&self, space: &SpaceId, id: &str, event: Event) -> Result<Result<State, Refused>, DbError> {
        if event == Event::Accept {
            return Ok(Err(Refused::PersonOnly));
        }
        let now = crate::clock::now();
        let mut tx = self.begin_write().await?;
        let Some(m) = load_moment(&mut tx, space, id).await? else { return Ok(Err(Refused::Missing)) };
        let Some(from) = m.state() else { return Ok(Err(Refused::Missing)) };
        let to = match next(from, &event) {
            Ok(to) => to,
            Err(refused) => return Ok(Err(refused)),
        };
        if event == Event::FactChanged {
            return match bump(&mut tx, space, &m, m.starts_at, m.ends_at).await? {
                Some(to) => {
                    tx.commit().await?;
                    Ok(Ok(to))
                }
                None => Ok(Err(Refused::NotFrom { from, event: event.name() })),
            };
        }
        let snooze_until = match &event {
            Event::NotNow { until } => Some(*until),
            _ => None,
        };
        let res = sqlx::query(
            "UPDATE life_moments SET state = ?, state_at = ?, updated_at = ?, snooze_until = ? \
             WHERE id = ? AND space_id = ? AND state = ? AND version = ?",
        )
        .bind(to.as_str())
        .bind(now)
        .bind(now)
        .bind(snooze_until)
        .bind(id)
        .bind(space.as_str())
        .bind(from.as_str())
        .bind(m.version)
        .execute(&mut *tx)
        .await?;
        if res.rows_affected() != 1 {
            return Ok(Err(Refused::NotFrom { from, event: event.name() }));
        }
        // The card ended: no send of it goes out (§5.7.9), in this same transaction
        let line = match event {
            Event::Cancelled | Event::Ended => Some(super::life_sends::LINE_GONE),
            Event::NeverForKind => Some(super::life_sends::LINE_NEVER),
            Event::PersonDone => Some(super::life_sends::LINE_DONE),
            _ => None,
        };
        if let Some(line) = line {
            super::life_sends::cancel_live_in(&mut tx, space.as_str(), id, line, now).await?;
        }
        if event == Event::PersonDone {
            // They did it themselves: nothing left to remind them of
            sqlx::query("DELETE FROM life_reminders WHERE space_id = ? AND moment_id = ? AND fired_at IS NULL")
                .bind(space.as_str())
                .bind(id)
                .execute(&mut *tx)
                .await?;
            // And nothing left to look up: a failed line isn't asked about again, and weather the
            // forecast didn't reach yet isn't asked about at all
            sqlx::query(
                "INSERT INTO life_step_retries (space_id, moment_id, step_key, version, attempts, retry_at, updated_at) \
                 SELECT space_id, moment_id, step_key, ?, 1, NULL, ? FROM life_steps \
                 WHERE space_id = ? AND moment_id = ? AND mode = 'auto' AND state = 'failed' \
                 ON CONFLICT(space_id, moment_id, step_key) DO UPDATE SET version = excluded.version, retry_at = NULL, \
                 updated_at = excluded.updated_at",
            )
            .bind(m.version)
            .bind(now)
            .bind(space.as_str())
            .bind(id)
            .execute(&mut *tx)
            .await?;
            if let Some(key) = crate::life::runner::weather_key(&m) {
                sqlx::query(
                    "INSERT INTO life_step_retries (space_id, moment_id, step_key, version, attempts, retry_at, updated_at) \
                     VALUES (?, ?, ?, ?, 1, NULL, ?) \
                     ON CONFLICT(space_id, moment_id, step_key) DO UPDATE SET version = excluded.version, retry_at = NULL, \
                     updated_at = excluded.updated_at",
                )
                .bind(space.as_str())
                .bind(id)
                .bind(key)
                .bind(m.version)
                .bind(now)
                .execute(&mut *tx)
                .await?;
            }
        }
        let pref = match event {
            Event::NeverForKind => Some("never = 1"),
            Event::NotNow { .. } => Some("not_now_30d = not_now_30d + 1"),
            _ => None,
        };
        if let Some(set) = pref {
            let (never, not_now) = if event == Event::NeverForKind { (1, 0) } else { (0, 1) };
            sqlx::query(&format!(
                "INSERT INTO life_kind_prefs (id, space_id, kind, never, not_now_30d) VALUES (?, ?, ?, ?, ?) \
                 ON CONFLICT(space_id, kind) DO UPDATE SET {set}"
            ))
            .bind(new_id("lpref"))
            .bind(space.as_str())
            .bind(&m.kind)
            .bind(never)
            .bind(not_now)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(Ok(to))
    }

    /// §1.2 retention: a Moment 30 days past its end goes with its facts, steps, signals and
    /// nudges; receipts stay 180 days, on their own clock.
    pub async fn life_prune(&self, space: &SpaceId, now: DateTime<Utc>) -> Result<Pruned, DbError> {
        let cutoff = now - Duration::days(MOMENT_KEEP_DAYS);
        let mut tx = self.pool.begin().await?;
        let rows: Vec<(String, DateTime<Utc>, Option<DateTime<Utc>>)> =
            sqlx::query_as("SELECT id, starts_at, ends_at FROM life_moments WHERE space_id = ?")
                .bind(space.as_str())
                .fetch_all(&mut *tx)
                .await?;
        let mut pruned = Pruned::default();
        for (id, starts_at, ends_at) in rows {
            if ends_at.unwrap_or(starts_at) >= cutoff {
                continue;
            }
            for table in [
                "life_facts",
                "life_steps",
                "life_signals",
                "life_nudges",
                "life_watch",
                "life_reminders",
                "life_step_retries",
                "life_sends",
            ] {
                sqlx::query(&format!("DELETE FROM {table} WHERE space_id = ? AND moment_id = ?"))
                    .bind(space.as_str())
                    .bind(&id)
                    .execute(&mut *tx)
                    .await?;
            }
            pruned.moments += sqlx::query("DELETE FROM life_moments WHERE space_id = ? AND id = ?")
                .bind(space.as_str())
                .bind(&id)
                .execute(&mut *tx)
                .await?
                .rows_affected();
        }
        let receipts: Vec<(String, DateTime<Utc>)> = sqlx::query_as("SELECT id, created_at FROM life_receipts WHERE space_id = ?")
            .bind(space.as_str())
            .fetch_all(&mut *tx)
            .await?;
        let receipt_cutoff = now - Duration::days(RECEIPT_KEEP_DAYS);
        for (id, created_at) in receipts {
            if created_at < receipt_cutoff {
                pruned.receipts += sqlx::query("DELETE FROM life_receipts WHERE space_id = ? AND id = ?")
                    .bind(space.as_str())
                    .bind(&id)
                    .execute(&mut *tx)
                    .await?
                    .rows_affected();
            }
        }
        tx.commit().await?;
        Ok(pruned)
    }
}
