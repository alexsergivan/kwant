//! What a forgotten source leaves in the facts of Moments that other sources keep ("Disconnect
//! and forget", onboarding spec §5.6). A fact names a source twice: the signal its value came
//! from, and in `conflict` the one that disagrees. Both go with the source, and what the sources
//! that stay say about the same key takes their place.

use super::life::{bump, cancels, load_moment, LifeFact, SignalField};
use super::life_today::conflict_of;
use super::spaces::SpaceId;
use super::DbError;
use crate::life::moments::State;
use chrono::{DateTime, Utc};
use sqlx::SqliteConnection;
use std::collections::{BTreeMap, BTreeSet};

/// One signal of a source that stays, with what it says about the fact's key (nothing, when the
/// person typed the value: such a signal has no fields).
struct Said {
    signal_id: String,
    strong_key: Option<String>,
    observed_at: DateTime<Utc>,
    person: bool,
    field: Option<SignalField>,
}

/// What a fact says once the source is gone.
#[derive(Debug, PartialEq)]
struct Kept {
    value: String,
    quote: String,
    signal_id: String,
    uncertain: bool,
    confirmed: bool,
    /// (value, quote, signal id) of a source that stays and disagrees.
    conflict: Option<(String, String, String)>,
}

/// `fact` as if the forgotten source had never spoken; `None` when nobody else said anything
/// about it. `said`: the signals that stay, oldest first. The rules are `apply_facts`' own: the
/// first value holds, a newer notice under the same strong key replaces it, and any other value
/// is a disagreement.
fn without_source(fact: &LifeFact, said: &[Said]) -> Option<Kept> {
    let mut at = match said.iter().position(|s| s.signal_id == fact.signal_id) {
        Some(i) => i,
        // The value came from the forgotten source: another that says the same, else the first
        None => {
            let says = |s: &Said| s.field.as_ref().map(|f| f.value.clone());
            said.iter().position(|s| says(s).as_ref() == Some(&fact.value)).or_else(|| said.iter().position(|s| s.field.is_some()))?
        }
    };
    let from = |s: &Said, f: &SignalField| Kept {
        value: f.value.clone(),
        quote: f.quote.clone(),
        signal_id: s.signal_id.clone(),
        uncertain: f.uncertain,
        confirmed: s.person && !f.uncertain,
        conflict: None,
    };
    let mut kept = match &said[at].field {
        Some(f) if said[at].signal_id != fact.signal_id || f.value == fact.value => from(&said[at], f),
        // The person's typed value is certain. A source that no longer says it: unsure
        _ => Kept {
            value: fact.value.clone(),
            quote: fact.quote.clone(),
            signal_id: fact.signal_id.clone(),
            uncertain: !said[at].person,
            confirmed: said[at].person,
            conflict: None,
        },
    };
    // The person settled this fact: their yes stays with the value. When the value goes with its
    // source, what they turned down comes back as a question, not as certain
    if fact.confirmed && kept.value == fact.value {
        return Some(Kept { uncertain: false, confirmed: true, ..kept });
    }
    // What the person typed answered every source before it: only a later one asks again
    let typed = (said[at].person && said[at].field.is_none()).then_some(said[at].observed_at);
    for (i, s) in said.iter().enumerate().filter(|(_, s)| typed.is_none_or(|t| s.observed_at > t)) {
        let Some(f) = s.field.as_ref().filter(|f| i != at && f.value != kept.value) else { continue };
        if s.strong_key.is_some() && s.strong_key == said[at].strong_key {
            if s.observed_at >= said[at].observed_at {
                kept = from(s, f);
                at = i;
            }
        } else {
            kept.conflict = Some((f.value.clone(), f.quote.clone(), s.signal_id.clone()));
        }
    }
    if kept.conflict.is_some() || (fact.confirmed && kept.value != fact.value) {
        kept.uncertain = true;
        kept.confirmed = false;
    }
    Some(kept)
}

/// Rewrites every fact that names `source_id` from the signals of the sources that stay, and
/// deletes those nobody else spoke about. Called before the source's signals are deleted, in the
/// same transaction. A Moment whose fact has another value, or a new question, gets a new version
/// (a yes given to the old value doesn't hold); one that is over stays as it is.
pub(super) async fn forget_facts(conn: &mut SqliteConnection, space: &SpaceId, source_id: &str) -> Result<(), DbError> {
    const FROM_SOURCE: &str = "SELECT id FROM life_signals WHERE space_id = ?1 AND source_id = ?2";
    let facts: Vec<LifeFact> = sqlx::query_as(&format!(
        "SELECT id, space_id, moment_id, key, value, signal_id, quote, uncertain, confirmed, conflict FROM life_facts \
         WHERE space_id = ?1 AND (signal_id IN ({FROM_SOURCE}) \
            OR CASE WHEN json_valid(conflict) THEN json_extract(conflict, '$.signal_id') END IN ({FROM_SOURCE})) \
         ORDER BY moment_id, key",
    ))
    .bind(space.as_str())
    .bind(source_id)
    .fetch_all(&mut *conn)
    .await?;
    let mut moved: BTreeSet<&str> = BTreeSet::new();
    for fact in &facts {
        let kept = without_source(fact, &said_about(conn, space, source_id, fact).await?);
        let Some(kept) = kept else {
            sqlx::query("DELETE FROM life_facts WHERE id = ? AND space_id = ?").bind(&fact.id).bind(space.as_str()).execute(&mut *conn).await?;
            continue;
        };
        let asked = conflict_of(fact).map(|(v, _, _)| v);
        if kept.value != fact.value || kept.conflict.as_ref().is_some_and(|(v, _, _)| Some(v) != asked.as_ref()) {
            moved.insert(&fact.moment_id);
        }
        let conflict = kept.conflict.map(|(value, quote, signal)| serde_json::json!({"value": value, "quote": quote, "signal_id": signal}).to_string());
        sqlx::query("UPDATE life_facts SET value = ?, quote = ?, signal_id = ?, uncertain = ?, confirmed = ?, conflict = ? WHERE id = ? AND space_id = ?")
            .bind(kept.value)
            .bind(kept.quote)
            .bind(kept.signal_id)
            .bind(kept.uncertain)
            .bind(kept.confirmed)
            .bind(conflict)
            .bind(&fact.id)
            .bind(space.as_str())
            .execute(&mut *conn)
            .await?;
    }
    for id in moved {
        let Some(m) = load_moment(conn, space, id).await? else { continue };
        if m.state() != Some(State::Done) {
            bump(conn, space, &m, m.starts_at, m.ends_at).await?;
        }
    }
    Ok(())
}

/// What the Moment's signals from other sources say about `fact`'s key, oldest first. A cancel
/// never gave a fact, nor did a field with no quote.
async fn said_about(conn: &mut SqliteConnection, space: &SpaceId, source_id: &str, fact: &LifeFact) -> Result<Vec<Said>, DbError> {
    type Row = (String, String, Option<String>, String, String, DateTime<Utc>);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT id, kind, strong_key, fields, parsed_by, observed_at FROM life_signals \
         WHERE space_id = ? AND moment_id = ? AND source_id <> ? ORDER BY observed_at, rowid",
    )
    .bind(space.as_str())
    .bind(&fact.moment_id)
    .bind(source_id)
    .fetch_all(&mut *conn)
    .await?;
    let mut said = Vec::new();
    for (signal_id, kind, strong_key, fields, parsed_by, observed_at) in rows {
        let mut fields: BTreeMap<String, SignalField> = serde_json::from_str(&fields)?;
        if cancels(&kind, &fields) {
            continue;
        }
        let field = fields.remove(&fact.key).filter(|f| !f.quote.trim().is_empty());
        said.push(Said { signal_id, strong_key, observed_at, person: parsed_by == "person", field });
    }
    Ok(said)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn said(id: &str, key: Option<&str>, day: u32, value: Option<&str>) -> Said {
        Said {
            signal_id: id.into(),
            strong_key: key.map(str::to_string),
            observed_at: Utc.with_ymd_and_hms(2026, 12, day, 9, 0, 0).unwrap(),
            person: value.is_none(),
            field: value.map(|v| SignalField { value: v.into(), quote: format!("says {v}"), uncertain: false }),
        }
    }

    /// The fact, whose value came from `signal`; "gone" is the forgotten source's signal.
    fn fact(value: &str, signal: &str, confirmed: bool) -> LifeFact {
        LifeFact {
            id: "lfact_1".into(),
            space_id: "spc_default".into(),
            moment_id: "lmom_1".into(),
            key: "event.starts".into(),
            value: value.into(),
            signal_id: signal.into(),
            quote: format!("says {value}"),
            uncertain: !confirmed,
            confirmed,
            conflict: None,
        }
    }

    fn short(k: Option<Kept>) -> Option<(String, String, bool, bool, Option<String>)> {
        k.map(|k| (k.value, k.signal_id, k.uncertain, k.confirmed, k.conflict.map(|c| c.0)))
    }

    fn is(value: &str, signal: &str, uncertain: bool, confirmed: bool, conflict: Option<&str>) -> Option<(String, String, bool, bool, Option<String>)> {
        Some((value.into(), signal.into(), uncertain, confirmed, conflict.map(str::to_string)))
    }

    #[test]
    fn a_fact_without_a_source_says_what_the_others_say() {
        // Only the forgotten source spoke
        assert_eq!(short(without_source(&fact("15:00", "gone", false), &[])), None);
        // Its disagreement goes, and the fact is certain again
        let a = [said("a", None, 1, Some("15:00"))];
        assert_eq!(short(without_source(&fact("15:00", "a", false), &a)), is("15:00", "a", false, false, None));
        // Its value goes: the one it hid takes its place
        assert_eq!(short(without_source(&fact("16:00", "gone", false), &a)), is("15:00", "a", false, false, None));
        // Two others disagree with each other: still a question
        let two = [said("a", None, 1, Some("15:00")), said("b", None, 2, Some("17:00"))];
        assert_eq!(short(without_source(&fact("16:00", "gone", false), &two)), is("15:00", "a", true, false, Some("17:00")));
        assert_eq!(short(without_source(&fact("17:00", "gone", false), &two)), is("17:00", "b", true, false, Some("15:00")));
        // The same booking's newer notice wins over its older one
        let notices = [said("a", Some("ABC"), 1, Some("15:00")), said("b", Some("ABC"), 2, Some("17:00"))];
        assert_eq!(short(without_source(&fact("16:00", "gone", false), &notices)), is("17:00", "b", false, false, None));
        assert_eq!(short(without_source(&fact("17:00", "b", false), &notices)), is("17:00", "b", false, false, None));
    }

    #[test]
    fn what_the_person_settled_stays_settled() {
        let person = [said("a", None, 1, Some("15:00")), said("p", None, 2, None)];
        assert_eq!(short(without_source(&fact("16:30", "p", false), &person)), is("16:30", "p", false, true, None));
        let later = [said("p", None, 1, None), said("a", None, 2, Some("15:00"))];
        assert_eq!(short(without_source(&fact("16:30", "p", false), &later)), is("16:30", "p", true, false, Some("15:00")));
        // They said yes to a value another source gives too
        let a = [said("a", None, 1, Some("15:00"))];
        assert_eq!(short(without_source(&fact("15:00", "gone", true), &a)), is("15:00", "a", false, true, None));
        // They chose the forgotten source's value over this one: it comes back as a question
        assert_eq!(short(without_source(&fact("16:00", "gone", true), &a)), is("15:00", "a", true, false, None));
    }
}
