//! kwant Life sources (S4, spec §2, Lin review §4 and R4): what the person added in Settings ›
//! Life, read into `life_signals`. Nothing is read that the person didn't add.
//!
//! - **Calendar or contacts link** (`ics`, `vcard`): fetched through [`fetch`] (https only,
//!   `public_only`, pinned addresses, 5 MB, 20 s, ETag). The link is a secret: it goes to the
//!   vault (owner [`VAULT_OWNER`], user name = the source id) and `config` keeps only its origin
//!   and a hint ("…a3f9"). The first hosted source (R4).
//! - **Mailbox, read-only** (`mailbox`): the loose-ends IMAP reader (EXAMINE, BODY.PEEK); each
//!   mail goes through [`mail::ingest`], so only booking JSON-LD or a booking sender's mail is
//!   read, and a newsletter never reaches a model.
//! - **Letters** (`letters`): a letter's confirmed deadline becomes a `deadline` signal.
//! - **Tell** ([`tell`]): the person's own words, read by the reader; facts it can quote are
//!   confirmed, a date it can't read stays uncertain.
//!
//! - **Gmail and Google Calendar** (`composio_gmail`, `composio_calendar`, slice G1f): read
//!   through Life's own Composio project ([`google`]), every
//!   [`crate::db::life_sources::COMPOSIO_SYNC_EVERY_HOURS`] hours (each read is billed).
//! - **Notion** (`composio_notion`, `notion_token`, slice G1g): the pages the person picked, through
//!   Life's Composio or with a pasted token ([`notion`]), once a day.
//! - **Outlook mail and calendar** (`composio_outlook_mail`, `composio_outlook_calendar`, slice
//!   G1l): the same way and as often ([`outlook`]).
//!
//! Calendars and mailboxes sync every [`SYNC_EVERY_MINUTES`] while the space has Life on.

pub mod fetch;
pub mod google;
pub mod mail;
pub mod notion;
pub mod outlook;

use crate::db::life::{Ingested, MomentHint, NewSignal, SignalField};
use crate::db::life_sources::LifeSourceRow;
use crate::db::spaces::SpaceId;
use crate::db::DbError;
use crate::life::ics::Candidate;
use crate::life::moments::{MomentKind, SignalKind};
use crate::life::reader::{Ask, LifeReader, ReadError, ReadOutput, ReadRequest, Started};
use crate::sandbox::credentials::{CredentialStore, StoreError};
use crate::server::AppState;
use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, TimeZone, Utc};
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;
use zeroize::Zeroizing;

/// The vault owner of every Life secret (spec §5.1 "Forget my Life data").
pub const VAULT_OWNER: &str = "kwnt-life";
pub const SYNC_EVERY_MINUTES: i64 = crate::db::life_sources::LINK_SYNC_EVERY_MINUTES;
/// How often the loop looks for sources that are due.
pub const TICK_SECS: u64 = 300;
/// Most sources synced in one tick.
pub const MAX_SYNCS_PER_TICK: i64 = 20;
/// The calendar window read (spec §2.2).
pub const WINDOW_BACK_DAYS: i64 = 1;
pub const WINDOW_AHEAD_DAYS: i64 = 120;
/// Most sources one space may have.
pub const MAX_SOURCES: usize = 20;
/// The longest Tell text.
pub const MAX_TELL_CHARS: usize = 2_000;
pub const MAX_LABEL_CHARS: usize = 80;
/// A new mailbox is read this far back; later syncs from a day before the last one.
pub const MAILBOX_LOOKBACK_DAYS: i64 = 14;
/// Most mails read in one mailbox sync.
pub const MAX_MAILS_PER_SYNC: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Ics,
    Vcard,
    Mailbox,
    Letters,
    /// Life onboarding (onboarding spec §4): Gmail and Google Calendar read through Life's own
    /// Composio project, Notion (picked pages), and wave 3's Outlook mail and calendar.
    ComposioGmail,
    ComposioCalendar,
    ComposioNotion,
    ComposioOutlookMail,
    ComposioOutlookCalendar,
    /// A pasted Notion internal-integration token, kept in the vault like a calendar link.
    NotionToken,
    /// The person's People list (names and birthdays they typed or imported).
    People,
}

impl Kind {
    /// Every kind a person's source can be (the Tell box's `chat` source is made by its first
    /// use, and `bot_email` is the bot email slice's). The `life_sources` CHECK lists each one.
    pub const ALL: [Kind; 11] = [
        Kind::Ics,
        Kind::Vcard,
        Kind::Mailbox,
        Kind::Letters,
        Kind::ComposioGmail,
        Kind::ComposioCalendar,
        Kind::ComposioNotion,
        Kind::ComposioOutlookMail,
        Kind::ComposioOutlookCalendar,
        Kind::NotionToken,
        Kind::People,
    ];

    pub fn parse(s: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.as_str() == s)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Ics => "ics",
            Kind::Vcard => "vcard",
            Kind::Mailbox => "mailbox",
            Kind::Letters => "letters",
            Kind::ComposioGmail => "composio_gmail",
            Kind::ComposioCalendar => "composio_calendar",
            Kind::ComposioNotion => "composio_notion",
            Kind::ComposioOutlookMail => "composio_outlook_mail",
            Kind::ComposioOutlookCalendar => "composio_outlook_calendar",
            Kind::NotionToken => "notion_token",
            Kind::People => "people",
        }
    }

    /// Read through Composio: the sign-in is Composio's, so a move leaves it behind.
    pub fn is_composio(self) -> bool {
        self.as_str().starts_with("composio_")
    }

    /// Whether `POST /api/life/sources` adds this kind yet. Each new kind's own slice (the
    /// Composio reads, the Notion token) turns it on with its add path; until then the route
    /// answers `bad_kind`, as for any kind it doesn't know. People is never added there: the
    /// first `POST /api/life/people` makes it (G1d).
    pub fn addable(self) -> bool {
        matches!(
            self,
            Kind::Ics
                | Kind::Vcard
                | Kind::Mailbox
                | Kind::Letters
                | Kind::ComposioGmail
                | Kind::ComposioCalendar
                | Kind::ComposioOutlookMail
                | Kind::ComposioOutlookCalendar
                | Kind::ComposioNotion
                | Kind::NotionToken
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceError {
    BadKind,
    BadConfig(String),
    /// The link or mail server is refused (`public_only`, not https…).
    Refused(String),
    TooMany,
    AlreadyAdded,
    VaultLocked,
    Vault,
    NotFound,
    Db,
    /// The app (Gmail, Google Calendar, Outlook) isn't signed in to Life's Composio user yet.
    NotConnected,
    /// No usable Life key (`needs_key`, `needs_project_key`, `cloud_off`).
    NeedsKey(&'static str),
    /// Composio couldn't be asked.
    Composio,
    /// A send through it is held or going out (Disconnect and forget waits; the card offers Undo).
    Sending,
    /// Notion refused the pasted token.
    NotionToken,
    /// Notion couldn't be asked.
    Notion,
}

impl SourceError {
    pub fn code(&self) -> &'static str {
        match self {
            SourceError::BadKind => "bad_kind",
            SourceError::BadConfig(_) => "bad_config",
            SourceError::Refused(_) => "url_refused",
            SourceError::TooMany => "too_many_sources",
            SourceError::AlreadyAdded => "already_added",
            SourceError::VaultLocked => "vault_locked",
            SourceError::Vault => "vault",
            SourceError::NotFound => "not_found",
            SourceError::Db => "internal",
            SourceError::NotConnected => "not_connected",
            SourceError::NeedsKey(reason) => reason,
            SourceError::Composio => "composio_unreachable",
            SourceError::Sending => "sending",
            SourceError::NotionToken => "token_refused",
            SourceError::Notion => "notion_unreachable",
        }
    }

    pub fn message(&self) -> String {
        match self {
            SourceError::BadKind => "A Life source is a calendar link, a contacts link, a mailbox or your letters.".into(),
            SourceError::BadConfig(m) | SourceError::Refused(m) => m.clone(),
            SourceError::TooMany => format!("A space can have at most {MAX_SOURCES} Life sources."),
            SourceError::AlreadyAdded => "That's already one of your Life sources.".into(),
            SourceError::VaultLocked => "The password vault is locked. Unlock it and try again.".into(),
            SourceError::Vault => "kwant couldn't use the password vault.".into(),
            SourceError::NotFound => "That Life source isn't there any more.".into(),
            SourceError::Db => "Something went wrong on kwant's side. Try again.".into(),
            SourceError::NotConnected => "Sign in on composio.dev first, then add it again.".into(),
            SourceError::NeedsKey(_) => "Life needs its Composio key first.".into(),
            SourceError::Composio => "Composio couldn't be reached; try again in a minute.".into(),
            SourceError::Sending => "A message is going out through it. Undo it or wait a few seconds, then try again.".into(),
            SourceError::NotionToken => "Notion didn't accept the token. Copy it again from your integration.".into(),
            SourceError::Notion => "Notion couldn't be reached; try again in a minute.".into(),
        }
    }
}

impl From<DbError> for SourceError {
    fn from(e: DbError) -> Self {
        if matches!(&e, DbError::Conflict(c) if c == crate::db::life_sends::SENDING) {
            return SourceError::Sending;
        }
        tracing::warn!("life sources: {e}");
        SourceError::Db
    }
}

fn vault_err(e: StoreError) -> SourceError {
    match e {
        StoreError::Locked => SourceError::VaultLocked,
        other => {
            tracing::warn!("life sources: vault: {other}");
            SourceError::Vault
        }
    }
}

/// `POST /api/life/sources`. `url`, `password` and `token` are secrets: they go to the vault only, and
/// this type has no `Debug` so none can reach a log.
#[derive(Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewSource {
    pub kind: String,
    #[serde(default)]
    pub label: Option<String>,
    /// `ics`, `vcard`: the secret link.
    #[serde(default)]
    pub url: Option<String>,
    /// `mailbox`: the IMAP settings (never the password).
    #[serde(default)]
    pub mailbox: Option<crate::zombie::imap::ImapConfig>,
    #[serde(default)]
    pub password: Option<String>,
    /// `mailbox`: the authentication servers whose DMARC verdict counts (`mx.google.com`).
    #[serde(default)]
    pub trusted_servers: Vec<String>,
    /// `notion_token`: the pasted integration token.
    #[serde(default)]
    pub token: Option<String>,
    /// `composio_notion`, `notion_token`: the picked page ids.
    #[serde(default)]
    pub pages: Vec<String>,
}

/// A mailbox source's `config`.
#[derive(Debug, Clone, serde::Serialize, Deserialize)]
pub struct MailboxConfig {
    pub imap: crate::zombie::imap::ImapConfig,
    #[serde(default)]
    pub trusted_servers: Vec<String>,
}

/// The servers that write a mailbox's Authentication-Results, for the providers kwant knows.
/// Elsewhere none: every booking fact from that mailbox waits for the person.
pub fn default_trusted(host: &str) -> Vec<String> {
    let h = host.trim().to_ascii_lowercase();
    if h == "imap.gmail.com" || h == "imap.googlemail.com" {
        vec!["mx.google.com".into()]
    } else {
        Vec::new()
    }
}

fn provider_name(host: &str) -> String {
    let h = host.to_ascii_lowercase();
    if h.ends_with("google.com") {
        "Google Calendar".into()
    } else if h.ends_with("icloud.com") {
        "iCloud Calendar".into()
    } else if h.ends_with("outlook.office365.com") || h.ends_with("outlook.live.com") || h.ends_with("outlook.com") {
        "Outlook Calendar".into()
    } else {
        h
    }
}

fn clip(s: &str, max: usize) -> String {
    s.trim().chars().take(max).collect()
}

/// The person's time zone (Settings), or UTC.
pub async fn person_tz(state: &AppState) -> String {
    state.db.get_setting(crate::server::bot_actions::TIMEZONE_SETTING).await.ok().flatten().filter(|t| !t.trim().is_empty()).unwrap_or_else(|| "UTC".into())
}

/// A date or date-time a source wrote: RFC 3339, a local `YYYY-MM-DDTHH:MM[:SS]` (read as UTC),
/// or a bare date (midnight UTC).
pub fn when(v: &str) -> Option<DateTime<Utc>> {
    let v = v.trim();
    if let Ok(d) = DateTime::parse_from_rfc3339(v) {
        return Some(d.with_timezone(&Utc));
    }
    for f in ["%Y-%m-%dT%H:%M:%S", "%Y-%m-%dT%H:%M", "%Y-%m-%d %H:%M:%S", "%Y-%m-%d %H:%M"] {
        if let Ok(n) = NaiveDateTime::parse_from_str(v, f) {
            return Some(Utc.from_utc_datetime(&n));
        }
    }
    let d = NaiveDate::parse_from_str(v.get(..10)?, "%Y-%m-%d").ok()?;
    Some(Utc.from_utc_datetime(&d.and_hms_opt(0, 0, 0)?))
}

/// The Moment a signal's fields point at: its start (none: no Moment, unless it is a cancel,
/// which finds its Moment by key), end, place and title.
pub(crate) fn hint_of(fields: &BTreeMap<String, SignalField>, kind: SignalKind, tz: &str, observed: DateTime<Utc>, cancel: bool) -> Option<MomentHint> {
    let starts_at = match mail::first(fields, mail::START_KEYS).and_then(|f| when(&f.value)) {
        Some(s) => s,
        None if cancel => observed,
        None => return None,
    };
    let ends_at = mail::first(fields, mail::END_KEYS).and_then(|f| when(&f.value)).filter(|e| *e >= starts_at);
    let subject = mail::first(fields, mail::PLACE_KEYS).map(|f| clip(&f.value, 120));
    let title = mail::first(fields, mail::TITLE_KEYS)
        .map(|f| clip(&f.value, 120))
        .or_else(|| subject.clone())
        .unwrap_or_else(|| kind.as_str().replace('_', " "));
    Some(MomentHint { title, starts_at, ends_at, tz: tz.to_string(), subject, kind: None })
}

fn field(value: impl Into<String>, quote: impl Into<String>, uncertain: bool) -> SignalField {
    SignalField { value: value.into(), quote: quote.into(), uncertain }
}

// ---- The vault ----

async fn save_secret(state: &AppState, id: &str, origin: &str, secret: &Zeroizing<String>) -> Result<(), SourceError> {
    let store: &dyn CredentialStore = state.credentials.as_ref();
    store.save(VAULT_OWNER, origin, id, secret.as_str()).await.map_err(vault_err)?;
    Ok(())
}

/// The source's link or password, if the vault still has it.
pub async fn secret_of(state: &AppState, source_id: &str) -> Result<Option<Zeroizing<String>>, SourceError> {
    let store: &dyn CredentialStore = state.credentials.as_ref();
    let Some(meta) = store.list(VAULT_OWNER).await.map_err(vault_err)?.into_iter().find(|m| m.username == source_id) else {
        return Ok(None);
    };
    Ok(store.get(VAULT_OWNER, &meta.id).await.map_err(vault_err)?.map(|c| Zeroizing::new(c.password.clone())))
}

/// Deletes the source's secret. A locked vault deletes nothing.
pub async fn forget_secret(state: &AppState, source_id: &str) -> Result<(), SourceError> {
    let store: &dyn CredentialStore = state.credentials.as_ref();
    for m in store.list(VAULT_OWNER).await.map_err(vault_err)?.into_iter().filter(|m| m.username == source_id) {
        store.delete(VAULT_OWNER, &m.id).await.map_err(vault_err)?;
    }
    Ok(())
}

// ---- Add, list, delete ----

/// Adds a source the person chose. A link is checked with `public_only` before anything is
/// saved; the secret goes to the vault first, and is taken back if the row can't be written.
pub async fn add(state: &AppState, space: &SpaceId, req: NewSource) -> Result<LifeSourceRow, SourceError> {
    let kind = Kind::parse(req.kind.trim()).filter(|k| k.addable()).ok_or(SourceError::BadKind)?;
    let existing = state.db.life_sources(space.as_str()).await?;
    if existing.len() >= MAX_SOURCES {
        return Err(SourceError::TooMany);
    }
    let id = format!("lsrc_{}", uuid::Uuid::new_v4().simple());
    let label_or = |default: String| req.label.as_deref().map(|l| clip(l, MAX_LABEL_CHARS)).filter(|l| !l.is_empty() && !l.chars().any(char::is_control)).unwrap_or(default);
    let (label, config, secret) = match kind {
        Kind::Ics | Kind::Vcard => {
            let (url, _, _) = fetch::check(req.url.as_deref().unwrap_or("")).await.map_err(SourceError::Refused)?;
            let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
            let origin = url.origin().ascii_serialization();
            let hint = fetch::hint(url.as_str());
            if existing.iter().any(|r| r.kind == kind.as_str() && r.config.contains(&format!("\"hint\":\"{hint}\"")) && r.config.contains(&format!("\"origin\":\"{origin}\""))) {
                return Err(SourceError::AlreadyAdded);
            }
            let name = if kind == Kind::Vcard { format!("{host} contacts") } else { provider_name(&host) };
            (label_or(format!("{name} · {hint}")), json!({"origin": origin, "host": host, "hint": hint}), Some((origin, Zeroizing::new(url.to_string()))))
        }
        Kind::Mailbox => {
            let imap = req.mailbox.clone().ok_or_else(|| SourceError::BadConfig("The mailbox settings are missing.".into()))?;
            imap.validate().map_err(SourceError::BadConfig)?;
            if state.config.hosted {
                if imap.accept_invalid_certs {
                    return Err(SourceError::Refused("kwant Cloud only connects to a mail server with a valid certificate.".into()));
                }
                // On kwant Cloud a mail server is never this box or its network
                let probe = format!("https://{}:{}/", imap.host.trim(), imap.port);
                tokio::task::spawn_blocking(move || crate::mcp::fetch_risk::public_only(&probe))
                    .await
                    .map_err(|_| SourceError::Refused("kwant couldn't check this mail server.".into()))?
                    .map_err(|why| SourceError::Refused(format!("kwant won't connect to this mail server: {why}.")))?;
            }
            let password = req.password.clone().filter(|p| !p.is_empty()).ok_or_else(|| SourceError::BadConfig("The mailbox password is missing.".into()))?;
            let mut trusted: Vec<String> = req
                .trusted_servers
                .iter()
                .map(|t| t.trim().to_ascii_lowercase())
                .filter(|t| !t.is_empty() && t.len() <= 100 && t.chars().all(|c| c.is_ascii_alphanumeric() || ".-*".contains(c)))
                .take(5)
                .collect();
            if trusted.is_empty() {
                trusted = default_trusted(&imap.host);
            }
            let origin = imap.vault_origin();
            let label = label_or(format!("{} · mail", clip(&imap.username, 60)));
            let config = serde_json::to_value(MailboxConfig { imap, trusted_servers: trusted }).map_err(|_| SourceError::Db)?;
            (label, config, Some((origin, Zeroizing::new(password))))
        }
        Kind::Letters => {
            if existing.iter().any(|r| r.kind == "letters") {
                return Err(SourceError::AlreadyAdded);
            }
            (label_or("Your letters".into()), json!({}), None)
        }
        Kind::ComposioGmail | Kind::ComposioCalendar | Kind::ComposioOutlookMail | Kind::ComposioOutlookCalendar => {
            if existing.iter().any(|r| r.kind == kind.as_str()) {
                return Err(SourceError::AlreadyAdded);
            }
            let (config, name) = composio_config(state, space, kind).await?;
            (label_or(name.into()), config, None)
        }
        Kind::ComposioNotion => {
            if existing.iter().any(|r| r.kind == kind.as_str()) {
                return Err(SourceError::AlreadyAdded);
            }
            let pages = notion::check_pages(&req.pages).map_err(SourceError::BadConfig)?;
            if pages.is_empty() {
                return Err(SourceError::BadConfig("Pick at least one Notion page.".into()));
            }
            let (mut config, name) = composio_config(state, space, kind).await?;
            config["pages"] = json!(pages);
            (label_or(name.into()), config, None)
        }
        Kind::NotionToken => {
            if existing.iter().any(|r| r.kind == kind.as_str()) {
                return Err(SourceError::AlreadyAdded);
            }
            // The picker needs the token, so the pages may come after it (`change`)
            let pages = notion::check_pages(&req.pages).map_err(SourceError::BadConfig)?;
            let token = Zeroizing::new(req.token.as_deref().unwrap_or_default().trim().to_string());
            let looks_right = (token.starts_with("ntn_") || token.starts_with("secret_")) && token.len() <= 200 && token.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            if !looks_right {
                return Err(SourceError::BadConfig("That isn't a Notion integration token (it starts with ntn_ or secret_).".into()));
            }
            state.notion_api.check(&token).await.map_err(notion_err)?;
            (label_or("Notion".into()), json!({"pages": pages}), Some((notion::NOTION_HOST.to_string(), token)))
        }
        // Refused above (`addable`)
        Kind::People => return Err(SourceError::BadKind),
    };
    if let Some((origin, secret)) = &secret {
        save_secret(state, &id, origin, secret).await?;
    }
    let row = LifeSourceRow {
        id: id.clone(),
        space_id: space.as_str().to_string(),
        kind: kind.as_str().into(),
        label,
        config: config.to_string(),
        enabled: true,
        etag: None,
        last_sync_at: None,
        last_status: None,
        last_error: None,
        created_at: crate::clock::now(),
    };
    if let Err(e) = state.db.life_source_add(&row).await {
        if secret.is_some() {
            let _ = forget_secret(state, &id).await;
        }
        return Err(e.into());
    }
    Ok(row)
}

/// A Notion answer as the add and picker routes' error.
pub fn notion_err(e: notion::NotionFail) -> SourceError {
    match e {
        notion::NotionFail::Token => SourceError::NotionToken,
        _ => SourceError::Notion,
    }
}

/// `PATCH /api/life/sources/:id`: the Notion pages Life reads, or whether Gmail also brings
/// birthdays from Google contacts. Turning that off removes the contacts it brought.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    #[serde(default)]
    pub pages: Option<Vec<String>>,
    #[serde(default)]
    pub people: Option<bool>,
}

pub async fn change(state: &AppState, space: &SpaceId, id: &str, change: Change) -> Result<LifeSourceRow, SourceError> {
    let row = state.db.life_source(space.as_str(), id).await?.ok_or(SourceError::NotFound)?;
    let kind = Kind::parse(&row.kind);
    match (change.pages, change.people) {
        (Some(pages), None) if matches!(kind, Some(Kind::ComposioNotion | Kind::NotionToken)) => {
            let pages = notion::check_pages(&pages).map_err(SourceError::BadConfig)?;
            if pages.is_empty() {
                return Err(SourceError::BadConfig("Pick at least one Notion page.".into()));
            }
            state.db.life_source_config_put(space.as_str(), id, "pages", &json!(pages)).await?;
        }
        (None, Some(on)) if kind == Some(Kind::ComposioGmail) => {
            // Read them at the next sync, not a day after the last time it was on
            state.db.life_source_config_put(space.as_str(), id, "people_synced_at", &serde_json::Value::Null).await?;
            state.db.life_source_config_put(space.as_str(), id, "people", &json!(on)).await?;
            if !on && state.db.life_people_drop_contacts(space.as_str(), id).await? > 0 {
                crate::life::people::sync_now(state, space).await?;
            }
        }
        _ => return Err(SourceError::BadConfig("That can't be changed on this source.".into())),
    }
    state.db.life_source(space.as_str(), id).await?.ok_or(SourceError::NotFound)
}

/// A Gmail, Google Calendar, Outlook or Notion source's `config` (§5.6) and its default label, once Life's
/// Composio user has an ACTIVE account for the app: `not_connected` otherwise, and no row.
async fn composio_config(state: &AppState, space: &SpaceId, kind: Kind) -> Result<(serde_json::Value, &'static str), SourceError> {
    let toolkit = crate::life::composio::toolkit(kind).ok_or(SourceError::BadKind)?;
    let key = crate::life::composio::key(state).await;
    let Some(secret) = key.secret() else {
        return Err(SourceError::NeedsKey(key.name()));
    };
    let install = crate::life::composio::install_id(&state.db).await?;
    let user = crate::life::composio::life_user(&install, space.as_str());
    let account = match state.composio_api.active_account_id(secret, &user, toolkit).await {
        Ok(Some(a)) => a,
        Ok(None) => return Err(SourceError::NotConnected),
        Err(e) if e.is_key() => return Err(SourceError::NeedsKey("key_refused")),
        Err(_) => return Err(SourceError::Composio),
    };
    let mut config = json!({"toolkit": toolkit, "user": user, "key_source": key.name(), "account_id": account});
    if kind != Kind::ComposioNotion {
        config["people"] = json!(false);
    }
    let name = match kind {
        Kind::ComposioOutlookMail => "Outlook mail",
        Kind::ComposioOutlookCalendar => "Outlook calendar",
        _ => app_name(toolkit),
    };
    Ok((config, name))
}

/// What a removal left behind: the apps whose Composio sign-in kwant couldn't remove.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Removed {
    pub composio_left: Vec<&'static str>,
    pub forgot: Option<crate::db::life_sources::SourceForgot>,
}

impl Removed {
    /// The sentence for the person when something was left, else `None`.
    pub fn message(&self) -> Option<String> {
        let names: Vec<&str> = self.composio_left.iter().map(|t| app_name(t)).collect();
        (!names.is_empty()).then(|| format!("Remove kwant Life's {} at composio.dev too", names.join(" and ")))
    }
}

pub(crate) fn app_name(toolkit: &str) -> &'static str {
    match toolkit {
        "gmail" => "Gmail",
        "googlecalendar" => "Google Calendar",
        "notion" => "Notion",
        "outlook" => "Outlook",
        _ => "app",
    }
}

/// Deletes a source: its secret first (a locked vault deletes nothing), then for a Composio
/// source Life's connected account for that app and the bots' account Life made for its grant
/// (§8.3, G1i; when Composio can't be asked, the row is still deleted and the app is named in
/// `composio_left`), then the row with its grant. With `forget`, what the
/// source taught Life goes too ([`crate::db::Database::life_source_forget`], §5.6).
pub async fn delete(state: &AppState, space: &SpaceId, id: &str, forget: bool) -> Result<Removed, SourceError> {
    let row = state.db.life_source(space.as_str(), id).await?.ok_or(SourceError::NotFound)?;
    // Before the secret goes: a send through it that's held or going out waits (§5.6)
    if forget && state.db.life_sends_in_flight(space.as_str(), Some(id)).await? {
        return Err(SourceError::Sending);
    }
    forget_secret(state, id).await?;
    let mut removed = Removed::default();
    if let Some(kind) = Kind::parse(&row.kind).filter(|k| k.is_composio()) {
        if let Some(toolkit) = crate::life::composio::toolkit(kind) {
            if !remove_composio_account(state, space, &row, kind, toolkit).await {
                removed.composio_left.push(toolkit);
            }
            // The bots' account Life made for it (G1i, §8.3); the grant row goes with the source
            if !crate::life::grant::source_removed(state, space, id).await && !removed.composio_left.contains(&toolkit) {
                removed.composio_left.push(toolkit);
            }
        }
    }
    if forget {
        removed.forgot = Some(state.db.life_source_forget(space.as_str(), id).await?);
    } else {
        state.db.life_source_delete(space.as_str(), id).await?;
    }
    if row.kind == Kind::ComposioGmail.as_str() {
        // The contacts it brought are gone: so are their birthdays
        crate::life::people::sync_now(state, space).await?;
    }
    Ok(removed)
}

/// Removes Life's connected account for `toolkit` unless another source of this space still
/// reads it (Outlook mail and calendar share one). Whether nothing is left on Composio.
async fn remove_composio_account(state: &AppState, space: &SpaceId, row: &LifeSourceRow, kind: Kind, toolkit: &str) -> bool {
    let others = state.db.life_sources(space.as_str()).await.unwrap_or_default();
    if others.iter().any(|o| o.id != row.id && Kind::parse(&o.kind).is_some_and(|k| k != kind && crate::life::composio::toolkit(k) == Some(toolkit))) {
        return true;
    }
    match composio_user(state, space, row).await {
        Some(user) => remove_life_account(state, &user, toolkit).await,
        None => false,
    }
}

/// Life's Composio user a source of `space` was connected for: the one in its `config`, else this
/// install's. Never another space's.
async fn composio_user(state: &AppState, space: &SpaceId, row: &LifeSourceRow) -> Option<String> {
    let saved = serde_json::from_str::<serde_json::Value>(&row.config)
        .ok()
        .and_then(|c| c["user"].as_str().map(str::to_string))
        .filter(|u| u.starts_with("kwant-life-") && u.ends_with(&format!("-{}", space.as_str())));
    match saved {
        Some(user) => Some(user),
        None => {
            let install = crate::life::composio::install_id(&state.db).await.ok()?;
            Some(crate::life::composio::life_user(&install, space.as_str()))
        }
    }
}

/// Removes the connected account Life's Composio user `user` has for `toolkit`, with Life's key.
/// Whether nothing is left on Composio.
async fn remove_life_account(state: &AppState, user: &str, toolkit: &str) -> bool {
    let key = crate::life::composio::key(state).await;
    let Some(secret) = key.secret() else { return false };
    match state.composio_api.delete_connected_account(secret, user, toolkit).await {
        Ok(_) => true,
        Err(e) => {
            tracing::warn!("life sources: couldn't remove Life's {toolkit} account on Composio ({})", if e.is_key() { "key refused" } else { "not reached" });
            false
        }
    }
}

/// How long "Forget my Life data" waits for Composio, for every app together.
pub const FORGET_COMPOSIO_WITHIN: std::time::Duration = std::time::Duration::from_secs(10);

/// "Forget my Life data" (§8.3): removes the sign-ins Life made at Composio for `space`, Life's own
/// and the bots' ones Life made, and answers the apps where one is left. Best effort, all apps at
/// once and within [`FORGET_COMPOSIO_WITHIN`]. Called before the rows go. It goes by app, not by
/// source: Outlook mail and calendar share one account, and as rows each would keep it for the
/// other.
pub async fn forget_composio(state: &AppState, space: &SpaceId) -> Result<Vec<&'static str>, DbError> {
    let mut apps: BTreeMap<&'static str, Vec<LifeSourceRow>> = BTreeMap::new();
    for row in state.db.life_sources(space.as_str()).await? {
        if let Some(toolkit) = Kind::parse(&row.kind).and_then(crate::life::composio::toolkit) {
            apps.entry(toolkit).or_default().push(row);
        }
    }
    let by = tokio::time::Instant::now() + FORGET_COMPOSIO_WITHIN;
    let mut asks = Vec::with_capacity(apps.len());
    for (toolkit, rows) in apps {
        asks.push(forget_app(state, space, toolkit, rows, by));
    }
    Ok(futures::future::join_all(asks).await.into_iter().flatten().collect())
}

/// One app of [`forget_composio`], with every source that reads it: the app when something Life
/// made is (or may be) left at Composio, else `None`.
async fn forget_app(
    state: &AppState,
    space: &SpaceId,
    toolkit: &'static str,
    rows: Vec<LifeSourceRow>,
    by: tokio::time::Instant,
) -> Option<&'static str> {
    let lifes = async {
        let mut gone = true;
        let mut users = std::collections::BTreeSet::new();
        for row in &rows {
            match composio_user(state, space, row).await {
                Some(user) => {
                    users.insert(user);
                }
                None => gone = false,
            }
        }
        for user in &users {
            gone &= remove_life_account(state, user, toolkit).await;
        }
        gone
    };
    let bots = async {
        let mut gone = true;
        for row in &rows {
            gone &= crate::life::grant::source_removed(state, space, &row.id).await;
        }
        gone
    };
    // Together, so a slow answer for one doesn't use up the other's time
    match tokio::time::timeout_at(by, async { tokio::join!(lifes, bots) }).await {
        Ok((true, true)) => None,
        Ok(_) => Some(toolkit),
        Err(_) => {
            tracing::warn!("life forget: Composio didn't answer in time for {toolkit}");
            Some(toolkit)
        }
    }
}

/// A source tile's last line (§5.6 `meta`).
pub fn tile_meta(kind: &str) -> &'static str {
    if tile_sends(kind) {
        "Reads to learn · sends only when you tap Send · sign-in kept by Composio"
    } else if kind == "composio_notion" {
        "Reads to learn · sign-in kept by Composio"
    } else if kind == "notion_token" {
        "A Notion token can see every page you can. I only read the pages you pick."
    } else if matches!(kind, "composio_outlook_mail" | "composio_outlook_calendar") {
        "Reads only · sign-in kept by Composio"
    } else {
        "Reads only · stays in your kwant"
    }
}

/// Whether Life may send through this source after the person's yes (§5.7): Gmail and Google
/// Calendar quick connect only.
pub fn tile_sends(kind: &str) -> bool {
    matches!(kind, "composio_gmail" | "composio_calendar")
}

// ---- Calendar and contacts ----

/// One calendar event as a signal, when `ics::classify` says it is for Life.
pub fn ics_signal(e: &crate::life::ics::Event, source_id: &str, observed: DateTime<Utc>) -> Option<NewSignal> {
    let candidate = crate::life::ics::classify(e)?;
    let quote = e.summary_line.clone().or_else(|| e.location_line.clone()).filter(|q| !q.trim().is_empty())?;
    let mut fields = BTreeMap::new();
    if let (Some(s), Some(q)) = (&e.summary, &e.summary_line) {
        fields.insert("title".to_string(), field(clip(s, 500), q.clone(), false));
    }
    if let (Some(l), Some(q)) = (&e.location, &e.location_line) {
        fields.insert("place".to_string(), field(clip(l, 500), q.clone(), false));
    }
    let start = match (e.all_day, e.date) {
        (true, Some(d)) => d.format("%Y-%m-%d").to_string(),
        _ => e.start.to_rfc3339(),
    };
    fields.insert("start".to_string(), field(start, quote.clone(), e.tz_uncertain));
    if let Some(end) = e.end.filter(|_| !e.all_day) {
        fields.insert("end".to_string(), field(end.to_rfc3339(), quote.clone(), e.tz_uncertain));
    }
    if e.cancelled {
        fields.insert("status".to_string(), field("cancelled", format!("STATUS:{}", e.status.as_deref().unwrap_or("CANCELLED")), false));
    }
    let (kind, moment_kind, subject) = match candidate {
        Candidate::Birthday { name } => (SignalKind::Birthday, None, Some(name)),
        Candidate::Appointment => (SignalKind::Appointment, None, e.location.clone().or_else(|| e.summary.clone())),
        Candidate::Trip => (SignalKind::Event, Some(MomentKind::Trip), e.location.clone().or_else(|| e.summary.clone())),
    };
    let title = e.summary.as_deref().map(|s| clip(s, 120)).or_else(|| subject.clone()).unwrap_or_else(|| "Calendar event".into());
    Some(NewSignal {
        source_id: source_id.into(),
        source_ref: e.source_ref.clone(),
        kind,
        strong_key: Some(e.source_ref.clone()),
        fields,
        source_label: "your calendar".into(),
        parsed_by: "ics".into(),
        observed_at: observed,
        moment: MomentHint { title, starts_at: e.start, ends_at: e.end, tz: e.tz.clone(), subject: subject.map(|s| clip(&s, 120)), kind: moment_kind },
    })
}

/// One person's birthday, from a contacts file or the People list.
pub struct Birthday<'a> {
    /// Already clipped, never empty.
    pub name: &'a str,
    /// The person's stable key at the source (`<uid>`, `name:<name>`, `people:<id>`); the
    /// signal's strong key is `<key>#<year>`.
    pub key: &'a str,
    pub bday: crate::life::vcard::Bday,
    /// What the birthday fact quotes (the `BDAY` line, or what the person typed).
    pub quote: String,
    pub source_label: &'a str,
    pub parsed_by: &'a str,
}

/// The birthday as a signal when its next date (on or after `today`) falls inside the window.
pub fn birthday_signal(b: Birthday<'_>, source_id: &str, today: NaiveDate, tz: &str, observed: DateTime<Utc>) -> Option<NewSignal> {
    let next = b.bday.next_on_or_after(today)?;
    if (next - today).num_days() > WINDOW_AHEAD_DAYS {
        return None;
    }
    let starts_at = next.and_hms_opt(0, 0, 0).map(|n| Utc.from_utc_datetime(&n))?;
    let key = format!("{}#{}", b.key, next.year());
    let name = b.name.to_string();
    let mut fields = BTreeMap::new();
    fields.insert("person".to_string(), field(name.clone(), name.clone(), false));
    fields.insert("birthday".to_string(), field(next.format("%Y-%m-%d").to_string(), b.quote, false));
    Some(NewSignal {
        source_id: source_id.into(),
        source_ref: key.clone(),
        kind: SignalKind::Birthday,
        strong_key: Some(key),
        fields,
        source_label: b.source_label.into(),
        parsed_by: b.parsed_by.into(),
        observed_at: observed,
        moment: MomentHint { title: format!("{name}'s birthday"), starts_at, ends_at: None, tz: tz.to_string(), subject: Some(name), kind: None },
    })
}

/// The birthdays in a contacts file that fall inside the window, as signals.
pub fn vcard_signals(text: &str, source_id: &str, today: NaiveDate, tz: &str, observed: DateTime<Utc>) -> Vec<NewSignal> {
    let mut out = Vec::new();
    for c in crate::life::vcard::parse(text).cards {
        let (Some(name), Some(bday), Some(line)) = (c.name.as_deref().map(|n| clip(n, 120)).filter(|n| !n.is_empty()), c.bday, c.bday_line.clone()) else { continue };
        let key = c.uid.clone().unwrap_or_else(|| format!("name:{}", crate::life::moments::normalize(&name)));
        let b = Birthday { name: &name, key: &key, bday, quote: line, source_label: "your contacts", parsed_by: "vcard" };
        out.extend(birthday_signal(b, source_id, today, tz, observed));
    }
    out
}

/// Reads a fetched calendar or contacts file into signals: how many it stored, and how many
/// calendar events the window had (0 for contacts). A source deleted mid-way stops it with
/// [`DbError::Gone`] ([`crate::db::life::source_gone`]).
pub async fn ingest_feed(state: &AppState, space: &SpaceId, row: &LifeSourceRow, text: &str) -> Result<(usize, usize), DbError> {
    let now = crate::clock::now();
    let tz = person_tz(state).await;
    let (signals, events) = if row.kind == "vcard" {
        (vcard_signals(text, &row.id, now.date_naive(), &tz, now), 0)
    } else {
        let feed = crate::life::ics::parse(text, now - Duration::days(WINDOW_BACK_DAYS), now + Duration::days(WINDOW_AHEAD_DAYS), &tz);
        (feed.events.iter().filter_map(|e| ics_signal(e, &row.id, now)).collect::<Vec<_>>(), feed.events.len())
    };
    let n = signals.len();
    for s in signals {
        state.db.life_ingest_signal_from_source(space, s).await?;
    }
    Ok((n, events))
}

// ---- Letters ----

/// Each open letter's confirmed deadline as a `deadline` signal (Coming up only in L1).
pub async fn ingest_letters(state: &AppState, space: &SpaceId, row: &LifeSourceRow) -> Result<usize, DbError> {
    let now = crate::clock::now();
    let tz = person_tz(state).await;
    let mut n = 0;
    for (case_id, title, fields_json) in state.db.life_letter_cases(space.as_str()).await? {
        let Ok(fields) = serde_json::from_str::<crate::documents::Fields>(&fields_json) else { continue };
        let (Some(date), Some(d)) = (fields.confirmed_deadline(), fields.deadline.as_ref()) else { continue };
        let Some(starts_at) = date.and_hms_opt(0, 0, 0).map(|n| Utc.from_utc_datetime(&n)) else { continue };
        let quote = if d.quote.trim().is_empty() { "you set this deadline".to_string() } else { d.quote.clone() };
        let title = clip(&title, 120);
        let mut f = BTreeMap::new();
        f.insert("deadline".to_string(), field(date.format("%Y-%m-%d").to_string(), quote, false));
        f.insert("title".to_string(), field(title.clone(), title.clone(), false));
        let signal = NewSignal {
            source_id: row.id.clone(),
            source_ref: case_id.clone(),
            kind: SignalKind::Deadline,
            strong_key: Some(case_id),
            fields: f,
            source_label: "your letter".into(),
            parsed_by: "letter".into(),
            observed_at: now,
            moment: MomentHint { title, starts_at, ends_at: None, tz: tz.clone(), subject: None, kind: None },
        };
        state.db.life_ingest_signal_from_source(space, signal).await?;
        n += 1;
    }
    Ok(n)
}

// ---- Tell ----

#[derive(Debug, Clone, PartialEq)]
pub enum TellError {
    Empty,
    TooLong,
    Read(ReadError),
    Db,
}

impl From<DbError> for TellError {
    fn from(e: DbError) -> Self {
        tracing::warn!("life tell: {e}");
        TellError::Db
    }
}

/// "Tell kwant what's coming" (spec §2.6): the person's words are the source and the quote.
/// What the reader can quote is confirmed; a date it couldn't read stays uncertain.
pub async fn tell(state: &AppState, space: &SpaceId, text: &str, reader: &dyn LifeReader) -> Result<Vec<Ingested>, TellError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(TellError::Empty);
    }
    if text.chars().count() > MAX_TELL_CHARS {
        return Err(TellError::TooLong);
    }
    let source = match state.db.life_source_of_kind(space.as_str(), "chat").await? {
        Some(s) => s,
        None => {
            let row = LifeSourceRow {
                id: format!("lsrc_{}", uuid::Uuid::new_v4().simple()),
                space_id: space.as_str().to_string(),
                kind: "chat".into(),
                label: "What you told kwant".into(),
                config: "{}".into(),
                enabled: true,
                etag: None,
                last_sync_at: None,
                last_status: None,
                last_error: None,
                created_at: crate::clock::now(),
            };
            state.db.life_source_add(&row).await?;
            row
        }
    };
    let req = ReadRequest { space_id: space.as_str().to_string(), started: Started::Person, ask: Ask::Signals, text: text.to_string(), facts: BTreeMap::new() };
    let proposals = match reader.read(&req).await {
        Ok(ReadOutput::Signals(p)) => p,
        Ok(ReadOutput::Items(_)) => Vec::new(),
        Err(e) => return Err(TellError::Read(e)),
    };
    let digest = {
        use sha2::Digest;
        sha2::Sha256::digest(text.as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect::<String>()
    };
    let now = crate::clock::now();
    let tz = person_tz(state).await;
    let mut out = Vec::new();
    for (i, p) in proposals.into_iter().enumerate() {
        let cancel = p.kind == SignalKind::Cancel;
        let Some(moment) = hint_of(&p.fields, p.kind, &tz, now, cancel) else { continue };
        let strong_key = mail::first(&p.fields, &["booking_ref"]).map(|f| f.value.clone());
        let signal = NewSignal {
            source_id: source.id.clone(),
            source_ref: format!("tell:{digest}#{i}"),
            kind: p.kind,
            strong_key,
            fields: p.fields,
            source_label: "you told kwant".into(),
            parsed_by: "person".into(),
            observed_at: now,
            moment,
        };
        let ingested = state.db.life_ingest_from_source(space, signal).await?;
        state.db.life_confirm_person_facts(space.as_str(), &ingested.signal_id).await?;
        out.push(ingested);
    }
    Ok(out)
}

// ---- Sync ----

/// Who started a sync and what it may use (onboarding spec §6). The tick and "Sync now" are
/// [`SyncCtx::background`]; the first read passes [`Started::Person`] with its own capped reader
/// and its Composio call budget.
#[derive(Clone)]
pub struct SyncCtx {
    pub started: Started,
    /// The reader a model read goes through; `None` is the server's own ([`crate::life::reader::server_reader`]).
    pub reader: Option<std::sync::Arc<dyn LifeReader>>,
    /// The Composio calls this sync may still make, on top of the monthly budget (§5.8); `None`:
    /// only the monthly budget. Every Composio read claims one with [`CallBudget::claim`] before
    /// its request.
    pub calls: Option<std::sync::Arc<CallBudget>>,
}

impl SyncCtx {
    pub fn background() -> Self {
        SyncCtx { started: Started::Background, reader: None, calls: None }
    }

    /// The reader for this sync.
    pub fn reader(&self, state: &AppState) -> std::sync::Arc<dyn LifeReader> {
        self.reader.clone().unwrap_or_else(|| crate::life::reader::server_reader(state))
    }

    /// Claims one Composio call before it is made. False: none is left, so make no request and
    /// leave the rest for the next sync.
    pub fn claim_call(&self) -> bool {
        self.calls.as_ref().is_none_or(|c| c.claim())
    }
}

/// A count of calls that only goes down: [`CallBudget::claim`] takes one while any is left, so
/// sources syncing in parallel can't pass it together.
#[derive(Debug)]
pub struct CallBudget {
    cap: u32,
    used: std::sync::atomic::AtomicU32,
}

impl CallBudget {
    pub fn new(cap: u32) -> Self {
        CallBudget { cap, used: std::sync::atomic::AtomicU32::new(0) }
    }

    pub fn claim(&self) -> bool {
        use std::sync::atomic::Ordering;
        let mut used = self.used.load(Ordering::SeqCst);
        while used < self.cap {
            match self.used.compare_exchange(used, used + 1, Ordering::SeqCst, Ordering::SeqCst) {
                Ok(_) => return true,
                Err(now) => used = now,
            }
        }
        false
    }

    /// Calls claimed so far.
    pub fn used(&self) -> u32 {
        self.used.load(std::sync::atomic::Ordering::SeqCst)
    }
}

/// What one sync did, for the source's status line.
#[derive(Debug, Clone, PartialEq)]
pub struct Synced {
    /// `ok`, `waiting` (a read waits: daily limit, light, a deferred first-read read), `error`, or
    /// `gone` (the source was deleted or forgotten mid-sync: nothing more was written).
    pub status: &'static str,
    pub signals: usize,
    /// Items this pass read: calendar events in the window (a link or Google Calendar), mails
    /// fetched (Gmail), pages (Notion); other kinds 0. The first read's line uses it.
    pub events: usize,
    pub error: Option<String>,
}

/// How a sync went before it is recorded: signals, items read ([`Synced::events`]), a read that waits.
type Pass = (usize, usize, Option<ReadError>);

/// Why a sync stopped: a status and a sentence for the person, or the source is gone (nothing is
/// recorded).
enum Stop {
    Status(&'static str, String),
    Gone,
}

impl From<String> for Stop {
    fn from(line: String) -> Self {
        Stop::Status("error", line)
    }
}

/// A failed save: [`Stop::Gone`] when the source went away mid-sync (either guard's error,
/// [`crate::db::life::source_gone`]), else an `error` with `line`.
fn saved(e: DbError, line: &str) -> Stop {
    if crate::db::life::source_gone(&e) {
        Stop::Gone
    } else {
        Stop::Status("error", line.to_string())
    }
}

async fn sync_mailbox(state: &AppState, space: &SpaceId, row: &LifeSourceRow, ctx: &SyncCtx) -> Result<Pass, Stop> {
    let cfg: MailboxConfig = serde_json::from_str(&row.config).map_err(|_| "The mailbox settings are unreadable. Add the mailbox again.".to_string())?;
    let password = secret_of(state, &row.id)
        .await
        .map_err(|e| e.message())?
        .ok_or_else(|| "The mailbox password is gone from the password vault. Add the mailbox again.".to_string())?;
    let now = crate::clock::now();
    let since = row.last_sync_at.map(|t| t - Duration::days(1)).unwrap_or_else(|| now - Duration::days(MAILBOX_LOOKBACK_DAYS));
    let mails = crate::zombie::imap::ImapSource::new(&row.id, cfg.imap.clone(), password, &[]).read_all(since).await?;
    let reader = ctx.reader(state);
    let (mut n, mut waiting) = (0, None);
    for m in mails.iter().filter(|m| !m.in_sent).take(MAX_MAILS_PER_SYNC) {
        let out = mail::ingest(state, space, &row.id, &m.bytes, &cfg.trusted_servers, reader.as_ref(), ctx.started)
            .await
            .map_err(|e| saved(e, "kwant couldn't save what it found."))?;
        n += out.ingested.len();
        if let Some(e) = out.read_error {
            waiting = Some(e);
        }
    }
    Ok((n, 0, waiting))
}

/// Syncs one source now and records how it went. Never logs the link or the text. A source
/// removed while it synced gets status `gone` and nothing is recorded (§6). `ctx` says who
/// started it ([`SyncCtx::background`] for the tick and "Sync now"; the first read passes
/// [`Started::Person`]).
pub async fn sync(state: &AppState, row: &LifeSourceRow, ctx: &SyncCtx) -> Synced {
    let space = SpaceId::new(row.space_id.clone());
    let mut etag = row.etag.clone();
    let result: Result<Pass, Stop> = match row.kind.as_str() {
        "ics" | "vcard" => match secret_of(state, &row.id).await {
            Err(e) => Err(Stop::Status("error", e.message())),
            Ok(None) => Err(Stop::Status("error", "The link is gone from the password vault. Add it again.".into())),
            Ok(Some(url)) => match fetch::fetch(&url, row.etag.as_deref()).await {
                Err(e) => Err(Stop::Status("error", e)),
                Ok(fetch::Fetched::NotModified) => Ok((0, 0, None)),
                Ok(fetch::Fetched::Body { text, etag: new_etag }) => {
                    etag = new_etag;
                    ingest_feed(state, &space, row, &text).await.map(|(n, events)| (n, events, None)).map_err(|e| saved(e, "kwant couldn't save what it found."))
                }
            },
        },
        "mailbox" => sync_mailbox(state, &space, row, ctx).await,
        "letters" => ingest_letters(state, &space, row).await.map(|n| (n, 0, None)).map_err(|e| saved(e, "kwant couldn't read your letters.")),
        "people" => match crate::life::people::sync_people(state, &space, row).await {
            Ok((n, new_etag)) => {
                etag = new_etag;
                Ok((n, 0, None))
            }
            Err(e) => Err(saved(e, "kwant couldn't read your people.")),
        },
        "composio_calendar" | "composio_gmail" | "composio_outlook_mail" | "composio_outlook_calendar" => {
            let read = match row.kind.as_str() {
                "composio_gmail" => google::sync_gmail(state, &space, row, ctx).await,
                "composio_outlook_mail" => outlook::sync_mail(state, &space, row, ctx).await,
                "composio_outlook_calendar" => outlook::sync_calendar(state, &space, row, ctx).await,
                _ => google::sync_calendar(state, &space, row, ctx).await,
            };
            read.map(|r| (r.signals, r.events, r.waiting)).map_err(|e| match e {
                google::GoogleFail::Gone => Stop::Gone,
                other => Stop::Status(other.status(), other.message()),
            })
        }
        "composio_notion" | "notion_token" => notion::sync_notion(state, &space, row, ctx).await,
        _ => Ok((0, 0, None)),
    };
    let synced = match result {
        Ok((signals, events, None)) => Synced { status: "ok", signals, events, error: None },
        Ok((signals, events, Some(e))) => Synced { status: "waiting", signals, events, error: Some(e.line()) },
        Err(Stop::Status(status, e)) => Synced { status, signals: 0, events: 0, error: Some(e) },
        // Deleted or forgotten mid-sync: there is no row left to record anything on
        Err(Stop::Gone) => return Synced { status: "gone", signals: 0, events: 0, error: None },
    };
    if let Err(e) = state.db.life_source_synced(&row.id, etag.as_deref(), synced.status, synced.error.as_deref(), crate::clock::now()).await {
        tracing::warn!("life sources: couldn't record a sync: {e}");
    }
    synced
}

/// Syncs the sources that are due. Returns at once when no space has Life on.
pub async fn tick(state: &AppState) {
    let due = match state.db.life_sources_due(crate::clock::now(), MAX_SYNCS_PER_TICK).await {
        Ok(d) => d,
        Err(e) => {
            tracing::warn!("life sources: {e}");
            return;
        }
    };
    let ctx = SyncCtx::background();
    for row in &due {
        sync(state, row, &ctx).await;
    }
}

pub fn spawn(state: AppState, shutdown: tokio_util::sync::CancellationToken) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = shutdown.cancelled() => break,
                _ = tokio::time::sleep(std::time::Duration::from_secs(TICK_SECS)) => {}
            }
            tick(&state).await;
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn when_reads_the_forms_sources_write() {
        assert_eq!(when("2027-01-10T09:30:00+01:00").unwrap().to_rfc3339(), "2027-01-10T08:30:00+00:00");
        assert_eq!(when("2027-01-10T09:30").unwrap().to_rfc3339(), "2027-01-10T09:30:00+00:00");
        assert_eq!(when("2027-01-10").unwrap().to_rfc3339(), "2027-01-10T00:00:00+00:00");
        assert!(when("next Tuesday").is_none());
        assert!(when("10. Jänner").is_none());
    }

    #[test]
    fn only_gmail_has_a_trusted_server_by_default() {
        assert_eq!(default_trusted("imap.gmail.com"), vec!["mx.google.com".to_string()]);
        assert!(default_trusted("imap.example.org").is_empty());
    }
}
