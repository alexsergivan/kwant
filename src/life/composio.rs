//! kwant Life's own Composio reader (Life spec §5, slice G1e): one executor, one rule.
//!
//! - Life has its own Composio project. Its key comes from two places only: on hosted the env
//!   `KWNT_LIFE_COMPOSIO_KEY` (the Cloud flag), self-hosted the vault (owner `kwnt-life`, name
//!   `composio-key`) written by the Life key sheet. Never the bots' key (`life::key_guard`).
//! - Life's Composio user is `kwant-life-<install8>-<space>`, never the bots' `kwant-<space>`.
//! - [`run`] reads: it checks [`ALLOWED`] before anything else, claims one call of the monthly
//!   budget (§5.8), and executes exactly one slug through a Life read session whose tool filter is
//!   that same list. [`run_send`] is the only other caller of `execute_tool`, and runs only the
//!   slugs in [`SEND_AFTER_YES`] (G1m gives it the approved-send token).
//!
//! Slug names are pinned from Composio's public toolkit pages; the recorded lists live in
//! `tests/fixtures/life_composio/<toolkit>_tools.json`.

use crate::config::Config;
use crate::db::{Database, DbError};
use crate::life::send;
use crate::life::sources::Kind;
use crate::mcp::composio::{self, ComposioApi, ComposioError, Via};
use crate::sandbox::credentials::{CredentialStore, StoreError};
use crate::server::AppState;
use chrono::{DateTime, Utc};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use tokio::sync::Semaphore;
use zeroize::Zeroizing;

/// Life's Composio reads per space per month on a self-hosted kwant (§5.8).
pub const READS_PER_MONTH_SELF: i64 = 3000;
/// The same on kwant Cloud when `KWNT_LIFE_COMPOSIO_READS_PER_MONTH` is unset.
pub const READS_PER_MONTH_CLOUD: i64 = 500;
/// Life's Composio calls in flight per space at once.
pub const MAX_IN_FLIGHT: usize = 3;
/// The vault entry of Life's key (owner [`crate::life::VAULT_OWNER`]).
pub const KEY_NAME: &str = "composio-key";
pub const KEY_ORIGIN: &str = "https://backend.composio.dev";
/// The settings row with this install's 8 hex characters.
pub const INSTALL_SETTING: &str = "life_install_id";

/// The read slugs, one list per kind, and nothing else (§5.3). Never a write: see
/// `no_write_verbs_in_allowlist`.
pub const ALLOWED: &[(Kind, &[&str])] = &[
    (Kind::ComposioCalendar, &["GOOGLECALENDAR_EVENTS_LIST"]),
    (Kind::ComposioGmail, &["GMAIL_FETCH_EMAILS", "GMAIL_FETCH_MESSAGE_BY_MESSAGE_ID", "GMAIL_GET_PEOPLE"]),
    (Kind::ComposioNotion, &["NOTION_SEARCH_NOTION_PAGE", "NOTION_GET_PAGE_MARKDOWN", "NOTION_FETCH_BLOCK_CONTENTS"]),
    (Kind::ComposioOutlookCalendar, &["OUTLOOK_GET_CALENDAR_VIEW"]),
    (Kind::ComposioOutlookMail, &["OUTLOOK_LIST_MESSAGES", "OUTLOOK_GET_MESSAGE"]),
];

/// The only writes Life can make, each after the person taps Send on a card that shows exactly
/// what goes out (§5.7.1). A new slug here is a reviewed change of `send_after_yes_is_exactly`.
pub const SEND_AFTER_YES: &[(Kind, &[&str])] = &[
    (Kind::ComposioGmail, &["GMAIL_SEND_EMAIL", "GMAIL_REPLY_TO_THREAD"]),
    (Kind::ComposioCalendar, &["GOOGLECALENDAR_CREATE_EVENT"]),
];

fn listed(list: &'static [(Kind, &'static [&'static str])], kind: Kind) -> &'static [&'static str] {
    list.iter().find(|(k, _)| *k == kind).map(|(_, slugs)| *slugs).unwrap_or(&[])
}

/// The read slugs of `kind` (empty for a kind that isn't a Composio kind).
pub fn allowed_slugs(kind: Kind) -> &'static [&'static str] {
    listed(ALLOWED, kind)
}

/// Whether [`run`] may execute `slug` for `kind`: in that kind's read list, and never a send.
pub fn allowed(kind: Kind, slug: &str) -> bool {
    allowed_slugs(kind).contains(&slug) && !SEND_AFTER_YES.iter().any(|(_, s)| s.contains(&slug))
}

/// Whether [`run_send`] may execute `slug` for `kind`.
pub fn send_allowed(kind: Kind, slug: &str) -> bool {
    listed(SEND_AFTER_YES, kind).contains(&slug)
}

/// The Composio app (toolkit slug) of a Composio kind.
pub fn toolkit(kind: Kind) -> Option<&'static str> {
    Some(match kind {
        Kind::ComposioGmail => "gmail",
        Kind::ComposioCalendar => "googlecalendar",
        Kind::ComposioNotion => "notion",
        Kind::ComposioOutlookMail | Kind::ComposioOutlookCalendar => "outlook",
        _ => return None,
    })
}

/// The Composio kind of a toolkit in a route (`gmail`, `googlecalendar`, `notion`, `outlook`).
pub fn kind_of_toolkit(toolkit: &str) -> Option<Kind> {
    Some(match toolkit {
        "gmail" => Kind::ComposioGmail,
        "googlecalendar" => Kind::ComposioCalendar,
        "notion" => Kind::ComposioNotion,
        "outlook" => Kind::ComposioOutlookMail,
        _ => return None,
    })
}

/// Life's Composio user for `space` on the install `install` (8 hex characters).
pub fn life_user(install: &str, space: &str) -> String {
    format!("kwant-life-{install}-{space}")
}

/// This install's id for Life's Composio users: 8 random hex characters, made once and kept in
/// settings `life_install_id`, so two installs that share one project don't share users. On
/// Cloud too (hosted config names no tenant; each hosted kwant is its own install).
pub async fn install_id(db: &Database) -> Result<String, DbError> {
    let made = uuid::Uuid::new_v4().simple().to_string()[..8].to_string();
    db.set_setting_if_blank(INSTALL_SETTING, &made).await?;
    Ok(db.get_setting(INSTALL_SETTING).await?.filter(|v| v.len() == 8 && v.chars().all(|c| c.is_ascii_hexdigit())).unwrap_or(made))
}

/// Where Life's Composio key comes from.
pub enum KeySource {
    /// Self-hosted: the vault entry the Life key sheet wrote.
    Vault(Zeroizing<String>),
    /// Hosted: kwant Cloud's own Life project (env `KWNT_LIFE_COMPOSIO_KEY`).
    Cloud(Zeroizing<String>),
    /// No usable key: `needs_key`, `needs_project_key` (a `ck_` Connect key) or `cloud_off`.
    None { reason: &'static str },
    /// The password store couldn't be read, so nobody knows whether a key is saved: no call goes
    /// out, and nobody is told to paste one.
    Unreadable(StoreError),
}

impl KeySource {
    pub fn secret(&self) -> Option<&str> {
        match self {
            Self::Vault(k) | Self::Cloud(k) => Some(k.as_str()),
            Self::None { .. } | Self::Unreadable(_) => None,
        }
    }

    /// `vault` or `cloud` for a source's config; the reason when there is no key.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Vault(_) => "vault",
            Self::Cloud(_) => "cloud",
            Self::None { reason } => reason,
            Self::Unreadable(_) => "error",
        }
    }
}

/// The key Life saved in the vault, if any (self-hosted only). `Err` when the store can't be
/// read, which is not the same as no key.
pub async fn vault_key(state: &AppState) -> Result<Option<Zeroizing<String>>, StoreError> {
    let store: &dyn CredentialStore = state.credentials.as_ref();
    let list = store.list(crate::life::VAULT_OWNER).await?;
    let Some(meta) = list.into_iter().find(|m| m.username == KEY_NAME && m.origin == KEY_ORIGIN) else {
        return Ok(None);
    };
    Ok(store.get(crate::life::VAULT_OWNER, &meta.id).await?.map(|c| Zeroizing::new(c.password)))
}

/// Life's Composio key: two sources only (§5.1), never the bots' key.
pub async fn key(state: &AppState) -> KeySource {
    if state.config.hosted {
        return match state.config.life_composio_key.as_ref() {
            Some(k) => KeySource::Cloud(Zeroizing::new(k.expose().to_string())),
            None => KeySource::None { reason: "cloud_off" },
        };
    }
    match vault_key(state).await {
        Ok(Some(k)) if composio::key_kind(&k) == Some(composio::KeyKind::Connect) => KeySource::None { reason: "needs_project_key" },
        Ok(Some(k)) => KeySource::Vault(k),
        Ok(None) => KeySource::None { reason: "needs_key" },
        Err(e) => {
            tracing::warn!("life composio: vault: {e}");
            KeySource::Unreadable(e)
        }
    }
}

/// Life's Composio reads per space per month on this kwant.
pub fn reads_cap(config: &Config) -> i64 {
    if config.hosted {
        config.life_composio_reads_per_month.unwrap_or(READS_PER_MONTH_CLOUD)
    } else {
        READS_PER_MONTH_SELF
    }
}

/// One slug with its arguments. Arguments are built by kwant from fixed structs, never from text
/// a model or a page wrote.
pub struct LifeCall {
    pub slug: &'static str,
    pub args: Value,
}

/// Who calls Composio for Life, and for which space.
pub struct Life<'a> {
    pub api: &'a ComposioApi,
    pub db: &'a Database,
    pub key: &'a str,
    /// `kwant-life-<install8>-<space>`.
    pub user: &'a str,
    pub space: &'a str,
    pub reads_cap: i64,
    pub now: DateTime<Utc>,
}

/// A read that ran: Composio's `data`, and the read session it used (the caller keeps it in the
/// source's `config`; it isn't a secret).
#[derive(Debug, Clone, PartialEq)]
pub struct Ran {
    pub data: Value,
    pub session_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LifeComposioError {
    /// Not on the list for this kind: no request was made.
    Refused,
    /// This month's reads are used up: no request was made.
    Budget,
    /// Composio refused the key or has no connected account: sign in again.
    Reconnect,
    /// Composio asked kwant to slow down.
    Waiting { retry_after: Option<u64> },
    /// Anything else, in kwant's words (never Composio's body).
    Error(String),
}

impl LifeComposioError {
    /// The source's `last_status` for this error.
    pub fn status(&self) -> &'static str {
        match self {
            Self::Refused | Self::Error(_) => "error",
            Self::Budget | Self::Waiting { .. } => "waiting",
            Self::Reconnect => "reconnect",
        }
    }

    pub fn message(&self) -> String {
        match self {
            Self::Refused => "Life doesn't read that.".into(),
            Self::Budget => "I've read a lot this month; I'll look again on the 1st.".into(),
            Self::Reconnect => "Sign in to this app again so I can keep reading it.".into(),
            Self::Waiting { .. } => "Composio asked me to wait; I'll try again later.".into(),
            Self::Error(m) => m.clone(),
        }
    }
}

const COULD_NOT_READ: &str = "Composio couldn't be reached; I'll try again later.";

fn no_account(text: &str) -> bool {
    let t = text.to_ascii_lowercase();
    t.contains("connected account") || t.contains("no connection") || t.contains("not connected")
}

fn from_composio(e: ComposioError) -> LifeComposioError {
    match e {
        ComposioError::KeyRefused | ComposioError::KeyNoAccess => LifeComposioError::Reconnect,
        // Composio's errors carry no headers here, so no retry-after
        ComposioError::Upstream(429, _) => LifeComposioError::Waiting { retry_after: None },
        ComposioError::Upstream(_, m) if no_account(&m) => LifeComposioError::Reconnect,
        _ => LifeComposioError::Error(COULD_NOT_READ.into()),
    }
}

/// Composio's execute answer (`{data, error, successful?}`) as Life's result.
fn answer(body: Value) -> Result<Value, LifeComposioError> {
    let error = match &body["error"] {
        Value::Null => None,
        Value::String(s) if s.trim().is_empty() => None,
        Value::String(s) => Some(s.clone()),
        other => Some(other.to_string()),
    };
    if let Some(e) = error {
        return Err(if no_account(&e) { LifeComposioError::Reconnect } else { LifeComposioError::Error(COULD_NOT_READ.into()) });
    }
    if body["successful"] == Value::Bool(false) {
        return Err(LifeComposioError::Error(COULD_NOT_READ.into()));
    }
    Ok(body.get("data").cloned().unwrap_or(Value::Null))
}

fn in_flight(space: &str) -> Arc<Semaphore> {
    static MAP: OnceLock<Mutex<HashMap<String, Arc<Semaphore>>>> = OnceLock::new();
    let mut map = MAP.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    map.entry(space.to_string()).or_insert_with(|| Arc::new(Semaphore::new(MAX_IN_FLIGHT))).clone()
}

/// Reads with exactly one slug for `kind`. Refuses anything outside [`ALLOWED`] (and every
/// [`SEND_AFTER_YES`] slug) before any network call, then claims one read of this month's budget,
/// then executes through `session` (a Life read session of this kind), or a new read session when
/// there is none or it went stale.
pub async fn run(life: &Life<'_>, kind: Kind, session: Option<&str>, call: LifeCall) -> Result<Ran, LifeComposioError> {
    if !allowed(kind, call.slug) {
        tracing::warn!("life composio refused {} {}", kind.as_str(), call.slug);
        return Err(LifeComposioError::Refused);
    }
    let Some(toolkit) = toolkit(kind) else {
        return Err(LifeComposioError::Refused);
    };
    match life.db.life_composio_claim_read(life.space, life.reads_cap, life.now).await {
        Ok(true) => {}
        Ok(false) => return Err(LifeComposioError::Budget),
        Err(_) => return Err(LifeComposioError::Error(COULD_NOT_READ.into())),
    }
    let gate = in_flight(life.space);
    let _permit = gate.acquire().await.map_err(|_| LifeComposioError::Error(COULD_NOT_READ.into()))?;
    let enable = allowed_slugs(kind);
    let mut session_id = match session {
        Some(s) => s.to_string(),
        None => life.api.create_tool_session(life.key, life.user, toolkit, enable).await.map_err(from_composio)?,
    };
    let mut fresh = session.is_none();
    loop {
        match life.api.execute_tool(life.key, life.user, call.slug, &call.args, Via::Session(&session_id)).await {
            Ok(body) => return answer(body).map(|data| Ran { data, session_id }),
            // A stale session: make a new one once (the read was claimed once)
            Err(ComposioError::Upstream(404, _)) if !fresh => {
                session_id = life.api.create_tool_session(life.key, life.user, toolkit, enable).await.map_err(from_composio)?;
                fresh = true;
            }
            Err(e) => return Err(from_composio(e)),
        }
    }
}

/// How one send call ended when it didn't surely go out (§5.7.6). Only the kind of end is
/// kept: never Composio's body, an address or a subject.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendFail {
    /// Not on the send list for this kind: no request was made.
    Refused,
    /// Composio refused the key, or the Google account isn't connected: nothing went out.
    Reconnect,
    /// Google Calendar can't write for this account (a 403 or an insufficient scope): nothing
    /// went out, and the card offers the `.ics` file instead (§5.7.9).
    Scope,
    /// A definite refusal (a 4xx, or Composio's own `successful: false`): nothing went out.
    Rejected,
    /// A timeout, a 5xx or no answer: it may have gone out, so it is never retried.
    Unknown,
}

fn scope_words(text: &str) -> bool {
    let t = text.to_ascii_lowercase();
    ["insufficient", "scope", "permission_denied", "permission denied", "forbidden", "403"].iter().any(|w| t.contains(w))
}

fn send_fail(e: ComposioError, calendar: bool) -> SendFail {
    match e {
        ComposioError::KeyRefused => SendFail::Reconnect,
        // Composio's 403: for Calendar the scope fallback (harmless if it was the key: the
        // card offers the file and the tile says reconnect)
        ComposioError::KeyNoAccess if calendar => SendFail::Scope,
        ComposioError::KeyNoAccess => SendFail::Reconnect,
        ComposioError::Upstream(_, m) if no_account(&m) => SendFail::Reconnect,
        ComposioError::Upstream(_, m) if calendar && scope_words(&m) => SendFail::Scope,
        // Too large or unreadable after a 2xx, a timeout status or a server error: maybe sent
        ComposioError::Upstream(s, _) if (200..300).contains(&s) || s == 408 || s >= 500 => SendFail::Unknown,
        // A bad slug (0) or a 4xx: Composio refused it before anything went out
        ComposioError::Upstream(_, _) => SendFail::Rejected,
        ComposioError::Unreachable => SendFail::Unknown,
    }
}

/// The send's answer envelope. Composio ran the tool and Google answered: an error there is
/// definite (nothing went out).
fn send_answer(body: Value, calendar: bool) -> Result<Value, SendFail> {
    let error = match &body["error"] {
        Value::Null => None,
        Value::String(s) if s.trim().is_empty() => None,
        Value::String(s) => Some(s.clone()),
        other => Some(other.to_string()),
    };
    if let Some(e) = error {
        return Err(if no_account(&e) {
            SendFail::Reconnect
        } else if calendar && scope_words(&e) {
            SendFail::Scope
        } else {
            SendFail::Rejected
        });
    }
    if body["successful"] == Value::Bool(false) {
        return Err(SendFail::Rejected);
    }
    Ok(body.get("data").cloned().unwrap_or(Value::Null))
}

/// Sends an approved send with its one [`SEND_AFTER_YES`] slug, directly for the connected
/// account recorded on the approved payload. Counted in the month's `sends`, never blocked by the
/// read budget. Takes only a [`send::Approved`], which only `life::send` can build from a row the
/// person approved, and its only caller is `life::send::run_approved` (G1m; a source scan in
/// `tests/life_send_test.rs` keeps it that way). One request, never retried.
pub(crate) async fn run_send(life: &Life<'_>, approved: &send::Approved) -> Result<Value, SendFail> {
    let (kind, slug) = (approved.source_kind(), approved.slug());
    if !send_allowed(kind, slug) {
        tracing::warn!("life composio refused {} send", kind.as_str());
        return Err(SendFail::Refused);
    }
    let calendar = kind == Kind::ComposioCalendar;
    let _ = life.db.life_composio_count_send(life.space, life.now).await;
    let gate = in_flight(life.space);
    let _permit = gate.acquire().await.map_err(|_| SendFail::Rejected)?;
    let body = life
        .api
        .execute_tool(life.key, life.user, slug, approved.args(), Via::Direct { connected_account_id: approved.account_id() })
        .await
        .map_err(|e| send_fail(e, calendar))?;
    send_answer(body, calendar)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{routing::post, Json, Router};
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// §5.8: a month whose reads are used up still sends what the person approved.
    #[tokio::test]
    async fn sends_not_blocked_by_read_budget() {
        let hits = Arc::new(AtomicUsize::new(0));
        let h = hits.clone();
        let app = Router::new().route(
            "/api/v3.1/tools/execute/:slug",
            post(move || {
                let h = h.clone();
                async move {
                    h.fetch_add(1, Ordering::SeqCst);
                    Json(serde_json::json!({"data": {"id": "sent-1"}, "error": null, "successful": true}))
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let api = ComposioApi::new(&url);
        let now = Utc::now();
        let life = Life { api: &api, db: &db, key: "ak_life_test_key_0123456789", user: "kwant-life-0a1b2c3d-default", space: "default", reads_cap: 1, now };
        assert!(db.life_composio_claim_read("default", 1, now).await.unwrap());
        assert!(!db.life_composio_claim_read("default", 1, now).await.unwrap(), "the read budget is used up");
        let read = run(&life, Kind::ComposioGmail, Some("sess_1"), LifeCall { slug: "GMAIL_FETCH_EMAILS", args: serde_json::json!({}) }).await;
        assert_eq!(read, Err(LifeComposioError::Budget));
        let mut row = sending_row();
        let approved = send::approved(&row).expect("an approved row in sending");
        let sent = run_send(&life, &approved).await;
        assert_eq!(sent, Ok(serde_json::json!({"id": "sent-1"})));
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert_eq!(db.life_composio_calls("default", now).await.unwrap(), (1, 1));
        // Nothing but an approved row in `sending` becomes something run_send takes
        row.state = "held".into();
        assert!(send::approved(&row).is_none());
        assert_eq!(hits.load(Ordering::SeqCst), 1, "only an approved send goes through the send door");
    }

    fn sending_row() -> crate::db::life_sends::LifeSendRow {
        let payload = send::canonical(&send::Payload {
            v: 1,
            kind: "email.new".into(),
            source_id: Some("lsrc_gmail".into()),
            account_id: Some("ca_1".into()),
            to: vec!["a@example.com".into()],
            cc: vec![],
            subject: "Hello".into(),
            body: "Hi".into(),
            thread_id: None,
            in_reply_to: None,
            event: None,
        })
        .unwrap();
        let hash = send::hash(&payload);
        let now = Utc::now();
        crate::db::life_sends::LifeSendRow {
            id: "lsend_1".into(),
            space_id: "default".into(),
            moment_id: "lmom_1".into(),
            step_key: "card".into(),
            kind: "email.new".into(),
            source_id: Some("lsrc_gmail".into()),
            payload,
            hash: hash.clone(),
            recipients: "[]".into(),
            dropped: 0,
            state: "sending".into(),
            approved_hash: Some(hash),
            approved_at: Some(now),
            send_at: Some(now),
            moment_version: Some(1),
            result: None,
            expires_at: now,
            created_at: now,
            updated_at: now,
        }
    }
}
