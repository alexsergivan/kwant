//! Moving a space to another kwant (away P1a, server side): the rows a `kwant.move/1` archive
//! carries, read out of one database and written into another under fresh ids, and the pause a
//! moved space keeps on the computer it left.
//!
//! What moves: the space's bots (settings, scope and memory), teams, channels (no tokens: those
//! live in the vault), skills (the space's and its bots'), routines (schedule, time zone and next
//! run exactly as stored), threads and messages. Every row is read column by column and written
//! back as stored, so timestamps and schedules are byte-for-byte the same; only ids and the
//! references between them change. Text goes through [`crate::import::scrub`] on the way out, so
//! nothing shaped like a key leaves this computer. Keys, tokens, OAuth grants and passwords never
//! move: the archive names them in `left_behind.keys`, and every other table holding rows of the
//! space is listed in `left_behind.tables` with its row count.
//!
//! Life (kwant Life S16, spec §13.5c) moves too: settings, sources, signals, Moments with their
//! facts, steps and receipts, and per-kind preferences. Sources arrive off, asking to be
//! reconnected (their secrets stay in the vault and are named in `left_behind.keys`), receipts
//! arrive not undoable, and `parked` Moments (a precise place, short-lived) never leave.

use super::spaces::SpaceId;
use super::{Database, DbError};
use crate::import::scrub::{scrub_text, REDACTED};
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sqlx::sqlite::SqliteRow;
use sqlx::{Column, Row, TypeInfo, ValueRef};
use std::collections::{BTreeMap, HashMap, HashSet};

pub const MOVE_FORMAT: &str = "kwant.move/1";
pub const MOVE_FORMAT_PREFIX: &str = "kwant.move/";
pub const MOVE_FORMAT_VERSION: u32 = 1;

/// One row as the archive carries it: column name to value. INTEGER is a JSON integer, REAL a
/// number, TEXT a string, NULL null and BLOB `{"$blob": "<base64>"}`.
pub type RowMap = Map<String, Value>;

/// The tables a move carries, in the order an import writes them (each after what it points to).
pub const MOVED_TABLES: [&str; 18] = [
    "kwants",
    "kwant_scope",
    "kwant_memories",
    "channels",
    "teams",
    "skills",
    "threads",
    "messages",
    "routines",
    "life_spaces",
    "life_sources",
    "life_signals",
    "life_moments",
    "life_facts",
    "life_steps",
    "life_receipts",
    "life_kind_prefs",
    // kwant Life About you (onboarding G1b). Its ledger mirror doesn't move: the import rebuilds it
    "life_about",
];

const BOTS: &str = "SELECT id FROM kwants WHERE space_id = ?1";
/// The space's Moments a move carries: every kind but `parked`.
const LIFE_MOMENTS: &str = "SELECT id FROM life_moments WHERE space_id = ?1 AND kind <> 'parked'";
/// The space's signals a move carries: those of a source it carries, and not of a `parked` Moment.
const LIFE_SIGNALS: &str = "SELECT id FROM life_signals WHERE space_id = ?1 \
    AND source_id IN (SELECT id FROM life_sources WHERE space_id = ?1) \
    AND (moment_id IS NULL OR moment_id NOT IN (SELECT id FROM life_moments WHERE space_id = ?1 AND kind = 'parked'))";
/// Life source kinds whose secret (a calendar or contacts link, a mailbox password) is in the vault.
const LIFE_SECRET_KINDS: [(&str, &str); 3] = [("ics", "Life calendar link"), ("vcard", "Life contacts link"), ("mailbox", "Life mailbox password")];

/// Which rows of `table` belong to the space `?1`.
fn owned_where(table: &str) -> Option<String> {
    Some(match table {
        "kwants" | "channels" | "teams" | "routines" => "space_id = ?1".to_string(),
        "kwant_scope" | "kwant_memories" | "threads" => format!("kwant_id IN ({BOTS})"),
        "skills" => format!("space_id = ?1 OR kwant_id IN ({BOTS})"),
        "messages" => format!(
            "channel_id IN (SELECT id FROM channels WHERE space_id = ?1) OR direct_kwant_id IN ({BOTS}) \
             OR thread_id IN (SELECT id FROM threads WHERE kwant_id IN ({BOTS}))"
        ),
        "life_spaces" | "life_sources" | "life_kind_prefs" | "life_about" => "space_id = ?1".to_string(),
        "life_moments" => format!("id IN ({LIFE_MOMENTS})"),
        "life_signals" => format!("id IN ({LIFE_SIGNALS})"),
        // Only rows whose Moment (and fact's signal) the archive carries, so it always hangs together
        "life_facts" => format!("space_id = ?1 AND moment_id IN ({LIFE_MOMENTS}) AND signal_id IN ({LIFE_SIGNALS})"),
        "life_steps" | "life_receipts" => format!("space_id = ?1 AND moment_id IN ({LIFE_MOMENTS})"),
        _ => return None,
    })
}

/// What a move carries, counted the same way on both ends. `files` and `file_bytes` are the
/// space's files (see `server::space_move`); the rest are rows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    pub bots: i64,
    pub threads: i64,
    pub messages: i64,
    pub memories: i64,
    pub routines: i64,
    pub skills: i64,
    pub teams: i64,
    pub channels: i64,
    pub files: i64,
    pub file_bytes: i64,
    /// Life Moments (S16). Absent in archives from before it, which carry none.
    #[serde(default)]
    pub life_moments: i64,
}

impl Counts {
    /// The row counts match (files aside).
    pub fn same_rows(&self, other: &Counts) -> bool {
        Counts { files: 0, file_bytes: 0, ..*self } == Counts { files: 0, file_bytes: 0, ..*other }
    }
}

/// A key the move did not carry, by name only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyName {
    pub kind: String,
    pub name: String,
}

/// A team folder the move did not carry, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderLeft {
    pub team: String,
    pub path: String,
    pub why: String,
}

/// Everything of the space that stays on this computer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeftBehind {
    pub keys: Vec<KeyName>,
    /// Every other table with rows of the space, and how many.
    pub tables: BTreeMap<String, i64>,
    pub folders: Vec<FolderLeft>,
    /// Files skipped because their name says they hold a secret (`.env`, `id_rsa`, …), relative
    /// to the space's folder.
    pub files: Vec<String>,
}

/// Where a moved space runs now. While a move job holds the space (away P1b), `server_space_id`
/// is empty: the space is moving to `server_url` and behaves as moved until the job ends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MovedTo {
    pub server_url: String,
    pub server_space_id: String,
    pub moved_at: String,
}

impl MovedTo {
    /// Held by a move job that hasn't finished: not moved yet, but nothing new starts here.
    pub fn is_moving(&self) -> bool {
        self.server_space_id.is_empty()
    }
}

/// How a space on this kwant came in by a move (the latest `in` row).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MovedIn {
    pub moved_at: String,
    pub source_version: String,
    pub source_space_id: String,
}

/// Why an archive could not come in.
#[derive(Debug)]
pub enum MoveInError {
    /// A space with that name exists here.
    NameClash,
    /// The archive's rows don't hang together (a reference to a row it doesn't carry, …).
    BadArchive(String),
    Db(DbError),
}

impl From<DbError> for MoveInError {
    fn from(e: DbError) -> Self {
        MoveInError::Db(e)
    }
}

impl From<sqlx::Error> for MoveInError {
    fn from(e: sqlx::Error) -> Self {
        MoveInError::Db(DbError::Sqlx(e))
    }
}

/// The ids an import gives the space and every row it writes, made before anything is written,
/// so the files can be laid out under the new bot ids first.
#[derive(Debug, Clone)]
pub struct IdPlan {
    pub space: SpaceId,
    /// Old id to new id, for every row id the archive carries (bots, channels, teams, …).
    pub ids: HashMap<String, String>,
    /// Old bot id to new bot id.
    pub kwants: HashMap<String, String>,
}

/// The space row an import makes.
#[derive(Debug, Clone)]
pub struct NewMovedSpace {
    pub name: String,
    pub icon: String,
    pub color: Option<String>,
    pub approvals: String,
    /// The person chose `approvals` on the kwant it came from (written as `approval_modes.chosen`).
    pub approvals_chosen: bool,
    pub source_space_id: String,
    pub source_version: String,
    pub exported_at: String,
    pub counts: Counts,
}

/// A saved account a sealed move carries (away P1c): the row, its key and a Custom API endpoint.
#[derive(Clone, Serialize, Deserialize)]
pub struct SealedAccount {
    /// Its id on the kwant it came from (bots pinned to it are pinned to the new one).
    pub id: String,
    pub engine: String,
    pub name: String,
    pub kind: String,
    pub priority: i64,
    pub enabled: bool,
    pub is_default: bool,
    #[serde(default)]
    pub endpoint: Option<SealedEndpoint>,
    #[serde(default)]
    pub api_key: Option<String>,
}

impl Drop for SealedAccount {
    fn drop(&mut self) {
        if let Some(k) = self.api_key.as_mut() {
            zeroize::Zeroize::zeroize(k);
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct SealedEndpoint {
    pub protocol: String,
    pub base_url: String,
    #[serde(default)]
    pub model: Option<String>,
}

/// A connection (MCP server) a sealed move carries, settings and headers included.
#[derive(Clone, Serialize, Deserialize)]
pub struct SealedConnection {
    pub id: String,
    pub name: String,
    pub transport: String,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    pub enabled: bool,
    pub timeout_secs: i64,
}

impl Drop for SealedConnection {
    fn drop(&mut self) {
        for v in self.env.values_mut().chain(self.headers.values_mut()) {
            zeroize::Zeroize::zeroize(v);
        }
    }
}

/// The [`KeyName::kind`] of an AI account's key.
pub const ACCOUNT_KEY: &str = "account key";

/// What a sealed move carries inside its box (away P1c). `covers` names the keys it holds,
/// exactly as `left_behind.keys` names them. Its `Debug` shows counts only.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct SealedKeys {
    pub accounts: Vec<SealedAccount>,
    pub connections: Vec<SealedConnection>,
    pub covers: Vec<KeyName>,
}

impl std::fmt::Debug for SealedKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SealedKeys")
            .field("accounts", &self.accounts.len())
            .field("connections", &self.connections.len())
            .field("covers", &self.covers.len())
            .finish()
    }
}

/// Account kinds whose key a sealed move carries. `system` and `cli_home` accounts are this
/// computer's own sign-ins, and stay.
const SEALED_ACCOUNT_KINDS: [&str; 2] = ["api_key", "custom_api"];

/// Fresh ids for every row in `rows` (tables in [`MOVED_TABLES`]). A duplicate id, or a row
/// without one where the table has ids, is a bad archive.
pub fn plan_ids(rows: &BTreeMap<String, Vec<RowMap>>) -> Result<IdPlan, String> {
    let mut ids = HashMap::new();
    let mut kwants = HashMap::new();
    for table in MOVED_TABLES {
        if table == "kwant_scope" {
            continue;
        }
        for row in rows.get(table).map(Vec::as_slice).unwrap_or_default() {
            let Some(old) = row.get("id").and_then(Value::as_str) else {
                return Err(format!("a row of {table} has no id"));
            };
            let new = uuid::Uuid::new_v4().to_string();
            if ids.insert(old.to_string(), new.clone()).is_some() {
                return Err(format!("the id {old} comes twice"));
            }
            if table == "kwants" {
                kwants.insert(old.to_string(), new);
            }
        }
    }
    Ok(IdPlan { space: SpaceId::new(format!("spc_{}", uuid::Uuid::new_v4().simple())), ids, kwants })
}

/// One row read column by column, every value as stored.
fn row_json(row: &SqliteRow) -> Result<RowMap, sqlx::Error> {
    let mut out = Map::new();
    for col in row.columns() {
        let i = col.ordinal();
        let kind = {
            let raw = row.try_get_raw(i)?;
            if raw.is_null() {
                None
            } else {
                Some(raw.type_info().name().to_string())
            }
        };
        let v = match kind.as_deref() {
            None => Value::Null,
            Some("INTEGER") => Value::from(row.try_get_unchecked::<i64, _>(i)?),
            Some("REAL") => serde_json::Number::from_f64(row.try_get_unchecked::<f64, _>(i)?).map(Value::Number).unwrap_or(Value::Null),
            Some("BLOB") => {
                let b: Vec<u8> = row.try_get_unchecked(i)?;
                let mut m = Map::new();
                m.insert("$blob".into(), Value::String(base64::engine::general_purpose::STANDARD.encode(b)));
                Value::Object(m)
            }
            Some(_) => Value::String(row.try_get_unchecked::<String, _>(i)?),
        };
        out.insert(col.name().to_string(), v);
    }
    Ok(out)
}

/// Columns whose text is an id, a time or a schedule: never scrubbed, so they stay exact.
fn exact_column(col: &str) -> bool {
    col == "id"
        || col.ends_with("_id")
        || col.ends_with("_at")
        || matches!(
            col,
            "member_kwants" | "schedule" | "forked_from_context" | "proposed_by" | "sender_id" | "created_by" | "last_ran_on" | "prep_bot"
        )
}

/// A JSON key whose string value is a secret.
fn secret_key(k: &str) -> bool {
    let k = k.to_ascii_lowercase();
    const WORDS: [&str; 10] =
        ["apikey", "api_key", "api-key", "secret", "password", "passwd", "authorization", "credential", "private_key", "bearer"];
    WORDS.iter().any(|w| k.contains(w)) || k == "token" || k.ends_with("_token") || k.ends_with("-token")
}

/// A name that says everything under it is secret: [`secret_key`], and the plurals and spellings
/// that say so for a list or an object (`tokens`, `accessTokens`, `pwd`).
fn secret_group(k: &str) -> bool {
    let k = k.to_ascii_lowercase();
    let one = k.strip_suffix('s').unwrap_or(&k);
    secret_key(&k) || ["token", "pwd", "passphrase"].iter().any(|w| one.ends_with(w))
}

/// Fields that only say what an entry is. Under a secret name their text is looked at like any
/// other, so an entry can still be recognised.
fn describes(k: &str) -> bool {
    ["name", "label", "title", "kind", "type", "description", "reason"].iter().any(|w| k.eq_ignore_ascii_case(w))
}

/// Shorter strings under a secret name stay: `on`, `Bearer`, `read`.
const SECRET_MIN: usize = 8;

/// Stands in for a removed key while a text is looked at twice, so the second look doesn't take
/// `password: [removed key]` for another secret.
const HELD: &str = "<\u{E000}>";

/// The same for a key that held the letters `aws` or `secret`: they still count for what comes after it.
const HELD_AWS: &str = "<\u{E000}aws";

/// A name whose value is a password even as a bare number. Never a count: those end in `tokens`.
fn numeric_password(k: &str) -> bool {
    let k = k.to_ascii_lowercase();
    ["password", "passwd", "pwd", "passphrase", "secret"].iter().any(|w| k.ends_with(w))
}

/// Whether a private key starts in `line` and goes on in the next one.
fn key_block_opens(line: &str) -> bool {
    line.rfind("-----BEGIN ").is_some_and(|i| line[i..].contains("PRIVATE KEY-----") && !line[i..].contains("-----END "))
}

/// Whether `text` can be lines of a private key, up to its END line: base64, a blank line, or one of
/// the headers an encrypted key starts with.
fn key_lines(text: &str) -> bool {
    let body = text.split("-----END ").next().unwrap_or_default();
    body.lines().map(str::trim).all(|l| {
        l.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
            || l.starts_with("Proc-Type:")
            || l.starts_with("DEK-Info:")
            || l == REDACTED
    })
}

/// How far back a mention of AWS still makes a bare 40-character key a secret.
const AWS_NEAR: usize = 80;

/// How often `text` mentions AWS or a secret.
fn aws_mentions(text: &str) -> usize {
    let t = text.to_ascii_lowercase();
    t.matches("aws").count() + t.matches("secret").count()
}

/// Scrubs parsed JSON one string at a time, so what is removed never takes a number, a quote or the
/// next field with it.
#[derive(Default)]
struct JsonScrub {
    /// Bytes since AWS or a secret was last mentioned: a bare AWS key only shows by its neighbour.
    /// Strings that were hidden aren't counted.
    since_aws: Option<usize>,
    /// The last few bytes before the current string: a mention may go on from one string to the next.
    tail: String,
    removed: usize,
    /// Fields under a secret name were dropped, however many.
    dropped: bool,
    /// A private key has begun and its END line hasn't come yet. It may go on in the next field or row.
    in_key: bool,
}

impl JsonScrub {
    /// `name` is the key `v` sits under; a list's items sit under the list's key. `secret`: a name
    /// above says that everything here is.
    fn value(&mut self, name: Option<&str>, secret: bool, v: &mut Value) {
        match v {
            Value::String(s) => *s = self.string(name, secret, s),
            Value::Array(items) => {
                // A private key kept as a list of lines goes up to its END line, or to the end of the list
                let mut in_list = false;
                for x in items {
                    let opens = x.as_str().is_some_and(key_block_opens);
                    match x {
                        Value::String(s) if in_list => {
                            in_list = !s.contains("-----END ");
                            self.in_key = in_list && key_lines(s);
                            *s = self.hide(s);
                        }
                        _ => self.value(name, secret, x),
                    }
                    in_list |= opens;
                }
            }
            Value::Object(m) => {
                for (k, mut val) in std::mem::take(m) {
                    // Narrower than `import::scrub::drop_secret_fields`, which would also drop counters
                    // such as `tokens_used` and whole `env` objects a message's meta can carry harmlessly
                    if let Some(s) = val.as_str().filter(|s| secret_key(&k) && s.len() >= SECRET_MIN) {
                        self.follow_key(Some(&k), s);
                        self.dropped = true;
                        continue;
                    }
                    let secret = secret_group(&k) || (secret && !(val.is_string() && describes(&k)));
                    let k = self.text(None, &k);
                    self.value(Some(&k), secret, &mut val);
                    m.insert(k, val);
                }
            }
            Value::Number(n) if name.is_some_and(numeric_password) && n.to_string().len() >= 8 => {
                *v = Value::String(REDACTED.into());
                self.removed += 1;
            }
            _ => {}
        }
    }

    fn string(&mut self, name: Option<&str>, secret: bool, s: &str) -> String {
        let key_line = self.follow_key(name, s);
        if key_line || (secret && s.len() >= SECRET_MIN) {
            self.pass(s, true);
            return self.hide(s);
        }
        self.text(name, s)
    }

    /// Keeps track of a private key split over strings. Whether `s` is one of its lines. A string that
    /// can't be ends it, so a key without an END line never takes the rest along; only a field that
    /// says what its row is may stand in between.
    fn follow_key(&mut self, name: Option<&str>, s: &str) -> bool {
        let line = self.in_key && key_lines(s);
        if line {
            self.in_key = !s.contains("-----END ");
        } else if !name.is_some_and(|n| describes(n) || n.eq_ignore_ascii_case("id")) {
            self.in_key = false;
        }
        self.in_key |= key_block_opens(s);
        line && !s.trim().is_empty()
    }

    /// Hides a whole string.
    fn hide(&mut self, s: &str) -> String {
        if s != REDACTED {
            self.removed += 1;
        }
        REDACTED.into()
    }

    /// Notes what `s` means for the strings after it: whether AWS was mentioned, and how far back.
    fn pass(&mut self, s: &str, hidden: bool) {
        let room = if hidden { 0 } else { s.len() };
        let text = std::mem::take(&mut self.tail) + &s.to_ascii_lowercase();
        let here = ["aws", "secret"].iter().filter_map(|w| text.rfind(w)).max();
        let here = here.map(|at| if hidden { 0 } else { text.len() - at });
        self.since_aws = here.into_iter().chain(self.since_aws.map(|n| n + room)).min();
        // One byte less than "secret"
        let mut cut = text.len().saturating_sub(5);
        while !text.is_char_boundary(cut) {
            cut += 1;
        }
        self.tail = text[cut..].to_string();
    }

    /// One string, looked at twice: as it is written in the JSON, after its own key (`"pwd":"…"`),
    /// and then as what it says, which may be JSON itself.
    fn text(&mut self, name: Option<&str>, s: &str) -> String {
        let quoted = |s: &str| Value::from(s).to_string();
        let written = quoted(&s.replace(REDACTED, HELD));
        let near = if self.since_aws.is_some_and(|n| n <= AWS_NEAR) { "aws " } else { "" };

        let head = format!("{near}{}\"", name.map(|n| quoted(n) + ":").unwrap_or_default());
        // The space ends a value that has no quotes of its own; it may still take the closing quote
        let (seen, n) = scrub_text(&format!("{head}{} ", &written[1..]));
        let mut said = s.replace(REDACTED, HELD);
        if n > 0 {
            let body = seen.strip_prefix(&head).map(|b| b.strip_suffix("\" ").unwrap_or(b.trim_end()));
            said = body
                .and_then(|b| serde_json::from_str::<String>(&format!("\"{b}\"")).ok())
                .unwrap_or_else(|| REDACTED.into());
            let held = if aws_mentions(&said) < aws_mentions(s) { HELD_AWS } else { HELD };
            said = said.replace(REDACTED, held);
        }
        let (said, more) = scrub_value(&said);
        self.removed += n + more;
        let clean = if n + more == 0 { s.to_string() } else { said.replace(HELD, REDACTED).replace(HELD_AWS, REDACTED) };
        self.pass(s, n + more > 0);
        clean
    }
}

/// `text` with secret JSON fields dropped and key-shaped words replaced. How many were removed.
/// JSON stays JSON: only its strings are looked at, so a count such as `"budget_tokens":5000` stays.
pub fn scrub_value(text: &str) -> (String, usize) {
    let (raw, found) = scrub_text(text);
    let t = text.trim_start();
    if !(t.starts_with('{') || t.starts_with('[')) {
        return (raw, found);
    }
    let Ok(mut v) = serde_json::from_str::<Value>(text) else {
        return (raw, found);
    };
    let mut scrub = JsonScrub::default();
    scrub.value(None, false, &mut v);
    let removed = usize::from(scrub.dropped) + scrub.removed;
    // `found` alone is a count, or a key in a field written twice: parsing kept only the last one
    if removed == 0 && found == 0 {
        return (text.to_string(), 0);
    }
    (v.to_string(), removed)
}

fn scrub_row(row: &mut RowMap) -> usize {
    let mut removed = 0;
    for (col, v) in row.iter_mut() {
        // A routine's webhook secret hash never leaves in an export: the moved routine needs a new
        // webhook anyway (its id changes). Null, not a placeholder: continuity reads any non-null
        // value as "has a webhook".
        if col == "webhook_sha256" {
            if !v.is_null() {
                *v = Value::Null;
                removed += 1;
            }
            continue;
        }
        if exact_column(col) {
            continue;
        }
        if let Value::String(s) = v {
            let (clean, n) = scrub_value(s);
            if n > 0 {
                *s = clean;
                removed += n;
            }
        }
    }
    removed
}

/// Quotes an identifier read from `sqlite_master`.
fn ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

impl Database {
    async fn table_exists(&self, table: &str) -> Result<bool, DbError> {
        let row: Option<(i64,)> = sqlx::query_as("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?")
            .bind(table)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.is_some())
    }

    async fn columns_of(&self, table: &str) -> Result<Vec<String>, DbError> {
        let cols: Vec<(String,)> = sqlx::query_as("SELECT name FROM pragma_table_info(?)").bind(table).fetch_all(&self.pool).await?;
        Ok(cols.into_iter().map(|(c,)| c).collect())
    }

    /// The space's rows in every moved table, scrubbed, and how many secrets were removed. The
    /// scrubbing can take seconds in a large space, so it runs on a background thread, one table at a time.
    pub async fn move_rows(&self, space: &SpaceId) -> Result<(BTreeMap<String, Vec<RowMap>>, usize), DbError> {
        let mut out = BTreeMap::new();
        let mut removed = 0;
        for table in MOVED_TABLES {
            if !self.table_exists(table).await? {
                continue;
            }
            let Some(filter) = owned_where(table) else { continue };
            let rows = sqlx::query(&format!("SELECT * FROM {} WHERE {filter} ORDER BY rowid", ident(table)))
                .bind(space.as_str())
                .fetch_all(&self.pool)
                .await?;
            let mut list = rows.iter().map(row_json).collect::<Result<Vec<_>, _>>()?;
            drop(rows);
            let (list, n) = tokio::task::spawn_blocking(move || {
                let n = list.iter_mut().map(scrub_row).sum::<usize>();
                (list, n)
            })
            .await
            .map_err(|e| DbError::Io(e.into()))?;
            removed += n;
            out.insert(table.to_string(), list);
        }
        Ok((out, removed))
    }

    /// The space's row counts (files are counted on disk by the caller).
    pub async fn move_counts(&self, space: &SpaceId) -> Result<Counts, DbError> {
        let mut c = Counts::default();
        for (table, slot) in [
            ("kwants", &mut c.bots),
            ("threads", &mut c.threads),
            ("messages", &mut c.messages),
            ("kwant_memories", &mut c.memories),
            ("routines", &mut c.routines),
            ("skills", &mut c.skills),
            ("teams", &mut c.teams),
            ("channels", &mut c.channels),
            ("life_moments", &mut c.life_moments),
        ] {
            let Some(filter) = owned_where(table) else { continue };
            let (n,): (i64,) = sqlx::query_as(&format!("SELECT COUNT(*) FROM {table} WHERE {filter}"))
                .bind(space.as_str())
                .fetch_one(&self.pool)
                .await?;
            *slot = n;
        }
        Ok(c)
    }

    /// What of the space stays here: keys by name, and every other table with rows of the space.
    pub async fn move_left_behind(&self, space: &SpaceId) -> Result<LeftBehind, DbError> {
        let mut left = LeftBehind::default();
        let s = space.as_str();
        if self.table_exists("llm_profiles").await? {
            let rows: Vec<(String, String)> =
                sqlx::query_as("SELECT name, engine FROM llm_profiles WHERE space_id = ? AND kind IN ('api_key', 'custom_api') ORDER BY name")
                    .bind(s)
                    .fetch_all(&self.pool)
                    .await?;
            left.keys.extend(rows.into_iter().map(|(name, engine)| KeyName { kind: ACCOUNT_KEY.into(), name: format!("{name} ({engine})") }));
        }
        if self.table_exists("mcp_servers").await? {
            let rows: Vec<(String, String, String, String)> =
                sqlx::query_as("SELECT id, name, env, headers FROM mcp_servers WHERE space_id = ? ORDER BY name").bind(s).fetch_all(&self.pool).await?;
            let oauth = self.table_exists("mcp_oauth_tokens").await?;
            for (id, name, env, headers) in rows {
                for (kind, json) in [("connection setting", env), ("connection header", headers)] {
                    if let Ok(Value::Object(m)) = serde_json::from_str::<Value>(&json) {
                        left.keys.extend(m.keys().map(|k| KeyName { kind: kind.into(), name: format!("{name}: {k}") }));
                    }
                }
                if oauth {
                    let has: Option<(i64,)> =
                        sqlx::query_as("SELECT 1 FROM mcp_oauth_tokens WHERE server_id = ?").bind(&id).fetch_optional(&self.pool).await?;
                    if has.is_some() {
                        left.keys.push(KeyName { kind: "connection sign-in".into(), name });
                    }
                }
            }
        }
        if self.table_exists("telegram_links").await? {
            let row: Option<(Option<String>,)> =
                sqlx::query_as("SELECT bot_username FROM telegram_links WHERE space_id = ?").bind(s).fetch_optional(&self.pool).await?;
            if let Some((user,)) = row {
                left.keys.push(KeyName { kind: "Telegram bot token".into(), name: user.map(|u| format!("@{u}")).unwrap_or_else(|| "Telegram".into()) });
            }
        }
        if self.table_exists("dev_jira_sites").await? {
            let row: Option<(String,)> = sqlx::query_as("SELECT jira_url FROM dev_jira_sites WHERE space_id = ?").bind(s).fetch_optional(&self.pool).await?;
            if let Some((url,)) = row {
                left.keys.push(KeyName { kind: "Jira token".into(), name: url });
            }
        }
        // A Life source moves, its secret stays in the vault: named by the source's redacted label
        if self.table_exists("life_sources").await? {
            let rows: Vec<(String, String)> =
                sqlx::query_as("SELECT kind, label FROM life_sources WHERE space_id = ? ORDER BY label, id").bind(s).fetch_all(&self.pool).await?;
            for (kind, label) in rows {
                if let Some((_, what)) = LIFE_SECRET_KINDS.iter().find(|(k, _)| *k == kind) {
                    left.keys.push(KeyName { kind: (*what).into(), name: label });
                }
            }
        }

        // Every other table with rows of the space, found by its columns
        let tables: Vec<(String, Option<String>)> =
            sqlx::query_as("SELECT name, sql FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name")
                .fetch_all(&self.pool)
                .await?;
        let virtual_tables: Vec<String> = tables
            .iter()
            .filter(|(_, sql)| sql.as_deref().is_some_and(|q| q.trim_start().to_ascii_uppercase().starts_with("CREATE VIRTUAL")))
            .map(|(n, _)| n.clone())
            .collect();
        for (table, _) in &tables {
            if MOVED_TABLES.contains(&table.as_str())
                || table == "spaces"
                || table == "space_moves"
                // new-look-layers-counts: read markers aren't data; every channel arrives read
                || table == "channel_reads"
                // Life S16: nudge budget counters start over on the new kwant
                || table == "life_nudges"
                // Life S5: the reader's daily read counts start over too
                || table == "life_reads"
                // Life S4: a mailbox's already-read markers name the old source ids; the source
                // arrives off and is read afresh once reconnected
                || table == "life_mail_seen"
                || virtual_tables.iter().any(|v| table == v || table.starts_with(&format!("{v}_")))
            {
                continue;
            }
            let cols = self.columns_of(table).await?;
            let has = |c: &str| cols.iter().any(|x| x == c);
            let filter = if has("space_id") {
                "space_id = ?1".to_string()
            } else if has("kwant_id") {
                format!("kwant_id IN ({BOTS})")
            } else if has("channel_id") {
                "channel_id IN (SELECT id FROM channels WHERE space_id = ?1)".to_string()
            } else if has("routine_id") {
                "routine_id IN (SELECT id FROM routines WHERE space_id = ?1)".to_string()
            } else if has("thread_id") {
                format!("thread_id IN (SELECT id FROM threads WHERE kwant_id IN ({BOTS}))")
            } else if has("team_id") {
                "team_id IN (SELECT id FROM teams WHERE space_id = ?1)".to_string()
            } else if has("server_id") && table.starts_with("mcp_") {
                "server_id IN (SELECT id FROM mcp_servers WHERE space_id = ?1)".to_string()
            } else if has("profile_id") {
                "profile_id IN (SELECT id FROM llm_profiles WHERE space_id = ?1)".to_string()
            } else {
                continue;
            };
            let n: Result<(i64,), sqlx::Error> =
                sqlx::query_as(&format!("SELECT COUNT(*) FROM {} WHERE {filter}", ident(table))).bind(s).fetch_one(&self.pool).await;
            // A column of the same name but another type (rare) is skipped, never a failed export
            if let Ok((n,)) = n {
                if n > 0 {
                    left.tables.insert(table.clone(), n);
                }
            }
        }
        Ok(left)
    }

    /// The space's saved keys, for a sealed move (away P1c): its API key and Custom API accounts
    /// and its connections, with their values. Only for sealing: never logged, never answered.
    pub async fn move_sealable_keys(&self, space: &SpaceId) -> Result<SealedKeys, DbError> {
        let mut out = SealedKeys::default();
        let s = space.as_str();
        if self.table_exists("llm_profiles").await? {
            let rows: Vec<(String, String, String, String, i64, bool, bool)> = sqlx::query_as(
                "SELECT id, engine, name, kind, priority, enabled, is_default FROM llm_profiles
                 WHERE space_id = ? AND kind IN ('api_key', 'custom_api') ORDER BY name",
            )
            .bind(s)
            .fetch_all(&self.pool)
            .await?;
            for (id, engine, name, kind, priority, enabled, is_default) in rows {
                let api_key = self.get_profile_key(&id).await?.map(|k| k.0.clone());
                let endpoint = self
                    .get_profile_endpoint(&id)
                    .await?
                    .map(|e| SealedEndpoint { protocol: e.protocol, base_url: e.base_url, model: e.model });
                if api_key.is_some() {
                    out.covers.push(KeyName { kind: ACCOUNT_KEY.into(), name: format!("{name} ({engine})") });
                }
                out.accounts.push(SealedAccount { id, engine, name, kind, priority, enabled, is_default, endpoint, api_key });
            }
        }
        if self.table_exists("mcp_servers").await? {
            for m in self.list_mcp_servers(space).await? {
                for (kind, map) in [("connection setting", &m.env), ("connection header", &m.headers)] {
                    out.covers.extend(map.keys().map(|k| KeyName { kind: kind.into(), name: format!("{}: {k}", m.name) }));
                }
                out.connections.push(SealedConnection {
                    id: m.id.clone(),
                    name: m.name.clone(),
                    transport: m.transport.clone(),
                    command: m.command.clone(),
                    args: m.args.clone(),
                    url: m.url.clone(),
                    env: m.env.clone(),
                    headers: m.headers.clone(),
                    enabled: m.enabled,
                    timeout_secs: m.timeout_secs,
                });
            }
        }
        Ok(out)
    }

    /// Writes a moved space in one transaction: the space (with its own This machine accounts and
    /// approvals), every row under the ids in `plan`, and a record that a move made it. Nothing is
    /// left if any of it fails.
    pub async fn import_moved_space(
        &self,
        space: &NewMovedSpace,
        rows: &BTreeMap<String, Vec<RowMap>>,
        plan: &IdPlan,
    ) -> Result<(), MoveInError> {
        self.import_moved_space_with_keys(space, rows, plan, None).await.map(|_| ())
    }

    /// [`Self::import_moved_space`], and the keys a sealed move opened (away P1c): accounts and
    /// connections under new ids in the new space, bots pinned to a moved account pinned to the
    /// new one. The keys are written all or nothing inside the import's transaction: when any of
    /// them can't be written, none is and the space still comes in. `Ok(Some(why))` says so; `why`
    /// is a class for the log, never a value.
    pub async fn import_moved_space_with_keys(
        &self,
        space: &NewMovedSpace,
        rows: &BTreeMap<String, Vec<RowMap>>,
        plan: &IdPlan,
        keys: Option<&SealedKeys>,
    ) -> Result<Option<&'static str>, MoveInError> {
        let mut columns: HashMap<&str, HashSet<String>> = HashMap::new();
        for table in MOVED_TABLES {
            columns.insert(table, self.columns_of(table).await?.into_iter().collect());
        }
        let mut tx = self.begin_write().await?;
        let clash: Option<(String,)> =
            sqlx::query_as("SELECT id FROM spaces WHERE name = ? COLLATE NOCASE").bind(space.name.trim()).fetch_optional(&mut *tx).await?;
        if clash.is_some() {
            return Err(MoveInError::NameClash);
        }
        super::spaces::insert_space_rows(&mut tx, &plan.space, space.name.trim(), &space.icon, &space.color, true, &space.approvals).await?;
        if space.approvals_chosen {
            sqlx::query("UPDATE approval_modes SET chosen = 1 WHERE scope = 'space' AND id = ?")
                .bind(plan.space.as_str())
                .execute(&mut *tx)
                .await?;
        }
        sqlx::query(
            "INSERT INTO space_moves (id, space_id, direction, counts, source_space_id, source_version, exported_at, created_at)
             VALUES (?, ?, 'in', ?, ?, ?, ?, ?)",
        )
        .bind(uuid::Uuid::new_v4().to_string())
        .bind(plan.space.as_str())
        .bind(serde_json::to_string(&space.counts).map_err(DbError::from)?)
        .bind(&space.source_space_id)
        .bind(&space.source_version)
        .bind(&space.exported_at)
        .bind(chrono::Utc::now().to_rfc3339())
        .execute(&mut *tx)
        .await?;

        for table in MOVED_TABLES {
            let have = &columns[table];
            for row in rows.get(table).map(Vec::as_slice).unwrap_or_default() {
                let row = remap_row(table, row, plan)?;
                let cols: Vec<(&String, &Value)> = row.iter().filter(|(c, _)| have.contains(*c)).collect();
                if cols.is_empty() {
                    continue;
                }
                let names: Vec<String> = cols.iter().map(|(c, _)| ident(c)).collect();
                let marks = vec!["?"; cols.len()].join(", ");
                let sql = format!("INSERT INTO {} ({}) VALUES ({marks})", ident(table), names.join(", "));
                let mut q = sqlx::query(&sql);
                for (_, v) in cols {
                    q = match v {
                        Value::Null => q.bind(None::<String>),
                        Value::Bool(b) => q.bind(*b),
                        Value::Number(n) => match n.as_i64() {
                            Some(i) => q.bind(i),
                            None => q.bind(n.as_f64().unwrap_or_default()),
                        },
                        Value::String(s) => q.bind(s.clone()),
                        Value::Object(m) => match m.get("$blob").and_then(Value::as_str) {
                            Some(b) => q.bind(
                                base64::engine::general_purpose::STANDARD
                                    .decode(b)
                                    .map_err(|_| MoveInError::BadArchive(format!("a value in {table} isn't valid base64")))?,
                            ),
                            None => return Err(MoveInError::BadArchive(format!("a value in {table} isn't a column value"))),
                        },
                        Value::Array(_) => return Err(MoveInError::BadArchive(format!("a value in {table} isn't a column value"))),
                    };
                }
                q.execute(&mut *tx).await.map_err(|e| match &e {
                    sqlx::Error::Database(d)
                        if d.is_unique_violation()
                            || d.is_foreign_key_violation()
                            || d.is_check_violation()
                            || d.code().as_deref() == Some(SQLITE_CONSTRAINT_TRIGGER) =>
                    {
                        MoveInError::BadArchive(format!("a row of {table} doesn't fit: {}", d.message()))
                    }
                    _ => MoveInError::Db(DbError::Sqlx(e)),
                })?;
            }
        }
        // About you's ledger mirror: one new space fact per carried row, in this transaction
        if rows.get("life_about").is_some_and(|r| !r.is_empty()) {
            Database::life_about_rebuild_in(&mut tx, plan.space.as_str()).await.map_err(DbError::from)?;
        }
        let mut refused = None;
        if let Some(keys) = keys {
            sqlx::query("SAVEPOINT move_keys").execute(&mut *tx).await?;
            match write_sealed_keys(&mut tx, rows, plan, keys).await {
                Ok(()) => {
                    sqlx::query("RELEASE move_keys").execute(&mut *tx).await?;
                }
                Err(why) => {
                    sqlx::query("ROLLBACK TO move_keys").execute(&mut *tx).await?;
                    sqlx::query("RELEASE move_keys").execute(&mut *tx).await?;
                    refused = Some(why);
                }
            }
        }
        tx.commit().await?;
        Ok(refused)
    }

    /// The narrowest delete, for a half copy a move left: only a space a move import made, and
    /// only while its rows are still what the import wrote (nothing ran there since). Returns
    /// `Ok(false)` when it isn't such a space; `Conflict` when it has been used.
    pub async fn delete_moved_in_space(&self, space: &SpaceId) -> Result<bool, DbError> {
        let rec: Option<(String,)> = sqlx::query_as("SELECT counts FROM space_moves WHERE space_id = ? AND direction = 'in'")
            .bind(space.as_str())
            .fetch_optional(&self.pool)
            .await?;
        let Some((counts,)) = rec else { return Ok(false) };
        let imported: Counts = serde_json::from_str(&counts)?;
        if !self.move_counts(space).await?.same_rows(&imported) {
            return Err(DbError::Conflict("this space has been used since it came in, so it isn't deleted".into()));
        }
        let s = space.as_str();
        let runs: Option<(i64,)> =
            sqlx::query_as("SELECT 1 FROM routine_runs WHERE routine_id IN (SELECT id FROM routines WHERE space_id = ?) LIMIT 1")
                .bind(s)
                .fetch_optional(&self.pool)
                .await?;
        if runs.is_some() {
            return Err(DbError::Conflict("this space's routines have run since it came in, so it isn't deleted".into()));
        }
        let bots: Vec<(String,)> = sqlx::query_as(BOTS).bind(s).fetch_all(&self.pool).await?;
        // Accounts and connections a sealed move brought (away P1c), and what hangs off them.
        // `foreign_keys` is set on one pooled connection only, so nothing is left to a cascade
        const PROFILES: &str = "SELECT id FROM llm_profiles WHERE space_id = ?1";
        const SERVERS: &str = "SELECT id FROM mcp_servers WHERE space_id = ?1";
        let mut owned: Vec<String> = Vec::new();
        for table in ["llm_profile_secrets", "llm_profile_state", "llm_profile_endpoints"] {
            if self.table_exists(table).await? {
                owned.push(format!("DELETE FROM {table} WHERE profile_id IN ({PROFILES})"));
            }
        }
        for table in ["kwant_mcp_disabled", "kwant_mcp_servers", "mcp_oauth_tokens", "mcp_oauth_clients", "mcp_server_facts", "mcp_servers"] {
            if self.table_exists(table).await? {
                owned.push(if table == "mcp_servers" {
                    "DELETE FROM mcp_servers WHERE space_id = ?1".into()
                } else {
                    format!("DELETE FROM {table} WHERE server_id IN ({SERVERS})")
                });
            }
        }
        // Life rows (S16), each before what it points at
        let mut life: Vec<String> = Vec::new();
        for table in ["life_mail_seen", "life_reads", "life_nudges", "life_receipts", "life_steps", "life_facts", "life_signals", "life_moments", "life_sources", "life_kind_prefs", "life_about", "life_spaces"] {
            if self.table_exists(table).await? {
                life.push(format!("DELETE FROM {table} WHERE space_id = ?1"));
            }
        }
        let mut tx = self.begin_write().await?;
        for sql in &life {
            sqlx::query(sql).bind(s).execute(&mut *tx).await?;
        }
        // What the hunt for loose ends wrote about its unanswered chats: it needs no new message, so
        // the check above doesn't see it
        for (k,) in &bots {
            super::deleted_chats::forget_bots_chats(&mut tx, k).await?;
        }
        for sql in [
            &format!("DELETE FROM messages WHERE {}", owned_where("messages").unwrap_or_default()),
            &format!("DELETE FROM threads WHERE {}", owned_where("threads").unwrap_or_default()),
            "DELETE FROM routines WHERE space_id = ?1",
            &format!("DELETE FROM skills WHERE {}", owned_where("skills").unwrap_or_default()),
            &format!("DELETE FROM kwant_memories WHERE {}", owned_where("kwant_memories").unwrap_or_default()),
            &format!("DELETE FROM kwant_scope WHERE {}", owned_where("kwant_scope").unwrap_or_default()),
            "DELETE FROM teams WHERE space_id = ?1",
            "DELETE FROM channels WHERE space_id = ?1",
        ] {
            sqlx::query(sql).bind(s).execute(&mut *tx).await?;
        }
        for (k,) in &bots {
            for sql in super::truth_ledger::PURGE_BOT_FACTS {
                sqlx::query(sql).bind(k).execute(&mut *tx).await?;
            }
        }
        // About you's mirror facts (onboarding G1b), with their history, evidence and disputes
        super::life_about::purge_in(&mut tx, s, None).await?;
        for sql in &owned {
            sqlx::query(sql).bind(s).execute(&mut *tx).await?;
        }
        for sql in [
            "DELETE FROM kwants WHERE space_id = ?1",
            "DELETE FROM llm_profiles WHERE space_id = ?1",
            "DELETE FROM approval_modes WHERE scope = 'space' AND id = ?1",
            "DELETE FROM space_moves WHERE space_id = ?1",
            "DELETE FROM spaces WHERE id = ?1",
        ] {
            sqlx::query(sql).bind(s).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok(true)
    }

    /// Records that an archive of the space was made, with what it carried.
    pub async fn record_move_out(&self, space: &SpaceId, counts: &Counts, exported_at: &str) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO space_moves (id, space_id, direction, counts, source_space_id, source_version, exported_at, created_at)
             VALUES (?, ?, 'out', ?, ?, ?, ?, ?)",
        )
        .bind(uuid::Uuid::new_v4().to_string())
        .bind(space.as_str())
        .bind(serde_json::to_string(counts)?)
        .bind(space.as_str())
        .bind(env!("CARGO_PKG_VERSION"))
        .bind(exported_at)
        .bind(chrono::Utc::now().to_rfc3339())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// What the latest archive of the space carried.
    pub async fn last_move_out(&self, space: &SpaceId) -> Result<Option<Counts>, DbError> {
        let row: Option<(String,)> = sqlx::query_as(
            "SELECT counts FROM space_moves WHERE space_id = ? AND direction = 'out' ORDER BY created_at DESC, rowid DESC LIMIT 1",
        )
        .bind(space.as_str())
        .fetch_optional(&self.pool)
        .await?;
        Ok(match row {
            Some((c,)) => Some(serde_json::from_str(&c)?),
            None => None,
        })
    }

    /// Where the space runs now, if it was moved away. `None` on a database without spaces.
    pub async fn space_moved_to(&self, space: &SpaceId) -> Result<Option<MovedTo>, DbError> {
        let row: Option<(Option<String>, Option<String>, Option<String>)> =
            sqlx::query_as("SELECT moved_to, moved_space_id, moved_at FROM spaces WHERE id = ?")
                .bind(space.as_str())
                .fetch_optional(&self.pool)
                .await?;
        Ok(match row {
            Some((Some(server_url), server_space_id, moved_at)) => Some(MovedTo {
                server_url,
                server_space_id: server_space_id.unwrap_or_default(),
                moved_at: moved_at.unwrap_or_default(),
            }),
            _ => None,
        })
    }

    /// Pauses the space here: it runs on `server_url` now.
    pub async fn set_space_moved(&self, space: &SpaceId, server_url: &str, server_space_id: &str) -> Result<(), DbError> {
        sqlx::query("UPDATE spaces SET moved_to = ?, moved_space_id = ?, moved_at = ? WHERE id = ?")
            .bind(server_url)
            .bind(server_space_id)
            .bind(chrono::Utc::now().to_rfc3339())
            .bind(space.as_str())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Lifts the pause. Whether the space was moved.
    pub async fn clear_space_moved(&self, space: &SpaceId) -> Result<bool, DbError> {
        let r = sqlx::query("UPDATE spaces SET moved_to = NULL, moved_space_id = NULL, moved_at = NULL WHERE id = ? AND moved_to IS NOT NULL")
            .bind(space.as_str())
            .execute(&self.pool)
            .await?;
        Ok(r.rows_affected() > 0)
    }

    /// Clears the next run of every routine in the space whose slot already passed, so the space
    /// coming back (a move back, or a move job's hold lifted) starts from its next slot instead of
    /// running late what ran on the server or never ran anywhere; as `restore_space` does for an
    /// archive. A slot still ahead is kept. How many were cleared.
    pub async fn drop_missed_slots(&self, space: &SpaceId, now: chrono::DateTime<chrono::Utc>) -> Result<u64, DbError> {
        let r = sqlx::query("UPDATE routines SET next_run_at = NULL WHERE space_id = ? AND next_run_at IS NOT NULL AND next_run_at <= ?")
            .bind(space.as_str())
            .bind(now)
            .execute(&self.pool)
            .await?;
        Ok(r.rows_affected())
    }

    /// Away P1b: holds the space for a move job to `server_url` (`moved_to` set, `moved_space_id`
    /// empty), so every check `moved_to` drives stops routines, turns and Telegram until the job
    /// ends. Kept in the database so a restart can undo it. False when the space is already moved
    /// or held (or doesn't exist).
    pub async fn set_space_moving(&self, space: &SpaceId, server_url: &str) -> Result<bool, DbError> {
        let r = sqlx::query("UPDATE spaces SET moved_to = ?, moved_space_id = '', moved_at = ? WHERE id = ? AND moved_to IS NULL")
            .bind(server_url)
            .bind(chrono::Utc::now().to_rfc3339())
            .bind(space.as_str())
            .execute(&self.pool)
            .await?;
        Ok(r.rows_affected() > 0)
    }

    /// Lifts a move job's hold, never a finished move. Whether the space was held.
    pub async fn clear_space_moving(&self, space: &SpaceId) -> Result<bool, DbError> {
        let r = sqlx::query(
            "UPDATE spaces SET moved_to = NULL, moved_space_id = NULL, moved_at = NULL WHERE id = ? AND moved_to IS NOT NULL AND moved_space_id = ''",
        )
        .bind(space.as_str())
        .execute(&self.pool)
        .await?;
        Ok(r.rows_affected() > 0)
    }

    /// The held spaces as (space, server URL): after a restart, moves that never ended.
    pub async fn spaces_moving(&self) -> Result<Vec<(SpaceId, String)>, DbError> {
        let rows: Vec<(String, String)> =
            sqlx::query_as("SELECT id, moved_to FROM spaces WHERE moved_to IS NOT NULL AND moved_space_id = ''").fetch_all(&self.pool).await?;
        Ok(rows.into_iter().map(|(id, url)| (SpaceId::new(&id), url)).collect())
    }

    /// The latest move that brought this space in, if one did.
    pub async fn space_moved_in(&self, space: &SpaceId) -> Result<Option<MovedIn>, DbError> {
        let row: Option<(String, String, String)> = sqlx::query_as(
            "SELECT created_at, source_version, source_space_id FROM space_moves WHERE space_id = ? AND direction = 'in' \
             ORDER BY created_at DESC, rowid DESC LIMIT 1",
        )
        .bind(space.as_str())
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|(moved_at, source_version, source_space_id)| MovedIn { moved_at, source_version, source_space_id }))
    }

    /// Adds `spaces.moved_to`, `moved_space_id`, `moved_at` and the `space_moves` record if
    /// missing. Additive, so an older binary still runs on the database.
    pub(super) async fn migrate_space_move(&self) -> Result<(), DbError> {
        let cols = self.columns_of("spaces").await?;
        for col in ["moved_to", "moved_space_id", "moved_at"] {
            if !cols.iter().any(|c| c == col) {
                sqlx::query(&format!("ALTER TABLE spaces ADD COLUMN {col} TEXT")).execute(&self.pool).await?;
            }
        }
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS space_moves (
                id TEXT PRIMARY KEY,
                space_id TEXT NOT NULL,
                direction TEXT NOT NULL CHECK (direction IN ('out', 'in')),
                counts TEXT NOT NULL,
                source_space_id TEXT NOT NULL,
                source_version TEXT NOT NULL,
                exported_at TEXT NOT NULL,
                created_at TEXT NOT NULL
            )",
        )
        .execute(&self.pool)
        .await?;
        sqlx::query("CREATE INDEX IF NOT EXISTS space_moves_by_space ON space_moves (space_id, direction)").execute(&self.pool).await?;
        Ok(())
    }
}

/// Writes what a sealed move opened into the new space (inside the import's savepoint). Any
/// failure is a class of reason, never a value, and the caller rolls all of it back.
async fn write_sealed_keys(
    tx: &mut sqlx::Transaction<'static, sqlx::Sqlite>,
    rows: &BTreeMap<String, Vec<RowMap>>,
    plan: &IdPlan,
    keys: &SealedKeys,
) -> Result<(), &'static str> {
    let s = plan.space.as_str();
    let mut accounts: HashMap<&str, String> = HashMap::new();
    for a in &keys.accounts {
        if !SEALED_ACCOUNT_KINDS.contains(&a.kind.as_str()) {
            return Err("an account of a kind a move doesn't carry");
        }
        let id = format!("prf_{}", uuid::Uuid::new_v4().simple());
        if a.is_default {
            sqlx::query("UPDATE llm_profiles SET is_default = 0 WHERE space_id = ? AND engine = ?")
                .bind(s)
                .bind(&a.engine)
                .execute(&mut **tx)
                .await
                .map_err(|_| "an account's default couldn't be set")?;
        }
        sqlx::query(
            "INSERT INTO llm_profiles (id, engine, name, kind, home_dir, priority, enabled, is_default, space_id)
             VALUES (?, ?, ?, ?, NULL, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(&a.engine)
        .bind(&a.name)
        .bind(&a.kind)
        .bind(a.priority)
        .bind(a.enabled)
        .bind(a.is_default)
        .bind(s)
        .execute(&mut **tx)
        .await
        .map_err(|_| "an account couldn't be written")?;
        if let Some(key) = &a.api_key {
            sqlx::query("INSERT INTO llm_profile_secrets (profile_id, api_key, updated_at) VALUES (?, ?, CURRENT_TIMESTAMP)")
                .bind(&id)
                .bind(key)
                .execute(&mut **tx)
                .await
                .map_err(|_| "an account key couldn't be written")?;
        }
        if let Some(e) = &a.endpoint {
            sqlx::query("INSERT INTO llm_profile_endpoints (profile_id, protocol, base_url, model, updated_at) VALUES (?, ?, ?, ?, CURRENT_TIMESTAMP)")
                .bind(&id)
                .bind(&e.protocol)
                .bind(&e.base_url)
                .bind(&e.model)
                .execute(&mut **tx)
                .await
                .map_err(|_| "a Custom API endpoint couldn't be written")?;
        }
        if accounts.insert(a.id.as_str(), id).is_some() {
            return Err("an account comes twice");
        }
    }
    // Bots pinned to a moved account use the new one (the import cleared every pin)
    for bot in rows.get("kwants").map(Vec::as_slice).unwrap_or_default() {
        let (Some(old_bot), Some(old_profile)) = (bot.get("id").and_then(Value::as_str), bot.get("profile_id").and_then(Value::as_str)) else {
            continue;
        };
        if let (Some(new_bot), Some(new_profile)) = (plan.kwants.get(old_bot), accounts.get(old_profile)) {
            sqlx::query("UPDATE kwants SET profile_id = ? WHERE id = ?")
                .bind(new_profile)
                .bind(new_bot)
                .execute(&mut **tx)
                .await
                .map_err(|_| "a bot's account couldn't be set")?;
        }
    }
    for c in &keys.connections {
        sqlx::query(
            "INSERT INTO mcp_servers (id, name, transport, command, args, url, env, headers, enabled, timeout_secs, space_id)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(uuid::Uuid::new_v4().to_string())
        .bind(&c.name)
        .bind(&c.transport)
        .bind(&c.command)
        .bind(serde_json::to_string(&c.args).map_err(|_| "a connection couldn't be written")?)
        .bind(&c.url)
        .bind(zeroize::Zeroizing::new(serde_json::to_string(&c.env).map_err(|_| "a connection couldn't be written")?).as_str())
        .bind(zeroize::Zeroizing::new(serde_json::to_string(&c.headers).map_err(|_| "a connection couldn't be written")?).as_str())
        .bind(c.enabled)
        .bind(c.timeout_secs)
        .bind(s)
        .execute(&mut **tx)
        .await
        .map_err(|_| "a connection couldn't be written")?;
    }
    Ok(())
}

/// How one column of a moved row points at another row.
#[derive(Clone, Copy, PartialEq)]
enum Ref {
    /// Must name a row the archive carries (a bad archive otherwise); NULL stays NULL.
    Required,
    /// Mapped when the archive carries the row, else NULL.
    Optional,
    /// Mapped when the archive carries the row, else kept (a name, `user`, an outside id).
    Soft,
    /// Always NULL here: an account, a computer or a suggestion of the old kwant.
    Clear,
}

fn refs(table: &str) -> &'static [(&'static str, Ref)] {
    use Ref::*;
    match table {
        "kwants" => &[("profile_id", Clear), ("last_ran_on", Clear)],
        "kwant_scope" => &[("kwant_id", Required)],
        "kwant_memories" => &[("kwant_id", Required)],
        "channels" => &[("lead_kwant_id", Soft)],
        "teams" => &[("lead_kwant_id", Soft), ("workspace_path", Clear)],
        "skills" => &[("kwant_id", Required), ("replaces_id", Optional), ("proposed_by", Soft)],
        "threads" => &[
            ("kwant_id", Required),
            ("team_id", Optional),
            ("created_by", Soft),
            ("forked_from_context", Soft),
            ("forked_from_message_id", Optional),
        ],
        "messages" => &[
            ("channel_id", Required),
            ("direct_kwant_id", Required),
            ("thread_id", Required),
            ("reply_to_message_id", Optional),
            ("sender_id", Soft),
        ],
        "routines" => &[
            ("kwant_id", Required),
            ("channel_id", Required),
            ("thread_id", Optional),
            ("context_message_id", Optional),
            ("suggestion_id", Clear),
        ],
        // `location` is this install's setting: Life wrote nothing there on the new one
        "life_spaces" => &[("prep_bot", Optional), ("wrote_location", Clear)],
        // The mirror fact stays behind (`knowledge_facts` isn't moved); the import makes a new one
        "life_about" => &[("fact_id", Clear)],
        "life_signals" => &[("source_id", Required), ("moment_id", Optional)],
        "life_moments" => &[("mission_id", Clear), ("prep_bot", Optional)],
        "life_facts" => &[("moment_id", Required), ("signal_id", Required)],
        "life_steps" => &[("moment_id", Required), ("task_id", Clear)],
        "life_receipts" => &[("moment_id", Required)],
        _ => &[],
    }
}

/// The error a step that was mid-run on the other kwant arrives with.
pub const STEP_STOPPED_BY_MOVE: &str = "Stopped when this space moved. Run it again here if it's still needed.";

/// Who alone says yes to a Moment (S1). Only read here: the yes is written in `life_accept`.
const YES_BY: &str = "person";

/// SQLite's extended code for a trigger's `RAISE(ABORT, …)`.
const SQLITE_CONSTRAINT_TRIGGER: &str = "1811";

/// Takes the id of the account a saved reply ran on out of its `meta.ran_on`. It names an account of
/// the old kwant, and This machine has the same id on every computer, so here it would read as proof
/// that this computer's sign-in worked (`Database::sign_in_worked`). The rest stays: the chat shows
/// it, the account's name included. A meta that can't be read moves as it is.
fn forget_account(message: &mut RowMap) {
    let Some(Value::String(text)) = message.get_mut("meta") else { return };
    let Ok(mut meta) = serde_json::from_str::<Value>(text) else { return };
    let ran_on = meta.get_mut("ran_on").and_then(Value::as_object_mut);
    if ran_on.is_some_and(|r| r.remove("profile_id").is_some()) {
        *text = meta.to_string();
    }
}

/// `row` with its id, space and references moved to the plan's ids.
fn remap_row(table: &str, row: &RowMap, plan: &IdPlan) -> Result<RowMap, MoveInError> {
    let mut out = row.clone();
    if table != "kwant_scope" {
        let old = row.get("id").and_then(Value::as_str).unwrap_or_default();
        let new = plan.ids.get(old).ok_or_else(|| MoveInError::BadArchive(format!("a row of {table} has no planned id")))?;
        out.insert("id".into(), Value::String(new.clone()));
    }
    if out.contains_key("space_id") {
        out.insert("space_id".into(), Value::String(plan.space.as_str().to_string()));
    }
    for (col, how) in refs(table) {
        let Some(v) = out.get(*col).cloned() else { continue };
        let mapped = match (&v, how) {
            (_, Ref::Clear) => Value::Null,
            (Value::Null, _) => Value::Null,
            (Value::String(s), _) => match (plan.ids.get(s), how) {
                (Some(n), _) => Value::String(n.clone()),
                (None, Ref::Required) => {
                    return Err(MoveInError::BadArchive(format!("{table}.{col} points at a row the archive doesn't carry")));
                }
                (None, Ref::Optional) => Value::Null,
                (None, _) => v.clone(),
            },
            _ => return Err(MoveInError::BadArchive(format!("{table}.{col} isn't text"))),
        };
        out.insert((*col).to_string(), mapped);
    }
    match table {
        "messages" => forget_account(&mut out),
        // Its secret stayed in the vault of the kwant it came from: off until the person reconnects it
        "life_sources" => {
            out.insert("enabled".into(), Value::from(0));
            out.insert("last_status".into(), Value::String("reconnect".into()));
        }
        // What a receipt would undo (a pocket, a calendar grant) didn't move ("made on your other kwant")
        "life_receipts" if out.get("undo").and_then(Value::as_str) == Some("undoable") => {
            out.insert("undo".into(), Value::String("not_undoable".into()));
        }
        // Nothing starts as doing here (S1 trigger), and nothing of the old run carries on: a
        // Moment mid-run arrives with the person's yes, waiting to start. A yes the archive
        // claims without the person doesn't arrive as one.
        "life_moments" => {
            let yes = out.get("accepted_by").and_then(Value::as_str) == Some(YES_BY);
            match out.get("state").and_then(Value::as_str) {
                Some("doing") if yes => {
                    out.insert("state".into(), Value::String("accepted".into()));
                }
                Some("accepted" | "doing") if !yes => {
                    out.insert("state".into(), Value::String("ready".into()));
                    out.insert("accepted_by".into(), Value::Null);
                    out.insert("accepted_at".into(), Value::Null);
                }
                _ => {}
            }
        }
        // A prep step that was running starts again here; an after-yes step never re-runs by
        // itself (it may have half-happened on the other kwant), so the person sees it stopped
        "life_steps" => match out.get("state").and_then(Value::as_str) {
            Some("running") => {
                out.insert("state".into(), Value::String("pending".into()));
            }
            Some("doing") => {
                out.insert("state".into(), Value::String("failed".into()));
                out.insert("error".into(), Value::String(STEP_STOPPED_BY_MOVE.into()));
            }
            _ => {}
        },
        _ => {}
    }
    if matches!(table, "teams" | "channels") {
        if let Some(Value::String(members)) = out.get("member_kwants") {
            let list: Vec<String> = serde_json::from_str(members).unwrap_or_default();
            let kept: Vec<&String> = list.iter().filter_map(|m| plan.kwants.get(m)).collect();
            out.insert("member_kwants".into(), Value::String(serde_json::to_string(&kept).unwrap_or_else(|_| "[]".into())));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_strings_go_and_counters_stay() {
        let (out, n) = scrub_value(r#"{"tokens_used":12,"api_key":"abcd1234efgh","nested":{"access_token":"zzzzzzzzzz"},"note":"hi"}"#);
        assert_eq!(n, 1);
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["tokens_used"], 12);
        assert!(v.get("api_key").is_none());
        assert!(v["nested"].get("access_token").is_none());
        assert_eq!(v["note"], "hi");
        let plain = "nothing secret here";
        assert_eq!(scrub_value(plain), (plain.to_string(), 0));
    }

    fn json_of(meta: &Value) -> (Value, usize) {
        let (out, n) = scrub_value(&meta.to_string());
        (serde_json::from_str(&out).unwrap_or_else(|e| panic!("{e} in {out}")), n)
    }

    #[test]
    fn counts_named_like_a_token_stay_and_json_stays_json() {
        for meta in [
            serde_json::json!({"kind": "bot_budget_stopped", "budget_tokens": 5000, "used_tokens": 5120, "used_usd": 0.42, "kwant_name": "Ana"}),
            serde_json::json!({"kind": "spend_stopped", "stop_tokens": 10000, "used_tokens": 17400, "over": "tokens"}),
            serde_json::json!({"inputs": [{"name": "Key", "required": true, "secret": true, "template": null}], "title": "Acme"}),
            serde_json::json!([{"arguments": {"max_tokens": 4096, "path": "notes.md"}, "result": "{\"used_tokens\":12,\"left\":\"7 of 9\"}"}]),
        ] {
            assert_eq!(json_of(&meta), (meta.clone(), 0));
        }
    }

    #[test]
    fn what_is_removed_never_takes_the_next_field() {
        let meta = serde_json::json!({"budget_tokens": 5000, "note": "password: hunter2abc", "steps": ["ran with api_key=[redacted]", "done"], "used_tokens": 12});
        let want = serde_json::json!({"budget_tokens": 5000, "note": "password: [removed key]", "steps": ["ran with api_key=[removed key]", "done"], "used_tokens": 12});
        assert_eq!(json_of(&meta), (want.clone(), 2));
        assert_eq!(json_of(&want), (want, 0), "a second move finds nothing more");
    }

    #[test]
    fn everything_secret_in_json_is_still_hidden() {
        let aws = "wJalrXUtnFEMIK7MDENGbPxRfiCYEXAMPLEKEY12";
        for (meta, secret, removed) in [
            (serde_json::json!({"used_tokens": 1, "api_key": "abcd1234efgh"}), "abcd1234efgh", 1),
            (serde_json::json!({"used_tokens": 1, "pwd": "hunter2abc"}), "hunter2abc", 1),
            (serde_json::json!({"used_tokens": 1, "accessToken": "abcd1234efgh"}), "abcd1234efgh", 1),
            (serde_json::json!({"used_tokens": 1, "tokens": ["abcd1234efgh", "ijkl5678mnop"]}), "ijkl5678mnop", 2),
            (serde_json::json!({"used_tokens": 1, "password": 1234567890}), "1234567890", 1),
            (serde_json::json!({"used_tokens": 1, "text": "use sk-ant-api03-AAAAAAAAAAAAAAAAAAAAAAAA now"}), "sk-ant", 1),
            (serde_json::json!({"used_tokens": 1, "text": "it is:\nsk-ant-api03-AAAAAAAAAAAAAAAAAAAAAAAA"}), "sk-ant", 1),
            (serde_json::json!({"used_tokens": 1, "text": "{\"note\":\"password: hunter2abc\",\"n\":1}"}), "hunter2abc", 1),
            (serde_json::json!({"used_tokens": 1, "sk-ant-api03-AAAAAAAAAAAAAAAAAAAAAAAA": 1}), "sk-ant", 1),
            (serde_json::json!({"used_tokens": 1, "a_from": "aws", "b_value": aws}), aws, 1),
            (serde_json::json!({"used_tokens": 1, "a_from": "aws", "b_note": format!("pwd: {}", "a1".repeat(50)), "c_value": aws}), aws, 2),
            (serde_json::json!({"lines": ["-----BEGIN PRIVATE KEY-----", "MIIabc", "-----END PRIVATE KEY-----", "after"]}), "MIIabc", 3),
        ] {
            let (got, n) = json_of(&meta);
            assert!(!got.to_string().contains(secret), "{got}");
            assert_eq!(n, removed, "{got}");
            assert_eq!(got.get("used_tokens"), meta.get("used_tokens"), "{got}");
        }
        // Written twice: reading keeps the last one, so the first may not slip through as text
        let (out, _) = scrub_value(r#"{"a":"sk-ant-api03-AAAAAAAAAAAAAAAAAAAAAAAA","a":"x"}"#);
        assert_eq!(out, r#"{"a":"x"}"#);
    }

    const HIDDEN: &str = "[removed key]";

    /// Scrubs `meta`, wants exactly `want` with `removed` gone, and nothing more the second time.
    fn becomes(meta: Value, want: Value, removed: usize) {
        assert_eq!(json_of(&meta), (want.clone(), removed), "from {meta}");
        assert_eq!(json_of(&want), (want, 0), "a second move finds nothing more");
    }

    #[test]
    fn a_secret_name_counts_for_everything_under_it() {
        let (a, b) = ("abcd1234efgh", "ijkl5678mnop");
        becomes(
            serde_json::json!({"secrets": [{"name": "my prod", "value": a}, {"name": "staging", "value": b}], "after": "stays as it is"}),
            serde_json::json!({"secrets": [{"name": "my prod", "value": HIDDEN}, {"name": "staging", "value": HIDDEN}], "after": "stays as it is"}),
            2,
        );
        becomes(serde_json::json!({"password": {"value": a}}), serde_json::json!({"password": {"value": HIDDEN}}), 1);
        becomes(serde_json::json!({"tokens": {"a": a, "input": 5000}}), serde_json::json!({"tokens": {"a": HIDDEN, "input": 5000}}), 1);
        becomes(serde_json::json!({"accessTokens": [[{"v": "only letters"}]]}), serde_json::json!({"accessTokens": [[{"v": HIDDEN}]]}), 1);
        // The same in JSON kept inside a string, as a tool's result is
        becomes(
            serde_json::json!({"result": serde_json::json!({"credentials": {"prod": {"value": a}}}).to_string()}),
            serde_json::json!({"result": serde_json::json!({"credentials": {"prod": {"value": HIDDEN}}}).to_string()}),
            1,
        );
    }

    #[test]
    fn what_an_entry_is_and_counts_stay_under_a_secret_name() {
        for meta in [
            serde_json::json!({"tokens": {"input": 5000, "output": 120, "cached": null, "exact": true}}),
            serde_json::json!({"inputs": [{"name": "Access key", "secret": true, "description": "Where to find it"}]}),
            serde_json::json!({"secret": false, "note": "nothing to see here"}),
            serde_json::json!({"secrets": [{"name": "production", "label": "Our main one", "title": "Main key", "kind": "deploy_key", "type": "read_only", "scope": "read"}]}),
            serde_json::json!({"security": {"secrets": {"state": "not_run", "count": 0, "reason": "the check didn't finish in time"}}}),
        ] {
            becomes(meta.clone(), meta, 0);
        }
        // Looked at like any other text, and only the field itself: not a list or an object in its place
        becomes(
            serde_json::json!({"secrets": [{"name": "password: hunter2abc"}, {"type": ["abcd1234efgh"]}]}),
            serde_json::json!({"secrets": [{"name": "password: [removed key]"}, {"type": [HIDDEN]}]}),
            2,
        );
    }

    #[test]
    fn a_private_key_split_over_fields_or_rows_is_hidden_to_its_end() {
        let (begin, end) = ("-----BEGIN PRIVATE KEY-----", "-----END PRIVATE KEY-----");
        becomes(
            serde_json::json!({"rows": [{"id": "row-1", "t": begin}, {"id": "row-2", "t": "MIIabc+/9="}, {"id": "row-3", "t": end}, {"id": "row-4", "t": "after"}]}),
            serde_json::json!({"rows": [{"id": "row-1", "t": HIDDEN}, {"id": "row-2", "t": HIDDEN}, {"id": "row-3", "t": HIDDEN}, {"id": "row-4", "t": "after"}]}),
            3,
        );
        becomes(
            serde_json::json!({"a": begin, "b": 1, "c": "MIIabc\nMIIdef", "d": {"e": ["MIIghi"]}, "f": end, "g": "after"}),
            serde_json::json!({"a": HIDDEN, "b": 1, "c": HIDDEN, "d": {"e": [HIDDEN]}, "f": HIDDEN, "g": "after"}),
            4,
        );
        becomes(
            serde_json::json!([[begin, "Proc-Type: 4,ENCRYPTED", "DEK-Info: AES-128-CBC,00FF", ""], ["MIIabc", end], ["after"]]),
            serde_json::json!([[HIDDEN, HIDDEN, HIDDEN, HIDDEN], [HIDDEN, HIDDEN], ["after"]]),
            6,
        );
        // A first line that goes with its field still starts the key
        becomes(serde_json::json!({"private_key": begin, "rest": "MIIabc"}), serde_json::json!({"rest": HIDDEN}), 2);
    }

    #[test]
    fn a_private_key_without_an_end_stops_at_the_first_other_text() {
        let begin = "-----BEGIN PRIVATE KEY-----";
        becomes(
            serde_json::json!({"rows": [{"t": begin}, {"t": "MIIabc"}, {"t": "That was the key."}, {"t": "Thanks"}], "status": "done"}),
            serde_json::json!({"rows": [{"t": HIDDEN}, {"t": HIDDEN}, {"t": "That was the key."}, {"t": "Thanks"}], "status": "done"}),
            2,
        );
        // In a plain list the rest of that list goes, and what comes after the list stays
        becomes(
            serde_json::json!({"lines": [begin, "MIIabc", "not a line"], "next": "Thanks", "text": "See you soon."}),
            serde_json::json!({"lines": [HIDDEN, HIDDEN, HIDDEN], "next": "Thanks", "text": "See you soon."}),
            3,
        );
        // A new value starts afresh
        assert_eq!(json_of(&serde_json::json!({"t": "MIIabc"})), (serde_json::json!({"t": "MIIabc"}), 0));
    }

    #[test]
    fn an_aws_key_after_a_hidden_text_that_names_aws_is_still_hidden() {
        let aws = "wJalrXUtnFEMIK7MDENGbPxRfiCYEXAMPLEKEY12";
        becomes(
            serde_json::json!({"credentials": {"a": "for aws only", "name": aws}}),
            serde_json::json!({"credentials": {"a": HIDDEN, "name": HIDDEN}}),
            2,
        );
        // The mention may be up to 80 bytes back, however long or short what stands for hidden text is
        let begin = "-----BEGIN PRIVATE KEY-----";
        let line = format!("{:76}", "a line of plain words");
        becomes(
            serde_json::json!([{"t": begin}, {"t": "aws"}, {"t": line}, aws]),
            serde_json::json!([{"t": HIDDEN}, {"t": HIDDEN}, {"t": line}, HIDDEN]),
            3,
        );
        becomes(
            serde_json::json!({"password": {"a": "what I saw", "s": 5000, "title": aws}}),
            serde_json::json!({"password": {"a": HIDDEN, "s": 5000, "title": HIDDEN}}),
            2,
        );
        // A key can hold the letters by chance, and what lies between may be dropped
        let chance = "wJalrXUtnFEMIK7MDENGAwSRfiCYEXAMPLEKEY12";
        let long = "words ".repeat(12);
        becomes(
            serde_json::json!(["aws", serde_json::json!([chance, {"password": long}, aws]).to_string()]),
            serde_json::json!(["aws", serde_json::json!([HIDDEN, {}, HIDDEN]).to_string()]),
            3,
        );
        let five = |w: &str| serde_json::json!({"tokens": [w, w, w, w, w]}).to_string();
        becomes(serde_json::json!(["aws", five("only one"), aws]), serde_json::json!(["aws", five(HIDDEN), HIDDEN]), 6);
    }

    #[test]
    fn text_that_is_not_json_is_scrubbed_as_before() {
        for text in ["password: hunter2abc and more", "{not json} token=abcd1234efgh", "[link](https://a.example) secret: abcd1234", ""] {
            assert_eq!(scrub_value(text), scrub_text(text));
        }
        let spaced = "{ \"b\": 1.50, \"a\": \"plain\" }";
        assert_eq!(scrub_value(spaced), (spaced.to_string(), 0), "nothing to hide: byte for byte");
    }

    #[test]
    fn rows_counts_ignore_files() {
        let a = Counts { bots: 2, files: 3, file_bytes: 10, ..Counts::default() };
        let b = Counts { bots: 2, ..Counts::default() };
        assert!(a.same_rows(&b));
        assert!(!a.same_rows(&Counts { bots: 1, ..b }));
    }

    fn rows_of(table: &str, list: Vec<Value>) -> BTreeMap<String, Vec<RowMap>> {
        let rows = list.into_iter().map(|v| v.as_object().cloned().unwrap_or_default()).collect();
        BTreeMap::from([(table.to_string(), rows)])
    }

    #[test]
    fn life_sources_arrive_off_asking_to_reconnect() {
        let rows = rows_of("life_sources", vec![serde_json::json!({"id": "src-1", "space_id": "old", "enabled": 1, "last_status": "ok"})]);
        let plan = plan_ids(&rows).unwrap();
        let out = remap_row("life_sources", &rows["life_sources"][0], &plan).unwrap();
        assert_eq!(out["enabled"], 0);
        assert_eq!(out["last_status"], "reconnect");
        assert_ne!(out["id"], "src-1");
        assert_eq!(out["space_id"], plan.space.as_str());
    }

    #[test]
    fn life_receipts_arrive_not_undoable_and_undone_stays() {
        let rows = rows_of(
            "life_receipts",
            vec![
                serde_json::json!({"id": "r-1", "space_id": "old", "moment_id": "m-1", "undo": "undoable"}),
                serde_json::json!({"id": "r-2", "space_id": "old", "moment_id": "m-1", "undo": "undone"}),
            ],
        );
        let mut plan = plan_ids(&rows).unwrap();
        plan.ids.insert("m-1".into(), "m-new".into());
        let a = remap_row("life_receipts", &rows["life_receipts"][0], &plan).unwrap();
        let b = remap_row("life_receipts", &rows["life_receipts"][1], &plan).unwrap();
        assert_eq!(a["undo"], "not_undoable");
        assert_eq!(b["undo"], "undone");
        assert_eq!(a["moment_id"], "m-new");
    }

    #[test]
    fn life_moments_mid_run_arrive_accepted_and_steps_stop() {
        let rows = rows_of(
            "life_moments",
            vec![
                serde_json::json!({"id": "m-doing", "state": "doing", "accepted_by": YES_BY, "accepted_at": "t"}),
                serde_json::json!({"id": "m-acc", "state": "accepted", "accepted_by": YES_BY, "accepted_at": "t"}),
                serde_json::json!({"id": "m-forged", "state": "doing", "accepted_by": "bot", "accepted_at": "t"}),
                serde_json::json!({"id": "m-ready", "state": "ready", "accepted_by": null}),
            ],
        );
        let plan = plan_ids(&rows).unwrap();
        let got: Vec<RowMap> = rows["life_moments"].iter().map(|r| remap_row("life_moments", r, &plan).unwrap()).collect();
        assert_eq!((got[0]["state"].as_str(), got[0]["accepted_by"].as_str()), (Some("accepted"), Some(YES_BY)));
        assert_eq!(got[0]["accepted_at"], "t", "the person's yes keeps its time");
        assert_eq!((got[1]["state"].as_str(), got[1]["accepted_by"].as_str()), (Some("accepted"), Some(YES_BY)));
        assert_eq!((got[2]["state"].as_str(), &got[2]["accepted_by"]), (Some("ready"), &Value::Null), "no yes without the person");
        assert_eq!(got[2]["accepted_at"], Value::Null);
        assert_eq!(got[3]["state"], "ready");

        let steps = rows_of(
            "life_steps",
            vec![
                serde_json::json!({"id": "s-run", "moment_id": "m-1", "state": "running", "error": null}),
                serde_json::json!({"id": "s-doing", "moment_id": "m-1", "state": "doing", "error": null}),
                serde_json::json!({"id": "s-done", "moment_id": "m-1", "state": "done", "error": null}),
            ],
        );
        let mut plan = plan_ids(&steps).unwrap();
        plan.ids.insert("m-1".into(), "m-new".into());
        let got: Vec<RowMap> = steps["life_steps"].iter().map(|r| remap_row("life_steps", r, &plan).unwrap()).collect();
        assert_eq!(got[0]["state"], "pending", "a prep step runs again");
        assert_eq!((got[1]["state"].as_str(), got[1]["error"].as_str()), (Some("failed"), Some(STEP_STOPPED_BY_MOVE)));
        assert_eq!((got[2]["state"].as_str(), &got[2]["error"]), (Some("done"), &Value::Null));
    }

    #[test]
    fn life_refs_follow_the_spec() {
        let rows = rows_of("life_moments", vec![serde_json::json!({"id": "m-1", "mission_id": "mis", "prep_bot": "gone"})]);
        let plan = plan_ids(&rows).unwrap();
        let out = remap_row("life_moments", &rows["life_moments"][0], &plan).unwrap();
        assert_eq!(out["mission_id"], Value::Null, "a mission stays behind");
        assert_eq!(out["prep_bot"], Value::Null, "a prep bot that didn't move is dropped");
        // A fact whose Moment the archive doesn't carry refuses the move
        let facts = rows_of("life_facts", vec![serde_json::json!({"id": "f-1", "moment_id": "nowhere", "signal_id": "nowhere"})]);
        let plan = plan_ids(&facts).unwrap();
        assert!(remap_row("life_facts", &facts["life_facts"][0], &plan).is_err());
        let steps = rows_of("life_steps", vec![serde_json::json!({"id": "s-1", "moment_id": "m-1", "task_id": "t-1"})]);
        let mut plan = plan_ids(&steps).unwrap();
        plan.ids.insert("m-1".into(), "m-new".into());
        assert_eq!(remap_row("life_steps", &steps["life_steps"][0], &plan).unwrap()["task_id"], Value::Null);
    }

    #[test]
    fn life_tables_move_in_fk_order_and_nudges_dont() {
        let at = |t: &str| MOVED_TABLES.iter().position(|x| *x == t).unwrap();
        assert!(at("routines") < at("life_spaces"));
        for (child, parent) in [("life_signals", "life_sources"), ("life_facts", "life_moments"), ("life_facts", "life_signals"), ("life_steps", "life_moments"), ("life_receipts", "life_moments")] {
            assert!(at(parent) < at(child), "{child} after {parent}");
        }
        assert!(!MOVED_TABLES.contains(&"life_nudges"));
        assert!(!MOVED_TABLES.contains(&"life_reads"));
        assert!(!MOVED_TABLES.contains(&"life_mail_seen"));
        assert!(!MOVED_TABLES.contains(&"life_geo_cache"));
        for t in MOVED_TABLES {
            assert!(owned_where(t).is_some(), "{t} has an owned_where arm");
        }
        assert!(owned_where("life_moments").unwrap().contains("'parked'"));
    }

    #[test]
    fn counts_from_before_life_read_as_zero() {
        let c: Counts = serde_json::from_str(
            r#"{"bots":1,"threads":0,"messages":0,"memories":0,"routines":0,"skills":0,"teams":0,"channels":0,"files":0,"file_bytes":0}"#,
        )
        .unwrap();
        assert_eq!(c.life_moments, 0);
    }

    /// space-export-webhook-hash: an export carries no routine's webhook secret hash. The column
    /// leaves as JSON null, never a placeholder (continuity reads any non-null value as "has a
    /// webhook"), it counts as one removed secret, every other column is unchanged, and the
    /// routine moved in arrives with no webhook.
    #[tokio::test]
    async fn export_drops_a_routines_webhook_hash_as_null() {
        use super::super::continuity::NewRoutine;
        use super::super::models::NewKwant;
        use super::super::spaces::NewSpace;
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let space = db
            .create_space(&NewSpace { name: "Studio".into(), icon: "box".into(), color: None, this_machine_enabled: true })
            .await
            .unwrap();
        let space = SpaceId::new(&space.id);
        let bot = NewKwant {
            name: "Ana".into(),
            title: "Helper".into(),
            persona_prompt: "You are Ana.".into(),
            soul: String::new(),
            avatar_sprite: "fox".into(),
            driver_type: "claude".into(),
            preferred_model: "auto".into(),
        };
        let ana = db.create_kwant(&space, &bot).await.unwrap();
        let mut ids = Vec::new();
        for name in ["Hooked", "Plain"] {
            let r = db
                .create_routine(&NewRoutine {
                    kwant_id: ana.id.clone(),
                    name: name.into(),
                    instructions: "Do the usual.".into(),
                    schedule: serde_json::json!({"type": "daily", "time": "07:30", "tz": "Europe/Berlin"}).to_string(),
                    enabled: true,
                    ..Default::default()
                })
                .await
                .unwrap();
            ids.push(r.id);
        }
        let (before, removed_before) = db.move_rows(&space).await.unwrap();
        let hash = "ab".repeat(32);
        assert!(db.set_routine_webhook(&ids[0], Some(&hash)).await.unwrap());
        let (after, removed_after) = db.move_rows(&space).await.unwrap();

        let routines = &after["routines"];
        assert_eq!(routines.len(), 2);
        for r in routines {
            assert_eq!(r.get("webhook_sha256"), Some(&Value::Null), "webhook_sha256 leaves as null: {r:?}");
        }
        assert!(!serde_json::to_string(&after).unwrap().contains(&hash), "the hash is nowhere in the export");
        assert_eq!(removed_after, removed_before + 1, "the hash counts as exactly one removed secret");
        assert_eq!(after, before, "every other column (ids, name, schedule, instructions) is unchanged");
        assert_eq!(routines[0]["id"], ids[0].as_str());
        assert_eq!(routines[0]["name"], "Hooked");
        assert_eq!(routines[1]["name"], "Plain");

        // Moved in elsewhere: neither routine has a webhook
        let tmp2 = tempfile::tempdir().unwrap();
        let db2 = Database::init(tmp2.path()).await.unwrap();
        let plan = plan_ids(&after).unwrap();
        let moved = NewMovedSpace {
            name: "Studio".into(),
            icon: "box".into(),
            color: None,
            approvals: super::super::approval_modes::NEW_SPACE.into(),
            approvals_chosen: false,
            source_space_id: space.as_str().into(),
            source_version: env!("CARGO_PKG_VERSION").into(),
            exported_at: chrono::Utc::now().to_rfc3339(),
            counts: Counts::default(),
        };
        db2.import_moved_space(&moved, &after, &plan).await.unwrap();
        let hooks: Vec<(String, Option<String>)> =
            sqlx::query_as("SELECT name, webhook_sha256 FROM routines WHERE space_id = ? ORDER BY name")
                .bind(plan.space.as_str())
                .fetch_all(&db2.pool)
                .await
                .unwrap();
        assert_eq!(hooks, vec![("Hooked".to_string(), None), ("Plain".to_string(), None)]);
    }
}
