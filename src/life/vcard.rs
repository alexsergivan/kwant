//! A bounded vCard (3.0 and 4.0) reader for kwant Life's contacts source (spec §2.4): each
//! card's name (`FN`), `UID`, birthday (`BDAY`) and `NOTE`, nothing else. Lines unfold and are
//! bounded like a calendar feed's (`ics::MAX_LINE_BYTES`, `ics::MAX_LINES`), and only the first
//! [`MAX_CARDS`] cards are kept.

use super::ics::{split_prop, unescape, unfold};
use chrono::{Datelike, NaiveDate};

/// The most cards read from one file; the rest is ignored and the file is `truncated`.
pub const MAX_CARDS: usize = 5_000;
/// The longest name or note kept, in characters.
const MAX_TEXT_CHARS: usize = 2_000;

#[derive(Debug, Clone, Default)]
pub struct Contacts {
    pub cards: Vec<Card>,
    /// More than [`MAX_CARDS`] cards, or more lines than a feed may have.
    pub truncated: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Card {
    pub name: Option<String>,
    pub uid: Option<String>,
    pub bday: Option<Bday>,
    pub note: Option<String>,
    /// The `BDAY` line as the file wrote it, for the quote.
    pub bday_line: Option<String>,
}

/// A birthday; `year` is `None` for the `--MMDD` forms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bday {
    pub year: Option<i32>,
    pub month: u32,
    pub day: u32,
}

impl Bday {
    /// The first birthday on or after `date`. A 29 February birthday falls on 28 February in
    /// years without one.
    pub fn next_on_or_after(&self, date: NaiveDate) -> Option<NaiveDate> {
        for year in date.year()..=date.year() + 1 {
            let day = NaiveDate::from_ymd_opt(year, self.month, self.day)
                .or_else(|| (self.month == 2 && self.day == 29).then(|| NaiveDate::from_ymd_opt(year, 2, 28)).flatten())?;
            if day >= date {
                return Some(day);
            }
        }
        None
    }
}

/// `--0614`, `--06-14`, `19851102`, `1985-11-02`, each optionally followed by a time
/// (`T…`), which is ignored. `None` for anything else or an impossible date.
fn parse_bday(v: &str) -> Option<Bday> {
    let v = v.trim();
    let v = v.split(['T', 't']).next().unwrap_or(v);
    let (year, rest) = match v.strip_prefix("--") {
        Some(rest) => (None, rest.to_string()),
        None => {
            let digits: String = v.chars().filter(|c| *c != '-').collect();
            if digits.len() != 8 || !digits.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            (Some(digits[..4].parse::<i32>().ok()?), digits[4..].to_string())
        }
    };
    let rest: String = rest.chars().filter(|c| *c != '-').collect();
    if rest.len() != 4 || !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (month, day) = (rest[..2].parse().ok()?, rest[2..].parse().ok()?);
    // Validate in a leap year when there's no year, so --0229 stays a birthday
    NaiveDate::from_ymd_opt(year.unwrap_or(2000), month, day)?;
    if year.is_some_and(|y| !(1800..=2200).contains(&y)) {
        return None;
    }
    Some(Bday { year, month, day })
}

fn text(v: &str) -> Option<String> {
    let t = unescape(v);
    (!t.is_empty()).then(|| t.chars().take(MAX_TEXT_CHARS).collect())
}

/// Reads every card in `text`. Never fails: what it can't read it skips.
pub fn parse(text_in: &str) -> Contacts {
    let unfolded = unfold(text_in);
    let mut out = Contacts { cards: Vec::new(), truncated: unfolded.truncated };
    let mut cur: Option<Card> = None;
    for line in &unfolded.lines {
        let Some(p) = split_prop(line) else { continue };
        match p.name.as_str() {
            "BEGIN" if p.value.trim().eq_ignore_ascii_case("VCARD") => cur = Some(Card::default()),
            "END" if p.value.trim().eq_ignore_ascii_case("VCARD") => {
                if let Some(card) = cur.take() {
                    if out.cards.len() == MAX_CARDS {
                        out.truncated = true;
                        break;
                    }
                    out.cards.push(card);
                }
            }
            _ => {
                let Some(card) = cur.as_mut() else { continue };
                match p.name.as_str() {
                    "FN" => card.name = text(p.value),
                    "UID" => card.uid = Some(p.value.trim().to_string()).filter(|u| !u.is_empty()),
                    "BDAY" => {
                        card.bday = parse_bday(p.value);
                        card.bday_line = Some(line.clone());
                    }
                    "NOTE" => card.note = text(p.value),
                    _ => {}
                }
            }
        }
    }
    out
}
