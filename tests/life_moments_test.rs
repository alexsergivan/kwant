//! kwant Life core (spec autonomy/kwant-life/spec.md §1.2–1.4, §13.3, Lin review R5b.1): the
//! Moment states, "one trip, many emails" matching, and the yes that only the person can give,
//! enforced by SQLite itself.

use chrono::{DateTime, Duration, TimeZone, Utc};
use kwnt::db::life::{AcceptOutcome, MomentHint, NewSignal, SignalField};
use kwnt::db::{spaces::SpaceId, Database};
use kwnt::life::moments::{next, Event, MomentKind, SignalKind, State};
use sqlx::sqlite::SqlitePoolOptions;
use sqlx::{Pool, Sqlite};
use std::collections::BTreeMap;
use tempfile::{tempdir, TempDir};

async fn setup() -> (Database, Pool<Sqlite>, TempDir) {
    let tmp = tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect(&format!("sqlite://{}", tmp.path().join("kwnt.db").display()))
        .await
        .unwrap();
    // The raw SQL rows below are written into this space
    assert_eq!(space().as_str(), "spc_default");
    (db, pool, tmp)
}

fn space() -> SpaceId {
    SpaceId::default_space()
}

fn at(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap()
}

fn field(value: &str, quote: &str) -> SignalField {
    SignalField { value: value.into(), quote: quote.into(), uncertain: false }
}

fn fields(pairs: &[(&str, &str)]) -> BTreeMap<String, SignalField> {
    pairs.iter().map(|(k, v)| (k.to_string(), field(v, &format!("{k}: {v}")))).collect()
}

fn hint(title: &str, subject: &str, start: DateTime<Utc>, end: Option<DateTime<Utc>>) -> MomentHint {
    MomentHint {
        title: title.into(),
        starts_at: start,
        ends_at: end,
        tz: "Europe/Berlin".into(),
        subject: Some(subject.into()),
        kind: None,
    }
}

/// A TAP Air Portugal mail: Berlin → Lisbon on May 3, reservation ABC123.
fn tap(source_ref: &str, departs: &str, observed: DateTime<Utc>, extra: &[(&str, &str)]) -> NewSignal {
    let mut f = fields(&[("flight.out.number", "TP 571"), ("flight.out.departs", departs)]);
    f.extend(fields(extra));
    NewSignal {
        source_id: "mail".into(),
        source_ref: source_ref.into(),
        kind: SignalKind::Flight,
        strong_key: Some("ABC123".into()),
        fields: f,
        source_label: "your TAP Air Portugal email".into(),
        parsed_by: "jsonld".into(),
        observed_at: observed,
        moment: hint("Lisbon", "Lisbon", at(2027, 5, 3, 5, 10), Some(at(2027, 5, 7, 18, 0))),
    }
}

fn hotel(source_ref: &str, city: &str, name: &str) -> NewSignal {
    NewSignal {
        source_id: "mail".into(),
        source_ref: source_ref.into(),
        kind: SignalKind::Lodging,
        strong_key: Some(format!("HOTEL-{name}")),
        fields: fields(&[("hotel.name", name)]),
        source_label: "your hotel email".into(),
        parsed_by: "jsonld".into(),
        observed_at: at(2026, 12, 13, 9, 0),
        moment: hint(city, city, at(2027, 5, 3, 14, 0), Some(at(2027, 5, 7, 10, 0))),
    }
}

fn dentist(source_id: &str, extra: &[(&str, &str)]) -> NewSignal {
    let mut f = fields(&[("place.name", "Dr. Example dental"), ("event.starts", "2027-01-12T15:00")]);
    f.extend(fields(extra));
    NewSignal {
        source_id: source_id.into(),
        source_ref: "uid-dentist-1".into(),
        kind: SignalKind::Appointment,
        strong_key: Some("uid-dentist-1".into()),
        fields: f,
        source_label: "your calendar".into(),
        parsed_by: "ics".into(),
        observed_at: at(2026, 12, 13, 9, 0),
        moment: hint("Dentist", "Example street 1", at(2027, 1, 12, 14, 0), Some(at(2027, 1, 12, 15, 0))),
    }
}

async fn count(pool: &Pool<Sqlite>, sql: &str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
}

/// A moment written straight into the table, as a bot or a buggy path could try to.
async fn raw_moment(pool: &Pool<Sqlite>, id: &str, state: &str, accepted_by: Option<&str>) -> Result<(), sqlx::Error> {
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO life_moments (id, space_id, kind, dedupe_key, title, starts_at, tz, state, state_at, \
         playbook, playbook_version, accepted_by, created_at, updated_at) \
         VALUES (?1, 'spc_default', 'trip', ?1, 't', ?2, 'Europe/Berlin', ?3, ?2, 'trip', 1, ?4, ?2, ?2)",
    )
    .bind(id)
    .bind(now)
    .bind(state)
    .bind(accepted_by)
    .execute(pool)
    .await
    .map(|_| ())
}

async fn raw_step(pool: &Pool<Sqlite>, id: &str, moment: &str, mode: &str, state: &str) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO life_steps (id, space_id, moment_id, step_key, mode, state, updated_at) \
         VALUES (?1, 'spc_default', ?2, ?1, ?3, ?4, ?5)",
    )
    .bind(id)
    .bind(moment)
    .bind(mode)
    .bind(state)
    .bind(Utc::now())
    .execute(pool)
    .await
    .map(|_| ())
}

/// noticed → preparing → ready, through the state machine.
async fn make_ready(db: &Database, id: &str) {
    assert_eq!(db.life_apply(&space(), id, Event::LeadReached).await.unwrap(), Ok(State::Preparing));
    assert_eq!(db.life_apply(&space(), id, Event::StepsSettled).await.unwrap(), Ok(State::Ready));
}

#[tokio::test]
async fn three_tap_emails_make_one_trip_at_version_2() {
    let (db, pool, _tmp) = setup().await;
    let booking = db
        .life_ingest_signal(&space(), tap("<b@tap>", "2027-05-03T07:10", at(2026, 12, 12, 9, 0), &[("flight.out.from", "BER")]))
        .await
        .unwrap();
    assert!(booking.created);
    assert_eq!(booking.version, Some(1));
    // The check-in reminder repeats facts the trip already has
    let checkin = db.life_ingest_signal(&space(), tap("<c@tap>", "2027-05-03T07:10", at(2026, 12, 13, 9, 0), &[])).await.unwrap();
    assert_eq!(checkin.moment_id, booking.moment_id);
    assert_eq!(checkin.version, Some(1), "nothing new, no new version");
    // The gate change moves the departure
    let change = db.life_ingest_signal(&space(), tap("<g@tap>", "2027-05-03T07:40", at(2026, 12, 14, 9, 0), &[])).await.unwrap();
    assert_eq!(change.moment_id, booking.moment_id);
    assert_eq!(change.version, Some(2));

    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_moments").await, 1);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_signals").await, 3);
    let id = booking.moment_id.unwrap();
    let m = db.life_moment(&space(), &id).await.unwrap().unwrap();
    assert_eq!(m.kind, "trip");
    assert_eq!(m.version, 2);
    let facts = db.life_facts(&space(), &id).await.unwrap();
    let departs = facts.iter().find(|f| f.key == "flight.out.departs").unwrap();
    assert_eq!(departs.value, "2027-05-03T07:40", "a change notice of the same booking wins");
    assert!(!departs.uncertain);
    assert!(departs.conflict.is_none());
    assert_eq!(departs.signal_id, change.signal_id, "the source chip is the gate change mail");
}

#[tokio::test]
async fn a_hotel_in_the_same_city_and_dates_joins_the_trip() {
    let (db, pool, _tmp) = setup().await;
    let flight = db.life_ingest_signal(&space(), tap("<b@tap>", "2027-05-03T07:10", at(2026, 12, 12, 9, 0), &[])).await.unwrap();
    let stay = db.life_ingest_signal(&space(), hotel("<h@hotel>", "lisbon ", "Casa Azul")).await.unwrap();
    assert_eq!(stay.moment_id, flight.moment_id);
    assert!(!stay.created);
    assert_eq!(stay.version, Some(2), "a new fact is a new version");
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_moments").await, 1);
    let facts = db.life_facts(&space(), &flight.moment_id.unwrap()).await.unwrap();
    assert!(facts.iter().any(|f| f.key == "hotel.name" && f.value == "Casa Azul"));
}

#[tokio::test]
async fn a_different_city_starts_a_new_trip() {
    let (db, pool, _tmp) = setup().await;
    let flight = db.life_ingest_signal(&space(), tap("<b@tap>", "2027-05-03T07:10", at(2026, 12, 12, 9, 0), &[])).await.unwrap();
    let porto = db.life_ingest_signal(&space(), hotel("<h@hotel>", "Porto", "Casa Norte")).await.unwrap();
    assert!(porto.created);
    assert_ne!(porto.moment_id, flight.moment_id);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_moments WHERE kind = 'trip'").await, 2);
    // A Lisbon stay a month later is another trip too
    let mut later = hotel("<h2@hotel>", "Lisbon", "Casa Tarde");
    later.moment.starts_at = at(2027, 6, 10, 14, 0);
    later.moment.ends_at = Some(at(2027, 6, 12, 10, 0));
    assert!(db.life_ingest_signal(&space(), later).await.unwrap().created);
}

#[tokio::test]
async fn two_calendars_with_one_uid_make_one_appointment() {
    let (db, pool, _tmp) = setup().await;
    let a = db.life_ingest_signal(&space(), dentist("cal-home", &[])).await.unwrap();
    let b = db.life_ingest_signal(&space(), dentist("cal-work", &[])).await.unwrap();
    assert!(a.created);
    assert!(!b.created);
    assert_eq!(a.moment_id, b.moment_id);
    assert_eq!(b.version, Some(1));
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_moments WHERE kind = 'appointment'").await, 1);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_signals").await, 2);
}

#[tokio::test]
async fn a_resync_changes_nothing() {
    let (db, pool, _tmp) = setup().await;
    let first = db.life_ingest_signal(&space(), dentist("cal-home", &[])).await.unwrap();
    let again = db.life_ingest_signal(&space(), dentist("cal-home", &[])).await.unwrap();
    assert_eq!(again.signal_id, first.signal_id);
    assert_eq!(again.moment_id, first.moment_id);
    assert!(!again.created);
    assert!(!again.changed);
    assert_eq!(again.version, Some(1));
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_signals").await, 1);
    // The same event, moved in the calendar: same signal row, a new version
    let moved = db.life_ingest_signal(&space(), dentist("cal-home", &[("event.starts", "2027-01-12T16:00")])).await.unwrap();
    assert_eq!(moved.signal_id, first.signal_id);
    assert_eq!(moved.version, Some(2));
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_signals").await, 1);
}

#[tokio::test]
async fn accepted_without_the_person_is_refused_by_sqlite() {
    let (_db, pool, _tmp) = setup().await;
    for state in ["accepted", "doing"] {
        assert!(raw_moment(&pool, &format!("a-{state}"), state, None).await.is_err(), "insert {state} with no one");
        assert!(raw_moment(&pool, &format!("b-{state}"), state, Some("bot")).await.is_err(), "insert {state} by a bot");
    }
    raw_moment(&pool, "m1", "ready", None).await.unwrap();
    for sql in [
        "UPDATE life_moments SET state = 'accepted' WHERE id = 'm1'",
        "UPDATE life_moments SET state = 'accepted', accepted_by = 'routine' WHERE id = 'm1'",
        "UPDATE life_moments SET state = 'doing' WHERE id = 'm1'",
    ] {
        assert!(sqlx::query(sql).execute(&pool).await.is_err(), "{sql}");
    }
    // The person's yes, then a bot trying to take it over, is refused too
    raw_moment(&pool, "m2", "accepted", Some("person")).await.unwrap();
    assert!(sqlx::query("UPDATE life_moments SET accepted_by = 'bot' WHERE id = 'm2'").execute(&pool).await.is_err());
    assert!(sqlx::query("UPDATE life_moments SET accepted_by = NULL WHERE id = 'm2'").execute(&pool).await.is_err());
    let state: String = sqlx::query_scalar("SELECT state FROM life_moments WHERE id = 'm1'").fetch_one(&pool).await.unwrap();
    assert_eq!(state, "ready");
}

#[tokio::test]
async fn ready_to_doing_jump_is_refused() {
    let (db, pool, _tmp) = setup().await;
    raw_moment(&pool, "m1", "ready", None).await.unwrap();
    // Even with the person's name on it, doing comes only after accepted
    assert!(sqlx::query("UPDATE life_moments SET state = 'doing', accepted_by = 'person' WHERE id = 'm1'")
        .execute(&pool)
        .await
        .is_err());
    assert!(raw_moment(&pool, "m2", "doing", Some("person")).await.is_err(), "nothing starts as doing");
    // And the state machine refuses it as well
    let m = db.life_ingest_signal(&space(), dentist("cal-home", &[])).await.unwrap().moment_id.unwrap();
    make_ready(&db, &m).await;
    assert!(db.life_apply(&space(), &m, Event::AfterYesStarted).await.unwrap().is_err());
    assert!(db.life_apply(&space(), &m, Event::Accept).await.unwrap().is_err(), "only life_accept says yes");
    assert_eq!(db.life_moment(&space(), &m).await.unwrap().unwrap().state, "ready");
}

#[tokio::test]
async fn a_version_bump_clears_a_stale_yes() {
    let (db, pool, _tmp) = setup().await;
    let m = db
        .life_ingest_signal(&space(), tap("<b@tap>", "2027-05-03T07:10", at(2026, 12, 12, 9, 0), &[]))
        .await
        .unwrap()
        .moment_id
        .unwrap();
    make_ready(&db, &m).await;
    assert_eq!(db.life_accept(&space(), &m, 1).await.unwrap(), AcceptOutcome::Accepted);
    assert_eq!(db.life_apply(&space(), &m, Event::AfterYesStarted).await.unwrap(), Ok(State::Doing));
    // The gate change arrives after the yes
    let change = db.life_ingest_signal(&space(), tap("<g@tap>", "2027-05-03T07:40", at(2026, 12, 14, 9, 0), &[])).await.unwrap();
    assert_eq!(change.version, Some(2));
    let after = db.life_moment(&space(), &m).await.unwrap().unwrap();
    assert_eq!(after.state, "ready");
    assert!(after.changed);
    assert_eq!(after.accepted_by, None);
    assert_eq!(after.accepted_at, None);
    // A bump that keeps the yes is refused by SQLite
    assert_eq!(db.life_accept(&space(), &m, 2).await.unwrap(), AcceptOutcome::Accepted);
    assert!(sqlx::query(&format!("UPDATE life_moments SET version = version + 1 WHERE id = '{m}'")).execute(&pool).await.is_err());
}

#[tokio::test]
async fn an_ask_step_cannot_run_before_the_yes() {
    let (db, pool, _tmp) = setup().await;
    let m = db.life_ingest_signal(&space(), dentist("cal-home", &[])).await.unwrap().moment_id.unwrap();
    raw_step(&pool, "calendar.add", &m, "ask", "ready").await.unwrap();
    raw_step(&pool, "weather", &m, "auto", "ready").await.unwrap();
    assert!(raw_step(&pool, "reminder.arm", &m, "ask", "done").await.is_err(), "insert as done before the yes");
    assert!(raw_step(&pool, "reminder.arm2", &m, "ask", "doing").await.is_err(), "insert as doing before the yes");
    for sql in [
        "UPDATE life_steps SET state = 'doing' WHERE id = 'calendar.add'",
        "UPDATE life_steps SET state = 'done' WHERE id = 'calendar.add'",
        "UPDATE life_steps SET mode = 'auto' WHERE id = 'calendar.add'",
    ] {
        assert!(sqlx::query(sql).execute(&pool).await.is_err(), "{sql}");
    }
    // Auto steps prepare without a yes
    sqlx::query("UPDATE life_steps SET state = 'done' WHERE id = 'weather'").execute(&pool).await.unwrap();
    make_ready(&db, &m).await;
    assert_eq!(db.life_accept(&space(), &m, 1).await.unwrap(), AcceptOutcome::Accepted);
    sqlx::query("UPDATE life_steps SET state = 'doing' WHERE id = 'calendar.add'").execute(&pool).await.unwrap();
    sqlx::query("UPDATE life_steps SET state = 'done' WHERE id = 'calendar.add'").execute(&pool).await.unwrap();
    // A step filed under another space can't borrow this space's yes
    let other = sqlx::query(
        "INSERT INTO life_steps (id, space_id, moment_id, step_key, mode, state, updated_at) \
         VALUES ('x-space', 'spc_other', ?1, 'calendar.other', 'ask', 'doing', ?2)",
    )
    .bind(&m)
    .bind(Utc::now())
    .execute(&pool)
    .await;
    let err = other.expect_err("another space's step").to_string();
    assert!(err.contains("an ask step runs only after the yes"), "{err}");
}

#[tokio::test]
async fn a_left_out_step_never_moves() {
    let (db, pool, _tmp) = setup().await;
    let m = db.life_ingest_signal(&space(), dentist("cal-home", &[])).await.unwrap().moment_id.unwrap();
    raw_step(&pool, "calendar.add", &m, "ask", "left_out").await.unwrap();
    make_ready(&db, &m).await;
    assert_eq!(db.life_accept(&space(), &m, 1).await.unwrap(), AcceptOutcome::Accepted);
    for state in ["pending", "ready", "doing", "done"] {
        let sql = format!("UPDATE life_steps SET state = '{state}' WHERE id = 'calendar.add'");
        assert!(sqlx::query(&sql).execute(&pool).await.is_err(), "left_out → {state}");
    }
}

#[tokio::test]
async fn accept_with_a_stale_version_is_refused() {
    let (db, _pool, _tmp) = setup().await;
    let m = db.life_ingest_signal(&space(), dentist("cal-home", &[])).await.unwrap().moment_id.unwrap();
    assert_eq!(db.life_accept(&space(), &m, 1).await.unwrap(), AcceptOutcome::Refused(State::Noticed));
    make_ready(&db, &m).await;
    db.life_ingest_signal(&space(), dentist("cal-home", &[("event.starts", "2027-01-12T16:00")])).await.unwrap();
    assert_eq!(db.life_accept(&space(), &m, 1).await.unwrap(), AcceptOutcome::Stale { current: 2 });
    assert_eq!(db.life_moment(&space(), &m).await.unwrap().unwrap().state, "ready");
    assert_eq!(db.life_accept(&space(), &m, 2).await.unwrap(), AcceptOutcome::Accepted);
    assert_eq!(db.life_accept(&space(), "no-such-moment", 1).await.unwrap(), AcceptOutcome::Missing);
    // Another space can't say yes to this one's moment
    assert_eq!(db.life_accept(&SpaceId::new("other"), &m, 2).await.unwrap(), AcceptOutcome::Missing);
}

#[tokio::test]
async fn never_for_this_kind_creates_nothing() {
    let (db, pool, _tmp) = setup().await;
    let m = db.life_ingest_signal(&space(), hotel("<h@hotel>", "Lisbon", "Casa Azul")).await.unwrap().moment_id.unwrap();
    assert_eq!(db.life_apply(&space(), &m, Event::NeverForKind).await.unwrap(), Ok(State::Never));
    let porto = db.life_ingest_signal(&space(), hotel("<h2@hotel>", "Porto", "Casa Norte")).await.unwrap();
    assert_eq!(porto.moment_id, None);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_moments").await, 1);
    assert_eq!(count(&pool, "SELECT never FROM life_kind_prefs WHERE kind = 'trip'").await, 1);
    // Other kinds still come
    assert!(db.life_ingest_signal(&space(), dentist("cal-home", &[])).await.unwrap().created);
}

#[tokio::test]
async fn a_cancel_signal_makes_the_moment_gone() {
    let (db, _pool, _tmp) = setup().await;
    let trip = db
        .life_ingest_signal(&space(), tap("<b@tap>", "2027-05-03T07:10", at(2026, 12, 12, 9, 0), &[]))
        .await
        .unwrap()
        .moment_id
        .unwrap();
    let mut cancel = tap("<x@tap>", "2027-05-03T07:10", at(2026, 12, 14, 9, 0), &[]);
    cancel.kind = SignalKind::Cancel;
    assert_eq!(db.life_ingest_signal(&space(), cancel).await.unwrap().moment_id.as_deref(), Some(trip.as_str()));
    assert_eq!(db.life_moment(&space(), &trip).await.unwrap().unwrap().state, "gone");
    // An ICS event with STATUS:CANCELLED, same UID
    let appt = db.life_ingest_signal(&space(), dentist("cal-home", &[])).await.unwrap().moment_id.unwrap();
    let mut cancelled = dentist("cal-home", &[("event.status", "CANCELLED")]);
    cancelled.source_ref = "uid-dentist-1#2".into();
    db.life_ingest_signal(&space(), cancelled).await.unwrap();
    assert_eq!(db.life_moment(&space(), &appt).await.unwrap().unwrap().state, "gone");
}

/// The §1.3 table (and §13.3's Done), written out on its own so `next` is checked against the spec.
fn expected(from: State, event: &Event) -> Option<State> {
    use State::*;
    let non_terminal = !matches!(from, Done | Never | Gone);
    match event {
        Event::LeadReached => (from == Noticed).then_some(Preparing),
        Event::StepsSettled => (from == Preparing).then_some(Ready),
        Event::Accept => (from == Ready).then_some(Accepted),
        Event::Change => (from == Ready).then_some(Preparing),
        Event::NotNow { .. } => matches!(from, Ready | Noticed).then_some(Snoozed),
        Event::SnoozeEnded { prepped } => (from == Snoozed).then_some(if *prepped { Ready } else { Noticed }),
        Event::NeverForKind => non_terminal.then_some(Never),
        Event::AfterYesStarted => (from == Accepted).then_some(Doing),
        Event::AfterYesFinished => (from == Doing).then_some(Done),
        Event::FactChanged => match from {
            Accepted | Doing | Done => Some(Ready),
            Noticed | Preparing | Ready | Snoozed => Some(from),
            Never | Gone => None,
        },
        Event::Cancelled | Event::Ended => (from != Gone).then_some(Gone),
        Event::PersonDone => matches!(from, Ready | Snoozed | Accepted | Doing).then_some(Done),
    }
}

#[test]
fn next_covers_every_state_and_event() {
    let until = Utc::now() + Duration::days(1);
    let events = [
        Event::LeadReached,
        Event::StepsSettled,
        Event::Accept,
        Event::Change,
        Event::NotNow { until },
        Event::SnoozeEnded { prepped: true },
        Event::SnoozeEnded { prepped: false },
        Event::NeverForKind,
        Event::AfterYesStarted,
        Event::AfterYesFinished,
        Event::FactChanged,
        Event::Cancelled,
        Event::Ended,
        Event::PersonDone,
    ];
    assert_eq!(State::ALL.len(), 9);
    let mut pairs = 0;
    for from in State::ALL {
        assert_eq!(State::parse(from.as_str()), Some(from));
        for event in &events {
            assert_eq!(next(from, event).ok(), expected(from, event), "{from:?} + {event:?}");
            pairs += 1;
        }
    }
    assert_eq!(pairs, 9 * 14);
    for kind in MomentKind::ALL {
        assert_eq!(MomentKind::parse(kind.as_str()), Some(kind));
    }
    assert_eq!(MomentKind::ALL.len(), 7);
}

#[test]
fn only_the_accept_writes_person() {
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    walk(&src, &mut files);
    let mut writes = Vec::new();
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        for (i, line) in lines.iter().enumerate() {
            if !line.contains("accepted_by") {
                continue;
            }
            let squeezed: String = line.chars().filter(|c| !c.is_whitespace()).collect();
            if squeezed.contains("accepted_by='person'") || squeezed.contains("accepted_by=\"person\"") || line.contains("\"person\"") {
                let func = lines[..i].iter().rev().find(|l| l.contains("fn ")).map(|l| l.trim().to_string()).unwrap_or_default();
                writes.push((file.strip_prefix(&src).unwrap().display().to_string(), func));
            }
        }
    }
    assert_eq!(writes.len(), 1, "the person's yes is written in one place: {writes:?}");
    assert_eq!(writes[0].0, "db/life.rs");
    assert!(writes[0].1.contains("fn life_accept("), "{writes:?}");
}

#[tokio::test]
async fn prune_drops_old_moments_and_keeps_receipts_180_days() {
    let (db, pool, _tmp) = setup().await;
    let now = kwnt::clock::now();
    let mut old = hotel("<old@hotel>", "Rome", "Casa Vecchia");
    old.moment.starts_at = now - Duration::days(45);
    old.moment.ends_at = Some(now - Duration::days(40));
    let old = db.life_ingest_signal(&space(), old).await.unwrap().moment_id.unwrap();
    let mut recent = hotel("<new@hotel>", "Lisbon", "Casa Azul");
    recent.moment.starts_at = now - Duration::days(20);
    recent.moment.ends_at = Some(now - Duration::days(15));
    let recent = db.life_ingest_signal(&space(), recent).await.unwrap().moment_id.unwrap();
    raw_step(&pool, "weather", &old, "auto", "ready").await.unwrap();
    for (id, days) in [("r-200", 200), ("r-100", 100)] {
        sqlx::query(
            "INSERT INTO life_receipts (id, space_id, moment_id, step_key, action, summary, detail, undo, created_at) \
             VALUES (?1, 'spc_default', ?2, 'calendar.add', 'calendar.add', 's', '{}', 'undoable', ?3)",
        )
        .bind(id)
        .bind(&old)
        .bind(now - Duration::days(days))
        .execute(&pool)
        .await
        .unwrap();
    }
    db.life_prune(&space(), now).await.unwrap();
    assert!(db.life_moment(&space(), &old).await.unwrap().is_none());
    assert!(db.life_moment(&space(), &recent).await.unwrap().is_some());
    let left = |sql: &'static str| {
        let pool = pool.clone();
        let old = old.clone();
        async move { sqlx::query_scalar::<_, i64>(sql).bind(old).fetch_one(&pool).await.unwrap() }
    };
    assert_eq!(left("SELECT COUNT(*) FROM life_facts WHERE moment_id = ?").await, 0);
    assert_eq!(left("SELECT COUNT(*) FROM life_steps WHERE moment_id = ?").await, 0);
    assert_eq!(left("SELECT COUNT(*) FROM life_signals WHERE moment_id = ?").await, 0);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_receipts WHERE id = 'r-100'").await, 1);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_receipts WHERE id = 'r-200'").await, 0);
}

/// Runs `work` while another connection is writing, and lets go once `work` answers or has waited
/// a while. Work that reads before it writes has to wait for the lock; SQLite's own wait doesn't
/// cover it.
async fn while_another_writes<T>(pool: &Pool<Sqlite>, work: impl std::future::Future<Output = T>) -> T {
    let other = pool.begin_with("BEGIN IMMEDIATE").await.unwrap();
    tokio::pin!(work);
    let early = tokio::select! {
        out = &mut work => Some(out),
        _ = tokio::time::sleep(std::time::Duration::from_millis(1500)) => None,
    };
    other.rollback().await.unwrap();
    match early {
        Some(out) => out,
        None => work.await,
    }
}

#[tokio::test]
async fn a_move_waits_for_another_write() {
    let (db, pool, _tmp) = setup().await;
    let m = db.life_ingest_signal(&space(), dentist("cal-home", &[])).await.unwrap().moment_id.unwrap();
    let moved = while_another_writes(&pool, db.life_apply(&space(), &m, Event::LeadReached)).await;
    assert_eq!(moved.expect("a move while something else writes"), Ok(State::Preparing));
}

#[tokio::test]
async fn a_new_signal_waits_for_another_write() {
    let (db, pool, _tmp) = setup().await;
    let got = while_another_writes(&pool, db.life_ingest_signal(&space(), dentist("cal-home", &[]))).await;
    assert!(got.expect("a signal while something else writes").created);
}

#[tokio::test]
async fn prune_waits_for_another_write() {
    let (db, pool, _tmp) = setup().await;
    let now = kwnt::clock::now();
    let mut old = hotel("<old@hotel>", "Rome", "Casa Vecchia");
    old.moment.starts_at = now - Duration::days(45);
    old.moment.ends_at = Some(now - Duration::days(40));
    db.life_ingest_signal(&space(), old).await.unwrap();
    let pruned = while_another_writes(&pool, db.life_prune(&space(), now)).await;
    assert_eq!(pruned.expect("a prune while something else writes").moments, 1);
}

#[tokio::test]
async fn a_fact_without_a_quote_is_refused() {
    let (db, pool, _tmp) = setup().await;
    let ing = db.life_ingest_signal(&space(), dentist("cal-home", &[])).await.unwrap();
    let m = ing.moment_id.unwrap();
    let insert = |quote: Option<&'static str>, signal: Option<String>| {
        let pool = pool.clone();
        let m = m.clone();
        async move {
            sqlx::query(
                "INSERT INTO life_facts (id, space_id, moment_id, key, value, signal_id, quote, uncertain, confirmed) \
                 VALUES (?1, 'spc_default', ?2, ?1, 'v', ?3, ?4, 0, 0)",
            )
            .bind(format!("k-{}", uuid_like()))
            .bind(m)
            .bind(signal)
            .bind(quote)
            .execute(&pool)
            .await
        }
    };
    assert!(insert(Some(""), Some(ing.signal_id.clone())).await.is_err(), "empty quote");
    assert!(insert(None, Some(ing.signal_id.clone())).await.is_err(), "no quote");
    assert!(insert(Some("q"), None).await.is_err(), "no source");
    insert(Some("q"), Some(ing.signal_id.clone())).await.unwrap();
    // A signal field with no quote never becomes a fact
    let mut quoteless = dentist("cal-home", &[]);
    quoteless.source_ref = "uid-dentist-1#q".into();
    quoteless.fields.insert("place.phone".into(), SignalField { value: "123".into(), quote: " ".into(), uncertain: false });
    db.life_ingest_signal(&space(), quoteless).await.unwrap();
    assert!(!db.life_facts(&space(), &m).await.unwrap().iter().any(|f| f.key == "place.phone"));
}

fn uuid_like() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
}
