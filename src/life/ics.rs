//! A small, hand-written reader for the RFC 5545 subset kwant Life needs from a calendar link
//! (spec §2.2; Lin review R1 chose hand-written over a crate: no crate expands `RRULE` or
//! resolves `TZID` for us, so we'd write both anyway).
//!
//! What it reads: line unfolding; `VEVENT` with `UID`, `RECURRENCE-ID`, `DTSTART`/`DTEND`
//! (`TZID`, `VALUE=DATE`, `Z` and floating times) or `DURATION`, `SUMMARY`, `LOCATION`,
//! `DESCRIPTION` and `STATUS`. `RRULE` only `FREQ=YEARLY` (birthdays) and `FREQ=WEEKLY` (with
//! `COUNT`, `UNTIL`, `INTERVAL`, `BYDAY`); any other rule keeps the first instance only.
//! `RECURRENCE-ID` overrides replace the instance they name. `EXDATE`, `VTIMEZONE` maths and
//! every other property or component are skipped, never an error.
//!
//! Time zones go through [`crate::routines::local_instant`] (the system tz database, no
//! `chrono-tz`). Outlook's Windows zone names map through [`windows_zone`]. Any other `TZID` is
//! read in the person's own zone and the event is marked `tz_uncertain`.
//!
//! A feed is hostile until proven otherwise, so every limit is a constant: a line over
//! [`MAX_LINE_BYTES`] after unfolding is skipped, only the first [`MAX_LINES`] lines are read,
//! `COUNT` is capped at [`MAX_COUNT`], and expansion stops at the window's edge or at
//! [`MAX_EVENTS`] events.

use crate::routines::{canonical_tz, local_instant};
use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc, Weekday};
use std::collections::{HashMap, HashSet};

/// The longest content line kept, in bytes, after unfolding.
pub const MAX_LINE_BYTES: usize = 8 * 1024;
/// The most (unfolded) lines read from one feed; the rest is ignored and the feed is `truncated`.
pub const MAX_LINES: usize = 20_000;
/// The highest `RRULE` `COUNT` honoured; a bigger one counts as this.
pub const MAX_COUNT: u32 = 500;
/// The most events one feed yields after expansion.
pub const MAX_EVENTS: usize = 2_000;
/// Components nest at most this deep (`VCALENDAR` › `VEVENT` › `VALARM` is 3).
const MAX_DEPTH: usize = 8;
/// A guard on any one rule's expansion loop, whatever its dates say.
const MAX_STEPS: u32 = 20_000;

/// One feed, read and expanded inside a window.
#[derive(Debug, Clone, Default)]
pub struct Feed {
    pub events: Vec<Event>,
    /// The feed had more than [`MAX_LINES`] lines; the rest was not read.
    pub truncated: bool,
    /// Lines over [`MAX_LINE_BYTES`] that were skipped.
    pub skipped_lines: usize,
    /// Expansion stopped at [`MAX_EVENTS`].
    pub capped: bool,
}

/// One event instance inside the window.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub uid: Option<String>,
    /// For an override, the original start of the instance it replaces.
    pub recurrence_id: Option<DateTime<Utc>>,
    /// The signal's `source_ref`: the `UID` for a single event, `UID#<instance>` for an instance
    /// of a series or its override (the original start in UTC, or the date for an all-day one),
    /// so a re-sync gives the same refs.
    pub source_ref: String,
    pub start: DateTime<Utc>,
    pub end: Option<DateTime<Utc>>,
    pub all_day: bool,
    /// The local date of an all-day event.
    pub date: Option<NaiveDate>,
    /// The IANA zone the times were read in ("UTC" for `Z` times).
    pub tz: String,
    /// The `TZID` was unknown, so the time was read in the person's zone and may be wrong.
    pub tz_uncertain: bool,
    pub summary: Option<String>,
    pub location: Option<String>,
    pub description: Option<String>,
    /// The `SUMMARY` and `LOCATION` lines as the feed wrote them (unfolded), for the quote.
    pub summary_line: Option<String>,
    pub location_line: Option<String>,
    pub status: Option<String>,
    pub cancelled: bool,
    /// Part of a series (any `RRULE`).
    pub recurring: bool,
    /// A `FREQ=YEARLY` series (birthdays, anniversaries).
    pub yearly: bool,
}

/// What an event may be for Life (§2.2 "Signals"). Pure: no geocoding, so a trip is only a
/// candidate until a source checks its place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Candidate {
    Birthday { name: String },
    Appointment,
    Trip,
}

/// Outlook's Windows zone names for the zones people use most, mapped to IANA names (Lin
/// review R1). Others are read in the person's zone and marked uncertain.
const WINDOWS_ZONES: &[(&str, &str)] = &[
    ("W. Europe Standard Time", "Europe/Berlin"),
    ("Central Europe Standard Time", "Europe/Budapest"),
    ("Central European Standard Time", "Europe/Warsaw"),
    ("Romance Standard Time", "Europe/Paris"),
    ("GMT Standard Time", "Europe/London"),
    ("Greenwich Standard Time", "Atlantic/Reykjavik"),
    ("E. Europe Standard Time", "Europe/Chisinau"),
    ("FLE Standard Time", "Europe/Kyiv"),
    ("GTB Standard Time", "Europe/Bucharest"),
    ("Russian Standard Time", "Europe/Moscow"),
    ("Turkey Standard Time", "Europe/Istanbul"),
    ("Israel Standard Time", "Asia/Jerusalem"),
    ("Arabian Standard Time", "Asia/Dubai"),
    ("India Standard Time", "Asia/Kolkata"),
    ("China Standard Time", "Asia/Shanghai"),
    ("Singapore Standard Time", "Asia/Singapore"),
    ("Tokyo Standard Time", "Asia/Tokyo"),
    ("AUS Eastern Standard Time", "Australia/Sydney"),
    ("Eastern Standard Time", "America/New_York"),
    ("Central Standard Time", "America/Chicago"),
    ("Mountain Standard Time", "America/Denver"),
    ("US Mountain Standard Time", "America/Phoenix"),
    ("Pacific Standard Time", "America/Los_Angeles"),
    ("Atlantic Standard Time", "America/Halifax"),
    ("E. South America Standard Time", "America/Sao_Paulo"),
    ("South Africa Standard Time", "Africa/Johannesburg"),
    ("New Zealand Standard Time", "Pacific/Auckland"),
    ("UTC", "UTC"),
    ("Coordinated Universal Time", "UTC"),
];

/// The IANA name for one of Outlook's Windows zone names, if it's in the table.
pub fn windows_zone(name: &str) -> Option<&'static str> {
    let name = name.trim();
    WINDOWS_ZONES.iter().find(|(w, _)| w.eq_ignore_ascii_case(name)).map(|(_, iana)| *iana)
}

// ---- lines and properties (shared with vcard.rs) ----

/// A feed's content lines after unfolding, bounded.
pub(crate) struct Unfolded {
    pub lines: Vec<String>,
    pub skipped: usize,
    pub truncated: bool,
}

/// Unfolds `text` (a CRLF or LF followed by a space or tab continues the line), keeping at most
/// [`MAX_LINES`] lines and dropping any over [`MAX_LINE_BYTES`].
pub(crate) fn unfold(text: &str) -> Unfolded {
    let mut out = Unfolded { lines: Vec::new(), skipped: 0, truncated: false };
    let mut cur: Option<String> = None;
    let mut oversize = false;
    let mut seen = 0usize;
    let finish = |cur: &mut Option<String>, oversize: &mut bool, out: &mut Unfolded| {
        if let Some(line) = cur.take() {
            if *oversize {
                out.skipped += 1;
            } else if !line.is_empty() {
                out.lines.push(line);
            }
        }
        *oversize = false;
    };
    for raw in text.split('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        if let (Some(rest), Some(line)) = (raw.strip_prefix([' ', '\t']), cur.as_mut()) {
            if !oversize {
                if line.len() + rest.len() > MAX_LINE_BYTES {
                    oversize = true;
                    line.clear();
                } else {
                    line.push_str(rest);
                }
            }
            continue;
        }
        finish(&mut cur, &mut oversize, &mut out);
        if raw.is_empty() {
            continue;
        }
        if seen == MAX_LINES {
            out.truncated = true;
            return out;
        }
        seen += 1;
        if raw.len() > MAX_LINE_BYTES {
            oversize = true;
            cur = Some(String::new());
        } else {
            cur = Some(raw.to_string());
        }
    }
    finish(&mut cur, &mut oversize, &mut out);
    out
}

/// One content line: `NAME;PARAM=value;…:value`, the name and parameter names uppercased.
pub(crate) struct Prop<'a> {
    pub name: String,
    pub params: Vec<(String, String)>,
    pub value: &'a str,
}

impl Prop<'_> {
    pub fn param(&self, name: &str) -> Option<&str> {
        self.params.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
}

/// Splits a content line; a colon inside a quoted parameter value is part of the value. `None`
/// for a line with no value. A vCard group prefix (`item1.BDAY`) is dropped from the name.
pub(crate) fn split_prop(line: &str) -> Option<Prop<'_>> {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i] != b';' && bytes[i] != b':' {
        i += 1;
    }
    if i == 0 || i == bytes.len() {
        return None;
    }
    let full = &line[..i];
    let name = full.rsplit('.').next().unwrap_or(full).to_ascii_uppercase();
    let mut params = Vec::new();
    while bytes.get(i) == Some(&b';') {
        i += 1;
        let start = i;
        while i < bytes.len() && bytes[i] != b'=' && bytes[i] != b';' && bytes[i] != b':' {
            i += 1;
        }
        let pname = line[start..i].trim().to_ascii_uppercase();
        let mut pval = String::new();
        if bytes.get(i) == Some(&b'=') {
            i += 1;
            let mut quoted = false;
            let vstart = i;
            while i < bytes.len() {
                match bytes[i] {
                    b'"' => quoted = !quoted,
                    b';' | b':' if !quoted => break,
                    _ => {}
                }
                i += 1;
            }
            pval = line[vstart..i].trim().trim_matches('"').to_string();
        }
        params.push((pname, pval));
    }
    if bytes.get(i) != Some(&b':') {
        return None;
    }
    Some(Prop { name, params, value: &line[i + 1..] })
}

/// RFC 5545 §3.3.11 text: `\n`, `\,`, `\;` and `\\`.
pub(crate) fn unescape(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    let mut chars = v.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n' | 'N') => out.push('\n'),
            Some(other) => out.push(other),
            None => {}
        }
    }
    out.trim().to_string()
}

// ---- times ----

/// A DTSTART-like value: a date (all day) or a local wall time in a zone (`None` = UTC).
#[derive(Debug, Clone)]
struct When {
    local: NaiveDateTime,
    all_day: bool,
    zone: Option<String>,
    uncertain: bool,
}

/// The person's zone if the tz database knows it, else UTC.
fn person_zone(person_tz: &str) -> Option<String> {
    let tz = canonical_tz(person_tz);
    let probe = NaiveDate::from_ymd_opt(2000, 1, 1).unwrap_or_default();
    match local_instant(&tz, probe, NaiveTime::MIN) {
        Ok(_) if tz != "UTC" => Some(tz),
        _ => None,
    }
}

/// A `TZID` to a zone the tz database knows: Windows names via the table, IANA names directly
/// (also after a vendor prefix like `/mozilla.org/20050126_1/Europe/Berlin`).
fn known_zone(tzid: &str) -> Option<String> {
    let tzid = tzid.trim().trim_matches('"');
    if let Some(iana) = windows_zone(tzid) {
        return Some(iana.to_string());
    }
    const REGIONS: [&str; 11] =
        ["Africa/", "America/", "Antarctica/", "Arctic/", "Asia/", "Atlantic/", "Australia/", "Europe/", "Indian/", "Pacific/", "Etc/"];
    let name = REGIONS.iter().filter_map(|r| tzid.rfind(r)).min().map_or(tzid, |at| &tzid[at..]);
    let name = canonical_tz(name);
    let probe = NaiveDate::from_ymd_opt(2000, 1, 1).unwrap_or_default();
    local_instant(&name, probe, NaiveTime::MIN).ok().map(|_| name)
}

fn parse_date(v: &str) -> Option<NaiveDate> {
    let v = v.trim();
    if v.len() < 8 || !v.as_bytes()[..8].iter().all(u8::is_ascii_digit) {
        return None;
    }
    NaiveDate::from_ymd_opt(v[..4].parse().ok()?, v[4..6].parse().ok()?, v[6..8].parse().ok()?)
}

/// Reads a DATE or DATE-TIME property. A `TZID` the tz database doesn't know (and isn't in the
/// Windows table) is read in the person's zone and marked uncertain; a floating time is the
/// person's local time.
fn parse_when(p: &Prop, person: &Option<String>) -> Option<When> {
    let v = p.value.trim();
    let date = parse_date(v)?;
    let is_date = p.param("VALUE").is_some_and(|x| x.eq_ignore_ascii_case("DATE")) || v.len() == 8;
    if is_date {
        return Some(When { local: date.and_time(NaiveTime::MIN), all_day: true, zone: person.clone(), uncertain: false });
    }
    let t = v.get(8..)?.strip_prefix('T')?;
    let (t, utc) = match t.strip_suffix(['Z', 'z']) {
        Some(t) => (t, true),
        None => (t, false),
    };
    if t.len() < 6 || !t.as_bytes()[..6].iter().all(u8::is_ascii_digit) {
        return None;
    }
    let time = NaiveTime::from_hms_opt(t[..2].parse().ok()?, t[2..4].parse().ok()?, t[4..6].parse::<u32>().ok()?.min(59))?;
    let local = date.and_time(time);
    if utc {
        return Some(When { local, all_day: false, zone: None, uncertain: false });
    }
    match p.param("TZID") {
        Some(tzid) => match known_zone(tzid) {
            Some(z) if z == "UTC" => Some(When { local, all_day: false, zone: None, uncertain: false }),
            Some(z) => Some(When { local, all_day: false, zone: Some(z), uncertain: false }),
            None => Some(When { local, all_day: false, zone: person.clone(), uncertain: true }),
        },
        None => Some(When { local, all_day: false, zone: person.clone(), uncertain: false }),
    }
}

/// The UTC instant of a wall time in `zone` (`None` = UTC), through `routines::local_instant`.
fn instant(zone: &Option<String>, local: NaiveDateTime) -> Option<DateTime<Utc>> {
    match zone {
        None => Some(Utc.from_utc_datetime(&local)),
        Some(z) => local_instant(z, local.date(), local.time()).ok().flatten(),
    }
}

/// `P1D`, `PT1H30M`, `P2W`, `-PT15M` (a negative one is ignored).
fn parse_duration(v: &str) -> Option<Duration> {
    let v = v.trim().strip_prefix('+').unwrap_or(v.trim());
    let mut rest = v.strip_prefix('P')?;
    let mut total = Duration::zero();
    let mut in_time = false;
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix('T') {
            in_time = true;
            rest = r;
            continue;
        }
        let digits = rest.chars().take_while(char::is_ascii_digit).count();
        let n: i64 = rest[..digits].parse().ok()?;
        let unit = rest[digits..].chars().next()?;
        total += match (unit, in_time) {
            ('W', false) => Duration::weeks(n.min(520)),
            ('D', false) => Duration::days(n.min(3650)),
            ('H', true) => Duration::hours(n.min(87_600)),
            ('M', true) => Duration::minutes(n.min(5_256_000)),
            ('S', true) => Duration::seconds(n.min(315_360_000)),
            _ => return None,
        };
        rest = &rest[digits + 1..];
    }
    Some(total)
}

// ---- recurrence ----

#[derive(Debug, Clone, Copy, PartialEq)]
enum Freq {
    Yearly,
    Weekly,
}

#[derive(Debug, Clone)]
struct Rule {
    freq: Freq,
    interval: u32,
    count: Option<u32>,
    until: Option<When>,
    byday: Vec<Weekday>,
}

/// The rules Life expands. `None` for anything else, which keeps the first instance only.
fn parse_rule(v: &str, start: &When, person: &Option<String>) -> Option<Rule> {
    let mut freq = None;
    let mut rule = Rule { freq: Freq::Weekly, interval: 1, count: None, until: None, byday: Vec::new() };
    for part in v.split(';') {
        let (k, val) = part.split_once('=')?;
        let val = val.trim();
        match k.trim().to_ascii_uppercase().as_str() {
            "FREQ" => {
                freq = match val.to_ascii_uppercase().as_str() {
                    "YEARLY" => Some(Freq::Yearly),
                    "WEEKLY" => Some(Freq::Weekly),
                    _ => return None,
                }
            }
            "INTERVAL" => rule.interval = val.parse::<u32>().ok().filter(|n| (1..=100).contains(n))?,
            "COUNT" => rule.count = Some(val.parse::<u64>().ok()?.min(u64::from(MAX_COUNT)) as u32),
            "UNTIL" => {
                let p = Prop { name: "UNTIL".into(), params: Vec::new(), value: val };
                rule.until = Some(parse_when(&p, person)?);
            }
            "BYDAY" => {
                for d in val.split(',') {
                    rule.byday.push(match d.trim().to_ascii_uppercase().as_str() {
                        "MO" => Weekday::Mon,
                        "TU" => Weekday::Tue,
                        "WE" => Weekday::Wed,
                        "TH" => Weekday::Thu,
                        "FR" => Weekday::Fri,
                        "SA" => Weekday::Sat,
                        "SU" => Weekday::Sun,
                        _ => return None,
                    });
                }
            }
            // A yearly rule that only restates the start's own month and day
            "BYMONTH" if val.parse::<u32>().ok() == Some(start.local.month()) => {}
            "BYMONTHDAY" if val.parse::<u32>().ok() == Some(start.local.day()) => {}
            "WKST" => {}
            _ => return None,
        }
    }
    rule.freq = freq?;
    if rule.freq == Freq::Yearly && !rule.byday.is_empty() {
        return None;
    }
    Some(rule)
}

/// The local start times of a series' instances, from its first up to `to`, honouring COUNT
/// (capped) and UNTIL. A series without COUNT jumps ahead to the window, so an old weekly event
/// costs no more than the window holds.
fn occurrences(start: &When, rule: &Rule, from: DateTime<Utc>, to: DateTime<Utc>) -> Vec<NaiveDateTime> {
    let mut out = Vec::new();
    let first = start.local.date();
    let time = start.local.time();
    let until_ok = |local: NaiveDateTime| match &rule.until {
        None => true,
        Some(u) if u.all_day => local.date() <= u.local.date(),
        Some(u) => match (instant(&start.zone, local), instant(&u.zone, u.local)) {
            (Some(a), Some(b)) => a <= b,
            _ => false,
        },
    };
    let last_date = (to + Duration::days(2)).date_naive();
    let step = i64::from(rule.interval);
    let mut n: u32 = 0;
    match rule.freq {
        Freq::Yearly => {
            let mut k: i64 = 0;
            if rule.count.is_none() {
                let behind = i64::from(from.year() - 1 - first.year());
                k = (behind / step).max(0);
            }
            for _ in 0..MAX_STEPS {
                let year = i64::from(first.year()) + k * step;
                if year > i64::from(last_date.year()) {
                    break;
                }
                k += 1;
                // 29 Feb in a year without it is no instance
                let Some(date) = NaiveDate::from_ymd_opt(year as i32, first.month(), first.day()) else { continue };
                n += 1;
                if rule.count.is_some_and(|c| n > c) {
                    break;
                }
                let local = date.and_time(time);
                if !until_ok(local) {
                    break;
                }
                out.push(local);
            }
        }
        Freq::Weekly => {
            let mut days = if rule.byday.is_empty() { vec![first.weekday()] } else { rule.byday.clone() };
            days.sort_by_key(Weekday::num_days_from_monday);
            days.dedup();
            let monday = first - Duration::days(i64::from(first.weekday().num_days_from_monday()));
            let mut w: i64 = 0;
            if rule.count.is_none() {
                let weeks_behind = (from.date_naive() - monday).num_days() / 7;
                w = (weeks_behind / step - 1).max(0);
            }
            'weeks: for _ in 0..MAX_STEPS {
                let week = monday + Duration::days(7 * step * w);
                w += 1;
                if week > last_date {
                    break;
                }
                for d in &days {
                    let date = week + Duration::days(i64::from(d.num_days_from_monday()));
                    if date < first {
                        continue;
                    }
                    n += 1;
                    if rule.count.is_some_and(|c| n > c) {
                        break 'weeks;
                    }
                    let local = date.and_time(time);
                    if !until_ok(local) || date > last_date {
                        break 'weeks;
                    }
                    out.push(local);
                }
            }
        }
    }
    out
}

// ---- events ----

/// The properties of one `VEVENT`, before expansion.
#[derive(Debug, Default, Clone)]
struct Raw {
    uid: Option<String>,
    recurrence_id: Option<When>,
    start: Option<When>,
    end: Option<When>,
    duration: Option<Duration>,
    rrule: Option<String>,
    summary: Option<String>,
    summary_line: Option<String>,
    location: Option<String>,
    location_line: Option<String>,
    description: Option<String>,
    status: Option<String>,
}

fn instance_key(at: DateTime<Utc>, all_day: bool, local: NaiveDateTime) -> String {
    if all_day {
        local.date().format("%Y-%m-%d").to_string()
    } else {
        at.format("%Y-%m-%dT%H:%M:%SZ").to_string()
    }
}

/// Reads `text` and returns the event instances that overlap `[from, to]`. Times without a
/// usable zone are read in `person_tz` (the person's `TIMEZONE_SETTING`). Never fails: what it
/// can't read it skips.
pub fn parse(text: &str, from: DateTime<Utc>, to: DateTime<Utc>, person_tz: &str) -> Feed {
    let person = person_zone(person_tz);
    let unfolded = unfold(text);
    let mut feed = Feed { events: Vec::new(), truncated: unfolded.truncated, skipped_lines: unfolded.skipped, capped: false };

    let mut stack: Vec<String> = Vec::new();
    let mut raws: Vec<Raw> = Vec::new();
    let mut cur: Option<Raw> = None;
    for line in &unfolded.lines {
        let Some(p) = split_prop(line) else { continue };
        match p.name.as_str() {
            "BEGIN" => {
                let comp = p.value.trim().to_ascii_uppercase();
                if stack.len() < MAX_DEPTH {
                    if comp == "VEVENT" && stack.last().is_some_and(|c| c == "VCALENDAR") {
                        cur = Some(Raw::default());
                    }
                    stack.push(comp);
                }
                continue;
            }
            "END" => {
                let comp = p.value.trim().to_ascii_uppercase();
                if let Some(at) = stack.iter().rposition(|c| *c == comp) {
                    stack.truncate(at);
                    if comp == "VEVENT" {
                        raws.extend(cur.take());
                    }
                }
                continue;
            }
            _ => {}
        }
        // Only the event's own properties: not those of a VALARM inside it
        if stack.last().map(String::as_str) != Some("VEVENT") {
            continue;
        }
        let Some(ev) = cur.as_mut() else { continue };
        match p.name.as_str() {
            "UID" => ev.uid = Some(p.value.trim().to_string()).filter(|u| !u.is_empty()),
            "RECURRENCE-ID" => ev.recurrence_id = parse_when(&p, &person),
            "DTSTART" => ev.start = parse_when(&p, &person),
            "DTEND" => ev.end = parse_when(&p, &person),
            "DURATION" => ev.duration = parse_duration(p.value),
            "RRULE" => ev.rrule = Some(p.value.trim().to_string()),
            "SUMMARY" => {
                ev.summary = Some(unescape(p.value)).filter(|s| !s.is_empty());
                ev.summary_line = Some(line.clone());
            }
            "LOCATION" => {
                ev.location = Some(unescape(p.value)).filter(|s| !s.is_empty());
                ev.location_line = Some(line.clone());
            }
            "DESCRIPTION" => ev.description = Some(unescape(p.value)).filter(|s| !s.is_empty()),
            "STATUS" => ev.status = Some(p.value.trim().to_ascii_uppercase()),
            _ => {}
        }
    }

    // Overrides by UID, keyed by the instant of the instance they replace
    let mut overridden: HashMap<String, HashSet<DateTime<Utc>>> = HashMap::new();
    for r in &raws {
        if let (Some(uid), Some(rid)) = (&r.uid, &r.recurrence_id) {
            if let Some(at) = instant(&rid.zone, rid.local) {
                overridden.entry(uid.clone()).or_default().insert(at);
            }
        }
    }

    for r in &raws {
        let Some(start) = &r.start else { continue };
        let Some(first_at) = instant(&start.zone, start.local) else { continue };
        // How long each instance lasts
        let length = match (&r.end, r.duration) {
            (Some(end), _) => instant(&end.zone, end.local).map(|e| e - first_at),
            (None, Some(d)) => Some(d),
            (None, None) if start.all_day => Some(Duration::days(1)),
            _ => None,
        }
        .filter(|d| *d >= Duration::zero());
        let rule = r.rrule.as_deref().and_then(|v| parse_rule(v, start, &person));
        let base_uid = r.uid.clone().unwrap_or_else(|| {
            format!("nouid:{}:{}", start.local.format("%Y%m%dT%H%M%S"), r.summary.as_deref().unwrap_or(""))
        });

        let push = |local: NaiveDateTime, at: DateTime<Utc>, source_ref: String, recurrence_id: Option<DateTime<Utc>>, feed: &mut Feed| -> bool {
            let end = length.map(|d| at + d);
            if at > to || end.unwrap_or(at) < from {
                return true;
            }
            if feed.events.len() >= MAX_EVENTS {
                feed.capped = true;
                return false;
            }
            let status = r.status.clone();
            feed.events.push(Event {
                uid: r.uid.clone(),
                recurrence_id,
                source_ref,
                start: at,
                end,
                all_day: start.all_day,
                date: start.all_day.then(|| local.date()),
                tz: start.zone.clone().unwrap_or_else(|| "UTC".into()),
                tz_uncertain: start.uncertain,
                summary: r.summary.clone(),
                location: r.location.clone(),
                description: r.description.clone(),
                summary_line: r.summary_line.clone(),
                location_line: r.location_line.clone(),
                cancelled: status.as_deref() == Some("CANCELLED"),
                status,
                recurring: r.rrule.is_some(),
                yearly: rule.as_ref().is_some_and(|x| x.freq == Freq::Yearly),
            });
            true
        };

        if let Some(rid) = &r.recurrence_id {
            // An override: its own times, the ref of the instance it replaces
            let Some(rid_at) = instant(&rid.zone, rid.local) else { continue };
            let source_ref = format!("{base_uid}#{}", instance_key(rid_at, rid.all_day, rid.local));
            if !push(start.local, first_at, source_ref, Some(rid_at), &mut feed) {
                break;
            }
            continue;
        }
        match &rule {
            None if r.rrule.is_none() => {
                if !push(start.local, first_at, base_uid.clone(), None, &mut feed) {
                    break;
                }
            }
            // A rule Life doesn't expand: the first instance only
            None => {
                let key = instance_key(first_at, start.all_day, start.local);
                if !push(start.local, first_at, format!("{base_uid}#{key}"), None, &mut feed) {
                    break;
                }
            }
            Some(rule) => {
                let skip = r.uid.as_ref().and_then(|u| overridden.get(u));
                let mut more = true;
                for local in occurrences(start, rule, from, to) {
                    let Some(at) = instant(&start.zone, local) else { continue };
                    if skip.is_some_and(|s| s.contains(&at)) {
                        continue;
                    }
                    let key = instance_key(at, start.all_day, local);
                    if !push(local, at, format!("{base_uid}#{key}"), None, &mut feed) {
                        more = false;
                        break;
                    }
                }
                if !more {
                    break;
                }
            }
        }
    }
    feed.events.sort_by(|a, b| a.start.cmp(&b.start).then_with(|| a.source_ref.cmp(&b.source_ref)));
    feed
}

/// Words in a title that make a timed event an appointment (§2.2), lowercase.
const APPOINTMENT_WORDS: &[&str] = &[
    "appointment", "dentist", "doctor", "dr.", "check-up", "checkup", "physio", "therapy", "clinic", "hospital",
    "vet", "hairdresser", "haircut", "barber", "optician", "termin", "arzt", "ärztin", "zahnarzt", "praxis",
    "friseur", "tierarzt", "physiotherapie", "untersuchung", "zdravnik", "zobozdravnik", "pregled", "frizer",
];

/// What the event may be for Life: a yearly all-day "…'s birthday" or "Geburtstag …" is a
/// birthday, an all-day event of 2 days or more a trip candidate, and a timed event with a
/// place or an appointment word an appointment. Pure: the place is never looked up here.
pub fn classify(e: &Event) -> Option<Candidate> {
    let summary = e.summary.as_deref().unwrap_or("").trim();
    if e.all_day && e.yearly {
        if let Some(name) = birthday_name(summary) {
            return Some(Candidate::Birthday { name });
        }
    }
    if e.all_day {
        let days = e.end.map_or(1, |end| (end - e.start).num_hours().div_euclid(24).max(1));
        return (days >= 2 && (!summary.is_empty() || e.location.is_some())).then_some(Candidate::Trip);
    }
    let lower = summary.to_lowercase();
    let word = APPOINTMENT_WORDS.iter().any(|w| {
        lower.split(|c: char| !(c.is_alphanumeric() || c == '-' || c == '.')).any(|t| t == *w) || (w.len() > 4 && lower.contains(w))
    });
    (word || e.location.as_deref().is_some_and(|l| !l.trim().is_empty())).then_some(Candidate::Appointment)
}

/// "Mara's birthday", "Mara’s Birthday", "Geburtstag Mara", "Geburtstag von Mara", "Mara hat
/// Geburtstag", "Birthday: Mara".
fn birthday_name(summary: &str) -> Option<String> {
    // ASCII-only lowercasing keeps byte offsets equal to `summary`'s, so the slices below stay
    // on char boundaries (Unicode lowercasing changes lengths, e.g. "İ" → "i̇").
    let lower = summary.to_ascii_lowercase();
    let clean = |s: &str| {
        let s = s.trim().trim_matches(|c: char| c == ':' || c == '-' || c == '🎂' || c.is_whitespace()).trim();
        (!s.is_empty() && s.chars().count() <= 80).then(|| s.to_string())
    };
    for suffix in ["'s birthday", "’s birthday", "s' birthday", " birthday"] {
        if lower.ends_with(suffix) {
            return clean(&summary[..summary.len() - suffix.len()]);
        }
    }
    if let Some(at) = lower.find(" hat geburtstag") {
        return clean(&summary[..at]);
    }
    for prefix in ["geburtstag von ", "geburtstag ", "birthday of ", "birthday: ", "birthday "] {
        if lower.starts_with(prefix) {
            return clean(&summary[prefix.len()..]);
        }
    }
    None
}
