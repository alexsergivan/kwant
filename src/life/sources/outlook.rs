//! Outlook mail and calendar into Life through Life's own Composio project (onboarding spec §5.3,
//! wave 3, slice G1l), the way [`super::google`] reads Gmail and Google Calendar: every read goes
//! through [`crate::life::composio::run`] (the allowlist, the month's budget, Life's read
//! session), and nothing here sends.
//!
//! - **Calendar** (`composio_outlook_calendar`): one `OUTLOOK_GET_CALENDAR_VIEW` call per sync for
//!   the main calendar, now−1 d … now+120 d, ≤ 250, without the event's body. Each event becomes
//!   a [`crate::life::ics::Event`] and goes through [`super::ics_signal`].
//! - **Mail** (`composio_outlook_mail`): one `OUTLOOK_LIST_MESSAGES` call for the ids and senders
//!   of the Inbox's last 14 days, then `OUTLOOK_GET_MESSAGE` once per message from a booking
//!   sender that wasn't read before (≤ 50). Outlook gives no RFC 822, so [`message_bytes`]
//!   rebuilds one from the message's headers and body for [`super::mail::ingest`].
//! - **No server is trusted.** Microsoft's own `Authentication-Results` names no server, so a
//!   header that does name one may be the sender's: every fact from Outlook mail is uncertain
//!   and waits for the person.
//! - Outlook removes scripts from the HTML it returns, booking JSON-LD with them, so most
//!   bookings go to the reader. A newsletter still never does: the headers that mark one are
//!   kept, and a mail whose headers didn't come is treated as one.

use super::google::{array_in, clean_text, config_of, ctx, header_list, keep_session, reply_addrs, saved, write_rfc822, GoogleFail, GoogleRead, MAX_EVENTS};
use super::mail::{self, is_booking_sender};
use super::{person_tz, LifeSourceRow, SyncCtx, WINDOW_AHEAD_DAYS, WINDOW_BACK_DAYS};
use crate::db::spaces::SpaceId;
use crate::life::composio::{self as lc, Life, LifeCall};
use crate::life::ics::{windows_zone, Event};
use crate::life::reader::ReadError;
use crate::life::sources::Kind;
use crate::routines::{canonical_tz, local_datetime, local_instant};
use crate::server::AppState;
use chrono::{DateTime, Duration, NaiveDate, NaiveDateTime, NaiveTime, SecondsFormat, TimeZone, Utc};
use serde_json::{json, Value};

pub const CALENDAR_VIEW: &str = "OUTLOOK_GET_CALENDAR_VIEW";
pub const MAIL_LIST: &str = "OUTLOOK_LIST_MESSAGES";
pub const MAIL_MESSAGE: &str = "OUTLOOK_GET_MESSAGE";
/// Most messages one list call returns (ids and senders only, newest first).
pub const MAIL_TOP: usize = 500;
/// Most messages fetched in one mail sync.
pub const MAX_MESSAGES: usize = 50;
/// Mails the reader couldn't read before a mail sync stops fetching more.
pub const MAX_UNREAD: usize = 3;
/// How far back the mail list looks.
pub const MAIL_NEWER_THAN_DAYS: i64 = 14;
/// The servers whose `Authentication-Results` kwant trusts for Outlook: none (see the module).
pub const TRUSTED: &[String] = &[];

/// The headers a rebuilt mail keeps: Gmail's, and the three that mark bulk mail.
const KEPT_HEADERS: &[&str] = &["From", "To", "Subject", "Date", "Message-ID", "Reply-To", "List-Unsubscribe", "List-Id", "Precedence"];

// ---- Arguments (built by kwant from constants, never from text) ----

/// `OUTLOOK_GET_CALENDAR_VIEW` for the main calendar's window, with times in UTC: Microsoft takes
/// only the IANA zones it lists, and the person's may not be one. Each event names its own zone.
pub fn calendar_args(now: DateTime<Utc>) -> Value {
    json!({
        "start_datetime": (now - Duration::days(WINDOW_BACK_DAYS)).to_rfc3339_opts(SecondsFormat::Secs, true),
        "end_datetime": (now + Duration::days(WINDOW_AHEAD_DAYS)).to_rfc3339_opts(SecondsFormat::Secs, true),
        "timezone": "UTC",
        "top": MAX_EVENTS,
        "orderby": "start/dateTime asc",
        "select": ["id", "iCalUId", "subject", "location", "start", "end", "isAllDay", "isCancelled", "type", "seriesMasterId", "originalStart", "originalStartTimeZone", "recurrence"],
    })
}

/// `OUTLOOK_LIST_MESSAGES` for the ids and senders of the Inbox's last 14 days.
pub fn mail_list_args(now: DateTime<Utc>) -> Value {
    let since = (now - Duration::days(MAIL_NEWER_THAN_DAYS)).to_rfc3339_opts(SecondsFormat::Secs, true);
    json!({"folder": "inbox", "filter": format!("receivedDateTime ge {since}"), "select": ["id", "from"], "top": MAIL_TOP})
}

/// `OUTLOOK_GET_MESSAGE` for one id: its headers and body, never its attachments.
pub fn mail_message_args(message_id: &str) -> Value {
    json!({
        "message_id": message_id,
        "select": ["id", "internetMessageId", "internetMessageHeaders", "subject", "from", "replyTo", "receivedDateTime", "body"],
    })
}

// ---- Mail ----

/// Outlook ids are base64 text; anything else is never sent back to Composio.
fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 500 && id.chars().all(|c| c.is_ascii_alphanumeric() || "-_=+/".contains(c))
}

/// A Graph recipient's address.
fn address_of(v: &Value) -> Option<&str> {
    v["emailAddress"]["address"].as_str().map(str::trim).filter(|a| !a.is_empty())
}

/// The ids of a list answer's messages from a booking sender, newest first. Other senders are
/// dropped here: their messages are never fetched, and nothing about them is kept.
pub fn booking_ids(data: &Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for m in array_in(data, &["value", "messages"]).iter().take(MAIL_TOP) {
        let Some(id) = m["id"].as_str().filter(|id| valid_id(id)) else { continue };
        if !address_of(&m["from"]).is_some_and(|a| is_booking_sender(&a.to_lowercase())) || out.iter().any(|seen| seen == id) {
            continue;
        }
        out.push(id.to_string());
    }
    out
}

/// The message in an `OUTLOOK_GET_MESSAGE` answer, under Composio's wrapper or not.
fn message_in(data: &Value) -> Option<&Value> {
    [data, &data["response_data"], &data["data"]].into_iter().find(|m| m["body"].is_object() || m["internetMessageHeaders"].is_array())
}

/// The message's own fields as headers, when its internet headers didn't come whole. Nothing then
/// says whether it is a newsletter, so it is marked bulk: booking JSON-LD still counts, and the
/// reader never sees it.
fn own_headers(m: &Value) -> Vec<(String, String)> {
    let mut out = vec![("Precedence".to_string(), "bulk".to_string())];
    let mut push = |name: &str, value: Option<String>| {
        if let Some(v) = value.filter(|v| !v.is_empty()) {
            out.push((name.to_string(), v));
        }
    };
    push("From", address_of(&m["from"]).map(|a| format!("<{a}>")));
    push("Reply-To", m["replyTo"].as_array().map(|l| l.iter().filter_map(address_of).map(|a| format!("<{a}>")).collect::<Vec<_>>().join(", ")));
    push("Subject", m["subject"].as_str().map(str::to_string));
    push("Message-ID", m["internetMessageId"].as_str().map(str::to_string));
    push("Date", m["receivedDateTime"].as_str().and_then(|d| DateTime::parse_from_rfc3339(d).ok()).map(|d| d.to_rfc2822()));
    out
}

/// The RFC 822 bytes rebuilt from an `OUTLOOK_GET_MESSAGE` answer (§5.3): the headers the mail
/// gate reads, every `Authentication-Results` in order (only from a well-formed list), and the
/// body. `None`: nothing readable.
pub fn message_bytes(data: &Value) -> Option<Vec<u8>> {
    let m = message_in(data)?;
    let (mut headers, mut ordered) = header_list(&m["internetMessageHeaders"]);
    if !ordered || !headers.iter().any(|(n, _)| n.eq_ignore_ascii_case("From")) {
        (headers, ordered) = (own_headers(m), false);
    }
    let body = m["body"]["content"].as_str().filter(|b| !b.trim().is_empty()).map(str::to_string);
    let is_text = m["body"]["contentType"].as_str().is_some_and(|t| t.eq_ignore_ascii_case("text"));
    let (text, html) = if is_text { (body, None) } else { (None, body) };
    write_rfc822(&headers, ordered, KEPT_HEADERS, text, html)
}

// ---- Calendar events ----

/// The IANA zone of a zone name Outlook wrote (its Windows name or an IANA one), if kwant knows it.
fn zone_of(name: &str) -> Option<String> {
    let zone = windows_zone(name).map_or_else(|| canonical_tz(name), str::to_string);
    local_datetime(&zone, DateTime::UNIX_EPOCH).is_ok().then_some(zone)
}

/// One Graph `{dateTime, timeZone}`: the time as written, its instant and zone, and whether the
/// zone had to be guessed.
struct GraphTime {
    local: NaiveDateTime,
    at: DateTime<Utc>,
    tz: String,
    guessed: bool,
}

/// Graph writes the time without an offset and names its zone next to it. A zone kwant doesn't
/// know is read as the person's, and the time is uncertain.
fn graph_time(v: &Value, person_tz: &str) -> Option<GraphTime> {
    let text = v["dateTime"].as_str()?.trim();
    let named = v["timeZone"].as_str().and_then(zone_of);
    if let Ok(exact) = DateTime::parse_from_rfc3339(text) {
        return Some(GraphTime { local: exact.naive_local(), at: exact.with_timezone(&Utc), tz: named.unwrap_or_else(|| "UTC".into()), guessed: false });
    }
    let local = NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%S%.f").ok()?;
    let guessed = named.is_none();
    let tz = named.or_else(|| zone_of(person_tz)).unwrap_or_else(|| "UTC".into());
    match local_instant(&tz, local.date(), local.time()).ok().flatten() {
        Some(at) => Some(GraphTime { local, at, tz, guessed }),
        // An hour the clocks skipped
        None => Some(GraphTime { local, at: Utc.from_utc_datetime(&local), tz: "UTC".into(), guessed: true }),
    }
}

/// The day an all-day time names. Outlook writes midnight; when the answer's zone moved it off
/// midnight, the day is the one in `zone`: the event's own, or the person's.
fn day_of(t: &GraphTime, zone: &str) -> NaiveDate {
    if t.local.time() == NaiveTime::MIN {
        return t.local.date();
    }
    local_datetime(zone, t.at).ok().flatten().map_or(t.local.date(), |l| l.date())
}

/// One Outlook event as the calendar reader's [`Event`], or `None` when it has no id or start, or
/// falls outside the window.
pub fn outlook_event(v: &Value, person_tz: &str, from: DateTime<Utc>, to: DateTime<Utc>) -> Option<Event> {
    let id = v["id"].as_str().filter(|id| !id.is_empty() && id.len() <= 1024)?;
    let begins = graph_time(&v["start"], person_tz)?;
    let ends = graph_time(&v["end"], person_tz);
    let own_zone = v["originalStartTimeZone"].as_str().and_then(zone_of);
    let all_day = v["isAllDay"].as_bool() == Some(true);
    let (start, end, date, tz, tz_uncertain) = if all_day {
        // A whole day has no zone of its own: it is the person's day
        let tz = zone_of(person_tz).unwrap_or_else(|| "UTC".into());
        let midnight = |d: NaiveDate| local_instant(&tz, d, NaiveTime::MIN).ok().flatten().unwrap_or_else(|| Utc.from_utc_datetime(&d.and_time(NaiveTime::MIN)));
        let own = own_zone.as_deref().unwrap_or(&tz);
        let day = day_of(&begins, own);
        let end = ends.as_ref().map(|e| midnight(day_of(e, own)));
        (midnight(day), end, Some(day), tz, false)
    } else {
        let guessed = begins.guessed || ends.as_ref().is_some_and(|e| e.guessed);
        // UTC is what kwant asked for, not where the event is: without its own zone, the person's
        let asked = if begins.tz == "UTC" { zone_of(person_tz).unwrap_or(begins.tz) } else { begins.tz };
        (begins.at, ends.map(|e| e.at), None, own_zone.unwrap_or(asked), guessed)
    };
    let end = end.filter(|e| *e >= start);
    if start > to || end.unwrap_or(start) < from {
        return None;
    }
    let text = |v: &Value| v.as_str().map(|s| clean_text(s, 500)).filter(|s| !s.is_empty());
    let summary = text(&v["subject"]);
    let location = text(&v["location"]["displayName"]);
    let cancelled = v["isCancelled"].as_bool() == Some(true);
    let repeats = matches!(v["type"].as_str(), Some("occurrence" | "exception" | "seriesMaster"));
    Some(Event {
        uid: Some(v["iCalUId"].as_str().unwrap_or(id).to_string()),
        recurrence_id: v["originalStart"].as_str().filter(|_| repeats).and_then(|s| DateTime::parse_from_rfc3339(s).ok()).map(|d| d.with_timezone(&Utc)),
        source_ref: format!("ocal:{id}"),
        start,
        end,
        all_day,
        date,
        tz,
        tz_uncertain,
        summary_line: summary.as_ref().map(|s| format!("SUMMARY:{s}")),
        location_line: location.as_ref().map(|l| format!("LOCATION:{l}")),
        summary,
        location,
        description: None,
        cancelled,
        status: cancelled.then(|| "CANCELLED".to_string()),
        recurring: repeats || v["recurrence"].is_object(),
        yearly: v["recurrence"]["pattern"]["type"].as_str().is_some_and(|t| t.to_ascii_lowercase().ends_with("yearly")),
    })
}

/// The events of an `OUTLOOK_GET_CALENDAR_VIEW` answer inside the window, at most [`MAX_EVENTS`].
/// Graph says that an occurrence repeats but not how often. An all-day one whose series is in
/// these four months only once is taken as yearly, so "Mara's birthday" is a birthday.
pub fn outlook_events(data: &Value, person_tz: &str, from: DateTime<Utc>, to: DateTime<Utc>) -> Vec<Event> {
    let list = array_in(data, &["value", "events"]);
    list.iter()
        .take(MAX_EVENTS)
        .filter_map(|v| {
            let mut e = outlook_event(v, person_tz, from, to)?;
            if let Some(series) = v["seriesMasterId"].as_str().filter(|_| e.all_day) {
                e.yearly |= list.iter().filter(|o| o["seriesMasterId"].as_str() == Some(series)).count() == 1;
            }
            Some(e)
        })
        .collect()
}

// ---- Sync ----

/// One Outlook calendar sync: one read, each Life event stored as an `ics` signal.
pub async fn sync_calendar(state: &AppState, space: &SpaceId, row: &LifeSourceRow, sync: &SyncCtx) -> Result<GoogleRead, GoogleFail> {
    let c = ctx(state, row).await?;
    let mut config = config_of(row);
    let now = crate::clock::now();
    let tz = person_tz(state).await;
    let life = Life { api: state.composio_api.as_ref(), db: &state.db, key: c.key.secret().unwrap_or_default(), user: &c.user, space: space.as_str(), reads_cap: c.cap, now };
    let session = config.get("session_id").and_then(Value::as_str).map(str::to_string);
    if !sync.claim_call() {
        return Ok(GoogleRead { waiting: Some(ReadError::Deferred), ..GoogleRead::default() });
    }
    let ran = lc::run(&life, Kind::ComposioOutlookCalendar, session.as_deref(), LifeCall { slug: CALENDAR_VIEW, args: calendar_args(now) })
        .await
        .map_err(GoogleFail::Composio)?;
    keep_session(state, row, &mut config, &ran.session_id).await?;
    let (from, to) = (now - Duration::days(WINDOW_BACK_DAYS), now + Duration::days(WINDOW_AHEAD_DAYS));
    let events: Vec<Event> = outlook_events(&ran.data, &tz, from, to);
    let mut read = GoogleRead { events: events.len(), ..GoogleRead::default() };
    for e in &events {
        let Some(signal) = super::ics_signal(e, &row.id, now) else { continue };
        state.db.life_ingest_signal_from_source(space, signal).await.map_err(saved)?;
        read.signals += 1;
    }
    Ok(read)
}

/// Whether a mail sync fetches no more mails after the reader's answer `e`, the sync's `unread`th
/// mail left unread. Each fetch counts towards the month's reads, and a mail left unread is
/// fetched again at the next sync. Most answers hold for every mail (today's limit, a pause, no
/// reader); one mail that is too long or failed says little about the next, [`MAX_UNREAD`] do.
pub fn stop_fetching(e: &ReadError, unread: usize) -> bool {
    match e {
        ReadError::DailyLimit
        | ReadError::Light { .. }
        | ReadError::Paused { .. }
        | ReadError::Unavailable
        | ReadError::SpendStop(_)
        | ReadError::NoReader(_)
        | ReadError::Deferred => true,
        ReadError::TooLong | ReadError::Failed(_) => unread >= MAX_UNREAD,
    }
}

/// One Outlook mail sync: the list, then each booking sender's message not read before through
/// the mail gate, until the reader has to wait ([`stop_fetching`]). A message that made a signal
/// keeps its reply addresses and its Outlook id (the id a reply has to name) in
/// `life_mail_threads`.
pub async fn sync_mail(state: &AppState, space: &SpaceId, row: &LifeSourceRow, sync: &SyncCtx) -> Result<GoogleRead, GoogleFail> {
    let c = ctx(state, row).await?;
    let mut config = config_of(row);
    let now = crate::clock::now();
    let life = Life { api: state.composio_api.as_ref(), db: &state.db, key: c.key.secret().unwrap_or_default(), user: &c.user, space: space.as_str(), reads_cap: c.cap, now };
    let mut session = config.get("session_id").and_then(Value::as_str).map(str::to_string);
    if !sync.claim_call() {
        return Ok(GoogleRead { waiting: Some(ReadError::Deferred), ..GoogleRead::default() });
    }
    let listed = lc::run(&life, Kind::ComposioOutlookMail, session.as_deref(), LifeCall { slug: MAIL_LIST, args: mail_list_args(now) })
        .await
        .map_err(GoogleFail::Composio)?;
    keep_session(state, row, &mut config, &listed.session_id).await?;
    session = Some(listed.session_id.clone());
    let reader = sync.reader(state);
    let mut read = GoogleRead::default();
    let mut unread = 0;
    for id in booking_ids(&listed.data) {
        let seen_ref = format!("outlook:{id}");
        if state.db.life_mail_seen(&row.id, &seen_ref).await.map_err(saved)? {
            continue;
        }
        // The next sync goes on with the older ones
        if read.events >= MAX_MESSAGES {
            break;
        }
        // The first read's calls are used up: the next sync reads the rest
        if !sync.claim_call() {
            read.waiting = Some(ReadError::Deferred);
            break;
        }
        let ran = lc::run(&life, Kind::ComposioOutlookMail, session.as_deref(), LifeCall { slug: MAIL_MESSAGE, args: mail_message_args(&id) })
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
        let out = mail::ingest(state, space, &row.id, &raw, TRUSTED, reader.as_ref(), sync.started).await.map_err(saved)?;
        read.signals += out.ingested.len();
        if !out.ingested.is_empty() {
            let message_id = crate::mail::parse::parse(&raw, TRUSTED).and_then(|p| p.message_id);
            let addrs = reply_addrs(&raw);
            for i in &out.ingested {
                state.db.life_mail_thread_put(space.as_str(), &row.id, &i.signal_id, &id, message_id.as_deref(), &addrs).await.map_err(saved)?;
            }
        }
        match out.read_error {
            None => state.db.life_mail_mark_seen(space.as_str(), &row.id, &seen_ref, crate::clock::now()).await.map_err(saved)?,
            Some(e) => {
                unread += 1;
                let stop = stop_fetching(&e, unread);
                read.waiting = Some(e);
                if stop {
                    break;
                }
            }
        }
    }
    Ok(read)
}
