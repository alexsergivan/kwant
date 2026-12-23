//! kwant Life's Composio key and the bots' Composio key can't be equal, in either direction
//! (Life spec §5.1). One module owns both checks, so there is one definition of "matches".
//!
//! - Bots' side: every writer of a bots' key (the Composio connector's add, switch and key
//!   replace; MCP create and edit; the one-step MCP installs; the sealed move import) calls
//!   [`refuse_life_key`] or [`refuse_life_key_in_server`] before it stores anything or calls
//!   Composio. `tests/life_key_guard_test.rs` scans `src/` so a new writer can't skip it.
//! - Life's side: the Life key sheet calls [`refuse_bots_key`] before it checks or keeps a key.
//!
//! The guard is against accidental reuse by the person: bots can't reach any of these writers. A
//! key split across two values is not matched (stated non-goal). Neither check logs or echoes a
//! value. A vault that can't be read counts as "no Life key" (the check fails open, with a
//! warning that names no value), so a broken vault never blocks the bots' setup.

use crate::db::models::McpServer;
use crate::db::space_move::SealedConnection;
use crate::server::AppState;
use axum::{http::StatusCode, response::IntoResponse, response::Response, Json};
use base64::Engine;
use serde_json::{json, Value};
use zeroize::Zeroizing;

/// Bots' side: the value carries kwant Life's key.
pub const SAME_AS_LIFE: &str = "That key belongs to kwant Life. Use a different Composio project for your bots.";
/// Life's side: the key is one of the bots' values.
pub const SAME_AS_BOTS: &str = "That's your bots' Composio key. Life needs its own project so your bots can't reach \
    these apps. Make a second project at composio.dev and paste its key.";
/// The move import: a moved-in connection carries kwant Life's key.
pub const MOVE_SAME_AS_LIFE: &str =
    "This space carries kwant Life's Composio key in one of its connections. Remove it there, then move again.";

/// Keys shorter than this never match by containment, so a short value can't block an
/// unrelated key (a Composio key is longer).
const MIN_CONTAINED: usize = 16;

/// A refused key: 422 with one of the texts above. Never carries either value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyClash {
    SameAsLife,
    SameAsBots,
    MoveSameAsLife,
}

impl KeyClash {
    pub fn code(self) -> &'static str {
        match self {
            Self::SameAsLife | Self::MoveSameAsLife => "same_as_life",
            Self::SameAsBots => "same_as_bots",
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::SameAsLife => SAME_AS_LIFE,
            Self::SameAsBots => SAME_AS_BOTS,
            Self::MoveSameAsLife => MOVE_SAME_AS_LIFE,
        }
    }

    pub fn body(self) -> Value {
        json!({"error": self.message(), "code": self.code()})
    }

    pub fn reply(self) -> (StatusCode, Json<Value>) {
        (StatusCode::UNPROCESSABLE_ENTITY, Json(self.body()))
    }
}

impl IntoResponse for KeyClash {
    fn into_response(self) -> Response {
        self.reply().into_response()
    }
}

fn equal_ct(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn strip_bearer(value: &str) -> &str {
    let v = value.trim();
    match v.get(..7) {
        Some(head) if head.eq_ignore_ascii_case("bearer ") => v[7..].trim(),
        _ => v,
    }
}

fn plain_match(value: &str, key: &str) -> bool {
    let v = strip_bearer(value);
    equal_ct(v.as_bytes(), key.as_bytes()) || (key.len() >= MIN_CONTAINED && v.contains(key))
}

/// Whether `value` carries `key`: as given, once percent-decoded, and (for a `Basic ` value) as
/// the base64-decoded text of the rest. Each form is trimmed, loses a leading `Bearer ` (any
/// case), then is equal to the key (constant time) or contains it (keys of 16+ characters).
pub fn matches(value: &str, key: &str) -> bool {
    let key = key.trim();
    if key.is_empty() {
        return false;
    }
    if plain_match(value, key) {
        return true;
    }
    let decoded = Zeroizing::new(percent_encoding::percent_decode_str(value).decode_utf8_lossy().into_owned());
    if plain_match(&decoded, key) {
        return true;
    }
    for form in [value, decoded.as_str()] {
        let v = form.trim();
        let Some(head) = v.get(..6) else { continue };
        if !head.eq_ignore_ascii_case("basic ") {
            continue;
        }
        let rest = v[6..].trim().trim_end_matches('=');
        let Ok(bytes) = base64::engine::general_purpose::STANDARD_NO_PAD.decode(rest) else { continue };
        let text = Zeroizing::new(String::from_utf8_lossy(&bytes).into_owned());
        if plain_match(&text, key) {
            return true;
        }
    }
    false
}

/// Every place an MCP server can carry a key: each header value, each env value, each `args`
/// item, `command` and `url`.
pub fn server_values(server: &McpServer) -> impl Iterator<Item = &str> {
    server
        .headers
        .values()
        .chain(server.env.values())
        .chain(server.args.iter())
        .map(String::as_str)
        .chain(server.command.as_deref())
        .chain(server.url.as_deref())
}

/// The same fields of a connection a sealed move carries.
pub fn sealed_values(conn: &SealedConnection) -> impl Iterator<Item = &str> {
    conn.headers
        .values()
        .chain(conn.env.values())
        .chain(conn.args.iter())
        .map(String::as_str)
        .chain(conn.command.as_deref())
        .chain(conn.url.as_deref())
}

/// kwant Life's Composio keys on this kwant: the vault entry of the Life key sheet, and on hosted
/// also the env key.
async fn life_keys(state: &AppState) -> Vec<Zeroizing<String>> {
    let mut keys = Vec::new();
    match life_vault_key(state).await {
        Ok(Some(k)) => keys.push(k),
        Ok(None) => {}
        Err(()) => tracing::warn!("life key guard: the vault couldn't be read; checking without Life's saved key"),
    }
    if state.config.hosted {
        if let Some(k) = state.config.life_composio_key.as_ref() {
            keys.push(Zeroizing::new(k.expose().to_string()));
        }
    }
    keys.retain(|k| !k.trim().is_empty());
    keys
}

async fn life_vault_key(state: &AppState) -> Result<Option<Zeroizing<String>>, ()> {
    use crate::life::composio::{KEY_NAME, KEY_ORIGIN};
    use crate::sandbox::credentials::CredentialStore;
    let store: &dyn CredentialStore = state.credentials.as_ref();
    let list = store.list(crate::life::VAULT_OWNER).await.map_err(|_| ())?;
    let Some(meta) = list.into_iter().find(|m| m.username == KEY_NAME && m.origin == KEY_ORIGIN) else {
        return Ok(None);
    };
    Ok(store.get(crate::life::VAULT_OWNER, &meta.id).await.map_err(|_| ())?.map(|c| Zeroizing::new(c.password)))
}

/// Bots' side: `Err(SameAsLife)` when `value` carries kwant Life's Composio key. No Life key
/// stored → `Ok`.
pub async fn refuse_life_key(state: &AppState, value: &str) -> Result<(), KeyClash> {
    refuse_life_key_in(state, std::iter::once(value)).await
}

/// Bots' side, the server form: [`refuse_life_key`] on every value [`server_values`] yields.
pub async fn refuse_life_key_in_server(state: &AppState, server: &McpServer) -> Result<(), KeyClash> {
    refuse_life_key_in(state, server_values(server)).await
}

/// The move import: [`refuse_life_key`] on every value of every moved-in connection.
pub async fn refuse_life_key_in_sealed(state: &AppState, conns: &[SealedConnection]) -> Result<(), KeyClash> {
    refuse_life_key_in(state, conns.iter().flat_map(sealed_values)).await.map_err(|_| KeyClash::MoveSameAsLife)
}

async fn refuse_life_key_in<'v>(state: &AppState, values: impl Iterator<Item = &'v str>) -> Result<(), KeyClash> {
    let keys = life_keys(state).await;
    if keys.is_empty() {
        return Ok(());
    }
    for value in values {
        if keys.iter().any(|k| matches(value, k)) {
            return Err(KeyClash::SameAsLife);
        }
    }
    Ok(())
}

/// Every value the bots' side could hold a key in: every header, env, `args`, `command` and url
/// value of every `mcp_servers` row in every space (the Composio connector's `x-api-key` header
/// is one of them).
async fn bots_values(state: &AppState) -> Result<Vec<Zeroizing<String>>, crate::db::DbError> {
    let servers = state.db.all_mcp_server_values().await?;
    Ok(servers.iter().flat_map(server_values).map(|v| Zeroizing::new(v.to_string())).collect())
}

/// Life's side (the Life key sheet): `Err(SameAsBots)` when `key` matches any bots' value. A
/// database that can't be read refuses (Life's key is new, so waiting costs nothing).
pub async fn refuse_bots_key(state: &AppState, key: &str) -> Result<(), KeyClash> {
    let Ok(values) = bots_values(state).await else {
        return Err(KeyClash::SameAsBots);
    };
    if values.iter().any(|v| matches(v, key)) {
        return Err(KeyClash::SameAsBots);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "ak_LifeKey0123456789abcdef";

    #[test]
    fn matches_percent_encoded_and_basic_auth() {
        let b64 = |s: &str| base64::engine::general_purpose::STANDARD.encode(s);
        // raw, Bearer, contained
        assert!(matches(KEY, KEY));
        assert!(matches(&format!("  Bearer {KEY} "), KEY));
        assert!(matches(&format!("bEaReR {KEY}"), KEY));
        assert!(matches(&format!("https://x.example/mcp?api_key={KEY}&u=1"), KEY));
        // fully percent-encoded
        let enc: String = KEY.bytes().map(|b| format!("%{b:02X}")).collect();
        assert!(matches(&format!("https://x.example/mcp?api_key={enc}"), KEY));
        // Basic with user:key, with key:, lower-case basic, without padding
        assert!(matches(&format!("Basic {}", b64(&format!("user:{KEY}"))), KEY));
        assert!(matches(&format!("Basic {}", b64(&format!("{KEY}:"))), KEY));
        assert!(matches(&format!("basic {}", b64(&format!("{KEY}:"))), KEY));
        assert!(matches(&format!("Basic {}", b64(&format!("u:{KEY}")).trim_end_matches('=')), KEY));
        // a non-base64 Basic value: no match, no panic
        assert!(!matches("Basic %%%not-base64%%%", KEY));
        assert!(!matches("Basic ", KEY));
        // a different key, a short key by containment, empty
        assert!(!matches("Bearer ak_SomeOtherKey9876543210zyx", KEY));
        assert!(!matches("Basic dXNlcjphawo=", KEY));
        assert!(!matches("xx-short-key-xx", "short-key"));
        assert!(matches("short-key", "short-key"));
        assert!(!matches(KEY, "  "));
    }
}
