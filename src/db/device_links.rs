//! mac-link: the Macs linked to this kwant and the servers they share. A shared server is an
//! ordinary `mcp_servers` row with the transport [`DEVICE_TRANSPORT`] and nothing about how it is
//! started (that stays on the Mac); the rest is kept beside it, as `mcp_server_facts` is, so an
//! older kwant reading the servers table is untouched. None of these tables is exported or moved
//! with a space: a shared server lives on one Mac, linked by one sign-in.
//!
//! Every "Always allow" is saved under a server's *name*. A share that goes, comes, is renamed or
//! turns out to be another program therefore takes the answers saved under its name with it; the
//! callers clear the broker's own copies from the returned [`ClearedGrants`].

use super::{Database, DbError};
use crate::mcp::McpTool;
use chrono::Utc;
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::{FromRow, Sqlite, Transaction};
use std::collections::{HashMap, HashSet};

/// `mcp_servers.transport` of a server shared from a Mac.
pub const DEVICE_TRANSPORT: &str = "device";

const TABLES: [&str; 5] = [
    "CREATE TABLE IF NOT EXISTS linked_devices (
        id TEXT PRIMARY KEY,
        label TEXT NOT NULL,
        session_id TEXT NOT NULL,
        app_version TEXT,
        created_at TEXT NOT NULL,
        last_seen TEXT
    )",
    "CREATE TABLE IF NOT EXISTS device_shares (
        server_id TEXT PRIMARY KEY,
        device_id TEXT NOT NULL,
        share_id TEXT NOT NULL,
        shared INTEGER NOT NULL DEFAULT 1,
        approval TEXT NOT NULL DEFAULT 'ask',
        fingerprint TEXT NOT NULL,
        server_info TEXT NOT NULL DEFAULT '{}',
        tools_json TEXT NOT NULL,
        updated_at TEXT NOT NULL,
        UNIQUE (device_id, share_id)
    )",
    // Removed on the server: the Mac's next list doesn't bring it back
    "CREATE TABLE IF NOT EXISTS device_shares_removed (
        device_id TEXT NOT NULL,
        share_id TEXT NOT NULL,
        PRIMARY KEY (device_id, share_id)
    )",
    // The space a share was last in, kept when that space and the server's row are gone: the share
    // must not turn up with another space's bots because of it
    "CREATE TABLE IF NOT EXISTS device_share_spaces (
        device_id TEXT NOT NULL,
        share_id TEXT NOT NULL,
        space_id TEXT NOT NULL,
        PRIMARY KEY (device_id, share_id)
    )",
    "CREATE TABLE IF NOT EXISTS device_call_log (
        id TEXT PRIMARY KEY,
        at TEXT NOT NULL,
        device_id TEXT NOT NULL,
        server_name TEXT NOT NULL,
        tool TEXT NOT NULL,
        kwant_id TEXT,
        turn_id TEXT,
        outcome TEXT NOT NULL,
        ms INTEGER,
        bytes INTEGER
    )",
];

/// A deleted server takes its share with it, whichever path deleted it.
const SERVER_GONE: &str = "CREATE TRIGGER IF NOT EXISTS device_shares_server_gone AFTER DELETE ON mcp_servers BEGIN \
    DELETE FROM device_shares WHERE server_id = OLD.id; END";

/// The tables that hold something under a server's id.
const SERVER_TABLES: [&str; 6] =
    ["kwant_mcp_disabled", "kwant_mcp_servers", "mcp_oauth_tokens", "mcp_oauth_clients", "mcp_server_facts", "device_shares"];

/// How much of the call log is kept.
const CALL_LOG_DAYS: i64 = 30;
const CALL_LOG_ROWS: i64 = 5_000;

/// The longest name made for a share before a number is added; the whole stays under the 48
/// characters a server name may have.
const NAME_CHARS: usize = 40;

#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct LinkedDevice {
    pub id: String,
    pub label: String,
    /// The sign-in it is linked with.
    pub session_id: String,
    pub app_version: Option<String>,
    pub created_at: String,
    pub last_seen: Option<String>,
}

/// A share with its server's name and its Mac, without its tools.
#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct DeviceShare {
    pub server_id: String,
    pub name: String,
    pub space_id: String,
    pub device_id: String,
    pub label: String,
    pub last_seen: Option<String>,
    pub share_id: String,
    /// Switched on on the Mac, as far as it last said.
    pub shared: bool,
    /// "ask" or "bot" (as the bot's own setting).
    pub approval: String,
    pub tool_count: i64,
    /// What the Mac said its program is, see [`Self::mark`].
    pub fingerprint: String,
}

impl DeviceShare {
    /// Stands for this server with the program it has now: another one, or the same thing shared
    /// anew, has another mark. It says nothing about either, so a card can carry it.
    pub fn mark(&self) -> String {
        let mut h = Sha256::new();
        h.update(self.server_id.as_bytes());
        h.update([0u8]);
        h.update(self.fingerprint.as_bytes());
        h.finalize().iter().take(8).map(|b| format!("{b:02x}")).collect()
    }
}

/// "Always allow" answers that were deleted: everything under one server name, for these bots.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClearedGrants {
    pub server: String,
    pub kwant_ids: Vec<String>,
}

/// One entry of a Mac's list, already checked and cut to size (`device_link::normalize`).
#[derive(Debug, Clone, PartialEq)]
pub struct ShareInput {
    pub share_id: String,
    /// What the Mac calls it; made to fit a server name here.
    pub name: String,
    pub space_id: Option<String>,
    pub fingerprint: String,
    pub server_info: Value,
    pub tools: Vec<Value>,
}

/// Where an accepted share is saved, or why it wasn't.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SavedShare {
    Kept { share_id: String, server_id: String, name: String, space_id: String },
    /// It was removed on the server.
    Removed { share_id: String },
    /// Its space isn't here (any more).
    NoSpace { share_id: String },
}

/// What applying a Mac's list did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppliedShares {
    pub shares: Vec<SavedShare>,
    pub cleared: Vec<ClearedGrants>,
    /// Servers that are another program than before.
    pub other_program: Vec<String>,
}

/// A logged call of a shared tool: names and numbers, never arguments or results.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, FromRow)]
pub struct DeviceCall {
    pub id: String,
    pub at: String,
    pub device_id: String,
    pub server_name: String,
    pub tool: String,
    pub kwant_id: Option<String>,
    pub turn_id: Option<String>,
    pub outcome: String,
    pub ms: Option<i64>,
    pub bytes: Option<i64>,
}

/// `name` made to fit a server name: letters, digits, `_` and `-`, at most [`NAME_CHARS`]. A name
/// with nothing usable left, or one of kwant's own, becomes "shared".
fn share_name(name: &str) -> String {
    let mut out = String::new();
    for c in name.trim().chars() {
        let c = if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' };
        if out.is_empty() && !c.is_ascii_alphanumeric() || c == '_' && out.ends_with('_') {
            continue;
        }
        out.push(c);
        if out.len() == NAME_CHARS {
            break;
        }
    }
    let out = out.trim_end_matches('_').to_string();
    if out.eq_ignore_ascii_case("kwant") || !crate::mcp::usable_server_name(&out) {
        return "shared".into();
    }
    out
}

/// `base`, or `base_mac`, `base_mac2`… when another server of the space has it, in any case.
fn free_name(base: &str, taken: &[String]) -> String {
    let free = |n: &str| !taken.iter().any(|t| t.trim().eq_ignore_ascii_case(n));
    if free(base) {
        return base.to_string();
    }
    let first = format!("{base}_mac");
    if free(&first) {
        return first;
    }
    (2..).map(|i| format!("{base}_mac{i}")).find(|n| free(n)).unwrap_or(first)
}

async fn names_in(tx: &mut Transaction<'_, Sqlite>, space: &str, except: &str) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT name FROM mcp_servers WHERE space_id = ? AND id <> ?").bind(space).bind(except).fetch_all(&mut **tx).await
}

/// Deletes every "Always allow" saved under the server name `name` for the bots and teams of
/// `space`. The prefix is compared as text: `_` matches anything in `LIKE`, so
/// `LIKE 'mcp__a_b__%'` would take the answers for `axb` too.
async fn clear_grants(tx: &mut Transaction<'_, Sqlite>, space: &str, name: &str) -> Result<ClearedGrants, sqlx::Error> {
    let prefix = crate::mcp::namespaced_tool_name(name, "");
    let len = prefix.chars().count() as i64;
    for sql in [
        "DELETE FROM always_allowed WHERE substr(tool_name, 1, ?1) = ?2 AND kwant_id IN (SELECT id FROM kwants WHERE space_id = ?3)",
        "DELETE FROM always_allowed_risks WHERE kind = 'app_tool' AND substr(value, 1, ?1) = ?2 \
         AND kwant_id IN (SELECT id FROM kwants WHERE space_id = ?3)",
        "DELETE FROM always_allowed_team_risks WHERE kind = 'app_tool' AND substr(value, 1, ?1) = ?2 \
         AND team_id IN (SELECT id FROM teams WHERE space_id = ?3)",
    ] {
        sqlx::query(sql).bind(len).bind(&prefix).bind(space).execute(&mut **tx).await?;
    }
    let kwant_ids = sqlx::query_scalar("SELECT id FROM kwants WHERE space_id = ?").bind(space).fetch_all(&mut **tx).await?;
    Ok(ClearedGrants { server: name.to_string(), kwant_ids })
}

/// Deletes the server rows of shares and everything under their ids, with their grants.
async fn delete_servers(tx: &mut Transaction<'_, Sqlite>, servers: &[(String, String, String)]) -> Result<Vec<ClearedGrants>, sqlx::Error> {
    let mut cleared = Vec::new();
    for (id, name, space) in servers {
        cleared.push(clear_grants(tx, space, name).await?);
        for table in SERVER_TABLES {
            sqlx::query(&format!("DELETE FROM {table} WHERE server_id = ?")).bind(id).execute(&mut **tx).await?;
        }
        sqlx::query("DELETE FROM mcp_servers WHERE id = ? AND transport = ?").bind(id).bind(DEVICE_TRANSPORT).execute(&mut **tx).await?;
    }
    Ok(cleared)
}

/// The Mac's servers as `(id, name, space)`.
async fn servers_of(tx: &mut Transaction<'_, Sqlite>, device_id: &str) -> Result<Vec<(String, String, String)>, sqlx::Error> {
    sqlx::query_as("SELECT s.id, s.name, s.space_id FROM device_shares d JOIN mcp_servers s ON s.id = d.server_id WHERE d.device_id = ?")
        .bind(device_id)
        .fetch_all(&mut **tx)
        .await
}

/// Forgets what the Mac's earlier shares were: which were removed here and which space they had.
async fn forget_removed(tx: &mut Transaction<'_, Sqlite>, device_id: &str) -> Result<(), sqlx::Error> {
    for table in ["device_shares_removed", "device_share_spaces"] {
        sqlx::query(&format!("DELETE FROM {table} WHERE device_id = ?")).bind(device_id).execute(&mut **tx).await?;
    }
    Ok(())
}

async fn note_space(tx: &mut Transaction<'_, Sqlite>, device_id: &str, share_id: &str, space_id: &str) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO device_share_spaces (device_id, share_id, space_id) VALUES (?, ?, ?) \
         ON CONFLICT(device_id, share_id) DO UPDATE SET space_id = excluded.space_id",
    )
    .bind(device_id)
    .bind(share_id)
    .bind(space_id)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn device_in(tx: &mut Transaction<'_, Sqlite>, device_id: &str) -> Result<Option<LinkedDevice>, sqlx::Error> {
    sqlx::query_as("SELECT * FROM linked_devices WHERE id = ?").bind(device_id).fetch_optional(&mut **tx).await
}

const SHARES: &str = "SELECT d.server_id, s.name, s.space_id, d.device_id, COALESCE(l.label, '') AS label, l.last_seen, d.share_id, \
    d.shared, d.approval, json_array_length(d.tools_json) AS tool_count, d.fingerprint \
    FROM device_shares d JOIN mcp_servers s ON s.id = d.server_id LEFT JOIN linked_devices l ON l.id = d.device_id";

/// The spaces a shared server can be in, the first one first.
const OPEN_SPACES: &str = "SELECT id, name FROM spaces WHERE archived_at IS NULL AND moved_to IS NULL ORDER BY sort, created_at, id";

impl Database {
    pub(super) async fn migrate_device_links(&self) -> Result<(), DbError> {
        for sql in TABLES {
            sqlx::query(sql).execute(&self.pool).await?;
        }
        sqlx::query(SERVER_GONE).execute(&self.pool).await?;
        Ok(())
    }

    /// Notes that the Mac `device_id` is linked with the sign-in `session_id`. `true` when it
    /// already was. A Mac last linked with another sign-in starts with nothing shared.
    pub async fn link_device(
        &self,
        device_id: &str,
        label: &str,
        app_version: Option<&str>,
        session_id: &str,
    ) -> Result<(bool, Vec<ClearedGrants>), DbError> {
        let mut tx = self.begin_write().await?;
        let before = device_in(&mut tx, device_id).await?;
        let known = before.as_ref().is_some_and(|d| d.session_id == session_id);
        let mut cleared = Vec::new();
        if !known {
            let servers = servers_of(&mut tx, device_id).await?;
            cleared = delete_servers(&mut tx, &servers).await?;
            // This Mac is told to switch everything off, so what it shares next is a new choice
            forget_removed(&mut tx, device_id).await?;
        }
        let now = Utc::now().to_rfc3339();
        sqlx::query(
            "INSERT INTO linked_devices (id, label, session_id, app_version, created_at, last_seen) VALUES (?1, ?2, ?3, ?4, ?5, ?5) \
             ON CONFLICT(id) DO UPDATE SET label = excluded.label, session_id = excluded.session_id, \
             app_version = excluded.app_version, last_seen = excluded.last_seen",
        )
        .bind(device_id)
        .bind(label)
        .bind(session_id)
        .bind(app_version)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok((known, cleared))
    }

    /// `(id, name)` of every space a server can be shared with: not archived, not moved away.
    pub async fn spaces_open_to_shares(&self) -> Result<Vec<(String, String)>, DbError> {
        Ok(sqlx::query_as(OPEN_SPACES).fetch_all(&self.pool).await?)
    }

    /// Notes that the Mac was heard from just now.
    pub async fn touch_device(&self, device_id: &str) -> Result<(), DbError> {
        sqlx::query("UPDATE linked_devices SET last_seen = ? WHERE id = ?")
            .bind(Utc::now().to_rfc3339())
            .bind(device_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn list_linked_devices(&self) -> Result<Vec<LinkedDevice>, DbError> {
        Ok(sqlx::query_as("SELECT * FROM linked_devices ORDER BY created_at, id").fetch_all(&self.pool).await?)
    }

    /// Every share of every Mac, by server name.
    pub async fn list_device_shares(&self) -> Result<Vec<DeviceShare>, DbError> {
        Ok(sqlx::query_as(&format!("{SHARES} ORDER BY s.name, d.server_id")).fetch_all(&self.pool).await?)
    }

    pub async fn device_share(&self, server_id: &str) -> Result<Option<DeviceShare>, DbError> {
        Ok(sqlx::query_as(&format!("{SHARES} WHERE d.server_id = ?")).bind(server_id).fetch_optional(&self.pool).await?)
    }

    /// Whether the bot is in the space `share` was read in: a turn that started before a move still
    /// has the server on its list.
    pub async fn share_is_for(&self, share: &DeviceShare, kwant_id: &str) -> Result<bool, DbError> {
        Ok(self.space_of_kwant(kwant_id).await?.is_some_and(|space| space.as_str() == share.space_id))
    }

    /// The shared server bots of `kwant_id`'s space call `name`. `None` when that server isn't one.
    pub async fn device_share_for_kwant(&self, kwant_id: &str, name: &str) -> Result<Option<DeviceShare>, DbError> {
        Ok(sqlx::query_as(&format!("{SHARES} WHERE s.name = ? AND s.space_id = (SELECT space_id FROM kwants WHERE id = ?)"))
            .bind(name)
            .bind(kwant_id)
            .fetch_optional(&self.pool)
            .await?)
    }

    /// What the shared server said it is and its tools, as the Mac last sent them.
    pub async fn device_share_tools(&self, server_id: &str) -> Result<Option<(Value, Vec<McpTool>)>, DbError> {
        let row: Option<(String, String)> = sqlx::query_as("SELECT server_info, tools_json FROM device_shares WHERE server_id = ?")
            .bind(server_id)
            .fetch_optional(&self.pool)
            .await?;
        let Some((info, tools)) = row else { return Ok(None) };
        let tools: Vec<Value> = serde_json::from_str(&tools)?;
        Ok(Some((serde_json::from_str(&info)?, tools.iter().filter_map(crate::mcp::client::tool_from_list_entry).collect())))
    }

    /// Saves the whole list a Mac sent, in one transaction. A share that is missing from it stays
    /// as a row (so a bot's own off switch survives) but is not shared any more. `None` when the
    /// Mac isn't linked with `session_id` any more: nothing was changed.
    pub async fn apply_device_shares(&self, device_id: &str, session_id: &str, list: &[ShareInput]) -> Result<Option<AppliedShares>, DbError> {
        let mut tx = self.begin_write().await?;
        if device_in(&mut tx, device_id).await?.is_none_or(|d| d.session_id != session_id) {
            return Ok(None);
        }
        let now = Utc::now().to_rfc3339();
        let spaces: Vec<String> =
            sqlx::query_as::<_, (String, String)>(OPEN_SPACES).fetch_all(&mut *tx).await?.into_iter().map(|(id, _)| id).collect();
        let removed: HashSet<String> = sqlx::query_scalar("SELECT share_id FROM device_shares_removed WHERE device_id = ?")
            .bind(device_id)
            .fetch_all(&mut *tx)
            .await?
            .into_iter()
            .collect();
        // The space a share had whose server is gone with it. It waits there until the person
        // switches the share off on the Mac, which makes the next time a new choice.
        let mut had_space: HashMap<String, String> = HashMap::new();
        for (share_id, space) in sqlx::query_as::<_, (String, String)>("SELECT share_id, space_id FROM device_share_spaces WHERE device_id = ?")
            .bind(device_id)
            .fetch_all(&mut *tx)
            .await?
        {
            if list.iter().any(|s| s.share_id == share_id) {
                had_space.insert(share_id, space);
            } else {
                sqlx::query(
                    "DELETE FROM device_share_spaces WHERE device_id = ?1 AND share_id = ?2 \
                     AND NOT EXISTS (SELECT 1 FROM device_shares WHERE device_id = ?1 AND share_id = ?2)",
                )
                .bind(device_id)
                .bind(&share_id)
                .execute(&mut *tx)
                .await?;
            }
        }
        let mut out = AppliedShares::default();
        let mut kept: HashSet<String> = HashSet::new();
        for share in list {
            let share_id = share.share_id.clone();
            if removed.contains(&share_id) {
                out.shares.push(SavedShare::Removed { share_id });
                continue;
            }
            let row: Option<(String, String, String, String)> = sqlx::query_as(
                "SELECT s.id, s.name, s.space_id, d.fingerprint FROM device_shares d JOIN mcp_servers s ON s.id = d.server_id \
                 WHERE d.device_id = ? AND d.share_id = ?",
            )
            .bind(device_id)
            .bind(&share_id)
            .fetch_optional(&mut *tx)
            .await?;
            let space = match &row {
                Some((_, _, space, _)) => Some(space.clone()),
                None => had_space.get(&share_id).or(share.space_id.as_ref()).or(spaces.first()).cloned(),
            };
            let Some(space_id) = space.filter(|s| spaces.contains(s)) else {
                out.shares.push(SavedShare::NoSpace { share_id });
                continue;
            };
            let (tools, info) = (serde_json::to_string(&share.tools)?, serde_json::to_string(&share.server_info)?);
            let (server_id, name) = match row {
                Some((server_id, name, _, fingerprint)) => {
                    if fingerprint != share.fingerprint {
                        // Another program behind the same share: nothing allowed for the old one holds
                        out.cleared.push(clear_grants(&mut tx, &space_id, &name).await?);
                        sqlx::query("UPDATE device_shares SET approval = 'ask' WHERE server_id = ?").bind(&server_id).execute(&mut *tx).await?;
                        out.other_program.push(server_id.clone());
                    }
                    sqlx::query(
                        "UPDATE device_shares SET shared = 1, fingerprint = ?, server_info = ?, tools_json = ?, updated_at = ? WHERE server_id = ?",
                    )
                    .bind(&share.fingerprint)
                    .bind(&info)
                    .bind(&tools)
                    .bind(&now)
                    .bind(&server_id)
                    .execute(&mut *tx)
                    .await?;
                    (server_id, name)
                }
                None => {
                    let name = free_name(&share_name(&share.name), &names_in(&mut tx, &space_id, "").await?);
                    // Answers left from an earlier server of this name aren't for this one
                    out.cleared.push(clear_grants(&mut tx, &space_id, &name).await?);
                    let server_id = uuid::Uuid::new_v4().to_string();
                    sqlx::query("INSERT INTO mcp_servers (id, name, transport, enabled, timeout_secs, space_id) VALUES (?, ?, ?, 1, ?, ?)")
                        .bind(&server_id)
                        .bind(&name)
                        .bind(DEVICE_TRANSPORT)
                        .bind(crate::device_link::proto::DEFAULT_TIMEOUT_SECS)
                        .bind(&space_id)
                        .execute(&mut *tx)
                        .await?;
                    sqlx::query(
                        "INSERT INTO device_shares (server_id, device_id, share_id, fingerprint, server_info, tools_json, updated_at) \
                         VALUES (?, ?, ?, ?, ?, ?, ?)",
                    )
                    .bind(&server_id)
                    .bind(device_id)
                    .bind(&share_id)
                    .bind(&share.fingerprint)
                    .bind(&info)
                    .bind(&tools)
                    .bind(&now)
                    .execute(&mut *tx)
                    .await?;
                    (server_id, name)
                }
            };
            sqlx::query(
                "INSERT INTO mcp_server_facts (server_id, reported_name, seen_at) VALUES (?, ?, ?) \
                 ON CONFLICT(server_id) DO UPDATE SET reported_name = excluded.reported_name, seen_at = excluded.seen_at",
            )
            .bind(&server_id)
            .bind(crate::mcp::home_floor::reported_name(&share.server_info))
            .bind(Utc::now())
            .execute(&mut *tx)
            .await?;
            note_space(&mut tx, device_id, &share_id, &space_id).await?;
            kept.insert(share_id.clone());
            out.shares.push(SavedShare::Kept { share_id, server_id, name, space_id });
        }
        // Switched off on the Mac, or refused now
        let on: Vec<(String, String, String, String)> = sqlx::query_as(
            "SELECT s.id, s.name, s.space_id, d.share_id FROM device_shares d JOIN mcp_servers s ON s.id = d.server_id \
             WHERE d.device_id = ? AND d.shared = 1",
        )
        .bind(device_id)
        .fetch_all(&mut *tx)
        .await?;
        for (server_id, name, space, _) in on.iter().filter(|(.., share_id)| !kept.contains(share_id)) {
            out.cleared.push(clear_grants(&mut tx, space, name).await?);
            sqlx::query("UPDATE device_shares SET shared = 0, approval = 'ask', updated_at = ? WHERE server_id = ?")
                .bind(&now)
                .bind(server_id)
                .execute(&mut *tx)
                .await?;
        }
        sqlx::query("UPDATE linked_devices SET last_seen = ? WHERE id = ?").bind(&now).bind(device_id).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(Some(out))
    }

    /// Forgets a Mac with everything it shared. `None` when it isn't linked.
    pub async fn remove_linked_device(&self, device_id: &str) -> Result<Option<Vec<ClearedGrants>>, DbError> {
        let mut tx = self.begin_write().await?;
        if device_in(&mut tx, device_id).await?.is_none() {
            return Ok(None);
        }
        let servers = servers_of(&mut tx, device_id).await?;
        let cleared = delete_servers(&mut tx, &servers).await?;
        forget_removed(&mut tx, device_id).await?;
        sqlx::query("DELETE FROM linked_devices WHERE id = ?").bind(device_id).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(Some(cleared))
    }

    /// Deletes one shared server and notes it, so its Mac's next list doesn't bring it back:
    /// `(device id, share id, what was cleared)`. `None` when it isn't a shared server.
    pub async fn remove_device_share(&self, server_id: &str) -> Result<Option<(String, String, Vec<ClearedGrants>)>, DbError> {
        let mut tx = self.begin_write().await?;
        let row: Option<(String, String, String, String)> = sqlx::query_as(
            "SELECT d.device_id, d.share_id, s.name, s.space_id FROM device_shares d JOIN mcp_servers s ON s.id = d.server_id WHERE d.server_id = ?",
        )
        .bind(server_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((device_id, share_id, name, space)) = row else { return Ok(None) };
        sqlx::query("INSERT OR IGNORE INTO device_shares_removed (device_id, share_id) VALUES (?, ?)")
            .bind(&device_id)
            .bind(&share_id)
            .execute(&mut *tx)
            .await?;
        let cleared = delete_servers(&mut tx, &[(server_id.to_string(), name, space)]).await?;
        tx.commit().await?;
        Ok(Some((device_id, share_id, cleared)))
    }

    /// Whether a shared server asks before every tool ("ask") or follows each bot's own setting
    /// ("bot"). `false` when it isn't a shared server.
    pub async fn set_device_share_approval(&self, server_id: &str, approval: &str) -> Result<bool, DbError> {
        let r = sqlx::query("UPDATE device_shares SET approval = ? WHERE server_id = ?").bind(approval).bind(server_id).execute(&self.pool).await?;
        Ok(r.rows_affected() > 0)
    }

    /// Gives a shared server to another space: a free name there, asking again, no bot's switch or
    /// "Always allow" carried over. The caller checks the space. `None` when it isn't a shared
    /// server.
    pub async fn move_device_share(&self, server_id: &str, space_id: &str) -> Result<Option<Vec<ClearedGrants>>, DbError> {
        let mut tx = self.begin_write().await?;
        let row: Option<(String, String, String, String)> = sqlx::query_as(
            "SELECT s.name, s.space_id, d.device_id, d.share_id FROM device_shares d JOIN mcp_servers s ON s.id = d.server_id WHERE d.server_id = ?",
        )
        .bind(server_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((name, from, device_id, share_id)) = row else { return Ok(None) };
        if from == space_id {
            return Ok(Some(Vec::new()));
        }
        let mut cleared = vec![clear_grants(&mut tx, &from, &name).await?];
        let taken = names_in(&mut tx, space_id, server_id).await?;
        let is_taken = taken.iter().any(|t| t.trim().eq_ignore_ascii_case(&name));
        let new_name = if is_taken { free_name(&share_name(&name), &taken) } else { name.clone() };
        cleared.push(clear_grants(&mut tx, space_id, &new_name).await?);
        for table in ["kwant_mcp_disabled", "kwant_mcp_servers"] {
            sqlx::query(&format!("DELETE FROM {table} WHERE server_id = ?")).bind(server_id).execute(&mut *tx).await?;
        }
        sqlx::query("UPDATE mcp_servers SET name = ?, space_id = ? WHERE id = ?")
            .bind(&new_name)
            .bind(space_id)
            .bind(server_id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE device_shares SET approval = 'ask' WHERE server_id = ?").bind(server_id).execute(&mut *tx).await?;
        note_space(&mut tx, &device_id, &share_id, space_id).await?;
        tx.commit().await?;
        Ok(Some(cleared))
    }

    /// Deletes the "Always allow" answers saved under these server names in the server's space (a
    /// shared server was renamed).
    pub async fn clear_server_grants(&self, server_id: &str, names: &[&str]) -> Result<Vec<ClearedGrants>, DbError> {
        let mut tx = self.begin_write().await?;
        let space: Option<String> =
            sqlx::query_scalar("SELECT space_id FROM mcp_servers WHERE id = ?").bind(server_id).fetch_optional(&mut *tx).await?;
        let Some(space) = space else { return Ok(Vec::new()) };
        let mut cleared = Vec::new();
        for name in names {
            cleared.push(clear_grants(&mut tx, &space, name).await?);
        }
        tx.commit().await?;
        Ok(cleared)
    }

    /// Saves one ended call and drops what is too old or too many.
    pub async fn log_device_call(&self, call: &DeviceCall) -> Result<(), DbError> {
        let mut tx = self.begin_write().await?;
        sqlx::query(
            "INSERT OR REPLACE INTO device_call_log (id, at, device_id, server_name, tool, kwant_id, turn_id, outcome, ms, bytes) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&call.id)
        .bind(&call.at)
        .bind(&call.device_id)
        .bind(&call.server_name)
        .bind(&call.tool)
        .bind(&call.kwant_id)
        .bind(&call.turn_id)
        .bind(&call.outcome)
        .bind(call.ms)
        .bind(call.bytes)
        .execute(&mut *tx)
        .await?;
        sqlx::query("DELETE FROM device_call_log WHERE at < ?")
            .bind((Utc::now() - chrono::Duration::days(CALL_LOG_DAYS)).to_rfc3339())
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM device_call_log WHERE rowid NOT IN (SELECT rowid FROM device_call_log ORDER BY at DESC, id LIMIT ?)")
            .bind(CALL_LOG_ROWS)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    /// The last 100 calls of a shared server, newest first; of every one without an id.
    pub async fn list_device_calls(&self, server_id: Option<&str>) -> Result<Vec<DeviceCall>, DbError> {
        Ok(sqlx::query_as(
            "SELECT c.* FROM device_call_log c WHERE ?1 IS NULL OR EXISTS (SELECT 1 FROM device_shares d JOIN mcp_servers s ON s.id = d.server_id \
             WHERE d.server_id = ?1 AND d.device_id = c.device_id AND s.name = c.server_name) ORDER BY c.at DESC, c.id LIMIT 100",
        )
        .bind(server_id)
        .fetch_all(&self.pool)
        .await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shares_name_fits_a_server_name() {
        for (from, to) in [
            ("blender", "blender"),
            ("Roblox Studio", "Roblox_Studio"),
            ("a__b", "a_b"),
            ("  __x!!  ", "x"),
            ("-odd-", "odd-"),
            ("миша", "shared"),
            ("", "shared"),
            ("kwnt", "shared"),
            ("kwnt_tools", "shared"),
            ("Kwant", "shared"),
        ] {
            assert_eq!(share_name(from), to, "{from:?}");
        }
        let long = free_name(&share_name(&"x".repeat(200)), &["x".repeat(NAME_CHARS)]);
        assert!(long.ends_with("_mac") && crate::mcp::usable_server_name(&long), "{long}");
    }

    #[test]
    fn a_taken_name_gets_a_number() {
        let taken = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        assert_eq!(free_name("blender", &taken(&["other"])), "blender");
        assert_eq!(free_name("blender", &taken(&["Blender "])), "blender_mac");
        assert_eq!(free_name("blender", &taken(&["blender", "BLENDER_mac", "blender_mac2"])), "blender_mac3");
    }
}
