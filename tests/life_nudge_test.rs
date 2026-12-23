//! kwant Life nudges (spec autonomy/kwant-life/spec.md §5.4, §6, §11 row S10): the life loop's
//! tick on a moved clock. At most `quiet_max` non-critical pushes per local day, checked and
//! counted in one statement; only kwant's three critical reasons skip the budget and quiet hours,
//! with their own cap of 6; the local day and quiet hours are the person's (TIMEZONE_SETTING),
//! never the server's; leave-by is looked up again before the nudge and moves it when the drive
//! changed by 5 minutes or more, with one "Done quietly" line.
//!
//! The map lookup is a fake behind the runner's `LifeData` trait, and the push is a fake behind
//! `nudge::Push` (production sends through `continuity::notify_in`).

use async_trait::async_trait;
use chrono::{DateTime, Duration, NaiveDate, TimeZone, Utc};
use kwnt::db::life::AcceptOutcome;
use kwnt::db::life_geo::GeoCacheRow;
use kwnt::db::life_today::FactPick;
use kwnt::db::life_switch::LifeSettings;
use kwnt::db::{spaces::SpaceId, Database};
use kwnt::life::deps::{DataAnswer, DataAsk, Deps, LifeData};
use kwnt::life::moments::{Event, State};
use kwnt::life::nudge::{self, Push, Sent};
use kwnt::life::runner::{self, AfterYes, Prepared};
use serde_json::{json, Value};
use sqlx::sqlite::SqlitePoolOptions;
use sqlx::{Pool, Sqlite};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use tempfile::{tempdir, TempDir};

const BERLIN: &str = "Europe/Berlin";

async fn setup() -> (Database, Pool<Sqlite>, TempDir) {
    let tmp = tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect(&format!("sqlite://{}", tmp.path().join("kwnt.db").display()))
        .await
        .unwrap();
    db.set_setting("timezone", BERLIN).await.unwrap();
    (db, pool, tmp)
}

fn space() -> SpaceId {
    SpaceId::default_space()
}

/// Berlin wall-clock time on 2026-12-16 (UTC+1 in December).
fn at(h: u32, m: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 16, h, m, 0).unwrap() - Duration::hours(1)
}

async fn life_on(db: &Database, quiet_max: i64, geo_on: bool) {
    let s = LifeSettings { on: true, quiet_max, geo_on, ..Default::default() };
    db.set_life_settings(&space(), &s, &[]).await.unwrap();
    assert!(db.any_life_on());
}

async fn moment(pool: &Pool<Sqlite>, kind: &str, title: &str, state: &str, starts_at: DateTime<Utc>, state_at: DateTime<Utc>) -> String {
    let id = format!("lmom_{}", uuid::Uuid::new_v4().simple());
    sqlx::query(
        "INSERT INTO life_moments (id, space_id, kind, dedupe_key, title, starts_at, ends_at, tz, state, state_at, \
         playbook, playbook_version, accepted_by, accepted_at, created_at, updated_at) \
         VALUES (?, ?, ?, ?, ?, ?, NULL, ?, ?, ?, ?, 1, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(space().as_str())
    .bind(kind)
    .bind(&id)
    .bind(title)
    .bind(starts_at)
    .bind(BERLIN)
    .bind(state)
    .bind(state_at)
    .bind(kind)
    // Only the person's yes makes a Moment accepted (S1's trigger)
    .bind((state == "accepted").then_some("person"))
    .bind((state == "accepted").then_some(state_at))
    .bind(state_at)
    .bind(state_at)
    .execute(pool)
    .await
    .unwrap();
    id
}

/// The yes has run: the Moment is `done` with the yes still on it, as `runner::after_yes` leaves it.
async fn yes_ran(pool: &Pool<Sqlite>, id: &str) {
    sqlx::query("UPDATE life_moments SET state = 'done' WHERE id = ? AND accepted_at IS NOT NULL").bind(id).execute(pool).await.unwrap();
}

/// A source change, as S1's bump does it: a new version, the yes cleared, back to ready with
/// "What changed".
async fn source_moves(pool: &Pool<Sqlite>, id: &str, starts_at: DateTime<Utc>, when: DateTime<Utc>) {
    sqlx::query(
        "UPDATE life_moments SET version = version + 1, accepted_by = NULL, accepted_at = NULL, state = 'ready', \
         state_at = ?, changed = 1, starts_at = ? WHERE id = ?",
    )
    .bind(when)
    .bind(starts_at)
    .bind(id)
    .execute(pool)
    .await
    .unwrap();
}

async fn fact(pool: &Pool<Sqlite>, moment_id: &str, key: &str, value: &str) {
    sqlx::query(
        "INSERT INTO life_facts (id, space_id, moment_id, key, value, signal_id, quote, uncertain, confirmed) \
         VALUES (?, ?, ?, ?, ?, 'lsig_test', ?, 0, 0) \
         ON CONFLICT(moment_id, key) DO UPDATE SET value = excluded.value",
    )
    .bind(format!("lfact_{}", uuid::Uuid::new_v4().simple()))
    .bind(space().as_str())
    .bind(moment_id)
    .bind(key)
    .bind(value)
    .bind(value)
    .execute(pool)
    .await
    .unwrap();
}

/// A ready `data.route` step (`leave`): arrive by `arrive_by`, `minutes` to drive.
async fn route_step(pool: &Pool<Sqlite>, moment_id: &str, arrive_by: DateTime<Utc>, minutes: i64, fetched_at: DateTime<Utc>) {
    let result = json!({
        "type": "data", "value": {"minutes": minutes}, "fetched_at": fetched_at,
        "arrive_by": arrive_by, "leave_at": arrive_by - Duration::minutes(minutes),
    });
    sqlx::query(
        "INSERT INTO life_steps (id, space_id, moment_id, step_key, mode, state, result, updated_at) \
         VALUES (?, ?, ?, 'leave', 'auto', 'ready', ?, ?) \
         ON CONFLICT(moment_id, step_key) DO UPDATE SET result = excluded.result",
    )
    .bind(format!("lstep_{}", uuid::Uuid::new_v4().simple()))
    .bind(space().as_str())
    .bind(moment_id)
    .bind(result.to_string())
    .bind(fetched_at)
    .execute(pool)
    .await
    .unwrap();
}

/// What the person's yes on a `remind` step arms (S7): one reminder per `at` key, armed an hour
/// before it fires (after the yes, as the runner does).
async fn arm(db: &Database, moment_id: &str, at_key: &str, fire_at: DateTime<Utc>) {
    db.life_reminders_add(&space(), moment_id, "remind", "lrcpt_test", &[(at_key.to_string(), fire_at)], fire_at - Duration::hours(1))
        .await
        .unwrap();
}

#[derive(Default)]
struct Phone {
    got: Mutex<Vec<Sent>>,
}

#[async_trait]
impl Push for Phone {
    async fn push(&self, _: &SpaceId, sent: &Sent) {
        self.got.lock().unwrap().push(sent.clone());
    }
}

impl Phone {
    fn kinds(&self) -> Vec<&'static str> {
        self.got.lock().unwrap().iter().map(|s| s.kind).collect()
    }
    fn count(&self) -> usize {
        self.got.lock().unwrap().len()
    }
}

type RouteFn = Box<dyn Fn(&DataAsk) -> Result<DataAnswer, String> + Send + Sync>;

struct Map {
    answer: RouteFn,
    calls: AtomicU32,
}

#[async_trait]
impl LifeData for Map {
    async fn fetch(&self, _: &SpaceId, ask: &DataAsk) -> Result<DataAnswer, String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        (self.answer)(ask)
    }
}

/// A map that says the drive takes `minutes` now.
fn drive(minutes: i64) -> (Deps, Arc<Map>) {
    let map = Arc::new(Map {
        answer: Box::new(move |ask| match ask {
            DataAsk::Route { .. } => Ok(DataAnswer { value: json!({"minutes": minutes}), fetched_at: Utc::now(), ttl_secs: 600, credit: None }),
            _ => Err("only routes here".into()),
        }),
        calls: AtomicU32::new(0),
    });
    let mut deps = Deps::not_yet();
    deps.data = map.clone();
    (deps, map)
}

async fn rows(pool: &Pool<Sqlite>) -> Vec<(String, i64, String)> {
    sqlx::query_as("SELECT reason, critical, local_day FROM life_nudges ORDER BY sent_at, rowid").fetch_all(pool).await.unwrap()
}

async fn five_ready(pool: &Pool<Sqlite>, now: DateTime<Utc>) -> Vec<String> {
    let mut ids = Vec::new();
    for (i, title) in ["Dentist", "Lisbon", "Anna's birthday", "Car service", "Parents' evening"].iter().enumerate() {
        let state_at = now - Duration::minutes(50 - i as i64);
        ids.push(moment(pool, "appointment", title, "ready", now + Duration::days(3), state_at).await);
    }
    ids
}

// ---------------------------------------------------------------- the quiet budget (§6.1)

#[tokio::test]
async fn five_nudges_in_a_day_send_three() {
    let (db, pool, _tmp) = setup().await;
    life_on(&db, 3, false).await;
    let now = at(10, 0);
    five_ready(&pool, now).await;
    let phone = Phone::default();

    nudge::tick(&db, &Deps::not_yet(), &phone, now).await.unwrap();
    assert_eq!(phone.kinds(), vec!["life_ready"; 3]);
    let r = rows(&pool).await;
    assert_eq!(r.len(), 3);
    assert!(r.iter().all(|(reason, critical, day)| reason.starts_with("ready:") && *critical == 0 && day == "2026-12-16"), "{r:?}");

    // Later the same day: still three, and a nudge is never sent twice
    nudge::tick(&db, &Deps::not_yet(), &phone, now + Duration::hours(2)).await.unwrap();
    assert_eq!(phone.count(), 3);
    assert_eq!(db.life_nudges_used(&space(), NaiveDate::from_ymd_opt(2026, 12, 16).unwrap()).await.unwrap(), 3);
    // The push says where to look and quotes no source
    let first = phone.got.lock().unwrap()[0].clone();
    assert_eq!(first.title, "Dentist");
    assert_eq!(first.body, "Ready in Today");
}

#[tokio::test]
async fn quiet_max_zero_sends_none() {
    let (db, pool, _tmp) = setup().await;
    life_on(&db, 0, false).await;
    let now = at(10, 0);
    five_ready(&pool, now).await;
    let phone = Phone::default();
    nudge::tick(&db, &Deps::not_yet(), &phone, now).await.unwrap();
    assert_eq!(phone.count(), 0);
    assert!(rows(&pool).await.is_empty());
}

#[tokio::test]
async fn two_ticks_racing_for_the_third_slot_send_one() {
    let (db, pool, _tmp) = setup().await;
    life_on(&db, 3, false).await;
    let now = at(10, 0);
    let ids = five_ready(&pool, now).await;
    // Two already went out today
    for id in &ids[..2] {
        assert!(db.life_nudge_take(&space(), id, "ready:v1", false, NaiveDate::from_ymd_opt(2026, 12, 16).unwrap(), 3, now).await.unwrap());
    }
    let (a, b) = (Phone::default(), Phone::default());
    let deps = Deps::not_yet();
    let (ra, rb) = tokio::join!(nudge::tick(&db, &deps, &a, now), nudge::tick(&db, &deps, &b, now));
    ra.unwrap();
    rb.unwrap();
    assert_eq!(a.count() + b.count(), 1, "one statement checks and takes the slot");
    assert_eq!(db.life_nudges_used(&space(), NaiveDate::from_ymd_opt(2026, 12, 16).unwrap()).await.unwrap(), 3);
}

// ---------------------------------------------------------------- critical (§6.2)

/// Seven appointments today whose leave-by nudges are all due now: each leaves 1 to 7 minutes
/// from now (the nudge is 10 minutes before leaving, and one past its leave time is stale).
async fn seven_leaves(db: &Database, pool: &Pool<Sqlite>, now: DateTime<Utc>) {
    for i in 0..7 {
        let starts = now + Duration::minutes(36 + i);
        let id = moment(pool, "appointment", &format!("Visit {i}"), "accepted", starts, now - Duration::days(1)).await;
        fact(pool, &id, "place.address", "Hauptstr. 1, Berlin").await;
        let arrive_by = starts - Duration::minutes(10);
        route_step(pool, &id, arrive_by, 25, now - Duration::hours(3)).await;
        arm(db, &id, "leave", arrive_by - Duration::minutes(25)).await;
        yes_ran(pool, &id).await;
    }
}

#[tokio::test]
async fn critical_skips_the_budget_and_quiet_hours_and_the_seventh_is_held() {
    let (db, pool, _tmp) = setup().await;
    life_on(&db, 1, false).await;
    // 23:10 local: quiet hours, and the one non-critical slot is already taken
    let now = at(23, 10);
    let used = moment(&pool, "appointment", "Earlier", "ready", now + Duration::days(2), now - Duration::hours(5)).await;
    assert!(db.life_nudge_take(&space(), &used, "ready:v1", false, NaiveDate::from_ymd_opt(2026, 12, 16).unwrap(), 1, now).await.unwrap());
    seven_leaves(&db, &pool, now).await;
    let phone = Phone::default();

    nudge::tick(&db, &Deps::not_yet(), &phone, now).await.unwrap();
    assert_eq!(phone.kinds(), vec!["life_now"; 6], "the safety cap holds the 7th");
    let critical: Vec<_> = rows(&pool).await.into_iter().filter(|r| r.1 == 1).collect();
    assert_eq!(critical.len(), 6);
    assert!(critical.iter().all(|r| r.0.starts_with("leave:")), "{critical:?}");
    let body = phone.got.lock().unwrap()[0].body.clone();
    assert!(body.starts_with("Visit 0 ") && body.contains(" · leave by "), "{body}");

    // The next tick still holds it: six a day is the cap
    nudge::tick(&db, &Deps::not_yet(), &phone, now + Duration::minutes(1)).await.unwrap();
    assert_eq!(phone.count(), 6);
}

#[test]
fn only_three_reasons_are_critical() {
    use nudge::Critical;
    assert_eq!(Critical::ALL.len(), 3);
    assert_eq!(Critical::ALL.map(|c| c.code()), ["leave_by", "changed_today", "checkin_closing"]);
    assert_eq!(nudge::CRITICAL_MAX, 6);
}

#[tokio::test]
async fn a_playbook_cant_mark_a_nudge_critical() {
    // The checker refuses the flag anywhere in a pack
    let mut v: Value = serde_json::from_str(include_str!("../src/life/playbooks/birthday_theirs.json")).unwrap();
    v["steps"][0]["critical"] = json!(true);
    assert!(kwnt::life::playbook::validate(&v).is_err());

    // A birthday reminder armed at "leave" is still an ordinary nudge: the budget holds it
    let (db, pool, _tmp) = setup().await;
    life_on(&db, 1, false).await;
    let now = at(10, 0);
    let used = moment(&pool, "appointment", "Earlier", "ready", now + Duration::days(2), now - Duration::hours(1)).await;
    assert!(db.life_nudge_take(&space(), &used, "ready:v1", false, NaiveDate::from_ymd_opt(2026, 12, 16).unwrap(), 1, now).await.unwrap());
    let bday = moment(&pool, "birthday_theirs", "Anna's birthday", "accepted", now + Duration::days(9), now - Duration::days(1)).await;
    route_step(&pool, &bday, now + Duration::minutes(30), 20, now - Duration::hours(1)).await;
    arm(&db, &bday, "leave", now - Duration::minutes(1)).await;
    let phone = Phone::default();
    nudge::tick(&db, &Deps::not_yet(), &phone, now).await.unwrap();
    assert_eq!(phone.count(), 0);
    assert!(rows(&pool).await.iter().all(|r| r.1 == 0));
}

#[tokio::test]
async fn a_time_changed_today_is_critical_only_within_two_hours_and_a_held_change_isnt_lost() {
    let (db, pool, _tmp) = setup().await;
    life_on(&db, 0, false).await;
    let now = at(9, 0);
    let id = moment(&pool, "appointment", "Dentist", "accepted", at(15, 30), now - Duration::days(1)).await;
    let phone = Phone::default();
    // The first look only notes what it saw
    nudge::tick(&db, &Deps::not_yet(), &phone, now).await.unwrap();
    assert_eq!(phone.count(), 0);
    // The practice moves it to 16:00: 7 hours ahead is an ordinary nudge, and quiet_max 0 holds it
    sqlx::query("UPDATE life_moments SET starts_at = ? WHERE id = ?").bind(at(16, 0)).bind(&id).execute(&pool).await.unwrap();
    nudge::tick(&db, &Deps::not_yet(), &phone, now + Duration::minutes(1)).await.unwrap();
    assert_eq!(phone.count(), 0, "not critical 7 hours ahead");
    nudge::tick(&db, &Deps::not_yet(), &phone, at(13, 59)).await.unwrap();
    assert_eq!(phone.count(), 0, "2 h 1 min ahead: still not critical");
    // 1 h 50 ahead: critical, and the held change is still there to send
    nudge::tick(&db, &Deps::not_yet(), &phone, at(14, 10)).await.unwrap();
    assert_eq!(phone.kinds(), vec!["life_now"], "quiet_max 0 doesn't hold a critical nudge");
    assert!(phone.got.lock().unwrap()[0].body.contains("16:00"));
    assert_eq!(rows(&pool).await.iter().map(|r| r.1).collect::<Vec<_>>(), vec![1]);
    nudge::tick(&db, &Deps::not_yet(), &phone, at(14, 11)).await.unwrap();
    assert_eq!(phone.count(), 1, "sent once");
}

#[tokio::test]
async fn a_time_changed_later_today_is_an_ordinary_nudge_under_the_budget() {
    let (db, pool, _tmp) = setup().await;
    life_on(&db, 1, false).await;
    let now = at(9, 0);
    let id = moment(&pool, "appointment", "Dentist", "accepted", at(15, 30), now - Duration::days(1)).await;
    let phone = Phone::default();
    nudge::tick(&db, &Deps::not_yet(), &phone, now).await.unwrap();
    sqlx::query("UPDATE life_moments SET starts_at = ? WHERE id = ?").bind(at(16, 0)).bind(&id).execute(&pool).await.unwrap();
    nudge::tick(&db, &Deps::not_yet(), &phone, now + Duration::minutes(1)).await.unwrap();
    assert_eq!(phone.kinds(), vec!["life_now"]);
    assert_eq!(phone.got.lock().unwrap()[0].title, "Changed today");
    let r = rows(&pool).await;
    assert_eq!(r.len(), 1);
    assert!(r[0].0.starts_with("changed:") && r[0].1 == 0, "{r:?}");
}

#[tokio::test]
async fn a_check_in_closing_within_two_hours_is_critical() {
    let (db, pool, _tmp) = setup().await;
    life_on(&db, 0, false).await;
    let now = at(6, 0);
    let id = moment(&pool, "trip", "Lisbon", "accepted", at(9, 10), now - Duration::days(1)).await;
    fact(&pool, &id, "flight.out.checkin_closes", &at(8, 30).to_rfc3339()).await;
    let phone = Phone::default();
    // 2 h 30 before: not yet
    nudge::tick(&db, &Deps::not_yet(), &phone, now).await.unwrap();
    assert_eq!(phone.count(), 0);
    // 1 h 30 before, still in quiet hours (06:30 < 07:00): sent
    nudge::tick(&db, &Deps::not_yet(), &phone, at(7, 0) - Duration::minutes(30)).await.unwrap();
    assert_eq!(phone.kinds(), vec!["life_now"]);
    assert!(phone.got.lock().unwrap()[0].body.contains("08:30"));
}

// ---------------------------------------------------------------- quiet hours and the person's day

#[tokio::test]
async fn a_nudge_at_23_local_waits_until_07_and_counts_on_that_day() {
    let (db, pool, _tmp) = setup().await;
    life_on(&db, 3, false).await;
    let now = at(23, 0);
    moment(&pool, "appointment", "Dentist", "ready", now + Duration::days(2), now - Duration::minutes(5)).await;
    let phone = Phone::default();
    nudge::tick(&db, &Deps::not_yet(), &phone, now).await.unwrap();
    nudge::tick(&db, &Deps::not_yet(), &phone, now + Duration::hours(7) + Duration::minutes(59)).await.unwrap();
    assert_eq!(phone.count(), 0, "06:59 is still quiet");
    let seven = now + Duration::hours(8);
    nudge::tick(&db, &Deps::not_yet(), &phone, seven).await.unwrap();
    assert_eq!(phone.kinds(), vec!["life_ready"]);
    assert_eq!(rows(&pool).await, vec![(rows(&pool).await[0].0.clone(), 0, "2026-12-17".to_string())]);
    assert_eq!(db.life_nudges_used(&space(), NaiveDate::from_ymd_opt(2026, 12, 17).unwrap()).await.unwrap(), 1);
}

#[tokio::test]
async fn the_persons_berlin_day_is_used_whatever_the_servers_zone() {
    // The server sits in New York; the person lives in Berlin
    std::env::set_var("TZ", "America/New_York");
    let (db, pool, _tmp) = setup().await;
    life_on(&db, 3, false).await;
    // 00:30 Berlin on the 17th is 18:30 on the 16th in New York
    let now = at(0, 30) + Duration::days(1);
    // 00:30 is quiet hours in Berlin (it wouldn't be in New York): nothing yet
    moment(&pool, "appointment", "Dentist", "ready", now + Duration::days(2), now - Duration::minutes(5)).await;
    let phone = Phone::default();
    nudge::tick(&db, &Deps::not_yet(), &phone, now).await.unwrap();
    assert_eq!(phone.count(), 0);
    // A critical one goes out and is counted on the person's day, the 17th
    let trip = moment(&pool, "trip", "Lisbon", "accepted", now + Duration::hours(3), now - Duration::days(1)).await;
    fact(&pool, &trip, "flight.out.checkin_closes", &(now + Duration::hours(1)).to_rfc3339()).await;
    nudge::tick(&db, &Deps::not_yet(), &phone, now + Duration::minutes(1)).await.unwrap();
    assert_eq!(phone.kinds(), vec!["life_now"]);
    assert_eq!(rows(&pool).await.into_iter().map(|r| r.2).collect::<Vec<_>>(), vec!["2026-12-17".to_string()]);
}

// ---------------------------------------------------------------- leave-by (§6.3)

/// Dentist 15:30 local, arrive 10 min early (15:20), 25 min drive: leave 14:55, nudge at 14:45.
async fn dentist(db: &Database, pool: &Pool<Sqlite>) -> String {
    let id = moment(pool, "appointment", "Dentist", "accepted", at(15, 30), at(8, 0)).await;
    fact(pool, &id, "place.address", "Hauptstr. 1, Berlin").await;
    route_step(pool, &id, at(15, 20), 25, at(8, 0)).await;
    arm(db, &id, "leave", at(14, 55)).await;
    yes_ran(pool, &id).await;
    id
}

async fn leave_at(db: &Database, id: &str) -> DateTime<Utc> {
    let s = db.life_steps(&space(), id).await.unwrap().into_iter().find(|s| s.step_key == "leave").unwrap();
    let r: Value = serde_json::from_str(s.result.as_deref().unwrap()).unwrap();
    serde_json::from_value(r["leave_at"].clone()).unwrap()
}

async fn moved_lines(pool: &Pool<Sqlite>) -> Vec<String> {
    sqlx::query_scalar("SELECT summary FROM life_receipts WHERE action = 'leave.moved'").fetch_all(pool).await.unwrap()
}

#[tokio::test]
async fn leave_by_moved_6_minutes_moves_the_nudge_with_one_done_quietly_line() {
    let (db, pool, _tmp) = setup().await;
    life_on(&db, 3, true).await;
    let id = dentist(&db, &pool).await;
    let (deps, map) = drive(31);
    let phone = Phone::default();

    // 14:00 is T−90 min: looked up again, and the drive is 31 min now
    nudge::tick(&db, &deps, &phone, at(14, 0)).await.unwrap();
    assert_eq!(map.calls.load(Ordering::SeqCst), 1);
    assert_eq!(leave_at(&db, &id).await, at(14, 49));
    assert_eq!(db.life_reminders(&space(), &id).await.unwrap()[0].fire_at, at(14, 49));
    assert_eq!(moved_lines(&pool).await, vec!["Leave time moved to 14:49 (was 14:55)".to_string()]);
    assert_eq!(phone.count(), 0);
    // That lookup used up T−1d too: no second one a minute later
    nudge::tick(&db, &deps, &phone, at(14, 1)).await.unwrap();
    assert_eq!(map.calls.load(Ordering::SeqCst), 1);

    // 14:24 is T−(lead+15): looked up again, no change this time
    nudge::tick(&db, &deps, &phone, at(14, 24)).await.unwrap();
    assert_eq!(map.calls.load(Ordering::SeqCst), 2);
    // 14:38 isn't due yet (14:49 − 10 = 14:39)
    nudge::tick(&db, &deps, &phone, at(14, 38)).await.unwrap();
    assert_eq!(phone.count(), 0);
    nudge::tick(&db, &deps, &phone, at(14, 39)).await.unwrap();
    assert_eq!(phone.kinds(), vec!["life_now"]);
    assert_eq!(phone.got.lock().unwrap()[0].body, "Dentist 15:30 · leave by 14:49");
    assert_eq!(moved_lines(&pool).await.len(), 1, "one Done quietly line");
    assert!(db.life_reminders(&space(), &id).await.unwrap()[0].fired_at.is_some());
    // Each checkpoint looks once
    nudge::tick(&db, &deps, &phone, at(14, 40)).await.unwrap();
    assert_eq!(map.calls.load(Ordering::SeqCst), 2);
    assert_eq!(phone.count(), 1);
}

#[tokio::test]
async fn leave_by_moved_3_minutes_changes_nothing() {
    let (db, pool, _tmp) = setup().await;
    life_on(&db, 3, true).await;
    let id = dentist(&db, &pool).await;
    let (deps, map) = drive(28);
    let phone = Phone::default();
    nudge::tick(&db, &deps, &phone, at(14, 0)).await.unwrap();
    assert_eq!(map.calls.load(Ordering::SeqCst), 1);
    assert_eq!(leave_at(&db, &id).await, at(14, 55));
    assert_eq!(db.life_reminders(&space(), &id).await.unwrap()[0].fire_at, at(14, 55));
    assert!(moved_lines(&pool).await.is_empty());
    nudge::tick(&db, &deps, &phone, at(14, 45)).await.unwrap();
    assert_eq!(phone.got.lock().unwrap()[0].body, "Dentist 15:30 · leave by 14:55");
}

#[tokio::test]
async fn a_leave_time_moved_into_the_past_still_says_leave_now() {
    let (db, pool, _tmp) = setup().await;
    life_on(&db, 0, true).await;
    let id = dentist(&db, &pool).await;
    // At T−(lead+15), 14:30, the drive is 65 min (40 longer): leave 14:15, already past
    let (deps, map) = drive(65);
    let phone = Phone::default();
    nudge::tick(&db, &deps, &phone, at(14, 30)).await.unwrap();
    assert_eq!(map.calls.load(Ordering::SeqCst), 1);
    assert_eq!(leave_at(&db, &id).await, at(14, 15));
    assert_eq!(moved_lines(&pool).await, vec!["Leave time moved to 14:15 (was 14:55)".to_string()]);
    assert_eq!(phone.kinds(), vec!["life_now"], "one critical push, budget 0 or not");
    let got = phone.got.lock().unwrap()[0].clone();
    assert_eq!((got.title.as_str(), got.body.as_str()), ("Time to leave", "Dentist 15:30 · leave now"));
    assert_eq!(got.critical, Some(nudge::Critical::LeaveBy));
    nudge::tick(&db, &deps, &phone, at(14, 31)).await.unwrap();
    assert_eq!(phone.count(), 1);
}

#[tokio::test]
async fn a_leave_by_never_sent_before_the_start_is_dropped() {
    let (db, pool, _tmp) = setup().await;
    life_on(&db, 3, false).await;
    let id = dentist(&db, &pool).await;
    let phone = Phone::default();
    // The box was down from 14:40 until the Dentist started
    nudge::tick(&db, &Deps::not_yet(), &phone, at(15, 30)).await.unwrap();
    assert_eq!(phone.count(), 0);
    assert!(db.life_reminders(&space(), &id).await.unwrap()[0].fired_at.is_some());
}

#[tokio::test]
async fn a_reminder_from_a_yes_the_source_cleared_never_fires() {
    let (db, pool, _tmp) = setup().await;
    life_on(&db, 3, false).await;
    let id = dentist(&db, &pool).await;
    // 09:00: the practice moves it to 16:00
    source_moves(&pool, &id, at(16, 0), at(9, 0)).await;
    let phone = Phone::default();
    // 14:45 was the old send time: no "Time to leave" for 16:00 with a 14:55 leave
    nudge::tick(&db, &Deps::not_yet(), &phone, at(14, 45)).await.unwrap();
    assert!(phone.got.lock().unwrap().iter().all(|s| s.title != "Time to leave"), "{:?}", phone.got.lock().unwrap());
    let old = db.life_reminders(&space(), &id).await.unwrap();
    assert!(old.iter().all(|r| r.fired_at.is_some()), "{old:?}");

    // 14:50: the person says yes again, and a reminder is armed at the time for the new start
    route_step(&pool, &id, at(15, 50), 25, at(14, 50)).await;
    sqlx::query("UPDATE life_moments SET state = 'accepted', accepted_by = 'person', accepted_at = ?, state_at = ?, changed = 0 WHERE id = ?")
        .bind(at(14, 50))
        .bind(at(14, 50))
        .bind(&id)
        .execute(&pool)
        .await
        .unwrap();
    db.life_reminders_add(&space(), &id, "remind", "lrcpt_test2", &[("leave".to_string(), at(15, 25))], at(14, 50)).await.unwrap();
    nudge::tick(&db, &Deps::not_yet(), &phone, at(15, 15)).await.unwrap();
    let leaves: Vec<_> = phone.got.lock().unwrap().iter().filter(|s| s.title == "Time to leave").map(|s| s.body.clone()).collect();
    assert_eq!(leaves, vec!["Dentist 16:00 · leave by 15:25".to_string()]);
}

#[tokio::test]
async fn a_real_yes_still_gets_its_recheck_and_its_leave_by_push() {
    let (db, pool, _tmp) = setup().await;
    life_on(&db, 0, true).await;
    // The real path: prepare, the person's yes, the steps after it. Those stamp the real clock, so
    // this test starts from now
    let starts = DateTime::from_timestamp(Utc::now().timestamp(), 0).unwrap() + Duration::hours(3);
    let id = moment(&pool, "appointment", "Dentist", "noticed", starts, Utc::now()).await;
    fact(&pool, &id, "event.title", "Dentist").await;
    fact(&pool, &id, "start", &starts.to_rfc3339()).await;
    fact(&pool, &id, "place.address", "Hauptstr. 1, Berlin").await;
    let (deps, _) = drive(25);
    let out = runner::prepare(&db, &deps, &space(), &id, Utc::now()).await.unwrap();
    assert!(matches!(out, Prepared::Ready { .. }), "{out:?}");
    let v = db.life_moment(&space(), &id).await.unwrap().unwrap().version;
    assert_eq!(db.life_accept(&space(), &id, v).await.unwrap(), AcceptOutcome::Accepted);
    let out = runner::after_yes(&db, &deps, &space(), &id, Utc::now()).await.unwrap();
    assert!(matches!(out, AfterYes::Done { done: 1, .. }), "{out:?}");
    // Done hours before the appointment, with the leave reminder still to come
    assert_eq!(db.life_moment(&space(), &id).await.unwrap().unwrap().state(), Some(State::Done));
    let armed = db.life_reminders(&space(), &id).await.unwrap();
    assert_eq!(armed.iter().map(|r| (r.at_key.as_str(), r.fire_at)).collect::<Vec<_>>(), vec![("leave", starts - Duration::minutes(35))]);

    // T−90: the drive is 31 min now, and the reminder moves with it
    let (deps, map) = drive(31);
    let phone = Phone::default();
    nudge::tick(&db, &deps, &phone, starts - Duration::minutes(90)).await.unwrap();
    assert_eq!(map.calls.load(Ordering::SeqCst), 1);
    let r = db.life_reminders(&space(), &id).await.unwrap();
    assert_eq!((r[0].fire_at, r[0].fired_at), (starts - Duration::minutes(41), None));
    assert_eq!(phone.count(), 0);

    nudge::tick(&db, &deps, &phone, starts - Duration::minutes(50)).await.unwrap();
    let got = phone.got.lock().unwrap().clone();
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!((got[0].title.as_str(), got[0].critical), ("Time to leave", Some(nudge::Critical::LeaveBy)));
    assert!(got[0].body.contains(" · leave by "), "{got:?}");
}

#[tokio::test]
async fn doing_it_yourself_drops_the_reminders_still_to_come() {
    let (db, pool, _tmp) = setup().await;
    life_on(&db, 3, false).await;
    let id = moment(&pool, "appointment", "Dentist", "accepted", at(15, 30), at(8, 0)).await;
    arm(&db, &id, "leave", at(14, 55)).await;
    assert_eq!(db.life_apply(&space(), &id, Event::PersonDone).await.unwrap(), Ok(State::Done));
    assert!(db.life_reminders(&space(), &id).await.unwrap().is_empty());
    // Closed without a yes: nothing about it any more, not even check-in
    let trip = moment(&pool, "trip", "Lisbon", "ready", at(16, 0), at(8, 0)).await;
    fact(&pool, &trip, "flight.out.checkin_closes", &at(15, 30).to_rfc3339()).await;
    assert_eq!(db.life_apply(&space(), &trip, Event::PersonDone).await.unwrap(), Ok(State::Done));
    let phone = Phone::default();
    nudge::tick(&db, &Deps::not_yet(), &phone, at(14, 50)).await.unwrap();
    assert_eq!(phone.count(), 0);
}

#[tokio::test]
async fn a_source_change_after_the_yes_is_one_push_not_two() {
    let (db, pool, _tmp) = setup().await;
    life_on(&db, 3, false).await;
    let id = dentist(&db, &pool).await;
    let phone = Phone::default();
    nudge::tick(&db, &Deps::not_yet(), &phone, at(9, 0)).await.unwrap();
    assert_eq!(phone.count(), 0);
    source_moves(&pool, &id, at(16, 0), at(9, 0)).await;
    nudge::tick(&db, &Deps::not_yet(), &phone, at(9, 1)).await.unwrap();
    nudge::tick(&db, &Deps::not_yet(), &phone, at(9, 2)).await.unwrap();
    let titles: Vec<_> = phone.got.lock().unwrap().iter().map(|s| s.title.clone()).collect();
    assert_eq!(titles, vec!["Changed today".to_string()], "no \"Ready in Today\" for the same change");
}

#[tokio::test]
async fn a_detail_the_person_settled_isnt_announced_as_changed() {
    let (db, pool, _tmp) = setup().await;
    life_on(&db, 3, false).await;
    let id = moment(&pool, "trip", "Lisbon", "accepted", at(15, 30), at(8, 0)).await;
    fact(&pool, &id, "flight.out.gate", "B12").await;
    let phone = Phone::default();
    nudge::tick(&db, &Deps::not_yet(), &phone, at(9, 0)).await.unwrap();
    sqlx::query("UPDATE life_facts SET confirmed = 1 WHERE moment_id = ?").bind(&id).execute(&pool).await.unwrap();
    nudge::tick(&db, &Deps::not_yet(), &phone, at(9, 1)).await.unwrap();
    assert_eq!(phone.count(), 0, "{:?}", phone.got.lock().unwrap());
}

#[tokio::test]
async fn a_leave_time_worked_out_for_the_old_start_is_never_pushed() {
    let (db, pool, _tmp) = setup().await;
    life_on(&db, 0, true).await;
    // The real path again, so from the real now: prepared for `starts`, not accepted yet
    let starts = DateTime::from_timestamp(Utc::now().timestamp(), 0).unwrap() + Duration::hours(3);
    let id = moment(&pool, "appointment", "Dentist", "noticed", starts, Utc::now()).await;
    fact(&pool, &id, "event.title", "Dentist").await;
    fact(&pool, &id, "start", &starts.to_rfc3339()).await;
    fact(&pool, &id, "place.address", "Hauptstr. 1, Berlin").await;
    let (deps, map) = drive(25);
    let out = runner::prepare(&db, &deps, &space(), &id, Utc::now()).await.unwrap();
    assert!(matches!(out, Prepared::Ready { .. }), "{out:?}");
    // The practice moves it half an hour back, and then the person says yes for the first time
    source_moves(&pool, &id, starts + Duration::minutes(30), Utc::now()).await;
    let v = db.life_moment(&space(), &id).await.unwrap().unwrap().version;
    assert_eq!(db.life_accept(&space(), &id, v).await.unwrap(), AcceptOutcome::Accepted);
    runner::after_yes(&db, &deps, &space(), &id, Utc::now()).await.unwrap();

    let phone = Phone::default();
    let asked = map.calls.load(Ordering::SeqCst);
    // The old T−90 and the old send time (35 + 10 minutes before the old start)
    for before in [90, 45, 40] {
        nudge::tick(&db, &deps, &phone, starts - Duration::minutes(before)).await.unwrap();
    }
    let old = today_hm(starts - Duration::minutes(35));
    assert!(phone.got.lock().unwrap().iter().all(|s| !s.body.contains(&old)), "{:?}", phone.got.lock().unwrap());
    assert_eq!(map.calls.load(Ordering::SeqCst), asked, "no lookup for a start that no longer stands");
}

/// The time as a push shows it to the person.
fn today_hm(t: DateTime<Utc>) -> String {
    kwnt::life::today::hm(BERLIN, t)
}

#[tokio::test]
async fn a_trip_with_an_earlier_booking_still_gets_its_leave_by_for_the_flight() {
    let (db, pool, _tmp) = setup().await;
    life_on(&db, 0, false).await;
    // The trip starts with a 15:00 booking; the flight is at 18:00, 2 h early, 40 min to drive
    let id = moment(&pool, "trip", "Lisbon", "accepted", at(15, 0), at(8, 0)).await;
    fact(&pool, &id, "flight.out.departure", &at(18, 0).to_rfc3339()).await;
    fact(&pool, &id, "flight.out.departure_airport", "BER").await;
    route_step(&pool, &id, at(16, 0), 40, at(8, 0)).await;
    arm(&db, &id, "leave", at(15, 20)).await;
    yes_ran(&pool, &id).await;
    let phone = Phone::default();
    nudge::tick(&db, &Deps::not_yet(), &phone, at(15, 10)).await.unwrap();
    let got = phone.got.lock().unwrap().clone();
    assert_eq!(got.iter().map(|s| s.body.as_str()).collect::<Vec<_>>(), vec!["Lisbon 18:00 · leave by 15:20"]);
    assert_eq!(got[0].critical, Some(nudge::Critical::LeaveBy));
}

// ---------------------------------------------------------------- what changed, on a trip with two legs

#[tokio::test]
async fn a_change_to_todays_outbound_flight_is_announced_with_its_own_time_and_gate() {
    let (db, pool, _tmp) = setup().await;
    life_on(&db, 0, false).await;
    let id = moment(&pool, "trip", "Athens", "accepted", at(14, 0), at(8, 0)).await;
    fact(&pool, &id, "flight.out.departure", &at(14, 0).to_rfc3339()).await;
    fact(&pool, &id, "flight.out.gate", "A1").await;
    fact(&pool, &id, "flight.back.departure", "2026-12-23T19:05:00+02:00").await;
    fact(&pool, &id, "flight.back.gate", "C3").await;
    let phone = Phone::default();
    nudge::tick(&db, &Deps::not_yet(), &phone, at(13, 0)).await.unwrap();
    assert_eq!(phone.count(), 0);
    // Delayed: the trip's own start stays where it was
    fact(&pool, &id, "flight.out.departure", &at(14, 30).to_rfc3339()).await;
    nudge::tick(&db, &Deps::not_yet(), &phone, at(13, 1)).await.unwrap();
    nudge::tick(&db, &Deps::not_yet(), &phone, at(13, 2)).await.unwrap();
    let got = phone.got.lock().unwrap().clone();
    assert_eq!(got.iter().map(|s| s.body.as_str()).collect::<Vec<_>>(), vec!["Athens · now 14:30 · gate A1"]);
    assert_eq!(got[0].critical, Some(nudge::Critical::ChangedToday));
}

#[tokio::test]
async fn a_new_gate_on_the_return_day_is_announced_with_the_return_time_and_gate() {
    let (db, pool, _tmp) = setup().await;
    life_on(&db, 0, false).await;
    let out = at(14, 0) - Duration::days(6);
    let id = moment(&pool, "trip", "Athens", "accepted", out, out - Duration::days(1)).await;
    sqlx::query("UPDATE life_moments SET ends_at = ? WHERE id = ?").bind(at(20, 0)).bind(&id).execute(&pool).await.unwrap();
    fact(&pool, &id, "flight.out.departure", &out.to_rfc3339()).await;
    fact(&pool, &id, "flight.out.gate", "A1").await;
    // 19:05 in Athens is 18:05 in Berlin: the push says what the ticket and the airport say
    fact(&pool, &id, "flight.back.departure", "2026-12-16T19:05:00+02:00").await;
    fact(&pool, &id, "flight.back.gate", "C3").await;
    let phone = Phone::default();
    nudge::tick(&db, &Deps::not_yet(), &phone, at(16, 30)).await.unwrap();
    fact(&pool, &id, "flight.back.gate", "B7").await;
    nudge::tick(&db, &Deps::not_yet(), &phone, at(16, 31)).await.unwrap();
    let got = phone.got.lock().unwrap().clone();
    assert_eq!(got.iter().map(|s| s.body.as_str()).collect::<Vec<_>>(), vec!["Athens · now 19:05 · gate B7"]);
    assert_eq!(got[0].critical, Some(nudge::Critical::ChangedToday));
}

#[tokio::test]
async fn something_due_soon_that_moves_to_another_day_is_announced() {
    let (db, pool, _tmp) = setup().await;
    life_on(&db, 0, false).await;
    let id = dentist(&db, &pool).await;
    let phone = Phone::default();
    nudge::tick(&db, &Deps::not_yet(), &phone, at(14, 0)).await.unwrap();
    source_moves(&pool, &id, at(15, 30) + Duration::days(1), at(14, 5)).await;
    nudge::tick(&db, &Deps::not_yet(), &phone, at(14, 6)).await.unwrap();
    let got = phone.got.lock().unwrap().clone();
    assert_eq!(got.iter().map(|s| s.body.as_str()).collect::<Vec<_>>(), vec!["Dentist · now Dec 17, 15:30"]);
    assert_eq!(got[0].critical, Some(nudge::Critical::ChangedToday), "they may be about to leave");
}

/// A map lookup during which the source changes the gate.
struct GateMovesMeanwhile {
    pool: Pool<Sqlite>,
    id: String,
    starts_at: DateTime<Utc>,
}

#[async_trait]
impl LifeData for GateMovesMeanwhile {
    async fn fetch(&self, _: &SpaceId, _: &DataAsk) -> Result<DataAnswer, String> {
        fact(&self.pool, &self.id, "flight.out.gate", "B7").await;
        source_moves(&self.pool, &self.id, self.starts_at, at(12, 40)).await;
        Ok(DataAnswer { value: json!({"minutes": 25}), fetched_at: Utc::now(), ttl_secs: 600, credit: None })
    }
}

#[tokio::test]
async fn a_gate_that_changes_during_a_map_lookup_isnt_lost() {
    let (db, pool, _tmp) = setup().await;
    life_on(&db, 3, true).await;
    let id = moment(&pool, "trip", "Lisbon", "accepted", at(15, 30), at(8, 0)).await;
    fact(&pool, &id, "flight.out.departure", &at(15, 30).to_rfc3339()).await;
    fact(&pool, &id, "flight.out.departure_airport", "BER").await;
    fact(&pool, &id, "flight.out.gate", "A1").await;
    // At the airport 13:30, 25 min to drive: leave 13:05, the last look is at 12:40
    route_step(&pool, &id, at(13, 30), 25, at(8, 0)).await;
    arm(&db, &id, "leave", at(13, 5)).await;
    yes_ran(&pool, &id).await;
    let phone = Phone::default();
    nudge::tick(&db, &Deps::not_yet(), &phone, at(10, 0)).await.unwrap();
    assert_eq!(phone.count(), 0);
    let mut deps = Deps::not_yet();
    deps.data = Arc::new(GateMovesMeanwhile { pool: pool.clone(), id: id.clone(), starts_at: at(15, 30) });
    nudge::tick(&db, &deps, &phone, at(12, 40)).await.unwrap();
    nudge::tick(&db, &Deps::not_yet(), &phone, at(12, 41)).await.unwrap();
    let bodies: Vec<_> = phone.got.lock().unwrap().iter().map(|s| s.body.clone()).collect();
    assert_eq!(bodies, vec!["Lisbon · now 15:30 · gate B7".to_string()]);
}

#[tokio::test]
async fn the_persons_own_edit_isnt_announced_as_ready_again() {
    let (db, pool, _tmp) = setup().await;
    life_on(&db, 3, false).await;
    let now = at(10, 0);
    let id = moment(&pool, "appointment", "Dentist", "ready", now + Duration::days(3), now).await;
    fact(&pool, &id, "place.address", "Hauptstr. 1, Berlin").await;
    sqlx::query(
        "INSERT INTO life_signals (id, space_id, source_id, source_ref, kind, fields, source_label, parsed_by, observed_at, moment_id, created_at) \
         VALUES ('lsig_test', ?, 'test', 'test', 'mention', '{}', 'a test', 'person', ?, ?, ?)",
    )
    .bind(space().as_str())
    .bind(now)
    .bind(&id)
    .bind(now)
    .execute(&pool)
    .await
    .unwrap();
    let phone = Phone::default();
    nudge::tick(&db, &Deps::not_yet(), &phone, now).await.unwrap();
    assert_eq!(phone.kinds(), vec!["life_ready"]);
    let pick = db.life_fact_confirm(&space(), &id, "place.address", "Hauptstr. 2, Berlin").await.unwrap();
    assert_eq!(pick, FactPick::Changed(State::Ready));
    nudge::tick(&db, &Deps::not_yet(), &phone, now + Duration::minutes(1)).await.unwrap();
    assert_eq!(phone.count(), 1, "{:?}", phone.got.lock().unwrap());
    // And it took nothing from the day's budget
    assert_eq!(db.life_nudges_used(&space(), NaiveDate::from_ymd_opt(2026, 12, 16).unwrap()).await.unwrap(), 1);
}

#[tokio::test]
async fn pruning_a_moment_drops_its_reminders() {
    let (db, pool, _tmp) = setup().await;
    let now = at(10, 0);
    let old = moment(&pool, "appointment", "Long ago", "done", now - Duration::days(40), now - Duration::days(41)).await;
    db.life_reminders_add(&space(), &old, "remind", "lrcpt_test", &[("leave".to_string(), now - Duration::days(40))], now - Duration::days(41))
        .await
        .unwrap();
    db.life_prune(&space(), now).await.unwrap();
    assert!(db.life_reminders(&space(), &old).await.unwrap().is_empty());
}

#[tokio::test]
async fn with_map_lookups_off_leave_by_isnt_looked_up_again() {
    let (db, pool, _tmp) = setup().await;
    life_on(&db, 3, false).await;
    let id = dentist(&db, &pool).await;
    let (deps, map) = drive(40);
    nudge::tick(&db, &deps, &Phone::default(), at(14, 0)).await.unwrap();
    assert_eq!(map.calls.load(Ordering::SeqCst), 0);
    assert_eq!(leave_at(&db, &id).await, at(14, 55));
}

// ---------------------------------------------------------------- old map answers

/// Their keys hold addresses, so they go also once Life is off.
#[tokio::test]
async fn the_tick_removes_old_map_answers_with_life_on_and_off() {
    let (db, pool, _tmp) = setup().await;
    let now = at(14, 0);
    let (deps, _map) = drive(40);
    for on in [false, true] {
        if on {
            life_on(&db, 3, true).await;
        }
        for (key, days) in [("nominatim:old address", 8), ("nominatim:newer address", 6)] {
            let row = GeoCacheRow {
                provider: "nominatim".into(),
                body: "[]".into(),
                fetched_at: now - Duration::days(38),
                expires_at: now - Duration::days(days),
                last_modified: None,
                etag: None,
            };
            assert!(db.life_geo_cache_put(key, &row, db.life_forgets()).await.unwrap());
        }
        nudge::tick(&db, &deps, &Phone::default(), now).await.unwrap();
        let left: Vec<String> = sqlx::query_scalar("SELECT key FROM life_geo_cache").fetch_all(&pool).await.unwrap();
        assert_eq!(left, ["nominatim:newer address"], "Life on: {on}");
    }
}

// ---------------------------------------------------------------- Life off

#[tokio::test]
async fn with_life_off_the_tick_does_nothing() {
    let (db, pool, _tmp) = setup().await;
    let now = at(14, 0);
    five_ready(&pool, now).await;
    let id = dentist(&db, &pool).await;
    let (deps, map) = drive(40);
    let phone = Phone::default();
    assert!(!db.any_life_on());
    let report = nudge::tick(&db, &deps, &phone, at(14, 50)).await.unwrap();
    assert_eq!(report, nudge::TickReport::default());
    assert_eq!(phone.count(), 0);
    assert_eq!(map.calls.load(Ordering::SeqCst), 0);
    assert!(rows(&pool).await.is_empty());
    assert!(db.life_reminders(&space(), &id).await.unwrap()[0].fired_at.is_none());

    // Turned on, then off again: still nothing, data kept
    life_on(&db, 3, true).await;
    let s = LifeSettings { on: false, ..Default::default() };
    db.set_life_settings(&space(), &s, &[]).await.unwrap();
    nudge::tick(&db, &deps, &phone, at(14, 50)).await.unwrap();
    assert_eq!(phone.count(), 0);
    assert!(rows(&pool).await.is_empty());
}
