//! cb1 memory tidy: a bot's own notes, tidied once a night by one quiet model call. The model only
//! proposes a plan (merge, drop, disagree); this module checks the plan whole, snapshots every
//! memory row of the bot byte for byte, applies the plan in one write transaction (opening Truth
//! Ledger disputes for pairs that disagree) and keeps the change list. Undo puts the snapshot back
//! byte for byte, unless something it would overwrite changed after the tidy.
//!
//! Add-only: one new table, `memory_tidy_runs`. Older binaries never read it.

use super::truth_ledger;
use super::{Database, DbError};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::{FromRow, SqliteConnection};
use std::collections::{HashMap, HashSet};

/// Below this many notes a tidy isn't worth the tokens.
pub const MIN_MEMORIES: usize = 60;
/// Runs kept per bot (each holds a full snapshot); older ones are pruned when a run is written.
pub const RUNS_KEPT: i64 = 30;
/// Longest reason (`why`) kept from the plan for the change list.
pub const WHY_CHARS: usize = 200;
/// Most entries one plan may have, all lists together (a bot has at most 100 notes).
pub const MAX_PLAN_ENTRIES: usize = 200;

/// Undoes [`Database::migrate_memory_tidy`]; kept for rollbacks and tested.
pub const MEMORY_TIDY_DOWN: &str = "DROP TRIGGER IF EXISTS memory_tidy_runs_bot_gone; DROP TABLE IF EXISTS memory_tidy_runs";

/// What the model returns: ids are memory ids of the bot.
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
pub struct Plan {
    #[serde(default)]
    pub merge: Vec<Merge>,
    #[serde(default)]
    pub drop: Vec<Drop>,
    #[serde(default)]
    pub disagree: Vec<Disagree>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct Merge {
    pub ids: Vec<String>,
    pub text: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct Drop {
    pub id: String,
    #[serde(default)]
    pub why: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct Disagree {
    pub a: String,
    pub b: String,
    #[serde(default)]
    pub why: String,
}

impl Plan {
    pub fn is_empty(&self) -> bool {
        self.merge.is_empty() && self.drop.is_empty() && self.disagree.is_empty()
    }
}

/// Why a plan was refused whole. Ids are the plan's own (memory ids), never anything else.
#[derive(Debug, Clone, PartialEq)]
pub enum PlanError {
    /// The plan has more entries than a bot has notes to tidy.
    TooBig,
    /// A merge with fewer than two notes.
    MergeNeedsTwo,
    /// No memory with this id at all.
    UnknownId(String),
    /// The id is another bot's memory.
    OtherBot(String),
    /// The id appears more than once in the plan.
    UsedTwice(String),
    /// A pinned note can't be merged or dropped.
    Pinned(String),
    /// A note the person wrote (or imported) can't be merged or dropped by the bot.
    PersonWritten(String),
    /// A note the Truth Ledger holds for the person (disputed, decided by them, or rejected).
    Held(String),
    /// A merged text that fails the memory rules (empty, or longer than the limit).
    BadText { ids: Vec<String>, why: String },
    /// The note changed after the model read it.
    Changed(String),
}

impl std::fmt::Display for PlanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PlanError::TooBig => write!(f, "the plan has more than {MAX_PLAN_ENTRIES} entries"),
            PlanError::MergeNeedsTwo => write!(f, "a merge needs at least two notes"),
            PlanError::UnknownId(id) => write!(f, "no memory {id}"),
            PlanError::OtherBot(id) => write!(f, "memory {id} belongs to another bot"),
            PlanError::UsedTwice(id) => write!(f, "memory {id} is used more than once"),
            PlanError::Pinned(id) => write!(f, "memory {id} is pinned, so it is never merged or dropped"),
            PlanError::PersonWritten(id) => write!(f, "the person wrote memory {id}, so the bot never merges or drops it"),
            PlanError::Held(id) => write!(f, "memory {id} waits for the person in the Truth Ledger, so it is never merged or dropped"),
            PlanError::BadText { ids, why } => write!(f, "the merged text for {} is not a valid memory: {why}", ids.join(", ")),
            PlanError::Changed(id) => write!(f, "memory {id} changed while the tidy ran"),
        }
    }
}

/// One memory as the model is shown it.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Shown {
    pub id: String,
    pub text: String,
    pub pinned: bool,
    /// Pinned, written by the person, or held by the Truth Ledger: the plan may name it only in
    /// `disagree`.
    pub keep: bool,
    pub created_at: String,
    #[serde(skip)]
    pub updated_at: String,
}

/// What the tidy read before the model call: every memory of the bot, as shown, plus whether any
/// of them came from outside text (then every merged text stays outside too).
#[derive(Debug, Clone, Default)]
pub struct Reading {
    pub memories: Vec<Shown>,
    pub outside: bool,
}

/// One run, as the API lists it.
#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Run {
    pub id: String,
    pub kwant_id: String,
    /// `night` or `now`.
    pub trigger: String,
    /// `applied`, `undone`, `rejected` (the plan failed its checks, nothing changed) or `failed`
    /// (the model call didn't return a plan, nothing changed).
    pub status: String,
    pub error: Option<String>,
    pub memories_before: i64,
    pub memories_after: i64,
    /// JSON: `{merged: [...], removed: [...], disagreeing: [...]}` (see [`Database::apply_memory_tidy`]).
    pub changes: String,
    pub started_at: DateTime<Utc>,
    pub finished_at: DateTime<Utc>,
    pub undone_at: Option<DateTime<Utc>>,
}

impl Run {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "kwant_id": self.kwant_id,
            "trigger": self.trigger,
            "status": self.status,
            "error": self.error,
            "memories_before": self.memories_before,
            "memories_after": self.memories_after,
            "changes": serde_json::from_str::<Value>(&self.changes).unwrap_or_else(|_| json!({})),
            "started_at": self.started_at,
            "finished_at": self.finished_at,
            "undone_at": self.undone_at,
            "can_undo": self.status == "applied",
        })
    }
}

/// Why Undo refused; nothing changed.
#[derive(Debug, Clone, PartialEq)]
pub enum UndoError {
    NotFound,
    /// The run isn't `applied` (already undone, or it changed nothing).
    NotApplied(String),
    /// A note the tidy wrote changed (or was removed) afterwards: `(id, text it had after the tidy)`.
    ChangedSince { id: String, text: String, removed: bool },
    /// A removed note's id is in use again.
    IdTaken(String),
    /// Putting the removed notes back would pass the per-bot cap.
    TooMany { now: i64, back: i64 },
    Db(String),
}

impl UndoError {
    /// The note the refusal is about, so the person's card can point at it: the note that changed
    /// or went after the tidy, or the removed note whose id is in use again.
    pub fn note_id(&self) -> Option<&str> {
        match self {
            UndoError::ChangedSince { id, .. } | UndoError::IdTaken(id) => Some(id),
            _ => None,
        }
    }
}

impl From<sqlx::Error> for UndoError {
    fn from(e: sqlx::Error) -> Self {
        UndoError::Db(e.to_string())
    }
}

impl std::fmt::Display for UndoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            UndoError::NotFound => write!(f, "no such tidy for this bot"),
            UndoError::NotApplied(s) => write!(f, "this tidy can't be undone (it is {s})"),
            UndoError::ChangedSince { id, text, removed: false } => write!(
                f,
                "the note \u{201c}{}\u{201d} ({id}) changed after the tidy, so Undo would overwrite that change. Nothing was restored",
                short(text)
            ),
            UndoError::ChangedSince { id, text, removed: true } => write!(
                f,
                "the note \u{201c}{}\u{201d} ({id}) was removed after the tidy, so Undo can't put the tidy's version back. Nothing was restored",
                short(text)
            ),
            UndoError::IdTaken(id) => write!(f, "memory {id} exists again, so Undo can't put the removed one back. Nothing was restored"),
            UndoError::TooMany { now, back } => write!(
                f,
                "putting back {back} notes would give this bot {} memories, over the limit of {}; remove {} first. Nothing was restored",
                now + back,
                super::continuity::MAX_MEMORIES_PER_KWANT,
                now + back - super::continuity::MAX_MEMORIES_PER_KWANT
            ),
            UndoError::Db(_) => write!(f, "database error"),
        }
    }
}

fn short(text: &str) -> String {
    if text.chars().count() <= 80 {
        return text.to_string();
    }
    let mut s: String = text.chars().take(79).collect();
    s.push('\u{2026}');
    s
}

/// One plain line of at most [`WHY_CHARS`] from the model's reason.
fn clean_why(text: &str) -> String {
    let line: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= WHY_CHARS {
        return line;
    }
    let mut s: String = line.chars().take(WHY_CHARS - 1).collect();
    s.push('\u{2026}');
    s
}

/// A memory row as stored: every column, raw, plus its rowid.
#[derive(Debug, Clone)]
struct RawRow {
    id: String,
    /// `json_object` of every column (and `_rowid`): text stays text, integers stay integers.
    json: String,
    v: Value,
}

impl RawRow {
    fn str(&self, k: &str) -> String {
        self.v.get(k).and_then(Value::as_str).unwrap_or_default().to_string()
    }
    fn pinned(&self) -> bool {
        self.v.get("pinned_by").is_some_and(|p| !p.is_null())
    }
}

/// The live (in-force) fact of a memory, raw.
#[derive(Debug, Clone, FromRow)]
struct LiveFact {
    memory_id: String,
    id: String,
    trust: String,
    status: String,
    decided_by: Option<String>,
}

/// The ledger columns Undo puts back on a restored note's new fact (its id, status and times are
/// the ledger's own).
const FACT_KEEP: [&str; 6] = ["source_kind", "source_ref", "trust", "valid_from", "valid_until", "subject"];

async fn memory_columns(conn: &mut SqliteConnection) -> Result<Vec<String>, sqlx::Error> {
    let cols: Vec<(String,)> = sqlx::query_as("SELECT name FROM pragma_table_info('kwant_memories') ORDER BY cid").fetch_all(&mut *conn).await?;
    Ok(cols.into_iter().map(|(c,)| c).collect())
}

fn quoted(col: &str) -> String {
    format!("\"{}\"", col.replace('"', "\"\""))
}

/// Every memory row of `kwant_id`, raw, oldest first.
async fn raw_rows(conn: &mut SqliteConnection, kwant_id: &str) -> Result<Vec<RawRow>, sqlx::Error> {
    let cols = memory_columns(conn).await?;
    let pairs: Vec<String> = cols.iter().map(|c| format!("'{}', {}", c.replace('\'', "''"), quoted(c))).collect();
    let sql = format!(
        "SELECT id, json_object('_rowid', rowid, {}) FROM kwant_memories WHERE kwant_id = ? ORDER BY created_at, rowid",
        pairs.join(", ")
    );
    let rows: Vec<(String, String)> = sqlx::query_as(&sql).bind(kwant_id).fetch_all(&mut *conn).await?;
    Ok(rows
        .into_iter()
        .map(|(id, json)| {
            let v = serde_json::from_str(&json).unwrap_or(Value::Null);
            RawRow { id, json, v }
        })
        .collect())
}

/// One memory row, raw, by id (any bot).
async fn raw_row(conn: &mut SqliteConnection, id: &str) -> Result<Option<RawRow>, sqlx::Error> {
    let cols = memory_columns(conn).await?;
    let pairs: Vec<String> = cols.iter().map(|c| format!("'{}', {}", c.replace('\'', "''"), quoted(c))).collect();
    let sql = format!("SELECT id, json_object('_rowid', rowid, {}) FROM kwant_memories WHERE id = ?", pairs.join(", "));
    let row: Option<(String, String)> = sqlx::query_as(&sql).bind(id).fetch_optional(&mut *conn).await?;
    Ok(row.map(|(id, json)| {
        let v = serde_json::from_str(&json).unwrap_or(Value::Null);
        RawRow { id, json, v }
    }))
}

async fn live_facts(conn: &mut SqliteConnection, kwant_id: &str) -> Result<HashMap<String, LiveFact>, sqlx::Error> {
    let rows: Vec<LiveFact> = sqlx::query_as(&format!(
        "SELECT f.memory_id, f.id, f.trust, f.status, f.decided_by FROM knowledge_facts f \
         JOIN kwant_memories m ON m.id = f.memory_id WHERE m.kwant_id = ? AND f.status IN {}",
        truth_ledger::LIVE
    ))
    .bind(kwant_id)
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows.into_iter().map(|f| (f.memory_id.clone(), f)).collect())
}

/// The live facts of the bot's memories, raw (every column), keyed by memory id: Undo's record of
/// the ledger mirror.
async fn raw_facts(conn: &mut SqliteConnection, kwant_id: &str) -> Result<HashMap<String, Value>, sqlx::Error> {
    let rows: Vec<(String, String)> = sqlx::query_as(&format!(
        "SELECT f.memory_id, json_object('id', f.id, 'statement', f.statement, 'subject', f.subject, 'source_kind', f.source_kind, \
           'source_ref', f.source_ref, 'author_kwant_id', f.author_kwant_id, 'trust', f.trust, 'status', f.status, \
           'valid_from', f.valid_from, 'valid_until', f.valid_until, 'pinned', f.pinned, 'decided_by', f.decided_by) \
         FROM knowledge_facts f JOIN kwant_memories m ON m.id = f.memory_id WHERE m.kwant_id = ? AND f.status IN {}",
        truth_ledger::LIVE
    ))
    .bind(kwant_id)
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows.into_iter().map(|(m, j)| (m, serde_json::from_str(&j).unwrap_or(Value::Null))).collect())
}

/// Whether a memory may be merged or dropped: not pinned, the bot's own, and its fact in force and
/// not waiting for (or decided by) the person.
fn keep_reason(row: &RawRow, fact: Option<&LiveFact>) -> Option<fn(String) -> PlanError> {
    if row.pinned() {
        return Some(PlanError::Pinned);
    }
    if row.str("source") != "agent" {
        return Some(PlanError::PersonWritten);
    }
    match fact {
        Some(f) if f.status != "disputed" && f.decided_by.is_none() => None,
        _ => Some(PlanError::Held),
    }
}

/// Checks `plan` against the bot's rows as they are now and as the model saw them (`seen`: id →
/// updated_at). Everything or nothing: the first problem refuses the whole plan.
fn validate(
    plan: &Plan,
    rows: &HashMap<String, &RawRow>,
    facts: &HashMap<String, LiveFact>,
    seen: &HashMap<String, String>,
    other_bot: &HashSet<String>,
) -> Result<Vec<String>, PlanError> {
    let entries = plan.merge.len() + plan.drop.len() + plan.disagree.len();
    if entries > MAX_PLAN_ENTRIES {
        return Err(PlanError::TooBig);
    }
    let mut used: HashSet<&str> = HashSet::new();
    let mut texts = Vec::new();
    let known = |id: &str| -> Result<&RawRow, PlanError> {
        match rows.get(id) {
            Some(r) => {
                if seen.get(id).is_none_or(|u| *u != r.str("updated_at")) {
                    return Err(PlanError::Changed(id.to_string()));
                }
                Ok(*r)
            }
            None if other_bot.contains(id) => Err(PlanError::OtherBot(id.to_string())),
            None => Err(PlanError::UnknownId(id.to_string())),
        }
    };
    fn once<'p>(id: &'p str, used: &mut HashSet<&'p str>) -> Result<(), PlanError> {
        if used.insert(id) {
            Ok(())
        } else {
            Err(PlanError::UsedTwice(id.to_string()))
        }
    }
    for m in &plan.merge {
        if m.ids.len() < 2 {
            return Err(PlanError::MergeNeedsTwo);
        }
        for id in &m.ids {
            let row = known(id)?;
            once(id, &mut used)?;
            if let Some(e) = keep_reason(row, facts.get(id)) {
                return Err(e(id.clone()));
            }
        }
        let text = super::continuity::clean_memory_text(&m.text).map_err(|e| PlanError::BadText { ids: m.ids.clone(), why: e.to_string() })?;
        texts.push(text);
    }
    for d in &plan.drop {
        let row = known(&d.id)?;
        once(&d.id, &mut used)?;
        if let Some(e) = keep_reason(row, facts.get(&d.id)) {
            return Err(e(d.id.clone()));
        }
    }
    for d in &plan.disagree {
        for id in [&d.a, &d.b] {
            known(id)?;
            once(id, &mut used)?;
            if !facts.contains_key(id.as_str()) {
                return Err(PlanError::Held(id.clone()));
            }
        }
    }
    Ok(texts)
}

/// What [`Database::apply_memory_tidy`] did.
#[derive(Debug)]
pub enum Applied {
    Done(Run),
    Rejected(Run, PlanError),
}

impl Database {
    /// Add-only: the tidy runs, each with its snapshot and change list.
    pub(super) async fn migrate_memory_tidy(&self) -> Result<(), DbError> {
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS memory_tidy_runs (\
             id TEXT PRIMARY KEY, kwant_id TEXT NOT NULL, trigger TEXT NOT NULL, status TEXT NOT NULL, error TEXT, \
             memories_before INTEGER NOT NULL DEFAULT 0, memories_after INTEGER NOT NULL DEFAULT 0, \
             snapshot TEXT NOT NULL DEFAULT '{}', after TEXT NOT NULL DEFAULT '{}', changes TEXT NOT NULL DEFAULT '{}', \
             started_at DATETIME NOT NULL, finished_at DATETIME NOT NULL, undone_at DATETIME, \
             seen_at DATETIME, seen_count INTEGER)",
        )
        .execute(&self.pool)
        .await?;
        sqlx::query("CREATE INDEX IF NOT EXISTS memory_tidy_runs_kwant ON memory_tidy_runs (kwant_id, started_at)")
            .execute(&self.pool)
            .await?;
        // A run holds a copy of the bot's notes: it goes with the bot
        sqlx::query(
            "CREATE TRIGGER IF NOT EXISTS memory_tidy_runs_bot_gone AFTER DELETE ON kwants BEGIN \
             DELETE FROM memory_tidy_runs WHERE kwant_id = old.id; END",
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// The bot's memories as the tidy shows them to the model.
    pub async fn memory_tidy_reading(&self, kwant_id: &str) -> Result<Reading, DbError> {
        let mut conn = self.pool.acquire().await?;
        let rows = raw_rows(&mut conn, kwant_id).await?;
        let facts = live_facts(&mut conn, kwant_id).await?;
        let outside = facts.values().any(|f| f.trust == "outside");
        let memories = rows
            .iter()
            .map(|r| Shown {
                id: r.id.clone(),
                text: r.str("text"),
                pinned: r.pinned(),
                keep: keep_reason(r, facts.get(&r.id)).is_some(),
                created_at: r.str("created_at"),
                updated_at: r.str("updated_at"),
            })
            .collect();
        Ok(Reading { memories, outside })
    }

    /// What the bot's last tidy saw (when, and how many notes there were): the newest run that
    /// read the notes and wasn't a failed call. `None` before the first.
    pub async fn memory_tidy_seen(&self, kwant_id: &str) -> Result<Option<(DateTime<Utc>, i64)>, DbError> {
        let row: Option<(Option<DateTime<Utc>>, Option<i64>)> = sqlx::query_as(
            "SELECT seen_at, seen_count FROM memory_tidy_runs WHERE kwant_id = ? AND seen_at IS NOT NULL \
             ORDER BY seen_at DESC, rowid DESC LIMIT 1",
        )
        .bind(kwant_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.and_then(|(at, n)| Some((at?, n?))))
    }

    /// When the bot's newest tidy run started, whatever came of it.
    pub async fn memory_tidy_last_started(&self, kwant_id: &str) -> Result<Option<DateTime<Utc>>, DbError> {
        let row: Option<(DateTime<Utc>,)> = sqlx::query_as("SELECT started_at FROM memory_tidy_runs WHERE kwant_id = ? ORDER BY started_at DESC LIMIT 1")
            .bind(kwant_id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.map(|(at,)| at))
    }

    /// The bot's tidy runs, newest first.
    pub async fn memory_tidy_runs(&self, kwant_id: &str, limit: i64) -> Result<Vec<Run>, DbError> {
        Ok(sqlx::query_as::<_, Run>(
            "SELECT id, kwant_id, trigger, status, error, memories_before, memories_after, changes, started_at, finished_at, undone_at \
             FROM memory_tidy_runs WHERE kwant_id = ? ORDER BY started_at DESC, rowid DESC LIMIT ?",
        )
        .bind(kwant_id)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn memory_tidy_run(&self, kwant_id: &str, run_id: &str) -> Result<Option<Run>, DbError> {
        Ok(sqlx::query_as::<_, Run>(
            "SELECT id, kwant_id, trigger, status, error, memories_before, memories_after, changes, started_at, finished_at, undone_at \
             FROM memory_tidy_runs WHERE kwant_id = ? AND id = ?",
        )
        .bind(kwant_id)
        .bind(run_id)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Records a run that changed nothing (`failed`: no plan came back).
    pub async fn record_memory_tidy_failure(
        &self,
        kwant_id: &str,
        trigger: &str,
        started_at: DateTime<Utc>,
        now: DateTime<Utc>,
        count: i64,
        error: &str,
    ) -> Result<Run, DbError> {
        let mut tx = self.begin_write().await?;
        let run = insert_run(&mut tx, kwant_id, trigger, "failed", Some(error), count, count, "{}", "{}", "{}", started_at, now).await?;
        tx.commit().await?;
        Ok(run)
    }

    /// Checks `plan` whole and, when it passes, applies it in one write transaction: snapshots
    /// every memory row of the bot (and the live ledger facts), merges (the oldest note of a group
    /// keeps its id and takes the merged text; the others go), drops, and opens a Truth Ledger
    /// dispute for each pair that disagrees. `seen` is what the model was shown (id → updated_at):
    /// a note changed since then refuses the plan. `outside`: the model read outside text, so
    /// every merged text is mirrored as outside. A refused plan changes no memory and is recorded
    /// as a `rejected` run.
    #[allow(clippy::too_many_arguments)]
    pub async fn apply_memory_tidy(
        &self,
        kwant_id: &str,
        trigger: &str,
        plan: &Plan,
        seen: &HashMap<String, String>,
        outside: bool,
        started_at: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> Result<Applied, DbError> {
        let mut tx = self.begin_write().await?;
        let rows = raw_rows(&mut tx, kwant_id).await?;
        let facts = live_facts(&mut tx, kwant_id).await?;
        let by_id: HashMap<String, &RawRow> = rows.iter().map(|r| (r.id.clone(), r)).collect();
        let named: Vec<&String> = plan
            .merge
            .iter()
            .flat_map(|m| m.ids.iter())
            .chain(plan.drop.iter().map(|d| &d.id))
            .chain(plan.disagree.iter().flat_map(|d| [&d.a, &d.b]))
            .filter(|id| !by_id.contains_key(id.as_str()))
            .collect();
        let mut other_bot = HashSet::new();
        for id in named {
            let found: Option<(String,)> = sqlx::query_as("SELECT kwant_id FROM kwant_memories WHERE id = ?").bind(id).fetch_optional(&mut *tx).await?;
            if found.is_some() {
                other_bot.insert(id.clone());
            }
        }
        let count = rows.len() as i64;
        let texts = match validate(plan, &by_id, &facts, seen, &other_bot) {
            Ok(t) => t,
            Err(e) => {
                let run = insert_run(&mut tx, kwant_id, trigger, "rejected", Some(&e.to_string()), count, count, "{}", "{}", "{}", started_at, now).await?;
                tx.commit().await?;
                return Ok(Applied::Rejected(run, e));
            }
        };
        let snapshot = json!({
            "rows": rows.iter().map(|r| serde_json::from_str::<Value>(&r.json).unwrap_or(Value::Null)).collect::<Vec<_>>(),
            "facts": raw_facts(&mut tx, kwant_id).await?,
        });
        let run_id = format!("mt_{}", uuid::Uuid::new_v4().simple());
        let taint = format!("memory-tidy:{run_id}");
        let mut merged = Vec::new();
        let mut kept_ids = Vec::new();
        let mut removed_ids = Vec::new();
        for (m, text) in plan.merge.iter().zip(texts) {
            // Oldest first, as the rows are read
            let mut group: Vec<&RawRow> = rows.iter().filter(|r| m.ids.contains(&r.id)).collect();
            group.dedup_by(|a, b| a.id == b.id);
            let kept = group[0];
            if outside {
                truth_ledger::note_provenance(&mut tx, &kept.id, truth_ledger::Provenance::Outside { turn_id: &taint }).await?;
            }
            sqlx::query("UPDATE kwant_memories SET text = ?, pin_hint_off_at = NULL, updated_at = ? WHERE id = ? AND kwant_id = ?")
                .bind(&text)
                .bind(now)
                .bind(&kept.id)
                .bind(kwant_id)
                .execute(&mut *tx)
                .await?;
            // Unchanged text fires no mirror; the marker must not outlive this write
            sqlx::query("DELETE FROM fact_provenance WHERE memory_id = ?").bind(&kept.id).execute(&mut *tx).await?;
            for r in &group[1..] {
                sqlx::query("DELETE FROM kwant_memories WHERE id = ? AND kwant_id = ?").bind(&r.id).bind(kwant_id).execute(&mut *tx).await?;
                removed_ids.push(r.id.clone());
            }
            kept_ids.push(kept.id.clone());
            merged.push(json!({
                "kept_id": kept.id,
                "removed_ids": group[1..].iter().map(|r| r.id.clone()).collect::<Vec<_>>(),
                "text": text,
                "before": group.iter().map(|r| json!({"id": r.id, "text": r.str("text")})).collect::<Vec<_>>(),
            }));
        }
        let mut removed = Vec::new();
        for d in &plan.drop {
            let r = by_id[d.id.as_str()];
            sqlx::query("DELETE FROM kwant_memories WHERE id = ? AND kwant_id = ?").bind(&d.id).bind(kwant_id).execute(&mut *tx).await?;
            removed_ids.push(d.id.clone());
            removed.push(json!({"id": d.id, "text": r.str("text"), "why": clean_why(&d.why)}));
        }
        let mut disagreeing = Vec::new();
        for d in &plan.disagree {
            let (fa, fb) = (&facts[d.a.as_str()], &facts[d.b.as_str()]);
            let dispute = truth_ledger::open_dispute_in(&mut tx, &fa.id, &fb.id, "bot", kwant_id).await?;
            disagreeing.push(json!({
                "a": {"id": d.a, "text": by_id[d.a.as_str()].str("text"), "fact_id": fa.id},
                "b": {"id": d.b, "text": by_id[d.b.as_str()].str("text"), "fact_id": fb.id},
                "why": clean_why(&d.why),
                "dispute_id": dispute,
            }));
        }
        let mut after = serde_json::Map::new();
        for id in &kept_ids {
            if let Some(r) = raw_row(&mut tx, id).await? {
                after.insert(id.clone(), serde_json::from_str(&r.json).unwrap_or(Value::Null));
            }
        }
        let changes = json!({"merged": merged, "removed": removed, "disagreeing": disagreeing});
        let snapshot = json!({"rows": snapshot["rows"], "facts": snapshot["facts"], "removed_ids": removed_ids});
        let (left,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM kwant_memories WHERE kwant_id = ?").bind(kwant_id).fetch_one(&mut *tx).await?;
        let run = insert_run_with_id(
            &mut tx,
            &run_id,
            kwant_id,
            trigger,
            "applied",
            None,
            count,
            left,
            &snapshot.to_string(),
            &Value::Object(after).to_string(),
            &changes.to_string(),
            started_at,
            now,
        )
        .await?;
        tx.commit().await?;
        Ok(Applied::Done(run))
    }

    /// Undo: puts every note the run merged or removed back as the snapshot has it, byte for byte,
    /// with its Truth Ledger fact as it was (trust, source, validity), and dismisses the disputes
    /// the run opened that are still open. Refused, with nothing changed, when a note the tidy
    /// wrote changed or went afterwards, or when the notes put back would pass the cap.
    pub async fn undo_memory_tidy(&self, kwant_id: &str, run_id: &str, now: DateTime<Utc>) -> Result<Run, UndoError> {
        let mut tx = self.begin_write().await?;
        let row: Option<(String, String, String, String)> =
            sqlx::query_as("SELECT status, snapshot, after, changes FROM memory_tidy_runs WHERE id = ? AND kwant_id = ?")
                .bind(run_id)
                .bind(kwant_id)
                .fetch_optional(&mut *tx)
                .await?;
        let Some((status, snapshot, after, changes)) = row else {
            tx.rollback().await?;
            return Err(UndoError::NotFound);
        };
        if status != "applied" {
            tx.rollback().await?;
            return Err(UndoError::NotApplied(status));
        }
        let snapshot: Value = serde_json::from_str(&snapshot).unwrap_or(Value::Null);
        let after: serde_json::Map<String, Value> = serde_json::from_str(&after).unwrap_or_default();
        let changes: Value = serde_json::from_str(&changes).unwrap_or(Value::Null);
        let snap_rows: HashMap<String, &Value> = snapshot["rows"]
            .as_array()
            .map(|a| a.iter().filter_map(|r| Some((r.get("id")?.as_str()?.to_string(), r))).collect())
            .unwrap_or_default();
        let snap_facts = snapshot["facts"].as_object().cloned().unwrap_or_default();
        let removed_ids: Vec<String> = snapshot["removed_ids"]
            .as_array()
            .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
            .unwrap_or_default();
        // A note the tidy wrote must still be exactly what it wrote
        for (id, wrote) in &after {
            let wrote_text = wrote.get("text").and_then(Value::as_str).unwrap_or_default().to_string();
            match raw_row(&mut tx, id).await? {
                Some(now) if serde_json::from_str::<Value>(&now.json).ok().as_ref() == Some(wrote) => {}
                Some(_) => {
                    tx.rollback().await?;
                    return Err(UndoError::ChangedSince { id: id.clone(), text: wrote_text, removed: false });
                }
                None => {
                    tx.rollback().await?;
                    return Err(UndoError::ChangedSince { id: id.clone(), text: wrote_text, removed: true });
                }
            }
        }
        for id in &removed_ids {
            let (taken,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM kwant_memories WHERE id = ?").bind(id).fetch_one(&mut *tx).await?;
            if taken > 0 {
                tx.rollback().await?;
                return Err(UndoError::IdTaken(id.clone()));
            }
        }
        let (count,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM kwant_memories WHERE kwant_id = ?").bind(kwant_id).fetch_one(&mut *tx).await?;
        let back = removed_ids.len() as i64;
        if count + back > super::continuity::MAX_MEMORIES_PER_KWANT {
            tx.rollback().await?;
            return Err(UndoError::TooMany { now: count, back });
        }
        let cols = memory_columns(&mut tx).await?;
        let restored: Vec<String> = after.keys().cloned().chain(removed_ids.iter().cloned()).collect();
        for id in &restored {
            let Some(snap) = snap_rows.get(id) else { continue };
            let snap_json = snap.to_string();
            // The mirror makes the restored note's new fact from this, as the old one was
            if let Some(f) = snap_facts.get(id) {
                sqlx::query("INSERT OR REPLACE INTO fact_provenance (memory_id, trust, source_kind, source_ref) VALUES (?, ?, ?, ?)")
                    .bind(id)
                    .bind(f.get("trust").and_then(Value::as_str))
                    .bind(f.get("source_kind").and_then(Value::as_str))
                    .bind(f.get("source_ref").and_then(Value::as_str))
                    .execute(&mut *tx)
                    .await?;
            }
            let present: Vec<&String> = cols.iter().filter(|c| snap.get(c.as_str()).is_some()).collect();
            if after.contains_key(id) {
                let sets: Vec<String> = present
                    .iter()
                    .filter(|c| c.as_str() != "id")
                    .map(|c| format!("{} = json_extract(?1, '$.\"{}\"')", quoted(c), c.replace('"', "")))
                    .collect();
                sqlx::query(&format!("UPDATE kwant_memories SET {} WHERE id = ?2", sets.join(", ")))
                    .bind(&snap_json)
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
            } else {
                let rowid = snap.get("_rowid").and_then(Value::as_i64);
                let free = match rowid {
                    Some(r) => sqlx::query_as::<_, (i64,)>("SELECT COUNT(*) FROM kwant_memories WHERE rowid = ?").bind(r).fetch_one(&mut *tx).await?.0 == 0,
                    None => false,
                };
                let mut names: Vec<String> = present.iter().map(|c| quoted(c)).collect();
                let mut values: Vec<String> = present.iter().map(|c| format!("json_extract(?1, '$.\"{}\"')", c.replace('"', ""))).collect();
                if free {
                    names.insert(0, "rowid".into());
                    values.insert(0, "json_extract(?1, '$._rowid')".into());
                }
                sqlx::query(&format!("INSERT INTO kwant_memories ({}) SELECT {}", names.join(", "), values.join(", ")))
                    .bind(&snap_json)
                    .execute(&mut *tx)
                    .await?;
            }
            sqlx::query("DELETE FROM fact_provenance WHERE memory_id = ?").bind(id).execute(&mut *tx).await?;
            if let Some(f) = snap_facts.get(id) {
                let sets: Vec<String> = FACT_KEEP.iter().map(|c| format!("{c} = json_extract(?1, '$.{c}')")).collect();
                sqlx::query(&format!(
                    "UPDATE knowledge_facts SET {} WHERE memory_id = ?2 AND status IN {}",
                    sets.join(", "),
                    truth_ledger::LIVE
                ))
                .bind(f.to_string())
                .bind(id)
                .execute(&mut *tx)
                .await?;
            }
        }
        if let Some(list) = changes["disagreeing"].as_array() {
            for d in list {
                if let Some(dispute) = d["dispute_id"].as_str() {
                    truth_ledger::dismiss_dispute_in(&mut tx, dispute, "person").await?;
                }
            }
        }
        let (left,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM kwant_memories WHERE kwant_id = ?").bind(kwant_id).fetch_one(&mut *tx).await?;
        // The notes as Undo left them count as seen: the next night doesn't tidy them again
        // unless the bot changes something
        sqlx::query("UPDATE memory_tidy_runs SET status = 'undone', undone_at = ?1, seen_at = ?1, seen_count = ?2 WHERE id = ?3")
            .bind(now)
            .bind(left)
            .bind(run_id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        self.memory_tidy_run(kwant_id, run_id).await.map_err(|e| UndoError::Db(e.to_string()))?.ok_or(UndoError::NotFound)
    }
}

#[allow(clippy::too_many_arguments)]
async fn insert_run(
    conn: &mut SqliteConnection,
    kwant_id: &str,
    trigger: &str,
    status: &str,
    error: Option<&str>,
    before: i64,
    after_count: i64,
    snapshot: &str,
    after: &str,
    changes: &str,
    started_at: DateTime<Utc>,
    finished_at: DateTime<Utc>,
) -> Result<Run, sqlx::Error> {
    let id = format!("mt_{}", uuid::Uuid::new_v4().simple());
    insert_run_with_id(conn, &id, kwant_id, trigger, status, error, before, after_count, snapshot, after, changes, started_at, finished_at).await
}

#[allow(clippy::too_many_arguments)]
async fn insert_run_with_id(
    conn: &mut SqliteConnection,
    id: &str,
    kwant_id: &str,
    trigger: &str,
    status: &str,
    error: Option<&str>,
    before: i64,
    after_count: i64,
    snapshot: &str,
    after: &str,
    changes: &str,
    started_at: DateTime<Utc>,
    finished_at: DateTime<Utc>,
) -> Result<Run, sqlx::Error> {
    let finished = finished_at.max(started_at);
    // What the tidy saw last (for "nothing new since"): a failed run read nothing it acted on
    let seen = (status != "failed").then_some(finished);
    sqlx::query(
        "INSERT INTO memory_tidy_runs (id, kwant_id, trigger, status, error, memories_before, memories_after, snapshot, after, changes, \
         started_at, finished_at, seen_at, seen_count) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(kwant_id)
    .bind(trigger)
    .bind(status)
    .bind(error)
    .bind(before)
    .bind(after_count)
    .bind(snapshot)
    .bind(after)
    .bind(changes)
    .bind(started_at)
    .bind(finished)
    .bind(seen)
    .bind(seen.map(|_| after_count))
    .execute(&mut *conn)
    .await?;
    // Each run holds a full snapshot: keep the newest few
    sqlx::query(
        "DELETE FROM memory_tidy_runs WHERE kwant_id = ?1 AND id NOT IN \
         (SELECT id FROM memory_tidy_runs WHERE kwant_id = ?1 ORDER BY started_at DESC, rowid DESC LIMIT ?2)",
    )
    .bind(kwant_id)
    .bind(RUNS_KEPT)
    .execute(&mut *conn)
    .await?;
    Ok(Run {
        id: id.to_string(),
        kwant_id: kwant_id.to_string(),
        trigger: trigger.to_string(),
        status: status.to_string(),
        error: error.map(String::from),
        memories_before: before,
        memories_after: after_count,
        changes: changes.to_string(),
        started_at,
        finished_at: finished,
        undone_at: None,
    })
}

/// Pulls the plan out of the model's reply: the whole reply, or the first `{` to the last `}`
/// (a model that wraps it in a sentence or a code fence). `None` when no plan parses.
pub fn parse_plan(reply: &str) -> Option<Plan> {
    let t = reply.trim();
    if let Ok(p) = serde_json::from_str::<Plan>(t) {
        return Some(p);
    }
    let (start, end) = (t.find('{')?, t.rfind('}')?);
    (start < end).then(|| serde_json::from_str::<Plan>(&t[start..=end]).ok()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plan_parses_bare_or_wrapped() {
        let bare = r#"{"merge":[{"ids":["a","b"],"text":"t"}],"drop":[{"id":"c","why":"done"}],"disagree":[]}"#;
        let p = parse_plan(bare).unwrap();
        assert_eq!(p.merge[0].ids, ["a", "b"]);
        assert_eq!(p.drop[0].why, "done");
        assert_eq!(parse_plan(&format!("Here is the plan:\n```json\n{bare}\n```")), Some(p));
        assert_eq!(parse_plan("{}"), Some(Plan::default()));
        assert_eq!(parse_plan("no plan today"), None);
        assert_eq!(parse_plan(r#"{"merge": "everything"}"#), None);
    }

    #[test]
    fn a_reason_is_one_short_line() {
        assert_eq!(clean_why(" two\nlines\t"), "two lines");
        assert_eq!(clean_why(&"x".repeat(500)).chars().count(), WHY_CHARS);
    }

    #[test]
    fn an_undo_refusal_names_its_note_only_when_it_is_about_one() {
        let changed = UndoError::ChangedSince { id: "mem_a".into(), text: "t".into(), removed: false };
        let removed = UndoError::ChangedSince { id: "mem_b".into(), text: "t".into(), removed: true };
        assert_eq!(changed.note_id(), Some("mem_a"));
        assert_eq!(removed.note_id(), Some("mem_b"));
        assert_eq!(UndoError::IdTaken("mem_c".into()).note_id(), Some("mem_c"));
        for none in [UndoError::NotFound, UndoError::NotApplied("undone".into()), UndoError::TooMany { now: 99, back: 2 }, UndoError::Db("x".into())] {
            assert_eq!(none.note_id(), None, "{none:?}");
        }
    }
}
