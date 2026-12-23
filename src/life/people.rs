//! kwant Life onboarding G1d (onboarding spec §3): the People list's checks, its one `people`
//! source per space, the sync that turns each birthday into a signal, and the .vcf upload that
//! keeps only names and birthdays.

use crate::db::life_people::{ImportedPerson, LifePerson};
use crate::db::life_sources::LifeSourceRow;
use crate::db::spaces::SpaceId;
use crate::db::DbError;
use crate::life::moments::Event;
use crate::life::sources::{birthday_signal, person_tz, Birthday};
use crate::life::vcard::Bday;
use crate::server::AppState;
use chrono::{NaiveDate, TimeZone, Utc};

pub const MAX_NAME_CHARS: usize = 60;
pub const MAX_RELATION_CHARS: usize = 40;
/// A .vcf upload is refused above this.
pub const MAX_IMPORT_BYTES: usize = 2 * 1024 * 1024;
/// An import keeps at most this many people (the table's cap stops it too).
pub const MAX_IMPORT_PEOPLE: usize = crate::db::life_people::MAX_PEOPLE as usize;
pub const SOURCE_LABEL: &str = "Your people";
/// What a People birthday's card says it came from.
pub const SIGNAL_LABEL: &str = "you told me";

/// A name: trimmed, 1–60 characters, no control characters.
pub fn check_name(name: &str) -> Result<String, &'static str> {
    let name = name.trim();
    let n = name.chars().count();
    if n == 0 || n > MAX_NAME_CHARS || name.chars().any(char::is_control) {
        return Err("bad_name");
    }
    Ok(name.to_string())
}

/// A relation ("Mom", "partner"): trimmed, at most 40 characters; empty is none.
pub fn check_relation(relation: Option<&str>) -> Result<Option<String>, &'static str> {
    let Some(r) = relation.map(str::trim).filter(|r| !r.is_empty()) else { return Ok(None) };
    if r.chars().count() > MAX_RELATION_CHARS || r.chars().any(char::is_control) {
        return Err("bad_relation");
    }
    Ok(Some(r.to_string()))
}

/// A birthday as exactly `MM-DD`, a real day in a leap year (`02-29` kept, `02-30` refused).
pub fn check_birthday(birthday: &str) -> Result<String, &'static str> {
    let b = birthday.as_bytes();
    let shaped = b.len() == 5 && b[2] == b'-' && [0, 1, 3, 4].iter().all(|&i| b[i].is_ascii_digit());
    if !shaped || NaiveDate::parse_from_str(&format!("2000-{birthday}"), "%Y-%m-%d").is_err() {
        return Err("bad_birthday");
    }
    Ok(birthday.to_string())
}

/// An address the person typed, refused when it could carry a second recipient or a header: one
/// `@` with something before and after it, 3–254 characters, and no whitespace, control
/// character, `,`, `;`, `<` or `>`.
pub fn check_email(email: &str) -> Result<String, &'static str> {
    let n = email.chars().count();
    let bad_char = email.chars().any(|c| c.is_whitespace() || c.is_control() || matches!(c, ',' | ';' | '<' | '>' | '"'));
    let parts: Vec<&str> = email.split('@').collect();
    if !(3..=254).contains(&n) || bad_char || parts.len() != 2 || parts[0].is_empty() || parts[1].is_empty() {
        return Err("bad_email");
    }
    Ok(email.to_string())
}

/// The space's one `people` source, made on first use. It has no secret.
pub async fn ensure_source(state: &AppState, space: &SpaceId) -> Result<LifeSourceRow, DbError> {
    if let Some(row) = state.db.life_source_of_kind(space.as_str(), "people").await? {
        return Ok(row);
    }
    let row = LifeSourceRow {
        id: format!("lsrc_{}", uuid::Uuid::new_v4().simple()),
        space_id: space.as_str().to_string(),
        kind: "people".into(),
        label: SOURCE_LABEL.into(),
        config: "{}".into(),
        enabled: true,
        etag: None,
        last_sync_at: None,
        last_status: None,
        last_error: None,
        created_at: crate::clock::now(),
    };
    state.db.life_source_add(&row).await?;
    Ok(row)
}

/// Syncs the space's people source now (after a write), recording it like any sync. It never
/// makes the source: when Forget (or a source delete) removed it since the write, there is
/// nothing to sync and nothing is written.
pub async fn sync_now(state: &AppState, space: &SpaceId) -> Result<(), DbError> {
    let Some(row) = state.db.life_source_of_kind(space.as_str(), "people").await? else { return Ok(()) };
    crate::life::sources::sync(state, &row, &crate::life::sources::SyncCtx::background()).await;
    Ok(())
}

/// What a people sync compares: the day, the zone and every person's id, name and birthday.
fn etag_of(today: NaiveDate, tz: &str, people: &[LifePerson]) -> String {
    use sha2::Digest;
    let mut h = sha2::Sha256::new();
    h.update(format!("{today}|{tz}\n"));
    for p in people {
        h.update(format!("{}|{}|{}\n", p.id, p.name, p.birthday.as_deref().unwrap_or("")));
    }
    h.finalize().iter().take(16).map(|b| format!("{b:02x}")).collect()
}

fn bday_of(mmdd: &str) -> Option<Bday> {
    let (m, d) = mmdd.split_once('-')?;
    Some(Bday { year: None, month: m.parse().ok()?, day: d.parse().ok()? })
}

/// The `people` arm of a sync: each person with a birthday inside the window becomes a
/// `parsed_by = person` signal (strong key `people:<id>#<year>`, facts confirmed, as Tell does),
/// and a future birthday Moment whose person was deleted, or whose birthday was cleared or
/// moved, goes `gone` (`life_ingest_signal` has no "signal withdrawn" path, so the sync applies
/// `Cancelled`). An unchanged list writes nothing. `(signals written, etag)`.
///
/// Every birthday goes through the guarded ingest (G1h F1): once Forget or a source delete has
/// removed the people source, the next write finds it gone, writes nothing and the sync ends
/// with a source-gone error ([`crate::db::life::source_gone`]; the caller records status `gone`).
pub async fn sync_people(state: &AppState, space: &SpaceId, row: &LifeSourceRow) -> Result<(usize, Option<String>), DbError> {
    sync_people_with(state, space, row, &NoPause).await
}

/// Test seam: runs after each birthday a people sync wrote, with how many it has written. The
/// server passes [`NoPause`]; a test can Forget at an exact point of a sync.
#[async_trait::async_trait]
pub trait AfterBirthday: Send + Sync {
    async fn after(&self, written: usize);
}

/// The server's [`AfterBirthday`]: nothing.
pub struct NoPause;

#[async_trait::async_trait]
impl AfterBirthday for NoPause {
    async fn after(&self, _written: usize) {}
}

/// [`sync_people`] with a [`AfterBirthday`] seam.
pub async fn sync_people_with(state: &AppState, space: &SpaceId, row: &LifeSourceRow, pause: &dyn AfterBirthday) -> Result<(usize, Option<String>), DbError> {
    let now = crate::clock::now();
    let today = now.date_naive();
    let tz = person_tz(state).await;
    let people = state.db.life_people(space.as_str()).await?;
    let etag = etag_of(today, &tz, &people);
    if row.etag.as_deref() == Some(etag.as_str()) {
        return Ok((0, Some(etag)));
    }
    let (mut n, mut live) = (0, Vec::new());
    for p in &people {
        let Some(bday) = p.birthday.as_deref().and_then(bday_of) else { continue };
        let key = format!("people:{}", p.id);
        let quote = format!("{}: {}", p.name, p.birthday.as_deref().unwrap_or_default());
        let b = Birthday { name: &p.name, key: &key, bday, quote, source_label: SIGNAL_LABEL, parsed_by: "person" };
        let Some(signal) = birthday_signal(b, &row.id, today, &tz, now) else { continue };
        live.extend(signal.strong_key.clone());
        // Guarded: a forgotten or deleted source ends the sync here (source_gone), nothing written
        let ingested = state.db.life_ingest_from_source(space, signal).await?;
        state.db.life_confirm_person_facts(space.as_str(), &ingested.signal_id).await?;
        n += 1;
        pause.after(n).await;
    }
    let from = Utc.from_utc_datetime(&today.and_hms_opt(0, 0, 0).unwrap_or_default());
    for moment in state.db.life_people_withdrawn(space.as_str(), &row.id, &live, from).await? {
        if let Err(refused) = state.db.life_apply(space, &moment, Event::Cancelled).await? {
            tracing::info!(moment = %moment, "life people: a withdrawn birthday stays: {refused:?}");
            continue;
        }
        state.db.life_people_retire_signals(space.as_str(), &row.id, &moment).await?;
    }
    Ok((n, Some(etag)))
}

/// The people a .vcf keeps: name + birthday only, deduped by UID (or the name), at most
/// [`MAX_IMPORT_PEOPLE`]. Nothing else from the file is kept. `(people, cards skipped, over the cap)`:
/// the last counts the different people with a birthday past the cap, who are in `skipped` too.
pub fn people_of_vcf(text: &str) -> (Vec<ImportedPerson>, usize, usize) {
    let cards = crate::life::vcard::parse(text).cards;
    let total = cards.len();
    let mut out: Vec<ImportedPerson> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut over_cap = 0;
    for c in cards {
        let Some(name) = c.name.as_deref().map(|n| n.trim().chars().take(MAX_NAME_CHARS).collect::<String>()) else { continue };
        let (Ok(name), Some(bday)) = (check_name(&name), c.bday) else { continue };
        let Ok(birthday) = check_birthday(&format!("{:02}-{:02}", bday.month, bday.day)) else { continue };
        let origin_ref = c
            .uid
            .as_deref()
            .map(str::trim)
            .filter(|u| !u.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("name:{}", crate::life::moments::normalize(&name)));
        if !seen.insert(origin_ref.clone()) {
            continue;
        }
        if out.len() >= MAX_IMPORT_PEOPLE {
            over_cap += 1;
            continue;
        }
        out.push(ImportedPerson { name, birthday, origin_ref });
    }
    let skipped = total - out.len();
    (out, skipped, over_cap)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn email_check_refuses_header_tricks() {
        for bad in ["a@b.si\nBcc: x@y.si", "a@b.si\r\n", "a@b.si,c@d.si", "a@b.si;c@d.si", "A <a@b.si>", "a @b.si", "@b.si", "a@", "ab", "a@@b.si", "a@b@c.si", "\"a\"@b.si"] {
            assert_eq!(check_email(bad), Err("bad_email"), "{bad:?}");
        }
        assert_eq!(check_email(&format!("{}@b.si", "a".repeat(250))), Err("bad_email"));
        assert_eq!(check_email("mom@example.com"), Ok("mom@example.com".into()));
    }

    #[test]
    fn birthday_is_exactly_mm_dd_and_a_real_day() {
        for ok in ["02-29", "12-31", "01-01"] {
            assert_eq!(check_birthday(ok), Ok(ok.into()));
        }
        for bad in ["02-30", "13-01", "00-10", "1-02", "01-2", "1985-11-02", "11/02", "", "ab-cd"] {
            assert_eq!(check_birthday(bad), Err("bad_birthday"), "{bad:?}");
        }
    }

    #[test]
    fn names_and_relations() {
        assert_eq!(check_name("  Mom "), Ok("Mom".into()));
        assert_eq!(check_name("   "), Err("bad_name"));
        assert_eq!(check_name(&"x".repeat(61)), Err("bad_name"));
        assert_eq!(check_name("Mo\nm"), Err("bad_name"));
        assert_eq!(check_relation(Some(" ")), Ok(None));
        assert_eq!(check_relation(Some(&"r".repeat(41))), Err("bad_relation"));
        assert_eq!(check_relation(Some("partner")), Ok(Some("partner".into())));
    }

    #[test]
    fn a_vcf_keeps_names_and_birthdays_only() {
        let vcf = "BEGIN:VCARD\r\nUID:u1\r\nFN:Ana\r\nBDAY:1985-11-02\r\nEMAIL:a@b.si\r\nEND:VCARD\r\n\
                   BEGIN:VCARD\r\nFN:Ana Again\r\nUID:u1\r\nBDAY:--0101\r\nEND:VCARD\r\n\
                   BEGIN:VCARD\r\nFN:Bo\r\nBDAY:--0229\r\nEND:VCARD\r\n\
                   BEGIN:VCARD\r\nFN:Cy\r\nEND:VCARD\r\n";
        let (people, skipped, over_cap) = people_of_vcf(vcf);
        assert_eq!(
            people,
            vec![
                ImportedPerson { name: "Ana".into(), birthday: "11-02".into(), origin_ref: "u1".into() },
                ImportedPerson { name: "Bo".into(), birthday: "02-29".into(), origin_ref: "name:bo".into() },
            ]
        );
        assert_eq!(skipped, 2, "the duplicate UID and the card with no birthday");
        assert_eq!(over_cap, 0, "nobody was left out for the cap");
    }

    #[test]
    fn the_etag_moves_with_the_day_and_the_list() {
        let d = NaiveDate::from_ymd_opt(2026, 12, 20).unwrap();
        let p = |b: Option<&str>| LifePerson {
            id: "lpp_1".into(),
            space_id: "s".into(),
            name: "Mom".into(),
            relation: None,
            birthday: b.map(str::to_string),
            email: None,
            origin: "person".into(),
            origin_source_id: None,
            origin_ref: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        };
        let a = etag_of(d, "UTC", &[p(Some("01-02"))]);
        assert_eq!(a, etag_of(d, "UTC", &[p(Some("01-02"))]));
        assert_ne!(a, etag_of(d, "UTC", &[p(Some("01-03"))]));
        assert_ne!(a, etag_of(d.succ_opt().unwrap(), "UTC", &[p(Some("01-02"))]));
        assert_ne!(a, etag_of(d, "Europe/Ljubljana", &[p(Some("01-02"))]));
    }
}
