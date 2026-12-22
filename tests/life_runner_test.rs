//! kwant Life prep runner (spec autonomy/kwant-life/spec.md §4, §6, §11 row S7, Lin review):
//! prepare runs the auto steps in the server and never shows a guess, nothing reaches outside
//! kwant before the person's yes, after-yes steps write receipts, Undo and Undo all reverse them,
//! and the calendar file is safe.
//!
//! The map/weather lookups (S8), the reader (S5, Lin's final `LifeReader` contract) and pockets
//! are fakes behind the runner's traits. A failed model step waits 1 min, 10 min, then hourly
//! before a background pass calls the reader again; a note or draft is exactly one idea item.

use async_trait::async_trait;
use chrono::{DateTime, Duration, NaiveTime, Utc};
use kwnt::db::life::AcceptOutcome;
use kwnt::db::{spaces::SpaceId, Database};
use kwnt::life::deps::{
    Ask, DataAnswer, DataAsk, Deps, GenItem, GenShape, LifeData, LifePockets, LifeReader, PocketMade, ReadError, ReadOutput, ReadRequest, Started,
};
use kwnt::life::moments::{Event, State};
use kwnt::life::runner::{self, AfterYes, Prepared, Settled, Undo, COULDNT};
use serde_json::{json, Value};
use sqlx::sqlite::SqlitePoolOptions;
use sqlx::{Pool, Sqlite};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use tempfile::{tempdir, TempDir};

async fn setup() -> (Database, Pool<Sqlite>, TempDir) {
    let tmp = tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect(&format!("sqlite://{}", tmp.path().join("kwnt.db").display()))
        .await
        .unwrap();
    (db, pool, tmp)
}

fn space() -> SpaceId {
    SpaceId::default_space()
}

async fn moment(pool: &Pool<Sqlite>, kind: &str, title: &str, starts_at: DateTime<Utc>, ends_at: Option<DateTime<Utc>>) -> String {
    let id = format!("lmom_{}", uuid::Uuid::new_v4().simple());
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO life_moments (id, space_id, kind, dedupe_key, title, starts_at, ends_at, tz, state, state_at, \
         playbook, playbook_version, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, 'Europe/Berlin', 'noticed', ?, ?, 1, ?, ?)",
    )
    .bind(&id)
    .bind(space().as_str())
    .bind(kind)
    .bind(&id)
    .bind(title)
    .bind(starts_at)
    .bind(ends_at)
    .bind(now)
    .bind(kind)
    .bind(now)
    .bind(now)
    .execute(pool)
    .await
    .unwrap();
    id
}

async fn fact(pool: &Pool<Sqlite>, moment_id: &str, key: &str, value: &str, quote: &str) {
    sqlx::query(
        "INSERT INTO life_facts (id, space_id, moment_id, key, value, signal_id, quote, uncertain, confirmed) \
         VALUES (?, ?, ?, ?, ?, 'lsig_test', ?, 0, 0)",
    )
    .bind(format!("lfact_{}", uuid::Uuid::new_v4().simple()))
    .bind(space().as_str())
    .bind(moment_id)
    .bind(key)
    .bind(value)
    .bind(quote)
    .execute(pool)
    .await
    .unwrap();
}

async fn geo_off(pool: &Pool<Sqlite>) {
    sqlx::query("INSERT INTO life_spaces (id, space_id, on_, geo_on, updated_at) VALUES ('lsp_t', ?, 1, 0, ?)")
        .bind(space().as_str())
        .bind(Utc::now())
        .execute(pool)
        .await
        .unwrap();
}

/// A Lisbon trip in 30 days (inside the 45-day lead, outside the 14-day weather window).
const INJECTED: &str = "Lisbon\r\nATTENDEE:mailto:someone@example.com\r\nMETHOD:REQUEST";

async fn trip(pool: &Pool<Sqlite>, title: &str, days: i64, with_people: bool) -> String {
    let start = Utc::now() + Duration::days(days);
    let id = moment(pool, "trip", title, start, Some(start + Duration::days(7))).await;
    let departs = (start + Duration::hours(8)).to_rfc3339();
    fact(pool, &id, "dest.city", "Lisbon", "Your trip to Lisbon").await;
    fact(pool, &id, "dest.country", "Portugal", "Lisbon, Portugal").await;
    fact(pool, &id, "flight.out.number", "TP 571", "Flight TP 571 Berlin to Lisbon").await;
    fact(pool, &id, "flight.out.departure", &departs, "Departs 09:10").await;
    fact(pool, &id, "flight.out.departure_airport", "BER Airport", "From Berlin Brandenburg (BER)").await;
    fact(pool, &id, "hotel.name", "Casa Azul", "Casa Azul has a rooftop pool").await;
    fact(pool, &id, "me.passport_valid_until", "2035-01-01", "Passport valid until 2035-01-01").await;
    if with_people {
        fact(pool, &id, "people", "Anna, Ben", "Travellers: Anna, Ben").await;
    }
    id
}

type DataFn = Box<dyn Fn(&DataAsk) -> Result<DataAnswer, String> + Send + Sync>;

struct FakeData {
    answer: DataFn,
    calls: AtomicU32,
}

#[async_trait]
impl LifeData for FakeData {
    async fn fetch(&self, _: &SpaceId, ask: &DataAsk) -> Result<DataAnswer, String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        (self.answer)(ask)
    }
}

fn fresh(value: Value) -> Result<DataAnswer, String> {
    Ok(DataAnswer { value, fetched_at: Utc::now(), ttl_secs: 3600, credit: Some("Data from a test map".into()) })
}

fn good_data() -> FakeData {
    FakeData {
        answer: Box::new(|ask| match ask {
            DataAsk::Route { .. } => fresh(json!({"minutes": 40})),
            DataAsk::Weather { .. } => fresh(json!({"high": 21, "rain": 0.1})),
            DataAsk::Nearby { .. } => fresh(json!({"places": [{"name": "P1"}]})),
        }),
        calls: AtomicU32::new(0),
    }
}

#[derive(Default)]
struct FakeReader {
    /// Every request, in order.
    asked: Mutex<Vec<ReadRequest>>,
    /// While set, every read fails with this.
    fail: Mutex<Option<ReadError>>,
    /// A note or draft comes back as two items instead of one.
    two_notes: AtomicBool,
}

fn item(text: &str, quote: Option<&str>, idea: bool) -> GenItem {
    GenItem { text: text.into(), quote: quote.map(Into::into), idea }
}

#[async_trait]
impl LifeReader for FakeReader {
    async fn read(&self, req: &ReadRequest) -> Result<ReadOutput, ReadError> {
        self.asked.lock().unwrap().push(req.clone());
        if let Some(e) = self.fail.lock().unwrap().clone() {
            return Err(e);
        }
        let Ask::Gen { shape, template } = &req.ask else { return Ok(ReadOutput::Signals(vec![])) };
        let two = self.two_notes.load(Ordering::SeqCst);
        Ok(ReadOutput::Items(match (shape, template.as_str()) {
            (GenShape::List, "packing") => vec![
                item("Swimsuit", Some("Casa Azul has a rooftop pool"), false),
                item("Snow boots", Some("the forecast says heavy snow"), false),
                item("Rain jacket", None, false),
                item("Sunscreen", None, true),
            ],
            (GenShape::List, _) => vec![item("Something Anna mentioned", Some("Anna loves plants"), false)],
            (_, _) if two => vec![item("One way to say it.", None, true), item("Another way.", None, true)],
            (GenShape::Note, _) => vec![item("Portugal uses the euro.", None, true)],
            _ => vec![item("Thanks for your message. I'm away and back soon.", None, true)],
        }))
    }
}

#[derive(Default)]
struct FakePockets {
    created: Mutex<Vec<String>>,
    ended: Mutex<Vec<String>>,
    guests: AtomicU32,
    /// On create, a fact changes at the source (the yes is cleared mid-run).
    change_on_create: Mutex<Option<(Database, String)>>,
    /// On create, someone else (an Undo, the send worker) tries to finish the card at a moment
    /// when no step is `doing`, as between two steps. What they were told goes to `settled`.
    settle_on_create: Mutex<Option<(Database, String)>>,
    settled: Mutex<Option<Settled>>,
}

#[async_trait]
impl LifePockets for FakePockets {
    async fn create(&self, _: &SpaceId, kit: &str, _: &str, _: &str) -> Result<PocketMade, String> {
        let id = format!("pkt_{}", self.created.lock().unwrap().len() + 1);
        self.created.lock().unwrap().push(kit.to_string());
        let change = self.change_on_create.lock().unwrap().take();
        if let Some((db, moment)) = change {
            assert_eq!(db.life_apply(&space(), &moment, Event::FactChanged).await.unwrap(), Ok(State::Ready));
        }
        let settle = self.settle_on_create.lock().unwrap().take();
        if let Some((db, moment)) = settle {
            assert!(db.life_step_put(&space(), &moment, "split", "ask", "ready", None, None, Utc::now()).await.unwrap());
            assert!(db.life_steps(&space(), &moment).await.unwrap().iter().all(|s| s.state != "doing"), "the gap between two steps");
            let told = runner::finish_if_settled(&db, &space(), &moment).await.unwrap();
            *self.settled.lock().unwrap() = Some(told);
        }
        Ok(PocketMade { link: format!("https://kwant.si/p/{id}"), pocket_id: id })
    }
    async fn guests_acted(&self, _: &SpaceId, _: &str) -> Result<u32, String> {
        Ok(self.guests.load(Ordering::SeqCst))
    }
    async fn end(&self, _: &SpaceId, pocket_id: &str) -> Result<(), String> {
        self.ended.lock().unwrap().push(pocket_id.to_string());
        Ok(())
    }
}

struct Fakes {
    data: Arc<FakeData>,
    reader: Arc<FakeReader>,
    pockets: Arc<FakePockets>,
    deps: Deps,
}

fn fakes_with(data: FakeData) -> Fakes {
    let data = Arc::new(data);
    let pockets = Arc::new(FakePockets::default());
    let reader = Arc::new(FakeReader::default());
    let deps = Deps { data: data.clone(), reader: reader.clone(), pockets: pockets.clone() };
    Fakes { data, reader, pockets, deps }
}

fn fakes() -> Fakes {
    fakes_with(good_data())
}

async fn step(db: &Database, id: &str, key: &str) -> Option<kwnt::db::life_runner::LifeStep> {
    db.life_steps(&space(), id).await.unwrap().into_iter().find(|s| s.step_key == key)
}

fn result(s: &kwnt::db::life_runner::LifeStep) -> Value {
    serde_json::from_str(s.result.as_deref().expect("a result")).unwrap()
}

async fn state(db: &Database, id: &str) -> State {
    db.life_moment(&space(), id).await.unwrap().unwrap().state().unwrap()
}

async fn accept(db: &Database, id: &str) {
    let v = db.life_moment(&space(), id).await.unwrap().unwrap().version;
    assert_eq!(db.life_accept(&space(), id, v).await.unwrap(), AcceptOutcome::Accepted);
}

#[tokio::test]
async fn prepare_runs_every_due_step_in_the_server_and_drops_invented_quotes() {
    let (db, pool, _tmp) = setup().await;
    let f = fakes();
    let id = trip(&pool, "Lisbon", 30, true).await;
    let out = runner::prepare(&db, &f.deps, &space(), &id, Utc::now()).await.unwrap();
    // The one failed step is the invite (G1n): Anna and Ben have no email in People
    assert!(matches!(out, Prepared::Ready { failed: 1, .. }), "{out:?}");
    assert_eq!(state(&db, &id).await, State::Ready);
    let invite = step(&db, &id, "invite").await.unwrap();
    assert_eq!((invite.state.as_str(), invite.result.as_deref()), ("failed", None));
    assert!(invite.error.as_deref().unwrap().starts_with("I couldn't make the invite"), "{:?}", invite.error);

    // `when: days_before_lte 14` 30 days out: no row at all (not left out, not failed)
    assert!(step(&db, &id, "weather").await.is_none());

    let flights = step(&db, &id, "flights").await.unwrap();
    assert_eq!(flights.state, "ready");
    assert_eq!(result(&flights)["items"][0]["signal_id"], "lsig_test");

    // The item quoting words that aren't in any source is dropped; the idea stays, marked
    let packing = result(&step(&db, &id, "packing").await.unwrap());
    let texts: Vec<&str> = packing["items"].as_array().unwrap().iter().map(|i| i["text"].as_str().unwrap()).collect();
    assert_eq!(texts, ["Swimsuit", "Sunscreen"], "{packing}");
    assert_eq!(packing["items"][1]["idea"], true);

    let leave = result(&step(&db, &id, "leave").await.unwrap());
    assert!(leave["leave_at"].is_string(), "{leave}");
    assert_eq!(result(&step(&db, &id, "passport").await.unwrap())["ok"], true);

    // Ask steps are prepared, not done: the draft is written, the rest says what the yes will do
    let ooo = step(&db, &id, "ooo").await.unwrap();
    assert_eq!((ooo.mode.as_str(), ooo.state.as_str()), ("ask", "ready"));
    assert_eq!(result(&ooo)["sent"], false);
    assert_eq!(result(&step(&db, &id, "split").await.unwrap())["type"], "after_yes");
    assert_eq!(result(&step(&db, &id, "calendar").await.unwrap())["type"], "after_yes");
}

#[tokio::test]
async fn a_step_that_fails_says_i_couldnt_and_never_guesses() {
    let (db, pool, _tmp) = setup().await;
    let id = trip(&pool, "Lisbon", 30, false).await;
    // What a running kwant has until S5/S8 land
    let out = runner::prepare(&db, &Deps::not_yet(), &space(), &id, Utc::now()).await.unwrap();
    assert!(matches!(out, Prepared::Ready { failed, .. } if failed >= 3), "{out:?}");
    // Failed steps settle: the card is shown, each failed line says what kwant couldn't do
    assert_eq!(state(&db, &id).await, State::Ready);
    for key in ["packing", "leave", "travel", "ooo"] {
        let s = step(&db, &id, key).await.unwrap();
        assert_eq!(s.state, "failed", "{key}");
        assert!(s.result.is_none(), "{key} shows a guess: {:?}", s.result);
        assert!(s.error.as_deref().unwrap().starts_with(COULDNT), "{key}: {:?}", s.error);
    }
    assert!(step(&db, &id, "leave").await.unwrap().error.unwrap().starts_with("I couldn't get the drive time"));
    // Facts don't need any helper
    assert_eq!(step(&db, &id, "flights").await.unwrap().state, "ready");
    // No people: the split pocket isn't due
    assert!(step(&db, &id, "split").await.is_none());
}

#[tokio::test]
async fn stale_or_empty_data_fails_its_check() {
    let (db, pool, _tmp) = setup().await;
    let stale = FakeData {
        answer: Box::new(|_| Ok(DataAnswer { value: json!({"minutes": 40}), fetched_at: Utc::now() - Duration::hours(3), ttl_secs: 3600, credit: None })),
        calls: AtomicU32::new(0),
    };
    let f = fakes_with(stale);
    let id = trip(&pool, "Lisbon", 30, false).await;
    runner::prepare(&db, &f.deps, &space(), &id, Utc::now()).await.unwrap();
    let leave = step(&db, &id, "leave").await.unwrap();
    assert_eq!(leave.state, "failed");
    assert!(leave.error.unwrap().contains("out of date"));

    let empty = FakeData { answer: Box::new(|_| fresh(json!({}))), calls: AtomicU32::new(0) };
    let f = fakes_with(empty);
    let id = trip(&pool, "Porto", 30, false).await;
    runner::prepare(&db, &f.deps, &space(), &id, Utc::now()).await.unwrap();
    assert!(step(&db, &id, "leave").await.unwrap().error.unwrap().contains("gave no answer"));
}

#[tokio::test]
async fn with_maps_lookups_off_nothing_is_looked_up() {
    let (db, pool, _tmp) = setup().await;
    geo_off(&pool).await;
    let f = fakes();
    let id = trip(&pool, "Lisbon", 30, false).await;
    runner::prepare(&db, &f.deps, &space(), &id, Utc::now()).await.unwrap();
    assert_eq!(f.data.calls.load(Ordering::SeqCst), 0);
    let leave = step(&db, &id, "leave").await.unwrap();
    assert_eq!(leave.error.as_deref(), Some("I couldn't get the drive time: Maps lookups are off."));
}

#[tokio::test]
async fn prepare_waits_for_the_lead_time_and_the_required_facts() {
    let (db, pool, _tmp) = setup().await;
    let f = fakes();
    let far = trip(&pool, "Lisbon", 60, false).await;
    assert_eq!(runner::prepare(&db, &f.deps, &space(), &far, Utc::now()).await.unwrap(), Prepared::NotDue);
    assert_eq!(state(&db, &far).await, State::Noticed);
    assert!(db.life_steps(&space(), &far).await.unwrap().is_empty());

    let start = Utc::now() + Duration::days(20);
    let bare = moment(&pool, "trip", "Somewhere", start, None).await;
    assert_eq!(runner::prepare(&db, &f.deps, &space(), &bare, Utc::now()).await.unwrap(), Prepared::NeedsFacts(vec!["dest.city".into()]));
    assert_eq!(state(&db, &bare).await, State::Noticed);
}

#[tokio::test]
async fn nothing_goes_outward_before_the_yes() {
    let (db, pool, _tmp) = setup().await;
    let f = fakes();
    let id = trip(&pool, "Lisbon", 30, true).await;
    runner::prepare(&db, &f.deps, &space(), &id, Utc::now()).await.unwrap();
    assert_eq!(state(&db, &id).await, State::Ready);

    assert_eq!(runner::after_yes(&db, &f.deps, &space(), &id, Utc::now()).await.unwrap(), AfterYes::NotAccepted(State::Ready));
    assert!(db.life_receipts(&space(), &id).await.unwrap().is_empty());
    assert!(db.life_reminders(&space(), &id).await.unwrap().is_empty());
    assert!(f.pockets.created.lock().unwrap().is_empty());
    assert_eq!(runner::event_ics(&db, &space(), &id, Utc::now()).await.unwrap(), None);
    // SQLite itself refuses an ask step reaching doing without the yes
    let refused = sqlx::query("UPDATE life_steps SET state = 'doing' WHERE moment_id = ? AND mode = 'ask'").bind(&id).execute(&pool).await;
    assert!(refused.is_err());
}

#[tokio::test]
async fn after_the_yes_each_kept_step_runs_once_with_a_receipt() {
    let (db, pool, _tmp) = setup().await;
    let f = fakes();
    let id = trip(&pool, INJECTED, 30, true).await;
    runner::prepare(&db, &f.deps, &space(), &id, Utc::now()).await.unwrap();
    // The person left the split pocket out before saying yes
    db.life_leave_out(&space(), &id, &[("split", "ask")], Utc::now()).await.unwrap();
    accept(&db, &id).await;

    let out = runner::after_yes(&db, &f.deps, &space(), &id, Utc::now()).await.unwrap();
    assert_eq!(out, AfterYes::Done { done: 3, failed: 0, waiting: 0 });
    assert_eq!(state(&db, &id).await, State::Done);
    assert!(f.pockets.created.lock().unwrap().is_empty(), "a left out step ran");
    assert_eq!(step(&db, &id, "split").await.unwrap().state, "left_out");

    let receipts = db.life_receipts(&space(), &id).await.unwrap();
    let mut actions: Vec<&str> = receipts.iter().map(|r| r.action.as_str()).collect();
    actions.sort();
    assert_eq!(actions, ["calendar.add", "draft.text", "reminder.arm"]);
    let cal = receipts.iter().find(|r| r.action == "calendar.add").unwrap();
    assert_eq!(cal.undo, "not_undoable");
    assert!(cal.detail.contains(runner::NOT_UNDONE));
    let draft = receipts.iter().find(|r| r.action == "draft.text").unwrap();
    assert!(draft.summary.contains("not sent"));

    // Check-in opening (departure − 24 h) and the leave time from the route step
    let reminders = db.life_reminders(&space(), &id).await.unwrap();
    let keys: Vec<&str> = reminders.iter().map(|r| r.at_key.as_str()).collect();
    assert_eq!(keys, ["checkin_opens", "leave"]);

    // A second run does nothing more
    let again = runner::after_yes(&db, &f.deps, &space(), &id, Utc::now()).await.unwrap();
    assert_eq!(again, AfterYes::NotAccepted(State::Done));
    assert_eq!(db.life_receipts(&space(), &id).await.unwrap().len(), 3);

    // The calendar file: CRLF, folded, and the injected lines stay inside SUMMARY
    let ics = runner::event_ics(&db, &space(), &id, Utc::now()).await.unwrap().expect("ics after the yes");
    assert!(ics.starts_with("BEGIN:VCALENDAR\r\n") && ics.ends_with("END:VCALENDAR\r\n"), "{ics}");
    assert!(!ics.replace("\r\n", "").contains('\n'), "a bare LF in {ics:?}");
    for bad in ["\r\nATTENDEE", "\r\nMETHOD", "\r\nORGANIZER"] {
        assert!(!ics.contains(bad), "{bad:?} in {ics}");
    }
    for line in ics.split("\r\n") {
        assert!(line.len() <= 75, "{line:?}");
    }
    assert!(ics.contains("LOCATION:Lisbon"), "{ics}");
}

/// Between two steps after the yes nothing is `doing`. An Undo or the send worker that looks then
/// must not finish the card: the steps still to come would never run (G1o-server F1).
#[tokio::test]
async fn a_card_never_finishes_between_two_steps_after_the_yes() {
    let (db, pool, _tmp) = setup().await;
    let f = fakes();
    let id = trip(&pool, "Lisbon", 30, true).await;
    runner::prepare(&db, &f.deps, &space(), &id, Utc::now()).await.unwrap();
    accept(&db, &id).await;
    *f.pockets.settle_on_create.lock().unwrap() = Some((db.clone(), id.clone()));

    let out = runner::after_yes(&db, &f.deps, &space(), &id, Utc::now()).await.unwrap();
    assert_eq!(*f.pockets.settled.lock().unwrap(), Some(Settled::Waiting), "the card waits for its later steps");
    assert_eq!(out, AfterYes::Done { done: 4, failed: 0, waiting: 0 });
    for key in ["ooo", "split", "calendar", "remind"] {
        assert_eq!(step(&db, &id, key).await.unwrap().state, "done", "{key}");
    }
    assert_eq!(db.life_reminders(&space(), &id).await.unwrap().len(), 2, "the reminders after it were set");
    // The pass finished the card itself, for the one it turned away
    assert_eq!(state(&db, &id).await, State::Done);
}

#[tokio::test]
async fn undo_all_reverses_newest_first_and_a_second_run_does_nothing() {
    let (db, pool, _tmp) = setup().await;
    let f = fakes();
    let id = trip(&pool, "Lisbon", 30, true).await;
    runner::prepare(&db, &f.deps, &space(), &id, Utc::now()).await.unwrap();
    accept(&db, &id).await;
    assert_eq!(runner::after_yes(&db, &f.deps, &space(), &id, Utc::now()).await.unwrap(), AfterYes::Done { done: 4, failed: 0, waiting: 0 });
    assert_eq!(*f.pockets.created.lock().unwrap(), ["split"]);
    assert_eq!(db.life_reminders(&space(), &id).await.unwrap().len(), 2);

    let undoable: Vec<String> = db.life_receipts(&space(), &id).await.unwrap().into_iter().filter(|r| r.undo == "undoable").map(|r| r.id).collect();
    assert_eq!(undoable.len(), 3);
    let results = runner::undo_all(&db, &f.deps, &space(), &id, Utc::now()).await.unwrap();
    let ids: Vec<String> = results.iter().map(|(r, _)| r.clone()).collect();
    assert_eq!(ids, undoable, "Undo all goes newest first");
    assert!(results.iter().all(|(_, u)| *u == Undo::Undone), "{results:?}");

    assert_eq!(*f.pockets.ended.lock().unwrap(), ["pkt_1"]);
    assert!(db.life_reminders(&space(), &id).await.unwrap().is_empty());
    for key in ["ooo", "split", "remind"] {
        assert_eq!(step(&db, &id, key).await.unwrap().state, "undone", "{key}");
    }
    let receipts = db.life_receipts(&space(), &id).await.unwrap();
    assert_eq!(receipts.iter().find(|r| r.action == "calendar.add").unwrap().undo, "not_undoable");
    assert_eq!(receipts.iter().filter(|r| r.undo == "undone").count(), 3);

    assert!(runner::undo_all(&db, &f.deps, &space(), &id, Utc::now()).await.unwrap().is_empty());
    assert_eq!(f.pockets.ended.lock().unwrap().len(), 1);
    // The downloaded calendar item can't be undone by kwant, and says so
    let cal = receipts.iter().find(|r| r.action == "calendar.add").unwrap();
    assert_eq!(runner::undo_receipt(&db, &f.deps, &space(), &cal.id, Utc::now()).await.unwrap(), Undo::NotUndoable(runner::NOT_UNDONE.into()));
}

#[tokio::test]
async fn an_older_change_is_not_undone_while_a_newer_one_stands() {
    let (db, pool, _tmp) = setup().await;
    let f = fakes();
    let id = trip(&pool, "Lisbon", 30, false).await;
    let s = space();
    let t0 = Utc::now();
    let older = db.life_receipt_add(&s, &id, "ooo", "draft.text", "Draft saved", "{\"text\":\"a\"}", "undoable", t0).await.unwrap();
    let newer = db.life_receipt_add(&s, &id, "ooo", "draft.text", "Draft saved", "{\"text\":\"b\"}", "undoable", t0 + Duration::seconds(1)).await.unwrap();
    assert_eq!(runner::undo_receipt(&db, &f.deps, &s, &older, Utc::now()).await.unwrap(), Undo::Newer);
    assert_eq!(runner::undo_receipt(&db, &f.deps, &s, &newer, Utc::now()).await.unwrap(), Undo::Undone);
    assert_eq!(runner::undo_receipt(&db, &f.deps, &s, &newer, Utc::now()).await.unwrap(), Undo::AlreadyUndone);
    assert_eq!(runner::undo_receipt(&db, &f.deps, &s, &older, Utc::now()).await.unwrap(), Undo::Undone);
    assert_eq!(runner::undo_receipt(&db, &f.deps, &s, "lrcpt_nope", Utc::now()).await.unwrap(), Undo::Missing);
}

#[tokio::test]
async fn a_pocket_friends_already_opened_is_not_undone() {
    let (db, pool, _tmp) = setup().await;
    let f = fakes();
    let id = trip(&pool, "Lisbon", 30, true).await;
    runner::prepare(&db, &f.deps, &space(), &id, Utc::now()).await.unwrap();
    accept(&db, &id).await;
    runner::after_yes(&db, &f.deps, &space(), &id, Utc::now()).await.unwrap();
    f.pockets.guests.store(2, Ordering::SeqCst);
    let pocket = db.life_receipts(&space(), &id).await.unwrap().into_iter().find(|r| r.action == "pocket.create").unwrap();
    let u = runner::undo_receipt(&db, &f.deps, &space(), &pocket.id, Utc::now()).await.unwrap();
    assert_eq!(u, Undo::NotUndoable("2 friends already opened it.".into()));
    assert!(f.pockets.ended.lock().unwrap().is_empty());
    assert_eq!(db.life_receipt(&space(), &pocket.id).await.unwrap().unwrap().undo, "not_undoable");
    assert_eq!(step(&db, &id, "split").await.unwrap().state, "done");
}

#[tokio::test]
async fn a_fact_change_after_the_yes_stops_the_outward_steps() {
    let (db, pool, _tmp) = setup().await;
    let f = fakes();
    let id = trip(&pool, "Lisbon", 30, true).await;
    runner::prepare(&db, &f.deps, &space(), &id, Utc::now()).await.unwrap();
    accept(&db, &id).await;
    // The flight moves while the split pocket is being made (steps run: ooo, split, calendar, remind)
    *f.pockets.change_on_create.lock().unwrap() = Some((db.clone(), id.clone()));
    assert_eq!(runner::after_yes(&db, &f.deps, &space(), &id, Utc::now()).await.unwrap(), AfterYes::Stopped);

    let m = db.life_moment(&space(), &id).await.unwrap().unwrap();
    assert_eq!((m.state().unwrap(), m.accepted_by), (State::Ready, None));
    let actions: Vec<String> = db.life_receipts(&space(), &id).await.unwrap().into_iter().map(|r| r.action).collect();
    assert!(!actions.iter().any(|a| a == "calendar.add" || a == "reminder.arm"), "{actions:?}");
    assert!(db.life_reminders(&space(), &id).await.unwrap().is_empty());
    let split = step(&db, &id, "split").await.unwrap();
    assert_eq!(split.state, "failed");
    assert!(split.error.unwrap().starts_with(COULDNT));
    assert_eq!(step(&db, &id, "calendar").await.unwrap().state, "ready");
    // The pocket made before the change keeps its receipt, so Undo still reaches it
    assert!(actions.iter().any(|a| a == "pocket.create"));
}

#[tokio::test]
async fn a_birthday_reminds_on_the_order_by_day_and_its_calendar_item_is_all_day() {
    let (db, pool, _tmp) = setup().await;
    let f = fakes();
    let start = Utc::now() + Duration::days(12);
    let id = moment(&pool, "birthday_theirs", "Anna's birthday", start, None).await;
    fact(&pool, &id, "person.name", "Anna", "Anna loves plants").await;
    let out = runner::prepare(&db, &f.deps, &space(), &id, Utc::now()).await.unwrap();
    assert!(matches!(out, Prepared::Ready { failed: 0, .. }), "{out:?}");
    let order_by = result(&step(&db, &id, "order_by").await.unwrap());
    let day = chrono::NaiveDate::parse_from_str(order_by["date"].as_str().unwrap(), "%Y-%m-%d").unwrap();
    // The wish is written, never sent: nobody in People, so no address and no draft to send (G1n)
    assert_eq!(result(&step(&db, &id, "wish").await.unwrap())["sent"], false);
    assert!(db.life_send_newest(&space(), &id, "wish").await.unwrap().is_none());

    accept(&db, &id).await;
    // The wish's text is saved on the card (not sent), then the reminder and the calendar item
    assert_eq!(runner::after_yes(&db, &f.deps, &space(), &id, Utc::now()).await.unwrap(), AfterYes::Done { done: 3, failed: 0, waiting: 0 });
    let wish = db.life_receipts(&space(), &id).await.unwrap().into_iter().find(|r| r.step_key == "wish").unwrap();
    assert_eq!((wish.action.as_str(), wish.summary.as_str()), ("draft.text", "Draft saved on the card (not sent)"));
    let reminders = db.life_reminders(&space(), &id).await.unwrap();
    assert_eq!(reminders.len(), 1);
    let nine = kwnt::routines::local_instant("Europe/Berlin", day, NaiveTime::from_hms_opt(9, 0, 0).unwrap()).unwrap().unwrap();
    assert_eq!(reminders[0].fire_at, nine);
    let ics = runner::event_ics(&db, &space(), &id, Utc::now()).await.unwrap().unwrap();
    assert!(ics.contains("\r\nDTSTART;VALUE=DATE:"), "{ics}");
}

#[tokio::test]
async fn an_appointment_without_an_address_skips_the_map_steps_and_a_clash_offers_a_reschedule() {
    let (db, pool, _tmp) = setup().await;
    let f = fakes();
    let start = Utc::now() + Duration::hours(20);
    let id = moment(&pool, "appointment", "Dentist", start, Some(start + Duration::minutes(45))).await;
    fact(&pool, &id, "event.title", "Dentist", "Dentist appointment").await;
    moment(&pool, "appointment", "Team call", start + Duration::minutes(15), Some(start + Duration::hours(1))).await;

    runner::prepare(&db, &f.deps, &space(), &id, Utc::now()).await.unwrap();
    for key in ["parking", "leave", "umbrella", "go", "remind"] {
        assert!(step(&db, &id, key).await.is_none(), "{key} has a row");
    }
    let conflict = result(&step(&db, &id, "conflict").await.unwrap());
    assert_eq!(conflict["flagged"], true, "{conflict}");
    assert_eq!(step(&db, &id, "reschedule").await.unwrap().state, "ready");
    assert_eq!(f.data.calls.load(Ordering::SeqCst), 0);
}

/// Reader calls so far for one step's template.
fn calls_for(f: &Fakes, template: &str) -> usize {
    f.reader.asked.lock().unwrap().iter().filter(|r| matches!(&r.ask, Ask::Gen { template: t, .. } if t == template)).count()
}

/// The person (or the life loop at a retry time) asks for the card again: Change, then a pass.
async fn again(db: &Database, f: &Fakes, id: &str, at: DateTime<Utc>, started: Started) -> Prepared {
    assert_eq!(db.life_apply(&space(), id, Event::Change).await.unwrap(), Ok(State::Preparing));
    runner::prepare_started(db, &f.deps, &space(), id, at, started).await.unwrap()
}

#[tokio::test]
async fn a_reader_outage_waits_1_then_10_then_60_minutes_between_tries() {
    let (db, pool, _tmp) = setup().await;
    let f = fakes();
    *f.reader.fail.lock().unwrap() = Some(ReadError::Unavailable);
    let id = trip(&pool, "Lisbon", 30, false).await;
    let t0 = Utc::now();
    runner::prepare(&db, &f.deps, &space(), &id, t0).await.unwrap();

    // The scheduled pass reads in the background, with the person's own words to check quotes against
    let asked = f.reader.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 3, "packing, travel note, out of office");
    assert!(asked.iter().all(|r| r.started == Started::Background && r.space_id == space().as_str()));
    assert!(asked.iter().any(|r| r.ask == Ask::Gen { shape: GenShape::Note, template: "travel_note".into() }));
    assert!(asked[0].text.contains("Casa Azul has a rooftop pool"));

    // The card says what kwant couldn't do, in the reader's words; never a guess
    let packing = step(&db, &id, "packing").await.unwrap();
    assert_eq!(packing.state, "failed");
    assert!(packing.result.is_none());
    let line = packing.error.unwrap();
    assert!(line.starts_with(COULDNT), "{line}");
    assert_eq!(runner::next_retry(&db, &space(), &id).await.unwrap(), Some(t0 + Duration::minutes(1)));

    // Too early: no model call at all, the line stays
    again(&db, &f, &id, t0 + Duration::seconds(30), Started::Background).await;
    assert_eq!(calls_for(&f, "packing"), 1);
    assert_eq!(step(&db, &id, "packing").await.unwrap().state, "failed");

    let mut at = t0 + Duration::minutes(2);
    for (tries, wait) in [(2, 10), (3, 60), (4, 60)] {
        again(&db, &f, &id, at, Started::Background).await;
        assert_eq!(calls_for(&f, "packing"), tries);
        assert_eq!(runner::next_retry(&db, &space(), &id).await.unwrap(), Some(at + Duration::minutes(wait)), "after {tries} tries");
        at += Duration::minutes(wait + 1);
    }

    // It answers again: the step is ready and nothing waits
    *f.reader.fail.lock().unwrap() = None;
    again(&db, &f, &id, at, Started::Background).await;
    assert_eq!(step(&db, &id, "packing").await.unwrap().state, "ready");
    assert_eq!(runner::next_retry(&db, &space(), &id).await.unwrap(), None);
    assert_eq!(runner::unavailable_wait(9), Duration::hours(1));
}

#[tokio::test]
async fn a_note_or_draft_is_exactly_one_idea_and_a_failed_check_waits_for_the_person() {
    let (db, pool, _tmp) = setup().await;
    let f = fakes();
    f.reader.two_notes.store(true, Ordering::SeqCst);
    let id = trip(&pool, "Lisbon", 30, false).await;
    let t0 = Utc::now();
    runner::prepare(&db, &f.deps, &space(), &id, t0).await.unwrap();
    for key in ["travel", "ooo"] {
        let s = step(&db, &id, key).await.unwrap();
        assert_eq!(s.state, "failed", "{key}");
        assert!(s.result.is_none(), "{key}");
        assert!(s.error.unwrap().contains("instead of one"), "{key}");
    }
    assert_eq!(step(&db, &id, "packing").await.unwrap().state, "ready");
    // A checked answer that failed has no timed retry: background passes leave it alone
    assert_eq!(runner::next_retry(&db, &space(), &id).await.unwrap(), None);
    f.reader.two_notes.store(false, Ordering::SeqCst);
    again(&db, &f, &id, t0 + Duration::hours(3), Started::Background).await;
    assert_eq!(calls_for(&f, "out_of_office"), 1);
    assert_eq!(step(&db, &id, "ooo").await.unwrap().state, "failed");

    // The person asks again (Change): one more try, read as theirs
    again(&db, &f, &id, t0 + Duration::hours(4), Started::Person).await;
    assert_eq!(calls_for(&f, "out_of_office"), 2);
    let ooo = step(&db, &id, "ooo").await.unwrap();
    assert_eq!(ooo.state, "ready");
    assert_eq!(result(&ooo)["idea"], true);
    assert_eq!(result(&ooo)["sent"], false);
    assert_eq!(f.reader.asked.lock().unwrap().last().unwrap().started, Started::Person);
}
