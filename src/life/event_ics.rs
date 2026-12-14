//! The `.ics` file a `calendar.add` step offers when kwant can't add the event itself (spec §4:
//! `GET /api/life/moments/:id/event.ics`). The person opens it in their own calendar.
//!
//! It has no `ATTENDEE`, `ORGANIZER` or `METHOD`: a calendar app never mails anyone because of it.
//! The title and place come from emails and calendars, so they are untrusted text: control
//! characters go, and the RFC 5545 escapes keep a line break in a title from starting a new
//! property.

use chrono::{DateTime, Duration, NaiveDate, Utc};

/// What goes in the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IcsEvent {
    /// Stable per Moment, so opening the file twice updates one event instead of making two.
    pub uid: String,
    pub title: String,
    pub starts_at: DateTime<Utc>,
    pub ends_at: Option<DateTime<Utc>>,
    /// A whole-day event (a birthday): `DTSTART;VALUE=DATE`.
    pub all_day: Option<NaiveDate>,
    pub location: Option<String>,
    pub stamp: DateTime<Utc>,
}

const TEXT_MAX: usize = 200;

/// RFC 5545 §3.3.11 TEXT: backslash, semicolon and comma escaped; every line break becomes `\n`;
/// other control and bidi characters are dropped.
pub fn escape_text(s: &str) -> String {
    let mut out = String::new();
    for c in crate::mail::safety::clean_text(s).chars().take(TEXT_MAX) {
        match c {
            '\\' => out.push_str("\\\\"),
            ';' => out.push_str("\\;"),
            ',' => out.push_str("\\,"),
            '\r' => {}
            '\n' => out.push_str("\\n"),
            // Line and paragraph separators (and NEL) end a line in some calendar apps: a space
            '\u{2028}' | '\u{2029}' | '\u{0085}' => out.push(' '),
            c if c.is_control() => {}
            '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200b}'..='\u{200f}' => {}
            c => out.push(c),
        }
    }
    out
}

/// Folds a content line at 75 octets (RFC 5545 §3.1), never inside a UTF-8 character.
fn fold(line: &str) -> String {
    let mut out = String::new();
    let mut width = 0;
    for c in line.chars() {
        let n = c.len_utf8();
        if width + n > 75 {
            out.push_str("\r\n ");
            width = 1;
        }
        out.push(c);
        width += n;
    }
    out.push_str("\r\n");
    out
}

fn utc(at: DateTime<Utc>) -> String {
    at.format("%Y%m%dT%H%M%SZ").to_string()
}

/// The whole file, CRLF line ends.
pub fn render(e: &IcsEvent) -> String {
    let uid: String = e.uid.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '@' | '.')).take(120).collect();
    let mut lines = vec![
        "BEGIN:VCALENDAR".to_string(),
        "VERSION:2.0".to_string(),
        "PRODID:-//kwant//Life//EN".to_string(),
        "CALSCALE:GREGORIAN".to_string(),
        "BEGIN:VEVENT".to_string(),
        format!("UID:{uid}"),
        format!("DTSTAMP:{}", utc(e.stamp)),
    ];
    match e.all_day {
        Some(day) => {
            lines.push(format!("DTSTART;VALUE=DATE:{}", day.format("%Y%m%d")));
            lines.push(format!("DTEND;VALUE=DATE:{}", (day + Duration::days(1)).format("%Y%m%d")));
        }
        None => {
            let end = e.ends_at.filter(|end| *end > e.starts_at).unwrap_or(e.starts_at + Duration::hours(1));
            lines.push(format!("DTSTART:{}", utc(e.starts_at)));
            lines.push(format!("DTEND:{}", utc(end)));
        }
    }
    lines.push(format!("SUMMARY:{}", escape_text(&e.title)));
    if let Some(place) = e.location.as_deref().map(escape_text).filter(|p| !p.is_empty()) {
        lines.push(format!("LOCATION:{place}"));
    }
    lines.push("TRANSP:OPAQUE".to_string());
    lines.push("END:VEVENT".to_string());
    lines.push("END:VCALENDAR".to_string());
    lines.iter().map(|l| fold(l)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn separators_never_start_a_new_line() {
        let out = escape_text("Dinner\u{2028}ATTENDEE:x\u{2029}y\u{0085}z");
        assert!(!out.contains(['\u{2028}', '\u{2029}', '\u{0085}', '\r', '\n']), "{out:?}");
        assert!(out.contains("Dinner"), "{out:?}");
    }

    #[test]
    fn long_lines_fold_at_75_octets_on_a_char_boundary() {
        let line = format!("SUMMARY:{}", "ü".repeat(60));
        let folded = fold(&line);
        for part in folded.split("\r\n").filter(|p| !p.is_empty()) {
            assert!(part.len() <= 75, "{part:?} is {} octets", part.len());
        }
        assert_eq!(folded.replace("\r\n ", "").trim_end(), line);
    }

    #[test]
    fn an_all_day_event_ends_the_next_day() {
        let e = IcsEvent {
            uid: "lmom_1@kwant.si".into(),
            title: "Anna's birthday".into(),
            starts_at: Utc.with_ymd_and_hms(2026, 12, 23, 0, 0, 0).unwrap(),
            ends_at: None,
            all_day: Some(NaiveDate::from_ymd_opt(2026, 12, 23).unwrap()),
            location: None,
            stamp: Utc.with_ymd_and_hms(2026, 12, 14, 9, 0, 0).unwrap(),
        };
        let ics = render(&e);
        assert!(ics.contains("DTSTART;VALUE=DATE:20261223\r\n"), "{ics}");
        assert!(ics.contains("DTEND;VALUE=DATE:20261224\r\n"), "{ics}");
    }
}
