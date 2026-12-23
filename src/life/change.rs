//! What the person types under Change on a card ("make it less formal, and we arrive on Friday"),
//! as [`super::runner`] uses it: the words go to every text the card has prepared, and a day or a
//! place in them becomes this card's own confirmed detail. They never start a second card.

use super::deps::{Ask, Proposal, ReadRequest, Started};
use super::moments::SignalKind;
use crate::db::life::{LifeFact, LifeMoment, SignalField};
use crate::db::life_change::{ChangeDetails, ChangeWords};
use crate::routines::{local_date, local_datetime, local_instant};
use chrono::{DateTime, NaiveDate, NaiveDateTime, Utc};
use std::collections::BTreeMap;

/// What the person may type at once, like Tell.
pub const MAX_WORDS: usize = 2_000;
/// The newest changes a prepared text gets, and their length together.
const KEEP: usize = 10;
const KEEP_CHARS: usize = 6_000;
/// A detail's length, like the one the person picks on the card.
const VALUE_MAX: usize = crate::db::life_today::FACT_VALUE_MAX;

/// The words a prepared text is written with, oldest first. The same words twice in a row (a
/// second try) count once.
pub fn words(changes: &[ChangeWords]) -> Vec<String> {
    let mut all: Vec<&str> = changes.iter().map(|c| c.text.as_str()).collect();
    all.dedup();
    let mut left = KEEP_CHARS;
    let mut kept: Vec<String> = vec![];
    for w in all.into_iter().rev().take(KEEP) {
        let n = w.chars().count();
        if n > left {
            break;
        }
        left -= n;
        kept.push(w.to_string());
    }
    kept.reverse();
    kept
}

/// The kinds of thing words on this card may say about the card itself. A dinner typed on a trip
/// is not the trip. A birthday's day is the person's, so nothing is read for one.
fn about(kind: &str) -> Option<&'static [SignalKind]> {
    match kind {
        "trip" => Some(&[SignalKind::Flight, SignalKind::Lodging, SignalKind::Mention]),
        "appointment" => Some(&[SignalKind::Appointment, SignalKind::Event, SignalKind::Mention]),
        _ => None,
    }
}

/// The read that finds a day or a place in one change, or `None` when this kind of card has none
/// to change. The day the words were typed goes with them, so "Friday" is the right one.
pub fn request(space: &str, m: &LifeMoment, change: &ChangeWords) -> Option<ReadRequest> {
    about(&m.kind)?;
    let day = |at: DateTime<Utc>| local_date(&m.tz, at).ok().flatten().unwrap_or(at.date_naive()).format("%Y-%m-%d (%A)").to_string();
    let mut facts = BTreeMap::from([("card".to_string(), m.title.clone()), ("written on".to_string(), day(change.observed_at)), ("start".to_string(), day(m.starts_at))]);
    if let Some(end) = m.ends_at {
        facts.insert("end".into(), day(end));
    }
    Some(ReadRequest { space_id: space.to_string(), started: Started::Person, ask: Ask::Signals, text: change.text.clone(), facts, asked: Default::default() })
}

/// An instant in a reader's value: a full one, a clock time where the card is, or a day at the
/// clock time `base` already has.
fn instant(value: &str, tz: &str, base: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let v = value.trim();
    if let Ok(t) = DateTime::parse_from_rfc3339(v) {
        return Some(t.with_timezone(&Utc));
    }
    let local = ["%Y-%m-%dT%H:%M", "%Y-%m-%dT%H:%M:%S"].iter().find_map(|f| NaiveDateTime::parse_from_str(v, f).ok());
    let (date, time) = match local {
        Some(t) => (t.date(), t.time()),
        None => (NaiveDate::parse_from_str(v, "%Y-%m-%d").ok()?, local_datetime(tz, base).ok().flatten()?.time()),
    };
    local_instant(tz, date, time).ok().flatten()
}

/// The details in a change that this card takes as confirmed. `None`: it has none. Only what the
/// reader was sure of counts, a day that has passed doesn't, and nothing here can name anyone to
/// write to.
pub fn details(m: &LifeMoment, facts: &[LifeFact], found: &[Proposal], now: DateTime<Utc>) -> Option<ChangeDetails> {
    let kinds = about(&m.kind)?;
    let found: Vec<&BTreeMap<String, SignalField>> = found.iter().filter(|p| kinds.contains(&p.kind)).map(|p| &p.fields).collect();
    let said = |key: &str| found.iter().find_map(|f| f.get(key)).filter(|f| !f.uncertain);
    let today = local_date(&m.tz, now).ok().flatten().unwrap_or(now.date_naive());
    let when = |keys: &[&str], base: DateTime<Utc>| {
        keys.iter().find_map(|k| {
            let f = said(k)?;
            let at = instant(&f.value, &m.tz, base)?;
            (local_date(&m.tz, at).ok().flatten()? >= today).then_some((f, at))
        })
    };
    let has = |key: &str| facts.iter().any(|f| f.key == key && !f.value.trim().is_empty());
    let trip = m.kind == "trip";
    // With a hotel on the card a check-in is the hotel's day, else it is the trip's
    let hotel = ["hotel.name", "hotel.checkin", "checkinTime", "check_in"].iter().any(|k| has(k));

    let mut out: Vec<(String, SignalField)> = vec![];
    let mut keep = |key: &str, f: &SignalField| {
        let value = super::today::one_line(&f.value, VALUE_MAX);
        if !value.is_empty() {
            out.push((key.to_string(), SignalField { value, quote: f.quote.clone(), uncertain: false }));
        }
    };

    let starts: &[&str] = match (trip, hotel) {
        (true, false) => &["start", "date", "depart_at", "arrive_at", "check_in"],
        (true, true) => &["start", "date", "depart_at", "arrive_at"],
        (false, _) => &["start", "date"],
    };
    let ends: &[&str] = if trip && !hotel { &["end", "check_out"] } else { &["end"] };
    let start = when(starts, m.starts_at);
    let starts_at = start.map_or(m.starts_at, |(_, at)| at);
    let end = when(ends, m.ends_at.unwrap_or(m.starts_at)).filter(|(_, at)| *at >= starts_at);
    let ends_at = match end {
        Some((_, at)) => Some(at),
        // A trip that starts another day keeps its last day; an appointment keeps its length
        None => m.ends_at.map(|e| if trip && e >= starts_at { e } else { e + (starts_at - m.starts_at) }),
    };
    if let Some((f, _)) = start {
        keep("start", f);
    }
    if let Some((f, _)) = end {
        keep("end", f);
    }
    if trip {
        // "Put the museum on the list" has a place too, so a place only counts when none is known
        let known = super::fact_names::named(&m.kind, facts.to_vec()).iter().any(|f| f.key == "dest.city");
        if let Some(f) = said("to").or_else(|| if known { None } else { said("place") }) {
            keep("dest.city", f);
        }
        if hotel {
            for (name, key) in [("hotel.checkin", "check_in"), ("hotel.checkout", "check_out")] {
                if let Some((f, _)) = when(&[key], m.starts_at) {
                    keep(name, f);
                }
            }
        }
    } else if let Some(f) = said("address").or_else(|| said("place")).filter(|f| !f.value.contains("://")) {
        keep("place.address", f);
    }
    (!out.is_empty()).then_some(ChangeDetails { facts: out, starts_at, ends_at })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(d: u32, h: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2027, 3, d, h, 0, 0).unwrap()
    }

    fn card(kind: &str, start: DateTime<Utc>, end: Option<DateTime<Utc>>) -> LifeMoment {
        LifeMoment {
            id: "lmom_a".into(),
            space_id: "s".into(),
            kind: kind.into(),
            dedupe_key: "k".into(),
            title: "Lisbon".into(),
            starts_at: start,
            ends_at: end,
            tz: "Europe/Berlin".into(),
            state: "preparing".into(),
            state_at: start,
            snooze_until: None,
            act_by: None,
            playbook: kind.into(),
            playbook_version: 1,
            version: 2,
            accepted_at: None,
            accepted_by: None,
            changed: false,
            prep_bot: None,
            mission_id: None,
            created_at: start,
            updated_at: start,
        }
    }

    fn fact(key: &str, value: &str) -> LifeFact {
        LifeFact {
            id: format!("f-{key}"),
            space_id: "s".into(),
            moment_id: "lmom_a".into(),
            key: key.into(),
            value: value.into(),
            signal_id: "sig".into(),
            quote: value.into(),
            uncertain: false,
            confirmed: false,
            conflict: None,
        }
    }

    fn found(kind: SignalKind, fields: &[(&str, &str)]) -> Vec<Proposal> {
        let fields = fields.iter().map(|(k, v)| (k.to_string(), SignalField { value: v.to_string(), quote: "q".into(), uncertain: false })).collect();
        vec![Proposal { kind, fields }]
    }

    fn keys(d: &ChangeDetails) -> Vec<&str> {
        d.facts.iter().map(|(k, _)| k.as_str()).collect()
    }

    #[test]
    fn a_day_moves_the_trip_and_keeps_its_clock_time_and_last_day() {
        let m = card("trip", at(4, 9), Some(at(9, 9)));
        let d = details(&m, &[], &found(SignalKind::Mention, &[("arrive_at", "2027-03-05")]), at(1, 9)).unwrap();
        assert_eq!((d.starts_at, d.ends_at, keys(&d)), (at(5, 9), Some(at(9, 9)), vec!["start"]));
        // Later than the last day: the trip keeps its length
        let d = details(&m, &[], &found(SignalKind::Mention, &[("start", "2027-03-11")]), at(1, 9)).unwrap();
        assert_eq!((d.starts_at, d.ends_at), (at(11, 9), Some(at(16, 9))));
        // A clock time is where the card is (Berlin, UTC+1 in March)
        let d = details(&m, &[], &found(SignalKind::Flight, &[("depart_at", "2027-03-05T09:30")]), at(1, 9)).unwrap();
        assert_eq!(d.starts_at, Utc.with_ymd_and_hms(2027, 3, 5, 8, 30, 0).unwrap());
    }

    #[test]
    fn an_appointment_keeps_its_length() {
        let m = card("appointment", at(4, 9), Some(at(4, 10)));
        let d = details(&m, &[], &found(SignalKind::Appointment, &[("date", "2027-03-05"), ("place", "Main Street 1")]), at(1, 9)).unwrap();
        assert_eq!((d.starts_at, d.ends_at, keys(&d)), (at(5, 9), Some(at(5, 10)), vec!["start", "place.address"]));
    }

    #[test]
    fn what_is_not_about_the_card_changes_nothing() {
        let m = card("trip", at(4, 9), Some(at(9, 9)));
        let none = |p: Vec<Proposal>| assert_eq!(details(&m, &[fact("dest.city", "Lisbon")], &p, at(1, 9)), None, "{p:?}");
        none(found(SignalKind::Event, &[("start", "2027-03-06T20:00"), ("place", "A restaurant")]));
        none(found(SignalKind::Cancel, &[("date", "2027-03-05")]));
        none(found(SignalKind::Mention, &[("place", "The museum")]));
        none(found(SignalKind::Mention, &[("start", "2027-02-20")]));
        none(found(SignalKind::Mention, &[("person", "Someone"), ("email", "someone@example.com")]));
        let mut unsure = found(SignalKind::Mention, &[("start", "2027-03-05")]);
        unsure[0].fields.get_mut("start").unwrap().uncertain = true;
        none(unsure);
        // A birthday stays on its day, and nothing is even read for it
        let b = card("birthday_theirs", at(4, 9), None);
        assert_eq!(details(&b, &[], &found(SignalKind::Mention, &[("date", "2027-03-05")]), at(1, 9)), None);
        assert!(about("birthday_theirs").is_none() && about("birthday_mine").is_none());
    }

    #[test]
    fn a_check_in_is_the_hotels_when_the_card_has_one() {
        let m = card("trip", at(4, 9), Some(at(9, 9)));
        let p = found(SignalKind::Lodging, &[("check_in", "2027-03-05"), ("check_out", "2027-03-08")]);
        let d = details(&m, &[fact("hotel.name", "Casa Azul")], &p, at(1, 9)).unwrap();
        assert_eq!((d.starts_at, keys(&d)), (at(4, 9), vec!["hotel.checkin", "hotel.checkout"]));
        let d = details(&m, &[], &p, at(1, 9)).unwrap();
        assert_eq!((d.starts_at, d.ends_at, keys(&d)), (at(5, 9), Some(at(8, 9)), vec!["start", "end"]));
    }

    #[test]
    fn the_newest_words_are_kept_oldest_first_and_once() {
        let say = |text: &str| ChangeWords { signal_id: "s".into(), text: text.into(), read: true, observed_at: at(1, 9), version: 2 };
        assert_eq!(words(&[say("shorter"), say("shorter"), say("warmer"), say("shorter")]), ["shorter", "warmer", "shorter"]);
        let long: Vec<ChangeWords> = (0..5).map(|i| say(&format!("{i}{}", "x".repeat(1_999)))).collect();
        let kept = words(&long);
        assert_eq!((kept.len(), kept[2].starts_with('4')), (3, true));
        let many: Vec<ChangeWords> = (0..15).map(|i| say(&format!("w{i}"))).collect();
        assert_eq!((words(&many).len(), words(&many)[9].as_str()), (KEEP, "w14"));
    }
}
