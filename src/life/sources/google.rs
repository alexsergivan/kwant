//! Gmail and Google Calendar into Life through Life's own Composio project (onboarding spec §5.3,
//! slice G1f). Every read goes through [`crate::life::composio::run`]: the allowlist, the month's
//! budget and Life's read session. Nothing here sends.
//!
//! - **Calendar** (`composio_calendar`): one `GOOGLECALENDAR_EVENTS_LIST` call per sync for the
//!   primary calendar, now−1 d … now+120 d, single events, ≤ 250. Each event becomes a
//!   [`crate::life::ics::Event`] and goes through [`super::ics_signal`], as a calendar link does.
//!   The description is never read by a model.
//! - **Gmail** (`composio_gmail`): one `GMAIL_FETCH_EMAILS` call for ids only (booking senders
//!   or `category:travel`, 14 days, ≤ 50), then `GMAIL_FETCH_MESSAGE_BY_MESSAGE_ID` once per id
//!   not read before. Each message goes to [`super::mail::ingest`] unchanged, with Gmail's
//!   trusted server, so it passes the same JSON-LD / booking sender / DMARC gate as IMAP. When
//!   Composio gives no RFC 822 (`raw`), [`rebuild_rfc822`] writes a minimal one from the
//!   payload, keeping every `Authentication-Results` in order or none at all (§5.3 rev 4).
//! - A message that made a signal keeps its reply addresses (`life_mail_threads`, §5.7.4).
//! - **Birthdays from Google contacts** (slice G1g): only while the Gmail source's `config.people`
//!   is `true` (off by default), `GMAIL_GET_PEOPLE` runs once a day inside the Gmail sync
//!   ([`people_of`]). Only a name and a birthday are kept. Google documents no birthdays for the
//!   list this tool returns, and kwant hasn't seen a real answer yet: the switch isn't offered
//!   in the app until one shows them.

use super::mail::{self, BOOKING_DOMAINS};
use super::{person_tz, LifeSourceRow, SyncCtx, MAX_MAILS_PER_SYNC, WINDOW_AHEAD_DAYS, WINDOW_BACK_DAYS};
use crate::db::life_mail_threads::{ReplyAddr, MAX_REPLY_ADDRS};
use crate::db::life_people::ImportedPerson;
use crate::db::spaces::SpaceId;
use crate::db::DbError;
use crate::life::composio::{self as lc, Life, LifeCall, LifeComposioError};
use crate::life::ics::Event;
use crate::life::people::{self, MAX_IMPORT_PEOPLE, MAX_NAME_CHARS};
use crate::life::reader::ReadError;
use crate::life::sources::Kind;
use crate::server::AppState;
use base64::Engine;
use chrono::{DateTime, Duration, NaiveDate, NaiveTime, TimeZone, Utc};
use serde_json::{json, Map, Value};

pub const CALENDAR_LIST: &str = "GOOGLECALENDAR_EVENTS_LIST";
pub const GMAIL_LIST: &str = "GMAIL_FETCH_EMAILS";
pub const GMAIL_MESSAGE: &str = "GMAIL_FETCH_MESSAGE_BY_MESSAGE_ID";
pub const GMAIL_PEOPLE: &str = "GMAIL_GET_PEOPLE";
/// Google contacts are read this often, and at most this many pages of them.
pub const PEOPLE_EVERY_HOURS: i64 = 24;
pub const PEOPLE_PAGES: usize = 2;
/// Most events read in one calendar sync (one page).
pub const MAX_EVENTS: usize = 250;
/// Most message ids one Gmail list call returns.
pub const GMAIL_MAX_RESULTS: usize = 50;
/// How far back the Gmail list looks.
pub const GMAIL_NEWER_THAN_DAYS: i64 = 14;
/// Mails the reader can't read before a Gmail sync stops trying the ones that wait.
const MAX_UNREAD: usize = 3;
/// The boundary of a rebuilt mail's body.
pub const REBUILT_BOUNDARY: &str = "kwant-rebuilt";
/// Gmail's server writes the Authentication-Results kwant trusts.
pub const GMAIL_IMAP_HOST: &str = "imap.gmail.com";

/// Why a Google sync stopped.
#[derive(Debug, Clone, PartialEq)]
pub enum GoogleFail {
    /// Composio's answer, with its status (`reconnect`, `waiting`, `error`).
    Composio(LifeComposioError),
    /// No usable Life key.
    NoKey,
    /// The source was removed (or Life forgotten) while it synced: nothing more is written.
    Gone,
    /// kwant couldn't save what it read.
    Save,
}

impl GoogleFail {
    pub fn status(&self) -> &'static str {
        match self {
            Self::Composio(e) => e.status(),
            Self::NoKey => "reconnect",
            Self::Gone => "gone",
            Self::Save => "error",
        }
    }

    pub fn message(&self) -> String {
        match self {
            Self::Composio(e) => e.message(),
            Self::NoKey => "Life's Composio key is missing. Add it again on the Life key sheet.".into(),
            Self::Gone => "This source was removed.".into(),
            Self::Save => "kwant couldn't save what it found.".into(),
        }
    }
}

pub(super) fn saved(e: DbError) -> GoogleFail {
    match e {
        e if crate::db::life::source_gone(&e) => GoogleFail::Gone,
        other => {
            tracing::warn!("life google: {other}");
            GoogleFail::Save
        }
    }
}

/// What one Google sync read: items read from Composio, signals stored, and the reader's wait.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GoogleRead {
    pub events: usize,
    pub signals: usize,
    pub waiting: Option<ReadError>,
}

// ---- Arguments (built by kwant from constants, never from text) ----

/// `GOOGLECALENDAR_EVENTS_LIST` for the primary calendar's window (§5.3).
pub fn calendar_args(now: DateTime<Utc>) -> Value {
    json!({
        "calendarId": "primary",
        "timeMin": (now - Duration::days(WINDOW_BACK_DAYS)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        "timeMax": (now + Duration::days(WINDOW_AHEAD_DAYS)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        "singleEvents": true,
        "maxResults": MAX_EVENTS,
    })
}

/// The Gmail search: 14 days, from a booking sender or in Gmail's travel category.
pub fn gmail_query() -> String {
    format!("newer_than:{GMAIL_NEWER_THAN_DAYS}d (from:({}) OR category:travel)", BOOKING_DOMAINS.join(" OR "))
}

/// `GMAIL_FETCH_EMAILS` for ids only, with `max_results` always set (Composio's default is 1).
pub fn gmail_list_args() -> Value {
    json!({"query": gmail_query(), "max_results": GMAIL_MAX_RESULTS, "include_payload": false})
}

/// `GMAIL_FETCH_MESSAGE_BY_MESSAGE_ID` for one id, as RFC 822 when Composio can.
pub fn gmail_message_args(message_id: &str) -> Value {
    json!({"message_id": message_id, "format": "raw"})
}

/// `GMAIL_GET_PEOPLE` for names and birthdays only.
pub fn gmail_people_args(page_token: Option<&str>) -> Value {
    let mut args = json!({
        "other_contacts": true,
        "person_fields": "names,birthdays",
        "sources": ["READ_SOURCE_TYPE_CONTACT", "READ_SOURCE_TYPE_PROFILE"],
        "page_size": 1000,
    });
    if let Some(t) = page_token {
        args["page_token"] = json!(t);
    }
    args
}

// ---- Answers ----

/// The first array under one of `keys`, in `data` or in Composio's `response_data` wrapper.
pub(super) fn array_in<'a>(data: &'a Value, keys: &[&str]) -> &'a [Value] {
    for v in [data, &data["response_data"], &data["data"]] {
        for k in keys {
            if let Some(a) = v[*k].as_array() {
                return a;
            }
        }
    }
    &[]
}

pub(super) fn str_in<'a>(data: &'a Value, keys: &[&str]) -> Option<&'a str> {
    for v in [data, &data["response_data"], &data["data"]] {
        for k in keys {
            if let Some(s) = v[*k].as_str().filter(|s| !s.is_empty()) {
                return Some(s);
            }
        }
    }
    None
}

/// Gmail ids are hex; anything else is never sent back to Composio.
fn valid_gmail_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// The (message id, thread id) pairs of a `GMAIL_FETCH_EMAILS` answer, at most `limit`.
pub fn gmail_ids(data: &Value, limit: usize) -> Vec<(String, Option<String>)> {
    let mut out: Vec<(String, Option<String>)> = Vec::new();
    for m in array_in(data, &["messages"]) {
        let Some(id) = m["messageId"].as_str().or_else(|| m["id"].as_str()).filter(|id| valid_gmail_id(id)) else { continue };
        if out.iter().any(|(seen, _)| seen == id) {
            continue;
        }
        let thread = m["threadId"].as_str().filter(|t| valid_gmail_id(t)).map(str::to_string);
        out.push((id.to_string(), thread));
        if out.len() >= limit {
            break;
        }
    }
    out
}

fn b64url(s: &str) -> Option<Vec<u8>> {
    let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    let s = s.trim_end_matches('=');
    base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(s).ok().or_else(|| base64::engine::general_purpose::STANDARD_NO_PAD.decode(s).ok())
}

/// One header value made safe to write into a rebuilt mail: no CR, LF or other control
/// characters (a header can't add headers), at most 2 000 characters.
fn clean_header(v: &str) -> String {
    v.chars().map(|c| if c == '\t' { ' ' } else { c }).filter(|c| !c.is_control()).take(2_000).collect::<String>().trim().to_string()
}

/// The headers a rebuilt mail keeps, with their written names.
const REBUILT_HEADERS: &[&str] = &["From", "To", "Subject", "Date", "Message-ID", "Reply-To"];
const AUTH_RESULTS: &str = "Authentication-Results";

/// A message's headers in order, and whether they came as a list of `{name, value}` whose
/// every entry is one (only then can the `Authentication-Results` order be trusted).
pub(super) fn header_list(headers: &Value) -> (Vec<(String, String)>, bool) {
    match headers {
        Value::Array(list) => {
            let mut out = Vec::new();
            let mut ordered = true;
            for h in list {
                match (h["name"].as_str(), h["value"].as_str()) {
                    (Some(n), Some(v)) => out.push((n.to_string(), v.to_string())),
                    _ => ordered = false,
                }
            }
            (out, ordered)
        }
        // One value per name: the A-R count and order are lost
        Value::Object(map) => (map.iter().filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string()))).collect(), false),
        _ => (Vec::new(), false),
    }
}

/// The text/plain and text/html parts of a Gmail payload, walking nested parts.
fn payload_bodies(payload: &Value, text: &mut Option<String>, html: &mut Option<String>, depth: usize) {
    if depth > 8 {
        return;
    }
    let mime = payload["mimeType"].as_str().unwrap_or_default().to_ascii_lowercase();
    if let Some(data) = payload["body"]["data"].as_str() {
        let decoded = b64url(data).map(|b| String::from_utf8_lossy(&b).into_owned());
        match mime.as_str() {
            "text/plain" if text.is_none() => *text = decoded,
            "text/html" if html.is_none() => *html = decoded,
            _ => {}
        }
    }
    if let Some(parts) = payload["parts"].as_array() {
        for p in parts {
            payload_bodies(p, text, html, depth + 1);
        }
    }
}

fn b64_lines(s: &str) -> String {
    let enc = base64::engine::general_purpose::STANDARD.encode(s.as_bytes());
    enc.as_bytes().chunks(76).map(|c| String::from_utf8_lossy(c).into_owned()).collect::<Vec<_>>().join("\r\n")
}

/// Writes a rebuilt mail: the first of each header in `keep`, every `Authentication-Results` in
/// order when `ordered` (else none), and `text` and `html` as base64 parts. `None` without a From.
pub(super) fn write_rfc822(headers: &[(String, String)], ordered: bool, keep: &[&str], text: Option<String>, html: Option<String>) -> Option<Vec<u8>> {
    let mut out = String::new();
    let mut written: Vec<&str> = Vec::new();
    for (name, value) in headers {
        if name.eq_ignore_ascii_case(AUTH_RESULTS) {
            if ordered {
                out.push_str(&format!("{AUTH_RESULTS}: {}\r\n", clean_header(value)));
            }
            continue;
        }
        let Some(canon) = keep.iter().find(|h| h.eq_ignore_ascii_case(name)) else { continue };
        if written.contains(canon) {
            continue;
        }
        written.push(canon);
        out.push_str(&format!("{canon}: {}\r\n", clean_header(value)));
    }
    if !written.contains(&"From") {
        return None;
    }
    out.push_str(&format!("MIME-Version: 1.0\r\nContent-Type: multipart/alternative; boundary=\"{REBUILT_BOUNDARY}\"\r\n\r\n"));
    for (mime, body) in [("text/plain", text), ("text/html", html)] {
        let Some(body) = body else { continue };
        out.push_str(&format!(
            "--{REBUILT_BOUNDARY}\r\nContent-Type: {mime}; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\n{}\r\n",
            b64_lines(&body)
        ));
    }
    out.push_str(&format!("--{REBUILT_BOUNDARY}--\r\n"));
    Some(out.into_bytes())
}

/// A minimal RFC 822 mail from a Gmail payload (§5.3): From, To, Subject, Date, Message-ID and
/// Reply-To (first of each), and every `Authentication-Results` in the payload's order, but only
/// when the headers came as a well-formed list; otherwise none, so DMARC is uncertain. The body
/// is `multipart/alternative` with the payload's text and html, base64.
pub fn rebuild_rfc822(data: &Value) -> Option<Vec<u8>> {
    let payload = [&data["payload"], &data["response_data"]["payload"], &data["data"]["payload"]].into_iter().find(|p| p.is_object())?;
    let (headers, ordered) = header_list(&payload["headers"]);
    let (mut text, mut html) = (None, None);
    payload_bodies(payload, &mut text, &mut html, 0);
    if text.is_none() && html.is_none() {
        text = str_in(data, &["messageText"]).map(str::to_string);
    }
    write_rfc822(&headers, ordered, REBUILT_HEADERS, text, html)
}

/// The RFC 822 bytes of a `GMAIL_FETCH_MESSAGE_BY_MESSAGE_ID` answer: `raw` when Composio gave
/// it, else the rebuilt mail. `None`: nothing readable.
pub fn message_bytes(data: &Value) -> Option<Vec<u8>> {
    if let Some(raw) = str_in(data, &["raw"]).and_then(b64url).filter(|b| !b.is_empty()) {
        return Some(raw);
    }
    rebuild_rfc822(data)
}

/// The reply addresses of a mail (§5.7.4), read by the same header parser as `mail::ingest`:
/// its Reply-To addresses (one on another domain than From is `new_to_you`), then From. ≤ 3.
pub fn reply_addrs(raw: &[u8]) -> Vec<ReplyAddr> {
    let trusted = super::default_trusted(GMAIL_IMAP_HOST);
    let Some(parsed) = crate::mail::parse::parse(raw, &trusted) else { return Vec::new() };
    let Some(from) = mail::from_address(&parsed.mail.header("from")) else { return Vec::new() };
    let from_domain = mail::domain_of(&from).to_string();
    let mut out: Vec<ReplyAddr> = Vec::new();
    for addr in crate::mail::safety::parse_addresses(&parsed.mail.header("reply-to")) {
        let addr = addr.trim().to_lowercase();
        if addr.matches('@').count() != 1 || addr.len() > 254 || out.iter().any(|a| a.addr == addr) {
            continue;
        }
        let new_to_you = mail::domain_of(&addr) != from_domain;
        out.push(ReplyAddr { addr, via: "reply_to".into(), new_to_you });
        if out.len() >= MAX_REPLY_ADDRS - 1 {
            break;
        }
    }
    if !out.iter().any(|a| a.addr == from) {
        out.push(ReplyAddr { addr: from, via: "from".into(), new_to_you: false });
    }
    out.truncate(MAX_REPLY_ADDRS);
    out
}

// ---- Calendar events ----

pub(super) fn clean_text(s: &str, max: usize) -> String {
    s.chars().map(|c| if c.is_control() { ' ' } else { c }).take(max).collect::<String>().trim().to_string()
}

/// A Google `{dateTime | date, timeZone}`: the instant, the all-day date, and the zone.
fn google_when(v: &Value, person_tz: &str) -> Option<(DateTime<Utc>, Option<NaiveDate>, String)> {
    let zone = v["timeZone"].as_str().map(crate::routines::canonical_tz);
    if let Some(dt) = v["dateTime"].as_str() {
        let at = DateTime::parse_from_rfc3339(dt.trim()).ok()?.with_timezone(&Utc);
        return Some((at, None, zone.unwrap_or_else(|| "UTC".into())));
    }
    let date = NaiveDate::parse_from_str(v["date"].as_str()?.trim(), "%Y-%m-%d").ok()?;
    let tz = zone.unwrap_or_else(|| crate::routines::canonical_tz(person_tz));
    let at = crate::routines::local_instant(&tz, date, NaiveTime::MIN).ok().flatten();
    match at {
        Some(at) => Some((at, Some(date), tz)),
        None => Some((Utc.from_utc_datetime(&date.and_time(NaiveTime::MIN)), Some(date), "UTC".into())),
    }
}

/// One Google Calendar event as the calendar reader's [`Event`], or `None` when it has no id or
/// start, or falls outside the window.
pub fn google_event(v: &Value, person_tz: &str, from: DateTime<Utc>, to: DateTime<Utc>) -> Option<Event> {
    let id = v["id"].as_str().filter(|id| !id.is_empty() && id.len() <= 1024)?;
    let (start, date, tz) = google_when(&v["start"], person_tz)?;
    let end = google_when(&v["end"], person_tz).map(|(e, _, _)| e).filter(|e| *e >= start);
    if start > to || end.unwrap_or(start) < from {
        return None;
    }
    let summary = v["summary"].as_str().map(|s| clean_text(s, 500)).filter(|s| !s.is_empty());
    let location = v["location"].as_str().map(|s| clean_text(s, 500)).filter(|s| !s.is_empty());
    let status = v["status"].as_str().map(|s| s.to_ascii_uppercase());
    let rules: Vec<&str> = v["recurrence"].as_array().map(|r| r.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    let recurring = v["recurringEventId"].as_str().is_some() || !rules.is_empty();
    let yearly = v["eventType"].as_str() == Some("birthday") || rules.iter().any(|r| r.to_ascii_uppercase().contains("FREQ=YEARLY"));
    let recurrence_id = v["originalStartTime"]["dateTime"].as_str().and_then(|s| DateTime::parse_from_rfc3339(s).ok()).map(|d| d.with_timezone(&Utc));
    Some(Event {
        uid: Some(v["iCalUID"].as_str().unwrap_or(id).to_string()),
        recurrence_id,
        source_ref: format!("gcal:{id}"),
        start,
        end,
        all_day: date.is_some(),
        date,
        tz,
        tz_uncertain: false,
        summary_line: summary.as_ref().map(|s| format!("SUMMARY:{s}")),
        location_line: location.as_ref().map(|l| format!("LOCATION:{l}")),
        summary,
        location,
        description: None,
        cancelled: status.as_deref() == Some("CANCELLED"),
        status,
        recurring,
        yearly,
    })
}

// ---- Sync ----

/// A Composio source's `config` (§5.6). No secret: the key is in the vault or the env.
pub(super) fn config_of(row: &LifeSourceRow) -> Map<String, Value> {
    serde_json::from_str::<Value>(&row.config).ok().and_then(|v| v.as_object().cloned()).unwrap_or_default()
}

pub(super) struct Ctx {
    pub(super) key: lc::KeySource,
    pub(super) user: String,
    pub(super) cap: i64,
}

pub(super) async fn ctx(state: &AppState, row: &LifeSourceRow) -> Result<Ctx, GoogleFail> {
    let key = lc::key(state).await;
    if key.secret().is_none() {
        return Err(GoogleFail::NoKey);
    }
    let install = lc::install_id(&state.db).await.map_err(saved)?;
    Ok(Ctx { key, user: lc::life_user(&install, &row.space_id), cap: lc::reads_cap(&state.config) })
}

/// Keeps the read session Composio used in the source's `config`. Only that key is written: the
/// person may change `pages` or `people` while a sync runs.
pub(super) async fn keep_session(state: &AppState, row: &LifeSourceRow, config: &mut Map<String, Value>, session: &str) -> Result<(), GoogleFail> {
    if config.get("session_id").and_then(Value::as_str) == Some(session) {
        return Ok(());
    }
    config.insert("session_id".into(), json!(session));
    state.db.life_source_config_put(&row.space_id, &row.id, "session_id", &json!(session)).await.map(|_| ()).map_err(saved)
}

/// One Google Calendar sync: one read, each Life event stored as an `ics` signal.
pub async fn sync_calendar(state: &AppState, space: &SpaceId, row: &LifeSourceRow, sync: &SyncCtx) -> Result<GoogleRead, GoogleFail> {
    let c = ctx(state, row).await?;
    let mut config = config_of(row);
    let now = crate::clock::now();
    let life = Life { api: state.composio_api.as_ref(), db: &state.db, key: c.key.secret().unwrap_or_default(), user: &c.user, space: space.as_str(), reads_cap: c.cap, now };
    let session = config.get("session_id").and_then(Value::as_str).map(str::to_string);
    if !sync.claim_call() {
        return Ok(GoogleRead { waiting: Some(ReadError::Deferred), ..GoogleRead::default() });
    }
    let ran = lc::run(&life, Kind::ComposioCalendar, session.as_deref(), LifeCall { slug: CALENDAR_LIST, args: calendar_args(now) })
        .await
        .map_err(GoogleFail::Composio)?;
    keep_session(state, row, &mut config, &ran.session_id).await?;
    let tz = person_tz(state).await;
    let (from, to) = (now - Duration::days(WINDOW_BACK_DAYS), now + Duration::days(WINDOW_AHEAD_DAYS));
    let events: Vec<Event> = array_in(&ran.data, &["items", "events"]).iter().take(MAX_EVENTS).filter_map(|v| google_event(v, &tz, from, to)).collect();
    let mut read = GoogleRead { events: events.len(), ..GoogleRead::default() };
    for e in &events {
        let Some(signal) = super::ics_signal(e, &row.id, now) else { continue };
        state.db.life_ingest_signal_from_source(space, signal).await.map_err(saved)?;
        read.signals += 1;
    }
    Ok(read)
}

/// The contact list in a `GMAIL_GET_PEOPLE` answer: Composio's schema puts Google's answer (the
/// people and the next page's token) under `other_contacts`.
fn contacts_in(data: &Value) -> &Value {
    [data, &data["response_data"], &data["data"]].into_iter().map(|v| &v["other_contacts"]).find(|v| v.is_object()).unwrap_or(data)
}

/// The next page's token in a `GMAIL_GET_PEOPLE` answer.
fn contacts_page_token(data: &Value) -> Option<&str> {
    str_in(contacts_in(data), &["nextPageToken", "next_page_token"]).filter(|t| t.len() <= 2048)
}

/// The people with a name and a birthday in a `GMAIL_GET_PEOPLE` answer. Nothing else in it is
/// looked at: no address, phone or birth year.
pub fn people_of(data: &Value) -> Vec<ImportedPerson> {
    let mut out: Vec<ImportedPerson> = Vec::new();
    for p in array_in(contacts_in(data), &["otherContacts", "connections", "people"]) {
        let Some(origin_ref) = p["resourceName"].as_str().filter(|r| !r.is_empty() && r.len() <= 200 && !r.chars().any(char::is_control)) else { continue };
        let name = p["names"].as_array().into_iter().flatten().find_map(|n| n["displayName"].as_str()).unwrap_or_default();
        let Ok(name) = people::check_name(&clean_text(name, MAX_NAME_CHARS)) else { continue };
        let birthday = p["birthdays"].as_array().into_iter().flatten().find_map(|b| {
            let (month, day) = (b["date"]["month"].as_u64()?, b["date"]["day"].as_u64()?);
            people::check_birthday(&format!("{month:02}-{day:02}")).ok()
        });
        let Some(birthday) = birthday else { continue };
        if !out.iter().any(|o| o.origin_ref == origin_ref) {
            out.push(ImportedPerson { name, birthday, origin_ref: origin_ref.to_string() });
        }
    }
    out
}

/// Whether the Gmail source reads contacts, and hasn't for [`PEOPLE_EVERY_HOURS`].
fn people_due(config: &Map<String, Value>, now: DateTime<Utc>) -> bool {
    let last = config.get("people_synced_at").and_then(Value::as_str).and_then(|t| DateTime::parse_from_rfc3339(t).ok());
    config.get("people") == Some(&Value::Bool(true)) && last.is_none_or(|t| now - t.with_timezone(&Utc) >= Duration::hours(PEOPLE_EVERY_HOURS))
}

/// Birthdays from the person's Google contacts into their People list (§3.3): at most
/// [`PEOPLE_PAGES`] calls, then the `people` source turns them into signals.
async fn read_people(state: &AppState, space: &SpaceId, row: &LifeSourceRow, life: &Life<'_>, session: Option<&str>, ctx: &SyncCtx) -> Result<(), GoogleFail> {
    let mut found: Vec<ImportedPerson> = Vec::new();
    let mut page_token: Option<String> = None;
    for _ in 0..PEOPLE_PAGES {
        if !ctx.claim_call() {
            return Ok(());
        }
        let args = gmail_people_args(page_token.as_deref());
        let ran = match lc::run(life, Kind::ComposioGmail, session, LifeCall { slug: GMAIL_PEOPLE, args }).await {
            Ok(r) => r,
            // Composio didn't take the call: not again before tomorrow (each try is billed)
            Err(LifeComposioError::Error(_)) if found.is_empty() => break,
            Err(e) => return Err(GoogleFail::Composio(e)),
        };
        found.extend(people_of(&ran.data));
        page_token = contacts_page_token(&ran.data).map(str::to_string);
        if page_token.is_none() || found.len() >= MAX_IMPORT_PEOPLE {
            break;
        }
    }
    found.truncate(MAX_IMPORT_PEOPLE);
    let imported = state.db.life_people_import(space.as_str(), &row.id, &found).await.map_err(saved)?.0;
    state.db.life_source_config_put(space.as_str(), &row.id, "people_synced_at", &json!(life.now.to_rfc3339())).await.map_err(saved)?;
    // Turned off while this ran: what it just wrote goes too
    let now_row = state.db.life_source(space.as_str(), &row.id).await.map_err(saved)?.ok_or(GoogleFail::Gone)?;
    if config_of(&now_row).get("people") != Some(&Value::Bool(true)) {
        state.db.life_people_drop_contacts(space.as_str(), &row.id).await.map_err(saved)?;
        return Ok(());
    }
    if imported > 0 {
        let list = people::ensure_source(state, space).await.map_err(saved)?;
        let (_, etag) = people::sync_people(state, space, &list).await.map_err(saved)?;
        state.db.life_source_synced(&list.id, etag.as_deref(), "ok", None, crate::clock::now()).await.map_err(saved)?;
    }
    Ok(())
}

/// One Gmail sync: the id list, then each id not read before through the mail gate, then (once a
/// day, only when the person turned it on) birthdays from their Google contacts.
pub async fn sync_gmail(state: &AppState, space: &SpaceId, row: &LifeSourceRow, sync: &SyncCtx) -> Result<GoogleRead, GoogleFail> {
    let c = ctx(state, row).await?;
    let mut config = config_of(row);
    let now = crate::clock::now();
    let life = Life { api: state.composio_api.as_ref(), db: &state.db, key: c.key.secret().unwrap_or_default(), user: &c.user, space: space.as_str(), reads_cap: c.cap, now };
    let mut session = config.get("session_id").and_then(Value::as_str).map(str::to_string);
    if !sync.claim_call() {
        return Ok(GoogleRead { waiting: Some(ReadError::Deferred), ..GoogleRead::default() });
    }
    let listed = lc::run(&life, Kind::ComposioGmail, session.as_deref(), LifeCall { slug: GMAIL_LIST, args: gmail_list_args() }).await.map_err(GoogleFail::Composio)?;
    keep_session(state, row, &mut config, &listed.session_id).await?;
    session = Some(listed.session_id.clone());
    let trusted = super::default_trusted(GMAIL_IMAP_HOST);
    let reader = sync.reader(state);
    let mut read = GoogleRead::default();
    let waiting = state.db.life_mail_waiting(&row.id).await.map_err(saved)?;
    let mut todo = Vec::new();
    for (id, list_thread) in gmail_ids(&listed.data, GMAIL_MAX_RESULTS.min(MAX_MAILS_PER_SYNC)) {
        if !state.db.life_mail_seen(&row.id, &format!("gmail:{id}")).await.map_err(saved)? {
            todo.push((waiting.iter().position(|w| *w == id), id, list_thread));
        }
    }
    // Every fetch is a billed read, so the mails that wait for the reader aren't all fetched again
    // while it still says to wait. New ones (`None`) go first, in the list's order: one with its
    // booking inside needs no reader. Then the waiting ones, the one tried longest ago first
    todo.sort_by_key(|(waits, _, _)| *waits);
    let mut unread = 0;
    for (waits, id, list_thread) in todo {
        if waits.is_some() && (unread >= MAX_UNREAD || read.waiting.as_ref().is_some_and(ReadError::holds_all)) {
            break;
        }
        let seen_ref = format!("gmail:{id}");
        // The first read's calls are used up: the next sync reads the rest
        if !sync.claim_call() {
            read.waiting = Some(ReadError::Deferred);
            break;
        }
        let ran = lc::run(&life, Kind::ComposioGmail, session.as_deref(), LifeCall { slug: GMAIL_MESSAGE, args: gmail_message_args(&id) })
            .await
            .map_err(GoogleFail::Composio)?;
        if session.as_deref() != Some(ran.session_id.as_str()) {
            keep_session(state, row, &mut config, &ran.session_id).await?;
            session = Some(ran.session_id.clone());
        }
        read.events += 1;
        let Some(raw) = message_bytes(&ran.data) else {
            state.db.life_mail_mark_seen(space.as_str(), &row.id, &seen_ref, crate::clock::now()).await.map_err(saved)?;
            continue;
        };
        let out = mail::ingest(state, space, &row.id, &raw, &trusted, reader.as_ref(), sync.started).await.map_err(saved)?;
        read.signals += out.ingested.len();
        if !out.ingested.is_empty() {
            let thread = str_in(&ran.data, &["threadId"]).filter(|t| valid_gmail_id(t)).map(str::to_string).or(list_thread).unwrap_or_else(|| id.clone());
            let message_id = crate::mail::parse::parse(&raw, &trusted).and_then(|p| p.message_id);
            let addrs = reply_addrs(&raw);
            for i in &out.ingested {
                state.db.life_mail_thread_put(space.as_str(), &row.id, &i.signal_id, &thread, message_id.as_deref(), &addrs).await.map_err(saved)?;
            }
        }
        match out.read_error {
            None => state.db.life_mail_mark_seen(space.as_str(), &row.id, &seen_ref, crate::clock::now()).await.map_err(saved)?,
            Some(e) => {
                state.db.life_mail_mark_waiting(space.as_str(), &row.id, &id, crate::clock::now()).await.map_err(saved)?;
                unread += 1;
                // What holds every mail is what the tile says, over one mail that failed
                if !read.waiting.as_ref().is_some_and(ReadError::holds_all) {
                    read.waiting = Some(e);
                }
            }
        }
    }
    if people_due(&config, now) {
        match read_people(state, space, row, &life, session.as_deref(), sync).await {
            Err(GoogleFail::Gone) => return Err(GoogleFail::Gone),
            // The mail was read: contacts that couldn't be don't turn the source red
            Err(e) => tracing::warn!("life google: contacts: {}", e.status()),
            Ok(()) => {}
        }
    }
    Ok(read)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_values_cannot_add_headers() {
        assert_eq!(clean_header("a@b.example\r\nBcc: x@evil.example"), "a@b.exampleBcc: x@evil.example");
        assert_eq!(clean_header("Hello\u{0}\tthere"), "Hello there");
    }

    #[test]
    fn gmail_ids_skip_bad_and_repeated_ids() {
        let data = json!({"messages": [{"messageId": "18c1a"}, {"messageId": "18c1a"}, {"messageId": "../x"}, {"id": "18c1b", "threadId": "t1"}]});
        assert_eq!(gmail_ids(&data, 10), vec![("18c1a".to_string(), None), ("18c1b".to_string(), Some("t1".to_string()))]);
        assert_eq!(gmail_ids(&data, 1).len(), 1);
    }

    #[test]
    fn the_query_names_booking_senders_and_travel() {
        let q = gmail_query();
        assert!(q.starts_with("newer_than:14d (from:(booking.com OR "), "{q}");
        assert!(q.ends_with(") OR category:travel)"), "{q}");
    }

    /// #2653 QA F1: Composio's schema puts the list and its page token under `other_contacts`;
    /// read one level up, contacts were billed and nobody was imported.
    #[test]
    fn contacts_are_read_where_composio_puts_them() {
        let list = json!({"otherContacts": [{"resourceName": "otherContacts/c1", "names": [{"displayName": "Mara Zeleni"}], "birthdays": [{"date": {"month": 3, "day": 9}}]}], "nextPageToken": "page-2"});
        let wrapped = json!({"display_url": "", "people_data": {}, "other_contacts": list.clone()});
        for data in [wrapped.clone(), json!({"response_data": wrapped}), list] {
            let names: Vec<String> = people_of(&data).into_iter().map(|p| p.name).collect();
            assert_eq!(names, vec!["Mara Zeleni".to_string()], "{data}");
            assert_eq!(contacts_page_token(&data), Some("page-2"), "{data}");
        }
        assert!(people_of(&json!({"people_data": {}, "other_contacts": {}})).is_empty());
    }
}
