//! kwant Life's send door (onboarding spec §5.7, slice G1m): what goes out, and the one token
//! that lets it go out.
//!
//! - [`canonical`] is the one byte string of a draft (fixed field order, every field present,
//!   addresses lower-cased and trimmed, `\r\n` → `\n`), checked against §5.7.4's limits.
//! - [`hash`] is `sha256("life-send/1\n" || payload)`; approve binds it, and any edit changes it.
//! - [`Approved`] can be built only here, by [`approved`], for a row in `sending` whose
//!   `approved_hash` equals its `hash` and the recomputed hash of its stored payload.
//! - [`run_approved`] is the only caller of [`composio::run_send`]: it re-checks the source's
//!   account and sends the stored payload, never anything a caller passes in.
//!
//! There is no BCC field and no attachment field in any argument struct, and mail is plain text.

use crate::db::life_sends::LifeSendRow;
use crate::db::DbError;
use crate::life::composio::{self, Life, SendFail};
use crate::life::sources::Kind;
use chrono::{DateTime, NaiveTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

/// What the hash is salted with, so a payload hash can't be any other kwant hash.
const HASH_SALT: &[u8] = b"life-send/1\n";
/// The stored payload's limit (the table's CHECK).
pub const MAX_PAYLOAD: usize = 16_384;
pub const MAX_ADDR: usize = 254;
/// To and Cc together.
pub const MAX_RECIPIENTS: usize = 10;
pub const MAX_GUESTS: usize = 20;
pub const MAX_SUBJECT: usize = 200;
pub const MAX_BODY: usize = 10_000;
const MAX_FIELD: usize = 500;

/// The three things Life can send in v1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendKind {
    EmailNew,
    EmailReply,
    CalendarInvite,
}

impl SendKind {
    pub fn as_str(self) -> &'static str {
        match self {
            SendKind::EmailNew => "email.new",
            SendKind::EmailReply => "email.reply",
            SendKind::CalendarInvite => "calendar.invite",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "email.new" => SendKind::EmailNew,
            "email.reply" => SendKind::EmailReply,
            "calendar.invite" => SendKind::CalendarInvite,
            _ => return None,
        })
    }

    /// The source kind it goes out through.
    pub fn source_kind(self) -> Kind {
        match self {
            SendKind::EmailNew | SendKind::EmailReply => Kind::ComposioGmail,
            SendKind::CalendarInvite => Kind::ComposioCalendar,
        }
    }

    /// The one `SEND_AFTER_YES` slug that sends it.
    pub fn slug(self) -> &'static str {
        match self {
            SendKind::EmailNew => "GMAIL_SEND_EMAIL",
            SendKind::EmailReply => "GMAIL_REPLY_TO_THREAD",
            SendKind::CalendarInvite => "GOOGLECALENDAR_CREATE_EVENT",
        }
    }
}

/// The event of a `calendar.invite`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventPart {
    pub title: String,
    /// RFC 3339.
    pub start: String,
    pub end: String,
    pub tz: String,
    pub place: Option<String>,
    pub guests: Vec<String>,
}

/// One draft, in the canonical field order (§5.7.3). No field is ever skipped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Payload {
    pub v: u8,
    pub kind: String,
    pub source_id: Option<String>,
    /// The connected account recorded on the source: a reconnect to another account voids the
    /// approval.
    pub account_id: Option<String>,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub subject: String,
    pub body: String,
    pub thread_id: Option<String>,
    pub in_reply_to: Option<String>,
    pub event: Option<EventPart>,
}

/// Why a draft can't be stored (422 on PATCH). Each names the field, never its content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Invalid {
    Kind,
    Address,
    TooManyRecipients,
    TooManyGuests,
    SubjectNewline,
    SubjectTooLong,
    BodyTooLong,
    Event,
    TooBig,
}

impl Invalid {
    pub fn code(self) -> &'static str {
        match self {
            Invalid::Kind => "bad_kind",
            Invalid::Address => "bad_address",
            Invalid::TooManyRecipients => "too_many_recipients",
            Invalid::TooManyGuests => "too_many_guests",
            Invalid::SubjectNewline => "subject_newline",
            Invalid::SubjectTooLong => "subject_too_long",
            Invalid::BodyTooLong => "body_too_long",
            Invalid::Event => "bad_event",
            Invalid::TooBig => "too_big",
        }
    }

    /// kwant's own line for the card.
    pub fn message(self) -> &'static str {
        match self {
            Invalid::Kind => "That isn't something kwant can send.",
            Invalid::Address => "One address isn't a plain email address. Write each one in full, like name@example.com.",
            Invalid::TooManyRecipients => "That's more than 10 people in To and Cc.",
            Invalid::TooManyGuests => "That's more than 20 guests.",
            Invalid::SubjectNewline => "The subject must be one line.",
            Invalid::SubjectTooLong => "The subject is longer than 200 characters.",
            Invalid::BodyTooLong => "The message is longer than 10,000 characters.",
            Invalid::Event => "The event needs a title, a start and an end.",
            Invalid::TooBig => "This draft is too long to send.",
        }
    }
}

/// An address as it is stored: trimmed and lower-cased.
pub fn norm_addr(a: &str) -> String {
    a.trim().to_lowercase()
}

/// A plain address: at most 254 characters, one `@` with text on both sides, no whitespace and
/// none of `,;<>` (so one field is always one address, never a list or a header).
pub fn addr_ok(a: &str) -> bool {
    a.len() <= MAX_ADDR
        && a.matches('@').count() == 1
        && !a.starts_with('@')
        && !a.ends_with('@')
        && !a.chars().any(|c| c.is_whitespace() || c.is_control() || matches!(c, ',' | ';' | '<' | '>' | '"'))
}

fn short(s: &Option<String>) -> bool {
    s.as_deref().is_none_or(|s| s.len() <= MAX_FIELD && !s.chars().any(char::is_control))
}

/// The draft's one byte string, or why it can't be stored. Normalizes before it checks.
pub fn canonical(p: &Payload) -> Result<String, Invalid> {
    let kind = SendKind::parse(&p.kind).ok_or(Invalid::Kind)?;
    let mut p = p.clone();
    p.v = 1;
    p.to = p.to.iter().map(|a| norm_addr(a)).collect();
    p.cc = p.cc.iter().map(|a| norm_addr(a)).collect();
    p.body = p.body.replace("\r\n", "\n");
    if let Some(e) = p.event.as_mut() {
        e.guests = e.guests.iter().map(|a| norm_addr(a)).collect();
    }
    if !p.to.iter().chain(&p.cc).all(|a| addr_ok(a)) {
        return Err(Invalid::Address);
    }
    if p.to.len() + p.cc.len() > MAX_RECIPIENTS {
        return Err(Invalid::TooManyRecipients);
    }
    if p.subject.contains(['\r', '\n']) {
        return Err(Invalid::SubjectNewline);
    }
    if p.subject.chars().count() > MAX_SUBJECT {
        return Err(Invalid::SubjectTooLong);
    }
    if p.body.chars().count() > MAX_BODY {
        return Err(Invalid::BodyTooLong);
    }
    if ![&p.source_id, &p.account_id, &p.thread_id, &p.in_reply_to].into_iter().all(short) {
        return Err(Invalid::TooBig);
    }
    match (kind, &p.event) {
        (SendKind::CalendarInvite, Some(e)) => {
            if !e.guests.iter().all(|a| addr_ok(a)) {
                return Err(Invalid::Address);
            }
            if e.guests.len() > MAX_GUESTS {
                return Err(Invalid::TooManyGuests);
            }
            let line = |s: &str| !s.trim().is_empty() && s.len() <= MAX_FIELD && !s.chars().any(char::is_control);
            let when = |s: &str| DateTime::parse_from_rfc3339(s).ok();
            let ordered = matches!((when(&e.start), when(&e.end)), (Some(a), Some(b)) if a <= b);
            if !line(&e.title) || !line(&e.tz) || !ordered || !short(&e.place) {
                return Err(Invalid::Event);
            }
        }
        (SendKind::CalendarInvite, None) => return Err(Invalid::Event),
        (_, Some(_)) => return Err(Invalid::Event),
        (_, None) => {}
    }
    let out = serde_json::to_string(&p).map_err(|_| Invalid::TooBig)?;
    if out.len() > MAX_PAYLOAD {
        return Err(Invalid::TooBig);
    }
    Ok(out)
}

/// `sha256("life-send/1\n" || payload)`, hex.
pub fn hash(payload: &str) -> String {
    let mut h = Sha256::new();
    h.update(HASH_SALT);
    h.update(payload.as_bytes());
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// The first moment of the person's day in `tz` (UTC when it doesn't parse): the 20-a-day cap
/// counts from here (§5.7.7).
pub fn day_start(tz: &str, now: DateTime<Utc>) -> DateTime<Utc> {
    let date = crate::life::today::day(tz, now);
    let midnight = NaiveTime::MIN;
    crate::routines::local_instant(tz, date, midnight).ok().flatten().unwrap_or_else(|| date.and_time(midnight).and_utc())
}

/// Gmail's new message. Plain text only; no BCC and no attachment field exists.
#[derive(Debug, Serialize)]
pub struct EmailArgs {
    pub recipient_email: String,
    pub extra_recipients: Vec<String>,
    pub cc: Vec<String>,
    pub subject: String,
    pub body: String,
    pub is_html: bool,
    /// Off: Composio's default appends the Gmail signature, and the stored draft goes out as is.
    pub include_signature: bool,
}

/// Gmail's reply in a thread. Plain text only; no BCC and no attachment field exists.
#[derive(Debug, Serialize)]
pub struct ReplyArgs {
    pub thread_id: String,
    pub recipient_email: String,
    pub extra_recipients: Vec<String>,
    pub cc: Vec<String>,
    pub message_body: String,
    pub is_html: bool,
    /// Off, as for a new message.
    pub include_signature: bool,
}

/// Google Calendar's new event: guests only from the approved card.
#[derive(Debug, Serialize)]
pub struct EventArgs {
    pub calendar_id: String,
    pub summary: String,
    pub start_datetime: String,
    pub end_datetime: String,
    pub timezone: String,
    /// Left out when the card has no place (the schema's `location` is a string).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    pub attendees: Vec<String>,
    /// `all` with guests, else `none`.
    pub send_updates: String,
    /// Off: Composio's default adds a Google Meet link the card never showed.
    pub create_meeting_room: bool,
}

/// The Composio arguments of a stored payload: built from it alone, field by field.
pub fn args_for(p: &Payload) -> Option<Value> {
    let kind = SendKind::parse(&p.kind)?;
    let mut to = p.to.iter().cloned();
    Some(match kind {
        SendKind::EmailNew => serde_json::to_value(EmailArgs {
            recipient_email: to.next()?,
            extra_recipients: to.collect(),
            cc: p.cc.clone(),
            subject: p.subject.clone(),
            body: p.body.clone(),
            is_html: false,
            include_signature: false,
        })
        .ok()?,
        SendKind::EmailReply => serde_json::to_value(ReplyArgs {
            thread_id: p.thread_id.clone()?,
            recipient_email: to.next()?,
            extra_recipients: to.collect(),
            cc: p.cc.clone(),
            message_body: p.body.clone(),
            is_html: false,
            include_signature: false,
        })
        .ok()?,
        SendKind::CalendarInvite => {
            let e = p.event.as_ref()?;
            serde_json::to_value(EventArgs {
                calendar_id: "primary".into(),
                summary: e.title.clone(),
                start_datetime: e.start.clone(),
                end_datetime: e.end.clone(),
                timezone: e.tz.clone(),
                location: e.place.clone(),
                attendees: e.guests.clone(),
                send_updates: if e.guests.is_empty() { "none" } else { "all" }.into(),
                create_meeting_room: false,
            })
            .ok()?
        }
    })
}

/// A send the person approved, read back from its row. The field is private and [`approved`]
/// is the only constructor, so nothing outside this module can make one:
///
/// ```compile_fail
/// let _ = kwnt::life::send::Approved { sealed: todo!() };
/// ```
#[derive(Debug)]
pub struct Approved {
    sealed: Sealed,
}

#[derive(Debug)]
struct Sealed {
    kind: SendKind,
    payload: Payload,
    args: Value,
}

impl Approved {
    pub fn kind(&self) -> SendKind {
        self.sealed.kind
    }
    pub fn slug(&self) -> &'static str {
        self.sealed.kind.slug()
    }
    pub fn source_kind(&self) -> Kind {
        self.sealed.kind.source_kind()
    }
    pub fn account_id(&self) -> Option<&str> {
        self.sealed.payload.account_id.as_deref()
    }
    pub fn source_id(&self) -> Option<&str> {
        self.sealed.payload.source_id.as_deref()
    }
    pub fn args(&self) -> &Value {
        &self.sealed.args
    }
}

/// `Some` only for a row in `sending` whose `approved_hash` equals its `hash`, which equals the
/// recomputed hash of its stored payload, and whose payload is a send kwant can build.
pub fn approved(row: &LifeSendRow) -> Option<Approved> {
    if row.state != "sending" || row.approved_hash.as_deref() != Some(row.hash.as_str()) || hash(&row.payload) != row.hash {
        return None;
    }
    let payload: Payload = serde_json::from_str(&row.payload).ok()?;
    let kind = SendKind::parse(&row.kind).filter(|k| k.as_str() == payload.kind)?;
    if payload.source_id != row.source_id {
        return None;
    }
    let args = args_for(&payload)?;
    Some(Approved { sealed: Sealed { kind, payload, args } })
}

/// Why [`run_approved`] sent nothing, or how the one call ended.
#[derive(Debug)]
pub enum SendError {
    /// The row isn't an approved send in `sending`.
    NotApproved,
    /// The source is gone, off, or on another account: "Reconnect and tap Send again".
    Reconnect,
    /// The one call didn't surely go out.
    Send(SendFail),
    Db(DbError),
}

impl From<DbError> for SendError {
    fn from(e: DbError) -> Self {
        SendError::Db(e)
    }
}

/// The one way to send: the stored payload of the row `send_id`, once, after the account is
/// checked again. Only the send worker calls it.
#[allow(dead_code)]
pub(crate) async fn run_approved(life: &Life<'_>, send_id: &str) -> Result<Value, SendError> {
    let row = life.db.life_send(life.space, send_id).await?.ok_or(SendError::NotApproved)?;
    let approved = approved(&row).ok_or(SendError::NotApproved)?;
    let source_id = approved.source_id().ok_or(SendError::Reconnect)?;
    let source = life.db.life_source(life.space, source_id).await?.ok_or(SendError::Reconnect)?;
    let account = serde_json::from_str::<Value>(&source.config).ok().and_then(|c| c.get("account_id").and_then(Value::as_str).map(str::to_string));
    if !source.enabled || source.kind != approved.source_kind().as_str() || account.is_none() || account.as_deref() != approved.account_id() {
        return Err(SendError::Reconnect);
    }
    composio::run_send(life, &approved).await.map_err(SendError::Send)
}

/// The longest `mailto:` link the card offers (§5.7.9); a longer body is clipped with "…".
pub const MAILTO_MAX: usize = 2000;

/// RFC 6068 percent-encoding: everything but the unreserved characters (and `@` in an address).
fn pct(s: &str, keep_at: bool) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') || (keep_at && b == b'@') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// "Open in my mail app" (§5.7.9): the stored draft as a `mailto:` link, every part
/// percent-encoded, at most [`MAILTO_MAX`] characters (the body clipped with "…" to fit).
pub fn mailto(p: &Payload) -> String {
    if crate::life::send_worker::RED_PROOF {
        return String::new();
    }
    let to: Vec<String> = p.to.iter().map(|a| pct(a, true)).collect();
    let mut head = format!("mailto:{}", to.join(","));
    let mut sep = '?';
    if !p.cc.is_empty() {
        let cc: Vec<String> = p.cc.iter().map(|a| pct(a, true)).collect();
        head.push_str(&format!("{sep}cc={}", cc.join(",")));
        sep = '&';
    }
    head.push_str(&format!("{sep}subject={}", pct(&p.subject, false)));
    if head.len() > MAILTO_MAX {
        // Addresses and a subject this long can't be shortened safely: the link is cut whole
        return head.chars().take(MAILTO_MAX).collect();
    }
    let body = pct(&p.body, false);
    let room = MAILTO_MAX - head.len();
    if "&body=".len() + body.len() <= room {
        return format!("{head}&body={body}");
    }
    let ellipsis = pct("…", false);
    let Some(mut left) = room.checked_sub("&body=".len() + ellipsis.len()) else { return head };
    let mut kept = String::new();
    for c in p.body.chars() {
        let e = pct(c.encode_utf8(&mut [0u8; 4]), false);
        if e.len() > left {
            break;
        }
        left -= e.len();
        kept.push_str(&e);
    }
    format!("{head}&body={kept}{ellipsis}")
}

/// "Add to my calendar" (§5.7.9): the stored event as an .ics with no ATTENDEE, ORGANIZER or
/// METHOD line, so the person's calendar app sends no invites by itself. `None` without an
/// event or with a time that doesn't parse.
pub fn ics(send_id: &str, p: &Payload, now: DateTime<Utc>) -> Option<String> {
    if crate::life::send_worker::RED_PROOF {
        return None;
    }
    let e = p.event.as_ref()?;
    let at = |s: &str| DateTime::parse_from_rfc3339(s).ok().map(|d| d.with_timezone(&Utc));
    Some(crate::life::event_ics::render(&crate::life::event_ics::IcsEvent {
        uid: format!("{send_id}@kwant.si"),
        title: e.title.clone(),
        starts_at: at(&e.start)?,
        ends_at: at(&e.end),
        all_day: None,
        location: e.place.clone(),
        stamp: now,
    }))
}

/// The card's view of a stored payload (GET).
pub fn view(p: &Payload) -> Value {
    json!({"to": p.to, "cc": p.cc, "subject": p.subject, "body": p.body, "event": p.event})
}
