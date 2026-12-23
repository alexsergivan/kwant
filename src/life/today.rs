//! The one serializer of kwant Life's cards (spec §5.1, §5.1a, slice S9): database rows in, the
//! JSON Today draws out. Every answer that carries a card goes through [`card`], so Today, "See
//! every step" and each action show the same thing.
//!
//! Two rules hold here whatever the rows say:
//! - **No source, not shown.** A fact is on a card only while its signal is in this space. A step's
//!   stored facts are never trusted: they are read again from `life_facts`.
//! - **Mails and models write text, never markup.** Every string is cleaned and capped, a link is
//!   `https:` or one of kwant's own Life routes, an icon comes from [`LINE_ICONS`].
//!
//! Pure: no database, no clock. The same rows always give the same card.

use super::moments::State;
use super::playbook::{AfterYes as Counts, Mode, Playbook, Step, Verb};
use super::runner::playbook_for;
use crate::db::life::{LifeFact, LifeMoment};
use crate::db::life_runner::{LifeReceipt, LifeStep};
use crate::db::life_today::{conflict_of, CardRows, CardSend, LifeSource};
use chrono::{DateTime, Duration, NaiveDate, NaiveDateTime, SecondsFormat, Utc};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashSet;

const PART_MAX: usize = 200;
const NOTE_MAX: usize = 120;
const QUOTE_MAX: usize = 500;
const DRAFT_MAX: usize = 2000;
const HREF_MAX: usize = 2000;
const MAX_FACTS: usize = 20;
const MAX_ITEMS: usize = 20;
const MAX_QUOTES: usize = 10;
const MAX_QUOTES_FULL: usize = 50;
const MAX_RECEIPTS: usize = 50;
/// Coming up looks this far ahead and lists at most this many rows (§5.1).
pub const COMING_DAYS: i64 = 90;
pub const MAX_ROWS: usize = 50;

/// The icons a card's line may name (pixel-kit names, §5.1a). Anything else is dropped.
pub const LINE_ICONS: [&str; 16] = [
    "plane", "bed", "clock", "luggage", "id-card", "mail", "link", "car", "parking", "gift", "cake", "bell", "calendar", "notebook", "umbrella",
    "sparkles",
];

/// One line of plain text: no control characters or line breaks, at most `max` characters.
pub fn one_line(s: &str, max: usize) -> String {
    let clean = crate::mail::safety::clean_text(s);
    clean.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max).collect()
}

/// Text that may keep its line breaks (a draft, a note).
fn block_text(s: &str, max: usize) -> String {
    crate::mail::safety::clean_text(s).trim().chars().take(max).collect()
}

/// A link a card may carry: `https:`, or one of kwant's own Life routes. Anything else (a script,
/// plain http, another path of this server, a name and password in the address) is dropped.
pub fn safe_href(href: &str) -> Option<String> {
    let h = href.trim();
    if h.is_empty() || h.len() > HREF_MAX || h.chars().any(|c| c.is_control() || c.is_whitespace() || c == '\\') {
        return None;
    }
    if h.starts_with("/api/life/") {
        let path = h.split(['?', '#']).next().unwrap_or(h);
        let plain = !path.contains('%') && path.split('/').all(|p| p != "." && p != "..") && !path[1..].contains("//");
        return plain.then(|| h.to_string());
    }
    let u = url::Url::parse(h).ok()?;
    let ok = u.scheme() == "https" && u.host_str().is_some_and(|x| !x.is_empty()) && u.username().is_empty() && u.password().is_none();
    ok.then(|| u.to_string()).filter(|s| s.len() <= HREF_MAX)
}

/// One of kwant's own Life links with the space it belongs to: without it the link opens the
/// default space, where this Moment isn't.
fn in_space(href: &str, space: &str) -> String {
    if !href.starts_with("/api/life/") || href.contains('?') {
        return href.to_string();
    }
    format!("{href}?space={}", url::form_urlencoded::byte_serialize(space.as_bytes()).collect::<String>())
}

/// `icon` when the list above has it.
pub fn line_icon(icon: &str) -> Option<&'static str> {
    LINE_ICONS.into_iter().find(|i| *i == icon)
}

/// The words of `text` to highlight, only when they really are in it.
fn mark_in(text: &str, mark: &str) -> Option<String> {
    let m = one_line(mark, PART_MAX);
    (!m.is_empty() && text.contains(&m)).then_some(m)
}

fn iso(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// "HH:MM" in `tz` (UTC when the zone isn't one).
pub fn hm(tz: &str, at: DateTime<Utc>) -> String {
    let local = crate::routines::local_datetime(tz, at).ok().flatten().unwrap_or_else(|| at.naive_utc());
    local.format("%H:%M").to_string()
}

/// The day in `tz`.
pub fn day(tz: &str, at: DateTime<Utc>) -> NaiveDate {
    crate::routines::local_date(tz, at).ok().flatten().unwrap_or_else(|| at.date_naive())
}

/// A fact's value as a person reads it: a machine date becomes "May 3, 2027", a machine time
/// "May 3, 18:05" on the clock of the place it names (the Moment's zone when it names none).
pub fn show_value(v: &str, tz: &str) -> String {
    const CLOCK: &str = "%b %-d, %H:%M";
    let v = one_line(v, PART_MAX);
    if let Ok(t) = DateTime::parse_from_rfc3339(&v) {
        let local = match t.offset().local_minus_utc() {
            0 => crate::routines::local_datetime(tz, t.with_timezone(&Utc)).ok().flatten().unwrap_or_else(|| t.naive_utc()),
            _ => t.naive_local(),
        };
        return local.format(CLOCK).to_string();
    }
    if let Some(t) = ["%Y-%m-%dT%H:%M:%S", "%Y-%m-%dT%H:%M"].iter().find_map(|f| NaiveDateTime::parse_from_str(&v, f).ok()) {
        return t.format(CLOCK).to_string();
    }
    match NaiveDate::parse_from_str(&v, "%Y-%m-%d") {
        Ok(d) => d.format("%b %-d, %Y").to_string(),
        Err(_) => v,
    }
}

/// The two readings of an unsure fact. When both would read the same, the raw ones are shown.
fn readings(a: &str, b: &str, tz: &str) -> (String, String) {
    let (x, y) = (show_value(a, tz), show_value(b, tz));
    match x == y {
        true => (one_line(a, PART_MAX), one_line(b, PART_MAX)),
        false => (x, y),
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PrepCard {
    pub moment_id: String,
    pub version: i64,
    pub kind: String,
    /// The playbook's own icon.
    pub icon: String,
    pub title: String,
    pub state: &'static str,
    pub why: Why,
    pub lines: Vec<Line>,
    pub uncertain: Vec<Uncertain>,
    pub changed: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changed_receipt_id: Option<String>,
    pub after_yes: AfterYes,
    pub act_by: String,
    /// True only when every step that is in is fine and nothing is unsure.
    pub checked: bool,
    pub receipts: Vec<Receipt>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub needs: Option<Needs>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<Progress>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snooze_until: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub done_at: Option<String>,
    /// "See every step" only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub steps: Option<Vec<StepRow>>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Why {
    pub source: String,
    pub quote: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signal_id: Option<String>,
    pub rule: String,
    /// Every quote the card rests on, the main one first.
    pub quotes: Vec<Quote>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Quote {
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mark: Option<String>,
    pub source: String,
    pub signal_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Line {
    pub step: String,
    pub state: String,
    pub mode: &'static str,
    pub draft: bool,
    pub text: String,
    pub parts: Vec<Part>,
    pub facts: Vec<Fact>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_icon: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub block: Option<Value>,
    /// The send this line offers or is waiting for ([`send_of`]): `GET /api/life/sends/:id`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub send_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Fact {
    pub key: String,
    pub value: String,
    pub signal_id: String,
    pub uncertain: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Part {
    Text(String),
    Fact {
        fact: String,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        strong: bool,
    },
    Pill {
        pill: &'static str,
        tone: &'static str,
    },
    Link {
        link: String,
        href: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Uncertain {
    pub key: String,
    pub question: String,
    pub options: Vec<String>,
    pub quotes: Vec<Quote>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AfterYes {
    pub calendar: u32,
    pub reminders: u32,
    pub pockets: u32,
    pub sends: u32,
    pub spends: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Receipt {
    pub receipt_id: String,
    pub summary: String,
    pub undo: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<Value>,
}

/// Button words for a card that couldn't finish on its own.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Needs {
    pub primary: String,
    pub secondary: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StepRow {
    pub step: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub mode: &'static str,
    pub state: String,
}

/// How a step is called on a card, and its icon.
fn step_look(key: &str) -> (&'static str, &'static str) {
    match key {
        "flights" => ("Flights", "plane"),
        "hotel" => ("Hotel", "bed"),
        "weather" => ("Weather", "umbrella"),
        "umbrella" => ("Take an umbrella?", "umbrella"),
        "packing" => ("Packing list", "luggage"),
        "leave" => ("When to leave", "clock"),
        "passport" => ("Passport check", "id-card"),
        "travel" => ("Getting around", "notebook"),
        "bring" => ("What to bring", "notebook"),
        "ooo" => ("Out-of-office reply", "mail"),
        "reschedule" => ("Message to reschedule", "mail"),
        // `message` is the auto draft cards made before G1n's `wish`
        "message" | "wish" => ("Birthday message", "mail"),
        "invite" => ("Invite to your calendar", "calendar"),
        "split" => ("Shared costs page", "link"),
        "share" => ("Wishlist page to share", "link"),
        "party" => ("Party page", "cake"),
        "calendar" => ("Add to calendar", "calendar"),
        "conflict" => ("Calendar check", "calendar"),
        "remind" => ("Reminders", "bell"),
        "parking" => ("Parking", "parking"),
        "go" => ("Directions", "car"),
        "wishlist" => ("Wishlist", "gift"),
        "gifts" => ("Gift ideas", "gift"),
        "order_by" => ("Order by", "clock"),
        _ => ("One more step", "sparkles"),
    }
}

fn mode_str(m: Mode) -> &'static str {
    match m {
        Mode::Auto => "auto",
        Mode::Ask => "ask",
    }
}

/// A fact the card may show, with where it came from.
struct Sourced<'a> {
    fact: &'a LifeFact,
    source: &'a LifeSource,
}

impl Sourced<'_> {
    fn unsure(&self) -> bool {
        self.fact.uncertain && !self.fact.confirmed
    }

    fn quote(&self, tz: &str) -> Quote {
        quote(&self.fact.quote, &self.fact.value, self.source, tz)
    }
}

fn quote(text: &str, value: &str, source: &LifeSource, tz: &str) -> Quote {
    let text = one_line(text, QUOTE_MAX);
    let mark = mark_in(&text, value).or_else(|| mark_in(&text, &show_value(value, tz)));
    Quote { mark, source: one_line(&source.source_label, PART_MAX), signal_id: source.id.clone(), text }
}

fn sourced(rows: &CardRows) -> Vec<Sourced<'_>> {
    sourced_in(rows, &rows.facts)
}

fn sourced_in<'a>(rows: &'a CardRows, facts: &'a [LifeFact]) -> Vec<Sourced<'a>> {
    facts
        .iter()
        .filter_map(|fact| rows.sources.get(&fact.signal_id).map(|source| Sourced { fact, source }))
        .filter(|s| !s.fact.quote.trim().is_empty() && !s.fact.value.trim().is_empty())
        .collect()
}

/// Whether a step's `uses` (a key, or `group.*`) names this fact.
fn uses(step: &Step, key: &str) -> bool {
    step.uses.iter().any(|u| match u.strip_suffix(".*") {
        Some(group) => key.strip_prefix(group).is_some_and(|rest| rest.starts_with('.')),
        None => u == key,
    })
}

fn stored(step: &LifeStep) -> Value {
    step.result.as_deref().and_then(|r| serde_json::from_str(r).ok()).unwrap_or(Value::Null)
}

fn str_of<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

fn time_of(v: &Value, key: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(str_of(v, key)).ok().map(|t| t.with_timezone(&Utc))
}

/// A whole number a source gave, when it is a sensible one.
fn whole(v: &Value, key: &str, max: i64) -> Option<i64> {
    let n = v.get(key)?.as_f64()?.round();
    (n.is_finite() && n.abs() <= max as f64).then_some(n as i64)
}

fn link(label: &str, href: &str) -> Option<Part> {
    Some(Part::Link { link: one_line(label, PART_MAX), href: safe_href(href)? })
}

/// "High 21°C, 10% chance of rain": only what the forecast gave.
fn weather_text(value: &Value) -> Option<String> {
    let mut bits = vec![];
    if let Some(h) = whole(value, "high", 80) {
        bits.push(format!("High {h}°C"));
    }
    if let Some(l) = whole(value, "low", 90) {
        bits.push(format!("low {l}°C"));
    }
    if let Some(r) = value.get("rain").and_then(Value::as_f64).filter(|r| (0.0..=1.0).contains(r)) {
        bits.push(format!("{}% chance of rain", (r * 100.0).round() as i64));
    }
    (!bits.is_empty()).then(|| bits.join(", "))
}

fn first_place(value: &Value) -> Option<&Value> {
    value.get("places")?.as_array()?.iter().find(|p| !str_of(p, "name").trim().is_empty())
}

/// What a `data.*` step found, in words.
fn data_text(verb: &Verb, result: &Value, tz: &str) -> Option<String> {
    let value = result.get("value")?;
    match verb {
        Verb::DataWeather => weather_text(value),
        Verb::DataRoute { .. } => {
            let drive = whole(value, "minutes", 10_000).filter(|m| *m >= 0).map(|m| format!("about {m} min by car"));
            match (time_of(result, "leave_at"), drive) {
                (Some(at), Some(d)) => Some(format!("Leave by {}, {d}", hm(tz, at))),
                (Some(at), None) => Some(format!("Leave by {}", hm(tz, at))),
                (None, Some(d)) => Some(format!("It's {d}")),
                (None, None) => None,
            }
        }
        Verb::DataNearby { .. } => {
            let place = first_place(value)?;
            let name = one_line(str_of(place, "name"), NOTE_MAX);
            Some(match whole(place, "walk_min", 600).filter(|m| *m >= 0) {
                Some(m) => format!("{name}, about {m} min walk"),
                None => name,
            })
        }
        _ => None,
    }
}

/// A list step's items. One with a quote stays only while a fact on this card backs it.
fn list_items(result: &Value, facts: &[Sourced<'_>]) -> Vec<Value> {
    let items = result.get("items").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let mut out = vec![];
    for item in items {
        let text = one_line(str_of(item, "text"), PART_MAX);
        if text.is_empty() {
            continue;
        }
        let quoted = one_line(str_of(item, "quote"), QUOTE_MAX);
        if quoted.is_empty() {
            out.push(json!({"text": text, "idea": true}));
        } else if let Some(s) = facts.iter().find(|s| crate::zombie::quote_in(&s.fact.quote, &quoted) || crate::zombie::quote_in(&s.fact.value, &quoted)) {
            out.push(json!({"text": text, "quote": quoted, "signal_id": s.source.id, "idea": item.get("idea") == Some(&Value::Bool(true))}));
        }
        if out.len() == MAX_ITEMS {
            break;
        }
    }
    out
}

fn pill(pill: &'static str, tone: &'static str) -> Part {
    Part::Pill { pill, tone }
}

/// The line in plain words, for a reader without `parts`. Pills say the state, not the line.
fn plain(parts: &[Part], facts: &[Fact]) -> String {
    let mut out = String::new();
    for p in parts {
        match p {
            Part::Text(t) => out.push_str(t),
            Part::Fact { fact, .. } => out.push_str(facts.iter().find(|f| &f.key == fact).map_or("", |f| f.value.as_str())),
            Part::Link { link, .. } => out.push_str(link),
            Part::Pill { .. } => {}
        }
    }
    one_line(&out, PART_MAX)
}

fn failed_text(s: &LifeStep) -> String {
    let text = one_line(s.error.as_deref().unwrap_or(""), PART_MAX);
    if text.is_empty() {
        "I couldn't finish this.".into()
    } else {
        text
    }
}

/// The newest send of a step, while the card offers it or waits for it to end: only on a `ready`,
/// `accepted` or `doing` card, for a step that is kept and has something to send (the same rule
/// as `STEP_OFFERS_SEND`). One that went out has its receipt instead (onboarding spec §5.7.9).
fn send_of<'a>(step: &Step, row: &LifeStep, rows: &'a CardRows) -> Option<&'a CardSend> {
    let open = matches!(rows.moment.state()?, State::Ready | State::Accepted | State::Doing);
    if !open || !step.verb.sends() || row.state == "left_out" || stored(row).get("nothing_to_send") == Some(&Value::Bool(true)) {
        return None;
    }
    rows.sends.get(&step.key).filter(|s| s.state != "sent")
}

/// Whether Today keeps this card in `sending`: the person said yes, and its send hasn't gone out
/// (held, on its way, failed, or a new draft after an Undo).
pub fn sending(rows: &CardRows, now: DateTime<Utc>) -> bool {
    let m = &rows.moment;
    matches!(m.state(), Some(State::Accepted | State::Doing))
        && !over(m, now)
        && playbook_for(m).is_some_and(|p| p.steps.iter().any(|s| rows.steps.iter().any(|r| r.step_key == s.key && send_of(s, r, rows).is_some())))
}

/// The text a failed step still has from before the person asked for a change.
fn old_block(verb: &Verb, result: &Value, facts: &[Sourced<'_>]) -> Option<Value> {
    if let Verb::GenList { .. } = verb {
        let items = list_items(result, facts);
        return (!items.is_empty()).then(|| json!({"kind": "steps", "items": items}));
    }
    let body = block_text(str_of(result, "text"), DRAFT_MAX);
    match verb {
        _ if body.is_empty() => None,
        Verb::GenNote { .. } => Some(json!({"kind": "note", "text": body})),
        Verb::DraftText { .. } | Verb::EmailSend { .. } => Some(json!({"kind": "draft", "text": body, "sent": false})),
        _ => None,
    }
}

fn line(step: &Step, row: &LifeStep, facts: &[Sourced<'_>], rows: &CardRows, tz: &str) -> Line {
    let m = &rows.moment;
    let (label, icon) = step_look(&step.key);
    let result = stored(row);
    let text = |s: &str| Part::Text(one_line(s, PART_MAX));
    let mut shown: Vec<Fact> = vec![];
    let mut block = None;
    let mut draft = false;
    let mut parts = vec![];
    match row.state.as_str() {
        "failed" => {
            parts.push(Part::Text(failed_text(row)));
            // A change that couldn't be written: what the card had is still there
            block = old_block(&step.verb, &result, facts);
            draft = block.is_some() && matches!(step.verb, Verb::DraftText { .. } | Verb::EmailSend { .. });
        }
        "left_out" => parts.push(text(label)),
        "pending" => parts.extend([text(label), pill("later", "later")]),
        "running" => parts.extend([text(label), pill("working", "work")]),
        "undone" => parts.extend([text(label), pill("undone", "later")]),
        // ready, doing, done
        _ => {
            match &step.verb {
                Verb::FactsShow => {
                    shown = facts
                        .iter()
                        .filter(|s| uses(step, &s.fact.key))
                        .take(MAX_FACTS)
                        .map(|s| Fact {
                            key: one_line(&s.fact.key, PART_MAX),
                            value: show_value(&s.fact.value, &m.tz),
                            signal_id: s.source.id.clone(),
                            uncertain: s.unsure(),
                        })
                        .collect();
                    for (i, f) in shown.iter().enumerate() {
                        if i > 0 {
                            parts.push(Part::Text(", ".into()));
                        }
                        parts.push(Part::Fact { fact: f.key.clone(), strong: i == 0 });
                    }
                }
                Verb::FactsCheck { .. } => parts.push(text(str_of(&result, "text"))),
                Verb::DataWeather | Verb::DataRoute { .. } | Verb::DataNearby { .. } => {
                    parts.extend(data_text(&step.verb, &result, tz).map(|t| text(&t)));
                }
                Verb::MapsLink { .. } => {
                    for l in [link("Google Maps", str_of(&result, "google")), link("Apple Maps", str_of(&result, "apple"))].into_iter().flatten() {
                        if !parts.is_empty() {
                            parts.push(Part::Text(" or ".into()));
                        }
                        parts.push(l);
                    }
                }
                Verb::GenList { .. } => {
                    let items = list_items(&result, facts);
                    if !items.is_empty() {
                        let n = items.len();
                        parts.push(text(&format!("{label}: {n} {}", if n == 1 { "thing" } else { "things" })));
                        block = Some(json!({"kind": "steps", "items": items}));
                    }
                }
                Verb::GenNote { .. } => {
                    let body = block_text(str_of(&result, "text"), DRAFT_MAX);
                    if !body.is_empty() {
                        parts.push(text(&body));
                        block = Some(json!({"kind": "note", "text": body}));
                    }
                }
                Verb::DraftText { .. } => {
                    let body = block_text(str_of(&result, "text"), DRAFT_MAX);
                    parts.push(text(label));
                    if !body.is_empty() {
                        draft = true;
                        parts.push(pill("draft, not sent", "draft"));
                        block = Some(json!({"kind": "draft", "text": body, "sent": false}));
                    }
                }
                Verb::CalendarAdd | Verb::ReminderArm { .. } | Verb::PocketCreate { .. } if row.state != "done" => {
                    parts.push(text(label));
                    parts.push(match row.state.as_str() {
                        "doing" => pill("working", "work"),
                        _ => pill("asks you first", "ask"),
                    });
                }
                Verb::CalendarAdd => parts.extend(link(label, &in_space(str_of(&result, "href"), &m.space_id))),
                Verb::ReminderArm { .. } => {
                    let n = result.get("items").and_then(Value::as_array).map_or(0, Vec::len);
                    if n > 0 {
                        parts.push(text(&format!("{n} {} set", if n == 1 { "reminder" } else { "reminders" })));
                    }
                }
                Verb::PocketCreate { .. } => parts.extend(link(label, str_of(&result, "link"))),
                // G1n: the Send card is the UI's (G1o); this line says where the send stands,
                // and shows the written text as a draft that hasn't gone out
                Verb::EmailSend { .. } | Verb::CalendarInvite { .. } => {
                    let sent = result.get("sent").and_then(Value::as_bool) == Some(true);
                    let body = block_text(str_of(&result, "text"), DRAFT_MAX);
                    parts.push(text(label));
                    if sent {
                        parts.push(text("sent"));
                    } else {
                        parts.push(match (row.state.as_str(), str_of(&result, "state")) {
                            ("doing", _) | (_, "held" | "sending") => pill("working", "work"),
                            _ => pill("asks you first", "ask"),
                        });
                        if !body.is_empty() {
                            draft = true;
                            block = Some(json!({"kind": "draft", "text": body, "sent": false}));
                        }
                    }
                }
            }
        }
    }
    parts.retain(|p| !matches!(p, Part::Text(t) if t.is_empty()));
    if parts.is_empty() {
        parts.push(text(label));
    }
    let note = one_line(str_of(&result, "note"), NOTE_MAX);
    Line {
        step: step.key.clone(),
        state: row.state.clone(),
        mode: mode_str(step.mode),
        draft,
        text: plain(&parts, &shown),
        parts,
        facts: shown,
        line_icon: line_icon(icon),
        note: (!note.is_empty() && matches!(step.verb, Verb::DataWeather | Verb::DataRoute { .. } | Verb::DataNearby { .. })).then_some(note),
        block,
        send_id: send_of(step, row, rows).map(|s| s.id.clone()),
    }
}

fn rule(kind: &str, p: Option<&Playbook>) -> String {
    let days = p.map_or(0, |p| p.notice.lead_days);
    let what = match kind {
        "trip" => "Trips are prepared",
        "birthday_mine" => "Your birthday is prepared",
        "birthday_theirs" => "Birthdays are prepared",
        "appointment" => "Appointments are prepared",
        _ => "This is kept in view",
    };
    match days {
        0 => format!("{what} · turn off in Settings › Life"),
        1 => format!("{what} 1 day ahead · turn off in Settings › Life"),
        n => format!("{what} {n} days ahead · turn off in Settings › Life"),
    }
}

fn why(rows: &CardRows, facts: &[Sourced<'_>], p: Option<&Playbook>, full: bool) -> Why {
    let m = &rows.moment;
    let rule = rule(&m.kind, p);
    let main = p.and_then(|p| p.notice.requires.first()).and_then(|key| facts.iter().position(|s| &s.fact.key == key)).unwrap_or(0);
    let mut quotes: Vec<Quote> = vec![];
    for s in facts.get(main).into_iter().chain(facts.iter()) {
        let q = s.quote(&m.tz);
        if !quotes.iter().any(|x| x.text == q.text && x.signal_id == q.signal_id) {
            quotes.push(q);
        }
    }
    quotes.truncate(if full { MAX_QUOTES_FULL } else { MAX_QUOTES });
    let read: HashSet<&str> = facts.iter().filter(|s| s.source.parsed_by != "person").map(|s| s.source.id.as_str()).collect();
    let notes = match read.len() {
        0 => vec![],
        1 => vec!["It read this source only.".to_string()],
        n => vec![format!("It read these {n} sources only.")],
    };
    if let Some(q) = quotes.first() {
        return Why { source: q.source.clone(), quote: q.text.clone(), signal_id: Some(q.signal_id.clone()), rule, quotes, notes };
    }
    // No fact with a source: say where the Moment came from, without words it can't back
    let mut made_by: Vec<&LifeSource> = rows.sources.values().filter(|s| s.moment_id.as_deref() == Some(m.id.as_str()) && s.source_label != crate::db::life_change::LABEL).collect();
    made_by.sort_by(|a, b| a.id.cmp(&b.id));
    let source = match made_by.first() {
        Some(s) => one_line(&s.source_label, PART_MAX),
        None if m.kind == "birthday_mine" => "your Life settings".into(),
        None => "The source is gone".into(),
    };
    Why { source, quote: String::new(), signal_id: None, rule, quotes, notes }
}

fn uncertain(rows: &CardRows, facts: &[Sourced<'_>]) -> Vec<Uncertain> {
    let tz = &rows.moment.tz;
    facts
        .iter()
        .filter(|s| s.unsure())
        .take(MAX_FACTS)
        .map(|s| {
            let other = conflict_of(s.fact).and_then(|(v, q, sig)| rows.sources.get(&sig).map(|src| (v, q, src)));
            let mut quotes = vec![s.quote(tz)];
            let (question, options) = match other {
                Some((v, q, src)) => {
                    let (a, b) = readings(&s.fact.value, &v, tz);
                    quotes.push(quote(&q, &v, src, tz));
                    (format!("Which one is right: {a} or {b}?"), vec![a, b])
                }
                None => {
                    let a = show_value(&s.fact.value, tz);
                    (format!("Is {a} right?"), vec![a])
                }
            };
            Uncertain { key: one_line(&s.fact.key, PART_MAX), question, options, quotes }
        })
        .collect()
}

/// A typed or picked value against one kwant stored: the raw words, or how the card shows them.
pub fn same_value(stored: &str, said: &str, tz: &str) -> bool {
    one_line(stored, PART_MAX) == said || show_value(stored, tz) == said
}

fn receipt(r: &LifeReceipt) -> Receipt {
    let detail: Value = serde_json::from_str(&r.detail).unwrap_or(Value::Null);
    let action = match r.action.as_str() {
        _ if r.undo == "undone" => None,
        "calendar.add" => safe_href(&in_space(str_of(&detail, "href"), &r.space_id)).map(|h| json!({"label": "Open", "href": h})),
        "pocket.create" => safe_href(str_of(&detail, "link")).map(|h| json!({"label": "Open", "href": h})),
        "draft.text" => Some(block_text(str_of(&detail, "text"), DRAFT_MAX)).filter(|t| !t.is_empty()).map(|t| json!({"label": "Copy", "text": t})),
        "reminder.arm" => Some(json!({"label": "See"})),
        _ => None,
    };
    Receipt { receipt_id: r.id.clone(), summary: one_line(&r.summary, PART_MAX), undo: r.undo.clone(), action }
}

/// When a Moment is over: its end, or a day after its start when it has none (an appointment: its start).
pub fn over(m: &LifeMoment, now: DateTime<Utc>) -> bool {
    let end = m.ends_at.unwrap_or(match m.kind.as_str() {
        "appointment" => m.starts_at,
        _ => m.starts_at + Duration::days(1),
    });
    end < now
}

/// Whether this Moment waits for the person's yes in Today. The away row counts with it too.
pub fn is_ready(m: &LifeMoment, now: DateTime<Utc>) -> bool {
    m.state() == Some(State::Ready) && !over(m, now)
}

/// When the person should have said yes: the stored time, else the playbook's `ready_by_days`.
pub fn act_by(m: &LifeMoment) -> DateTime<Utc> {
    m.act_by.unwrap_or_else(|| m.starts_at - Duration::days(playbook_for(m).map_or(0, |p| i64::from(p.notice.ready_by_days))))
}

/// The card. `tz` is the person's zone (when to leave); `full` is "See every step".
pub fn card(rows: &CardRows, tz: &str, full: bool) -> PrepCard {
    let m = &rows.moment;
    let p = playbook_for(m);
    let state = m.state().unwrap_or(State::Gone);
    let facts = sourced(rows);
    // The lines read the playbook's names, also for a fact a source stored under its own
    let named = super::fact_names::named(&m.kind, rows.facts.clone());
    let by_name = sourced_in(rows, &named);
    // The playbook's order, and only its steps
    let steps: Vec<(&Step, &LifeStep)> =
        p.map(|p| p.steps.iter().filter_map(|s| rows.steps.iter().find(|r| r.step_key == s.key).map(|r| (s, r))).collect()).unwrap_or_default();
    let in_it = || steps.iter().filter(|(_, r)| r.state != "left_out");
    let failed: Vec<&(&Step, &LifeStep)> = in_it().filter(|(_, r)| r.state == "failed").collect();
    let uncertain = uncertain(rows, &facts);

    let mut needs = None;
    let mut summary = None;
    if let (State::Ready, Some((step, row))) = (state, failed.first()) {
        summary = Some(failed_text(row));
        let primary = match step.key.as_str() {
            "flights" => "Tell me the flight",
            "hotel" => "Tell me the hotel",
            _ => "Tell me",
        };
        needs = Some(Needs { primary: primary.into(), secondary: "Ready without it".into() });
    }

    let progress = match state {
        State::Preparing => Some((in_it().count(), in_it().filter(|(_, r)| matches!(r.state.as_str(), "ready" | "failed")).count())),
        State::Accepted | State::Doing | State::Done => {
            let ask = || in_it().filter(|(s, _)| s.mode == Mode::Ask);
            Some((ask().count(), ask().filter(|(_, r)| matches!(r.state.as_str(), "done" | "failed" | "undone")).count()))
        }
        _ => None,
    }
    .map(|(total, done)| Progress { done, total });

    let check_fails = steps.iter().any(|(s, r)| {
        matches!(s.verb, Verb::FactsCheck { .. }) && r.state != "left_out" && stored(r).get("ok") == Some(&Value::Bool(false))
    });
    let checked = matches!(state, State::Ready | State::Accepted | State::Doing | State::Done)
        && in_it().next().is_some()
        && in_it().all(|(_, r)| matches!(r.state.as_str(), "ready" | "doing" | "done"))
        && !check_fails
        && uncertain.is_empty();

    // "After your yes": the ask steps that will really run. One that ran for an earlier yes doesn't
    // run again; once the yes is given, the counts say what it covered
    let out: Vec<&str> = p
        .map(|p| {
            p.ask_steps()
                .map(|s| s.key.as_str())
                .filter(|k| match rows.steps.iter().find(|r| r.step_key == *k) {
                    Some(r) => matches!(r.state.as_str(), "left_out" | "failed") || (state == State::Ready && matches!(r.state.as_str(), "done" | "undone")),
                    None => !rows.steps.is_empty(),
                })
                .collect()
        })
        .unwrap_or_default();
    let Counts { calendar, reminders, pockets, sends, spends, .. } = p.map(|p| p.after_yes(&out)).unwrap_or_default();

    PrepCard {
        moment_id: m.id.clone(),
        version: m.version,
        kind: m.kind.clone(),
        icon: p.map_or_else(|| "📌".to_string(), |p| p.card.icon.clone()),
        title: one_line(&m.title, PART_MAX),
        state: if needs.is_some() { "needs_you" } else { state.as_str() },
        why: why(rows, &facts, p, full),
        lines: steps.iter().map(|(s, r)| line(s, r, &by_name, rows, tz)).collect(),
        uncertain,
        changed: m.changed.then(|| "A detail changed after your yes. Check it again.".to_string()),
        changed_receipt_id: m.changed.then(|| rows.receipts.iter().rev().find(|r| r.undo == "undoable").map(|r| r.id.clone())).flatten(),
        after_yes: AfterYes { calendar, reminders, pockets, sends, spends },
        act_by: iso(act_by(m)),
        checked,
        receipts: rows.receipts.iter().skip(rows.receipts.len().saturating_sub(MAX_RECEIPTS)).map(receipt).collect(),
        summary,
        needs,
        progress,
        snooze_until: (state == State::Snoozed).then_some(m.snooze_until).flatten().map(iso),
        done_at: (state == State::Done).then(|| iso(m.state_at)),
        steps: full.then(|| {
            steps
                .iter()
                .map(|(s, r)| StepRow {
                    step: s.key.clone(),
                    title: step_look(&s.key).0.to_string(),
                    reason: (r.state == "failed").then(|| failed_text(r)),
                    mode: mode_str(s.mode),
                    state: r.state.clone(),
                })
                .collect()
        }),
    }
}

/// A row in "What kwant did today".
pub fn quiet_row(r: &LifeReceipt) -> Value {
    json!({"receipt_id": r.id, "summary": one_line(&r.summary, PART_MAX), "undo": r.undo})
}

/// The Live strip's row: an appointment from 2 hours before its start until 15 minutes after. Only
/// with a real time to leave and two safe map links; kwant never guesses either.
pub fn live(rows: &CardRows, tz: &str, now: DateTime<Utc>) -> Option<Value> {
    let m = &rows.moment;
    let hidden = matches!(m.state()?, State::Snoozed | State::Never | State::Gone);
    if hidden || m.kind != "appointment" || now < m.starts_at - Duration::hours(2) || now > m.starts_at + Duration::minutes(15) {
        return None;
    }
    let p = playbook_for(m)?;
    let found = |want: fn(&Verb) -> bool| {
        p.steps.iter().filter(move |s| want(&s.verb)).find_map(|s| rows.steps.iter().find(|r| r.step_key == s.key && r.state != "left_out"))
    };
    let ready = |r: &&LifeStep| r.state == "ready";
    let route = stored(found(|v| matches!(v, Verb::DataRoute { .. })).filter(ready)?);
    let maps = stored(found(|v| matches!(v, Verb::MapsLink { .. })).filter(ready)?);
    let go = json!({"google": safe_href(str_of(&maps, "google"))?, "apple": safe_href(str_of(&maps, "apple"))?});
    let leave_at = time_of(&route, "leave_at")?;
    let drive = route.get("value").and_then(|v| whole(v, "minutes", 10_000)).filter(|n| *n >= 0);
    let parking = match found(|v| matches!(v, Verb::DataNearby { .. })) {
        Some(r) if r.state == "failed" => json!({"status": "failed"}),
        Some(r) if r.state == "ready" => {
            let got = stored(r);
            let place = got.get("value").and_then(first_place);
            match place.and_then(|p| whole(p, "walk_min", 600).filter(|n| *n >= 0).map(|w| (p, w))) {
                Some((p, walk)) => {
                    let source = Some(one_line(str_of(&got, "note"), NOTE_MAX)).filter(|s| !s.is_empty()).unwrap_or_else(|| "OpenStreetMap".into());
                    json!({"status": "found", "name": one_line(str_of(p, "name"), NOTE_MAX), "walk_min": walk, "source": source})
                }
                None => json!({"status": "none"}),
            }
        }
        _ => Value::Null,
    };
    let weather = found(|v| matches!(v, Verb::DataWeather)).filter(ready).map(stored).and_then(|r| weather_text(r.get("value")?));
    Some(json!({
        "moment_id": m.id,
        "title": format!("{} at {}", one_line(&m.title, NOTE_MAX), hm(tz, m.starts_at)),
        "leave_by": hm(tz, leave_at),
        "drive_min": drive,
        "parking": parking,
        "weather": weather,
        "go": go,
        "starts_at": iso(m.starts_at),
        "changed": m.changed.then_some("A detail changed. Check it again."),
    }))
}

/// A row in Coming up: the next 90 days, never the past, never a snoozed one.
pub fn coming(rows: &CardRows, tz: &str, now: DateTime<Utc>) -> Option<Value> {
    let m = &rows.moment;
    let (today, date) = (day(tz, now), day(tz, m.starts_at));
    let ahead = m.starts_at > now || (m.kind != "appointment" && date == today);
    if !ahead || over(m, now) || m.starts_at > now + Duration::days(COMING_DAYS) {
        return None;
    }
    let state = match m.state()? {
        State::Ready | State::Accepted | State::Doing | State::Done => "ready",
        State::Preparing => "preparing",
        State::Noticed => "later",
        State::Snoozed | State::Never | State::Gone => return None,
    };
    let people: Vec<String> = sourced(rows)
        .iter()
        .filter(|s| matches!(s.fact.key.as_str(), "person.name" | "people" | "event.with"))
        .flat_map(|s| one_line(&s.fact.value, PART_MAX).split([',', '&']).map(|n| n.trim().to_string()).collect::<Vec<_>>())
        .filter_map(|n| n.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()))
        .take(10)
        .collect();
    let mut row = json!({
        "moment_id": m.id,
        "date": date.format("%Y-%m-%d").to_string(),
        "kind": m.kind,
        "title": one_line(&m.title, PART_MAX),
        "state": state,
        "people": people,
    });
    if state == "later" {
        let on = day(tz, m.starts_at - Duration::days(playbook_for(m).map_or(0, |p| i64::from(p.notice.ready_by_days))));
        if on > today {
            row["ready_on"] = json!(on.format("%Y-%m-%d").to_string());
        }
    }
    Some(row)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_is_https_or_one_of_our_life_routes() {
        for ok in ["https://maps.apple.com/?daddr=x", "https://kwant.si/p/abc", "/api/life/moments/lmom_a/event.ics", "/api/life/moments/lmom_a/event.ics?space=s"] {
            assert_eq!(safe_href(ok).as_deref(), Some(ok));
        }
        for bad in [
            "",
            "javascript:alert(1)",
            " javascript:alert(1)",
            "java\nscript:alert(1)",
            "data:text/html,x",
            "http://maps.apple.com/",
            "//evil.example/x",
            "/api/vault/secrets",
            "/api/life/../vault",
            "/api/life/%2e%2e/vault",
            "/api/life//evil.example",
            "/api/life/\\evil.example",
            "https://",
            "https://me:pw@evil.example/",
            "https://a b.example/",
        ] {
            assert_eq!(safe_href(bad), None, "{bad}");
        }
        assert_eq!(safe_href(&format!("https://a.example/{}", "x".repeat(HREF_MAX))), None);
    }

    #[test]
    fn our_own_link_names_its_space() {
        assert_eq!(in_space("/api/life/moments/m/event.ics", "spc_a"), "/api/life/moments/m/event.ics?space=spc_a");
        assert_eq!(in_space("/api/life/moments/m/event.ics", "a&b=c"), "/api/life/moments/m/event.ics?space=a%26b%3Dc");
        assert_eq!(in_space("/api/life/moments/m/event.ics?space=s", "spc_a"), "/api/life/moments/m/event.ics?space=s");
        assert_eq!(in_space("https://kwant.si/p/abc", "spc_a"), "https://kwant.si/p/abc");
    }

    #[test]
    fn an_icon_is_on_the_list_and_every_step_of_every_playbook_has_one() {
        assert_eq!(line_icon("plane"), Some("plane"));
        for bad in ["skull", "✈️", "", "Plane", "plane "] {
            assert_eq!(line_icon(bad), None, "{bad}");
        }
        for kind in super::super::playbook::Kind::ALL {
            for s in super::super::playbook::builtin(kind).map(|p| p.steps.as_slice()).unwrap_or_default() {
                let (label, icon) = step_look(&s.key);
                assert!(line_icon(icon).is_some() && label != "One more step", "{} has its own words and icon", s.key);
            }
        }
    }

    #[test]
    fn a_mark_is_always_words_of_its_quote() {
        assert_eq!(mark_in("Flight TP 571 to Lisbon", "TP 571").as_deref(), Some("TP 571"));
        assert_eq!(mark_in("Flight TP 571 to Lisbon", "TP 999"), None);
        assert_eq!(mark_in("Flight TP 571 to Lisbon", ""), None);
    }

    #[test]
    fn text_is_one_clean_capped_line() {
        assert_eq!(one_line("  Den\u{1b}[31mtist\u{202e}\n\tat  9 ", 50), "Dentist at 9");
        assert_eq!(one_line(&"é".repeat(300), 200).chars().count(), 200);
    }

    #[test]
    fn machine_dates_read_like_dates_and_still_match_a_pick() {
        assert_eq!(show_value("2027-08-01", "UTC"), "Aug 1, 2027");
        assert_eq!(show_value("2027-05-03T18:05:00+01:00", "Europe/Berlin"), "May 3, 18:05");
        assert_eq!(show_value("2027-05-03T16:05:00Z", "Europe/Berlin"), "May 3, 18:05");
        assert_eq!(show_value("TP 571", "UTC"), "TP 571");
        assert!(same_value("2027-08-01", "Aug 1, 2027", "UTC") && same_value("2027-08-01", "2027-08-01", "UTC"));
        assert!(!same_value("2027-08-01", "Aug 2, 2027", "UTC"));
        // Two times a year apart would read the same: then the raw ones are shown
        assert_eq!(readings("2027-05-03T10:00:00Z", "2028-05-03T10:00:00Z", "UTC").0, "2027-05-03T10:00:00Z");
    }
}
