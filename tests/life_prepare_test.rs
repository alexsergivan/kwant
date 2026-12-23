//! kwant Life's prepare loop (spec autonomy/kwant-life/spec.md §3.4, §4, §6): a moment that comes
//! due becomes a ready card by itself, on a moved clock. Nothing runs with Life off, a pass that
//! was cut off goes on where it stopped, at most two model calls run at a time and none of them
//! holds up a nudge, and preparing sends and shares nothing.
//!
//! The model and the maps are fakes behind the runner's traits; the shared pages are the server's.

mod common;

use async_trait::async_trait;
use axum::http::StatusCode;
use chrono::{DateTime, Duration, Utc};
use common::*;
use futures::future::BoxFuture;
use kwnt::db::life_switch::LifeSettings;
use kwnt::db::spaces::SpaceId;
use kwnt::life::deps::{
    Ask, DataAnswer, DataAsk, Deps, GenItem, GenShape, LifeData, LifeReader, ReadError, ReadOutput, ReadRequest, Started, MAP_SILENT,
};
use kwnt::life::moments::Event;
use kwnt::life::nudge::{self, Push, Sent};
use kwnt::life::prepare::{self, CardReady, Today};
use kwnt::life::runner::hold::{self, At, Held};
use kwnt::life::runner::{self, GEO_OFF};
use kwnt::server::{life_runner_routes, spend_stop};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const HOME: &str = "spc_default";
const TRIP: &str = "lmom_trip";
/// Longer than any wait here should take, so a test that hangs says so.
const PATIENCE: std::time::Duration = std::time::Duration::from_secs(30);

// ---------------------------------------------------------------- what is stored

async fn on() -> (Env, SqlitePool) {
    let env = setup().await;
    turn_on(&env, HOME).await;
    let pool = raw(&env).await;
    (env, pool)
}

async fn raw(env: &Env) -> SqlitePool {
    SqlitePool::connect(&format!("sqlite://{}", env.tmp.path().join("data").join("kwnt.db").display())).await.unwrap()
}

async fn turn_on(env: &Env, space: &str) {
    let (s, v) = call(&env.app, "PUT", &format!("/api/spaces/{space}/life"), Some(json!({"on": true}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
}

async fn signal(pool: &SqlitePool, space: &str, id: &str) {
    sqlx::query(
        "INSERT INTO life_signals (id, space_id, source_id, source_ref, kind, fields, source_label, parsed_by, observed_at, created_at) \
         VALUES (?, ?, 'lsrc_mail', ?, 'flight', '[]', 'Airline email, Dec 12', 'jsonld', ?, ?)",
    )
    .bind(id)
    .bind(space)
    .bind(id)
    .bind(Utc::now())
    .bind(Utc::now())
    .execute(pool)
    .await
    .unwrap();
}

async fn moment(pool: &SqlitePool, space: &str, id: &str, kind: &str, title: &str, state: &str, starts_at: DateTime<Utc>) {
    let now = Utc::now();
    // Only the person's yes makes a moment accepted
    let yes = state == "accepted";
    sqlx::query(
        "INSERT INTO life_moments (id, space_id, kind, dedupe_key, title, starts_at, ends_at, tz, state, state_at, \
         playbook, playbook_version, accepted_by, accepted_at, created_at, updated_at) \
         VALUES (?, ?, ?, ?, ?, ?, NULL, 'UTC', ?, ?, ?, 1, ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(space)
    .bind(kind)
    .bind(id)
    .bind(title)
    .bind(starts_at)
    .bind(state)
    .bind(now)
    .bind(kind)
    .bind(yes.then_some("person"))
    .bind(yes.then_some(now))
    .bind(now)
    .bind(now)
    .execute(pool)
    .await
    .unwrap();
}

async fn fact(pool: &SqlitePool, moment: &str, key: &str, value: &str) {
    sqlx::query(
        "INSERT INTO life_facts (id, space_id, moment_id, key, value, signal_id, quote, uncertain, confirmed) \
         VALUES (?, (SELECT space_id FROM life_moments WHERE id = ?), ?, ?, ?, ?, ?, 0, 0)",
    )
    .bind(format!("lfact_{}", uuid::Uuid::new_v4().simple()))
    .bind(moment)
    .bind(moment)
    .bind(key)
    .bind(value)
    .bind(format!("lsig_{moment}"))
    .bind(format!("Booked: {value}"))
    .execute(pool)
    .await
    .unwrap();
}

/// A trip kwant only noticed, in `days` days, that nobody has prepared.
async fn trip(pool: &SqlitePool, space: &str, id: &str, days: i64) {
    signal(pool, space, &format!("lsig_{id}")).await;
    moment(pool, space, id, "trip", "Lisbon", "noticed", Utc::now() + Duration::days(days)).await;
    fact(pool, id, "dest.city", "Lisbon").await;
    fact(pool, id, "dest.country", "Portugal").await;
}

async fn state(pool: &SqlitePool, id: &str) -> String {
    sqlx::query_scalar("SELECT state FROM life_moments WHERE id = ?").bind(id).fetch_one(pool).await.unwrap()
}

/// A step's state and its "I couldn't" line.
async fn step(pool: &SqlitePool, moment: &str, key: &str) -> (String, Option<String>) {
    sqlx::query_as("SELECT state, error FROM life_steps WHERE moment_id = ? AND step_key = ?")
        .bind(moment)
        .bind(key)
        .fetch_optional(pool)
        .await
        .unwrap()
        .unwrap_or_else(|| panic!("no {key} step"))
}

async fn count(pool: &SqlitePool, sql: &str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
}

async fn details(env: &Env, id: &str) -> Value {
    let (s, v) = call(&env.app, "GET", &format!("/api/life/moments/{id}"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v
}

async fn ready_on_today(env: &Env) -> Vec<String> {
    let (s, v) = call(&env.app, "GET", "/api/life/today", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v["ready"].as_array().unwrap().iter().map(|m| m["moment_id"].as_str().unwrap().to_string()).collect()
}

fn line<'a>(card: &'a Value, step: &str) -> &'a Value {
    card["lines"].as_array().unwrap().iter().find(|l| l["step"] == step).unwrap_or_else(|| panic!("no {step} line in {card}"))
}

// ---------------------------------------------------------------- the fakes

/// What happens inside a model call, given what it was asked to write: an error, or the answer.
type During = Box<dyn Fn(&str) -> BoxFuture<'static, Option<ReadError>> + Send + Sync>;

struct Model {
    /// The space and the template of every call, in order.
    asked: Mutex<Vec<(String, String)>>,
    during: During,
}

impl Model {
    fn new(during: During) -> Arc<Self> {
        Arc::new(Model { asked: Mutex::new(vec![]), during })
    }

    fn plain() -> Arc<Self> {
        Model::new(Box::new(|_| Box::pin(async { None })))
    }

    fn calls(&self) -> usize {
        self.asked.lock().unwrap().len()
    }

    fn templates(&self) -> Vec<String> {
        self.asked.lock().unwrap().iter().map(|(_, t)| t.clone()).collect()
    }
}

#[async_trait]
impl LifeReader for Model {
    async fn read(&self, req: &ReadRequest) -> Result<ReadOutput, ReadError> {
        let Ask::Gen { shape, template } = &req.ask else { return Ok(ReadOutput::Signals(vec![])) };
        self.asked.lock().unwrap().push((req.space_id.clone(), template.clone()));
        if let Some(e) = (self.during)(template.as_str()).await {
            return Err(e);
        }
        let text = match shape {
            GenShape::List => "Sunscreen",
            _ => "Thanks for your message. I'm away and back soon.",
        };
        Ok(ReadOutput::Items(vec![GenItem { text: text.into(), quote: None, idea: true }]))
    }
}

/// No map and no weather today.
struct NoMap;

#[async_trait]
impl LifeData for NoMap {
    async fn fetch(&self, _: &SpaceId, _: &DataAsk) -> Result<DataAnswer, String> {
        Err("the map didn't answer".into())
    }
}

type Drive = Box<dyn Fn(usize) -> Result<i64, &'static str> + Send + Sync>;

/// A map that knows drives and nothing else: the minutes, or why not, by how often it was asked.
struct Map {
    asked: AtomicUsize,
    drive: Drive,
}

impl Map {
    fn new(drive: Drive) -> Arc<Self> {
        Arc::new(Map { asked: AtomicUsize::new(0), drive })
    }

    /// Doesn't answer the first `n` times, then says 40 minutes.
    fn silent_for(n: usize) -> Arc<Self> {
        Map::new(Box::new(move |asked| if asked < n { Err(MAP_SILENT) } else { Ok(40) }))
    }

    fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }
}

#[async_trait]
impl LifeData for Map {
    async fn fetch(&self, _: &SpaceId, ask: &DataAsk) -> Result<DataAnswer, String> {
        let DataAsk::Route { .. } = ask else { return Err("not today".into()) };
        let minutes = (self.drive)(self.asked.fetch_add(1, Ordering::SeqCst))?;
        // Good for days: the looks here are on a moved clock
        Ok(DataAnswer { value: json!({"minutes": minutes}), fetched_at: Utc::now(), ttl_secs: 7 * 86_400, credit: None })
    }
}

/// The server's own helpers, with this model and no maps.
fn helpers(env: &Env, model: &Arc<Model>) -> Deps {
    helpers_with(env, model, Arc::new(NoMap))
}

fn helpers_with(env: &Env, model: &Arc<Model>, data: Arc<dyn LifeData>) -> Deps {
    Deps { data, reader: model.clone(), pockets: life_runner_routes::deps(&env.state).pockets }
}

/// Who is told that a card is ready.
#[derive(Default)]
struct Heard(Mutex<Vec<String>>);

impl CardReady for Heard {
    fn ready(&self, _: &SpaceId, id: &str) {
        self.0.lock().unwrap().push(id.to_string());
    }
}

/// One look of the loop at `now`.
async fn look(env: &Env, model: &Arc<Model>, now: DateTime<Utc>) -> Vec<String> {
    look_with(env, &helpers(env, model), now).await
}

async fn look_with(env: &Env, deps: &Deps, now: DateTime<Utc>) -> Vec<String> {
    let heard = Heard::default();
    prepare::pass(&env.state.db, deps, &heard, now).await.unwrap();
    heard.0.into_inner().unwrap()
}

#[derive(Default)]
struct Phone(Mutex<Vec<Sent>>);

#[async_trait]
impl Push for Phone {
    async fn push(&self, _: &SpaceId, sent: &Sent) {
        self.0.lock().unwrap().push(sent.clone());
    }
}

// ---------------------------------------------------------------- what comes due

#[tokio::test]
async fn a_trip_that_comes_due_is_ready_by_itself_and_nothing_goes_out() {
    let (env, pool) = on().await;
    trip(&pool, HOME, TRIP, 30).await;
    // Two people come along, so the card offers a shared page. Only a yes makes it
    fact(&pool, TRIP, "people", "Anna, Ben").await;
    let model = Model::plain();
    let mut events = env.state.event_sender.subscribe();

    prepare::pass(&env.state.db, &helpers(&env, &model), &Today(env.state.clone()), Utc::now()).await.unwrap();

    assert_eq!(state(&pool, TRIP).await, "ready");
    assert_eq!(ready_on_today(&env).await, [TRIP]);
    // One card of a trip is three model calls
    assert_eq!(model.templates(), ["packing", "travel_note", "out_of_office"]);
    // An open Today hears it
    let mut told = vec![];
    while let Ok(e) = events.try_recv() {
        let wire = e.to_wire();
        if wire["type"] == "life" {
            told.push(wire["data"].clone());
        }
    }
    assert_eq!(told, [json!({"space_id": HOME, "moment_id": TRIP, "state": "ready"})]);

    // Nothing was sent, shared or said yes to
    assert_eq!(step(&pool, TRIP, "split").await.0, "ready");
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM pocket_apps").await, 0);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_receipts").await, 0);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_reminders").await, 0);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_sends WHERE state != 'draft'").await, 0);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_moments WHERE accepted_at IS NOT NULL").await, 0);

    // The next look leaves a ready card alone
    assert!(look(&env, &model, Utc::now() + Duration::minutes(1)).await.is_empty());
    assert_eq!(model.calls(), 3);
}

/// The page shows "ready by" and "I'll prepare it" only when Today says kwant prepares cards.
#[tokio::test]
async fn today_says_that_kwant_prepares_cards() {
    let env = setup().await;
    let (s, v) = call(&env.app, "GET", "/api/life/today", None).await;
    assert_eq!((s, v), (StatusCode::OK, json!({"on": false})), "nothing is promised while Life is off");

    turn_on(&env, HOME).await;
    let (s, v) = call(&env.app, "GET", "/api/life/today", None).await;
    assert_eq!((s, &v["on"], &v["prepares"]), (StatusCode::OK, &json!(true), &json!(true)), "{v}");
}

#[tokio::test]
async fn a_trip_known_only_from_its_booking_mail_is_prepared() {
    let (env, pool) = on().await;
    signal(&pool, HOME, &format!("lsig_{TRIP}")).await;
    moment(&pool, HOME, TRIP, "trip", "Lisbon", "noticed", Utc::now() + Duration::days(30)).await;
    // The names a booking mail gives its facts, as the source stores them
    fact(&pool, TRIP, "reservationFor.flightNumber", "TP 571").await;
    fact(&pool, TRIP, "reservationFor.arrivalAirport.name", "Lisbon Airport").await;

    assert_eq!(look(&env, &Model::plain(), Utc::now()).await, [TRIP]);
    assert_eq!(state(&pool, TRIP).await, "ready");
    let card = details(&env, TRIP).await;
    let flights = line(&card, "flights");
    assert!(flights["state"] == "ready" && flights.to_string().contains("TP 571"), "{flights}");
}

#[tokio::test]
async fn a_trip_that_is_not_due_yet_waits_for_its_day() {
    let (env, pool) = on().await;
    trip(&pool, HOME, TRIP, 60).await;
    let model = Model::plain();
    let now = Utc::now();

    assert!(look(&env, &model, now).await.is_empty());
    assert_eq!((state(&pool, TRIP).await.as_str(), model.calls()), ("noticed", 0));
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_steps").await, 0);

    // 40 days before it starts, inside the 45 a trip is prepared ahead
    assert_eq!(look(&env, &model, now + Duration::days(20)).await, [TRIP]);
    assert_eq!((state(&pool, TRIP).await.as_str(), model.calls()), ("ready", 3));
}

#[tokio::test]
async fn a_trip_kwant_is_not_sure_about_asks_first() {
    let (env, pool) = on().await;
    trip(&pool, HOME, TRIP, 30).await;
    sqlx::query("UPDATE life_facts SET uncertain = 1 WHERE key = 'dest.city'").execute(&pool).await.unwrap();
    let model = Model::plain();

    assert!(look(&env, &model, Utc::now()).await.is_empty());
    assert_eq!((state(&pool, TRIP).await.as_str(), model.calls()), ("noticed", 0));
    let card = details(&env, TRIP).await;
    assert_eq!(card["uncertain"][0]["question"], "Is Lisbon right?", "{card}");

    // The person says it is right: the next look prepares it
    sqlx::query("UPDATE life_facts SET confirmed = 1 WHERE key = 'dest.city'").execute(&pool).await.unwrap();
    assert_eq!(look(&env, &model, Utc::now()).await, [TRIP]);
    assert_eq!(state(&pool, TRIP).await, "ready");
}

// ---------------------------------------------------------------- switched off, forgotten, cut off

#[tokio::test]
async fn only_a_space_with_life_on_is_prepared() {
    let env = setup().await;
    let pool = raw(&env).await;
    trip(&pool, HOME, TRIP, 30).await;
    let model = Model::plain();
    assert!(look(&env, &model, Utc::now()).await.is_empty());
    assert_eq!(model.calls(), 0);

    // Another space turns Life on: only its own trip is prepared
    let (s, v) = call(&env.app, "POST", "/api/spaces", Some(json!({"name": "Family"}))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let family = v["id"].as_str().unwrap().to_string();
    turn_on(&env, &family).await;
    trip(&pool, &family, "lmom_family", 30).await;
    assert_eq!(look(&env, &model, Utc::now()).await, ["lmom_family"]);
    assert_eq!(state(&pool, "lmom_family").await, "ready");
    assert!(model.asked.lock().unwrap().iter().all(|(space, _)| *space == family));
    assert_eq!(state(&pool, TRIP).await, "noticed");
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_steps WHERE moment_id = 'lmom_trip'").await, 0);
}

#[tokio::test]
async fn switching_life_off_in_the_middle_stops_it_at_the_next_step() {
    let (env, pool) = on().await;
    trip(&pool, HOME, TRIP, 30).await;
    let (db, once) = (env.state.db.clone(), Arc::new(AtomicBool::new(false)));
    let model = Model::new(Box::new(move |_| {
        let (db, first) = (db.clone(), !once.swap(true, Ordering::SeqCst));
        Box::pin(async move {
            if first {
                db.set_life_settings(&SpaceId::default_space(), &LifeSettings::default(), &[]).await.unwrap();
            }
            None
        })
    }));

    assert!(look(&env, &model, Utc::now()).await.is_empty());
    assert_eq!(model.templates(), ["packing"], "nothing more is asked once Life is off");
    assert_eq!(state(&pool, TRIP).await, "preparing");
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_steps WHERE step_key = 'packing' AND result IS NOT NULL").await, 0, "the late answer is thrown away");
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_sends").await, 0);

    // On again: it goes on
    turn_on(&env, HOME).await;
    assert_eq!(look(&env, &model, Utc::now()).await, [TRIP]);
    assert_eq!(model.templates(), ["packing", "packing", "travel_note", "out_of_office"]);
}

#[tokio::test]
async fn forgetting_life_in_the_middle_leaves_nothing_behind() {
    let (env, pool) = on().await;
    trip(&pool, HOME, TRIP, 30).await;
    let db = env.state.db.clone();
    let model = Model::new(Box::new(move |_| {
        let db = db.clone();
        Box::pin(async move {
            db.life_forget(&SpaceId::default_space()).await.unwrap();
            None
        })
    }));

    assert!(look(&env, &model, Utc::now()).await.is_empty());
    assert_eq!(model.calls(), 1);
    for table in ["life_moments", "life_facts", "life_steps", "life_step_retries", "life_sends"] {
        assert_eq!(count(&pool, &format!("SELECT COUNT(*) FROM {table}")).await, 0, "{table}");
    }
}

#[tokio::test]
async fn a_restart_in_the_middle_goes_on_where_it_stopped() {
    let (env, pool) = on().await;
    trip(&pool, HOME, TRIP, 30).await;
    let (reached, once) = (Arc::new(tokio::sync::Notify::new()), Arc::new(AtomicBool::new(false)));
    let tell = reached.clone();
    let model = Model::new(Box::new(move |template| {
        let hangs = template == "travel_note" && !once.swap(true, Ordering::SeqCst);
        let tell = tell.clone();
        Box::pin(async move {
            if hangs {
                tell.notify_one();
                std::future::pending::<()>().await;
            }
            None
        })
    }));

    // kwant stops while the second model call is out
    tokio::select! {
        heard = look(&env, &model, Utc::now()) => panic!("it was done before the restart: {heard:?}"),
        _ = reached.notified() => {}
        _ = tokio::time::sleep(PATIENCE) => panic!("the second model call never came"),
    }
    assert_eq!(state(&pool, TRIP).await, "preparing");

    assert_eq!(look(&env, &model, Utc::now()).await, [TRIP]);
    assert_eq!(model.templates(), ["packing", "travel_note", "travel_note", "out_of_office"], "the finished list is not written again");
    assert_eq!(step(&pool, TRIP, "packing").await.0, "ready");
}

#[tokio::test]
async fn a_failed_step_is_tried_again_at_its_time_and_not_before() {
    let (env, pool) = on().await;
    trip(&pool, HOME, TRIP, 30).await;
    let once = Arc::new(AtomicBool::new(false));
    let model = Model::new(Box::new(move |template| {
        let busy = template == "travel_note" && !once.swap(true, Ordering::SeqCst);
        Box::pin(async move { busy.then_some(ReadError::Unavailable) })
    }));
    let now = Utc::now();

    // The card is ready without that line
    assert_eq!(look(&env, &model, now).await, [TRIP]);
    let (failed, error) = step(&pool, TRIP, "travel").await;
    assert!(failed == "failed" && error.as_deref().is_some_and(|e| e.starts_with("I couldn't")), "{error:?}");
    assert_eq!(model.calls(), 3);

    // Its first retry is a minute later, never earlier
    assert!(look(&env, &model, now + Duration::seconds(20)).await.is_empty());
    assert_eq!((model.calls(), state(&pool, TRIP).await.as_str()), (3, "ready"));

    assert_eq!(look(&env, &model, now + Duration::minutes(3)).await, [TRIP]);
    assert_eq!(model.templates(), ["packing", "travel_note", "out_of_office", "travel_note"], "only the failed one is asked again");
    assert_eq!(step(&pool, TRIP, "travel").await.0, "ready");
    assert_eq!(state(&pool, TRIP).await, "ready");
}

// ---------------------------------------------------------------- limits

/// The person said yes to an appointment, and it is time to leave: the nudge that must go out.
async fn time_to_leave(env: &Env, pool: &SqlitePool, now: DateTime<Utc>) {
    let id = "lmom_dentist";
    let starts_at = now + Duration::minutes(36);
    let arrive_by = starts_at - Duration::minutes(10);
    let leave_at = arrive_by - Duration::minutes(25);
    moment(pool, HOME, id, "appointment", "Dentist", "accepted", starts_at).await;
    fact(pool, id, "place.address", "Main Street 1").await;
    let route = json!({"type": "data", "value": {"minutes": 25}, "fetched_at": now, "arrive_by": arrive_by, "leave_at": leave_at});
    sqlx::query(
        "INSERT INTO life_steps (id, space_id, moment_id, step_key, mode, state, result, updated_at) \
         VALUES ('lstep_leave', ?, ?, 'leave', 'auto', 'ready', ?, ?)",
    )
    .bind(HOME)
    .bind(id)
    .bind(route.to_string())
    .bind(now)
    .execute(pool)
    .await
    .unwrap();
    // Armed by that yes, never before it: the nudge drops a reminder older than the yes that stands
    let yes: DateTime<Utc> = sqlx::query_scalar("SELECT accepted_at FROM life_moments WHERE id = ?").bind(id).fetch_one(pool).await.unwrap();
    env.state
        .db
        .life_reminders_add(&SpaceId::default_space(), id, "remind", "lrcpt_test", &[("leave".to_string(), leave_at)], yes)
        .await
        .unwrap();
    sqlx::query("UPDATE life_moments SET state = 'done' WHERE id = ?").bind(id).execute(pool).await.unwrap();
}

#[tokio::test]
async fn three_trips_at_once_make_two_calls_at_a_time_and_the_nudge_still_goes_out() {
    let (env, pool) = on().await;
    let maps_off = LifeSettings { on: true, geo_on: false, ..Default::default() };
    env.state.db.set_life_settings(&SpaceId::default_space(), &maps_off, &[]).await.unwrap();
    let ids = ["lmom_1", "lmom_2", "lmom_3"];
    for (id, days) in ids.into_iter().zip([28, 29, 30]) {
        trip(&pool, HOME, id, days).await;
    }
    let now = Utc::now();
    time_to_leave(&env, &pool, now).await;

    let (busy, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let gate = Arc::new(tokio::sync::Semaphore::new(0));
    let (b, m, g) = (busy.clone(), most.clone(), gate.clone());
    let model = Model::new(Box::new(move |_| {
        let (busy, most, gate) = (b.clone(), m.clone(), g.clone());
        Box::pin(async move {
            most.fetch_max(busy.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
            gate.acquire().await.unwrap().forget();
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            busy.fetch_sub(1, Ordering::SeqCst);
            None
        })
    }));

    let phone = Phone::default();
    let meanwhile = async {
        let two = async {
            while busy.load(Ordering::SeqCst) < 2 {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        };
        tokio::time::timeout(PATIENCE, two).await.expect("two model calls at a time");
        // Time for a third to start, if anything let it
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        assert_eq!(busy.load(Ordering::SeqCst), 2);
        // Both calls hang, and the nudge goes out all the same
        nudge::tick(&env.state.db, &helpers(&env, &model), &phone, now).await.unwrap();
        let sent: Vec<(&str, String)> = phone.0.lock().unwrap().iter().map(|s| (s.kind, s.moment_id.clone())).collect();
        assert_eq!(sent, [("life_now", "lmom_dentist".to_string())]);
        gate.add_permits(100);
    };
    let (mut ready, ()) = tokio::join!(look(&env, &model, now), meanwhile);
    ready.sort();
    assert_eq!(ready, ids);
    assert_eq!((model.calls(), most.load(Ordering::SeqCst)), (9, 2));
}

#[tokio::test]
async fn without_maps_and_weather_the_card_is_still_ready() {
    let (env, pool) = on().await;
    trip(&pool, HOME, TRIP, 8).await;
    fact(&pool, TRIP, "flight.out.departure_airport", "Berlin Airport").await;
    fact(&pool, TRIP, "flight.out.departure", &(Utc::now() + Duration::days(8)).to_rfc3339()).await;

    assert_eq!(look(&env, &Model::plain(), Utc::now()).await, [TRIP]);
    assert_eq!(ready_on_today(&env).await, [TRIP]);
    let card = details(&env, TRIP).await;
    for (key, says) in [("weather", "I couldn't get the weather"), ("leave", "I couldn't get the drive time")] {
        let l = line(&card, key);
        assert!(l["state"] == "failed" && l["text"].as_str().is_some_and(|t| t.starts_with(says)), "{l}");
    }
    assert_eq!(line(&card, "packing")["state"], "ready", "{card}");
}

// ---------------------------------------------------------------- the weather, once the forecast reaches the day

/// What the weather service says to its nth lookup: the high, or why not.
type Sky = Box<dyn Fn(usize) -> BoxFuture<'static, Result<f64, String>> + Send + Sync>;

/// A weather service that keeps what it was asked. There is no map today.
struct Weather {
    asked: Mutex<Vec<(String, DateTime<Utc>)>>,
    now: Mutex<DateTime<Utc>>,
    sky: Sky,
}

impl Weather {
    fn new(sky: Sky) -> Arc<Self> {
        Arc::new(Weather { asked: Mutex::new(vec![]), now: Mutex::new(Utc::now()), sky })
    }

    fn fine() -> Arc<Self> {
        Weather::new(Box::new(|_| Box::pin(async { Ok(21.0) })))
    }

    /// `why` for the first `n` lookups, then an answer.
    fn after(n: usize, why: &'static str) -> Arc<Self> {
        Weather::new(Box::new(move |i| Box::pin(async move { if i <= n { Err(why.to_string()) } else { Ok(21.0) } })))
    }

    fn lookups(&self) -> usize {
        self.asked.lock().unwrap().len()
    }
}

#[async_trait]
impl LifeData for Weather {
    async fn fetch(&self, _: &SpaceId, ask: &DataAsk) -> Result<DataAnswer, String> {
        let DataAsk::Weather { place, at } = ask else { return Err("the map didn't answer".into()) };
        let n = {
            let mut asked = self.asked.lock().unwrap();
            asked.push((place.clone(), *at));
            asked.len()
        };
        let high = (self.sky)(n).await?;
        let fetched_at = *self.now.lock().unwrap();
        Ok(DataAnswer { value: json!({"high": high, "low": 12.0}), fetched_at, ttl_secs: 3600, credit: Some("Data from MET Norway".into()) })
    }
}

/// One look of the loop at `now`, with this weather.
async fn look_up(env: &Env, model: &Arc<Model>, weather: &Arc<Weather>, now: DateTime<Utc>) -> Vec<String> {
    *weather.now.lock().unwrap() = now;
    let deps = Deps { data: weather.clone(), ..helpers(env, model) };
    let heard = Heard::default();
    prepare::pass(&env.state.db, &deps, &heard, now).await.unwrap();
    heard.0.into_inner().unwrap()
}

/// A trip in 30 days whose card is ready, before any forecast. Returns when it was looked at: after
/// the trip was made, so 21 days later it is never more than 9 days away.
async fn ready_trip(env: &Env, pool: &SqlitePool, model: &Arc<Model>, weather: &Arc<Weather>) -> DateTime<Utc> {
    trip(pool, HOME, TRIP, 30).await;
    let now = Utc::now();
    assert_eq!(look_up(env, model, weather, now).await, [TRIP]);
    assert_eq!((state(pool, TRIP).await.as_str(), model.calls(), weather.lookups()), ("ready", 3, 0));
    now
}

/// Everything on the card but its weather line: the moment's own row, then its steps.
async fn all_but_weather(pool: &SqlitePool) -> Vec<(String, String, i64, Option<String>)> {
    sqlx::query_as(
        "SELECT id, state, version, CAST(state_at AS TEXT) FROM life_moments WHERE id = ?1 \
         UNION ALL SELECT * FROM (SELECT step_key || ' ' || CAST(updated_at AS TEXT), state, COALESCE(made_version, -1), \
           COALESCE(result, error) FROM life_steps WHERE moment_id = ?1 AND step_key != 'weather' ORDER BY step_key)",
    )
    .bind(TRIP)
    .fetch_all(pool)
    .await
    .unwrap()
}

/// The state of the weather step, if it has a row.
async fn weather_row(pool: &SqlitePool, moment: &str) -> Option<String> {
    sqlx::query_scalar("SELECT state FROM life_steps WHERE moment_id = ? AND step_key = 'weather'").bind(moment).fetch_optional(pool).await.unwrap()
}

async fn assert_the_weather_is_there(env: &Env) {
    let card = details(env, TRIP).await;
    let l = line(&card, "weather");
    assert!(l["state"] == "ready" && l.to_string().contains("High 21°C, low 12°C"), "{l}");
}

#[tokio::test]
async fn the_weather_comes_nine_days_before_and_nothing_else_changes() {
    let (env, pool) = on().await;
    let (model, weather) = (Model::plain(), Weather::fine());
    let now = ready_trip(&env, &pool, &model, &weather).await;
    let card = details(&env, TRIP).await;
    assert!(card["lines"].as_array().unwrap().iter().all(|l| l["step"] != "weather"), "nothing is said about the weather yet: {card}");
    let before = all_but_weather(&pool).await;

    // 10 days ahead the forecast doesn't reach the day
    assert!(look_up(&env, &model, &weather, now + Duration::days(20)).await.is_empty());
    assert_eq!((weather.lookups(), weather_row(&pool, TRIP).await), (0, None));

    // 9 days ahead it does: one lookup, one line
    let nine = now + Duration::days(21);
    assert_eq!(look_up(&env, &model, &weather, nine).await, [TRIP]);
    let starts_at: DateTime<Utc> = sqlx::query_scalar("SELECT starts_at FROM life_moments WHERE id = ?").bind(TRIP).fetch_one(&pool).await.unwrap();
    assert_eq!(*weather.asked.lock().unwrap(), [("Lisbon".to_string(), starts_at)]);
    assert_the_weather_is_there(&env).await;
    assert_eq!(ready_on_today(&env).await, [TRIP]);
    assert_eq!(model.calls(), 3, "no model is asked for it");
    assert_eq!(all_but_weather(&pool).await, before, "nothing else on the card changed");

    // It is asked for once
    assert!(look_up(&env, &model, &weather, nine + Duration::minutes(1)).await.is_empty());
    assert_eq!((weather.lookups(), model.calls()), (1, 3));
}

#[tokio::test]
async fn an_open_today_hears_that_the_weather_came_and_where_the_card_stands() {
    for yes in [false, true] {
        let (env, pool) = on().await;
        let (model, weather) = (Model::plain(), Weather::fine());
        let now = ready_trip(&env, &pool, &model, &weather).await;
        if yes {
            say_yes(&env, &pool).await;
        }
        let stands = state(&pool, TRIP).await;
        assert_eq!(stands == "ready", !yes, "{stands}");
        let mut events = env.state.event_sender.subscribe();

        let nine = now + Duration::days(21);
        *weather.now.lock().unwrap() = nine;
        let deps = Deps { data: weather.clone(), ..helpers(&env, &model) };
        prepare::pass(&env.state.db, &deps, &Today(env.state.clone()), nine).await.unwrap();
        let mut told = vec![];
        while let Ok(e) = events.try_recv() {
            let wire = e.to_wire();
            if wire["type"] == "life" {
                told.push(wire["data"].clone());
            }
        }
        assert_eq!(told, [json!({"space_id": HOME, "moment_id": TRIP, "state": stands})]);
    }
}

#[tokio::test]
async fn a_yes_with_the_version_from_before_the_weather_counts() {
    let (env, pool) = on().await;
    let (model, weather) = (Model::plain(), Weather::fine());
    let now = ready_trip(&env, &pool, &model, &weather).await;
    let seen = details(&env, TRIP).await["version"].as_i64().unwrap();

    look_up(&env, &model, &weather, now + Duration::days(21)).await;
    assert_eq!(weather.lookups(), 1);

    let body = json!({"version": seen, "left_out": []});
    let (s, v) = call(&env.app, "POST", &format!("/api/life/moments/{TRIP}/accept"), Some(body)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_the_weather_is_there(&env).await;
}

#[tokio::test]
async fn a_yes_while_the_weather_is_looked_up_counts_and_its_steps_run() {
    let (env, pool) = on().await;
    let model = Model::plain();
    let app = env.app.clone();
    let weather = Weather::new(Box::new(move |_| {
        let app = app.clone();
        Box::pin(async move {
            let (_, card) = call(&app, "GET", &format!("/api/life/moments/{TRIP}"), None).await;
            let body = json!({"version": card["version"], "left_out": []});
            let (s, v) = call(&app, "POST", &format!("/api/life/moments/{TRIP}/accept"), Some(body)).await;
            assert_eq!(s, StatusCode::OK, "{v}");
            Ok(21.0)
        })
    }));
    let now = ready_trip(&env, &pool, &model, &weather).await;

    look_up(&env, &model, &weather, now + Duration::days(21)).await;
    assert_eq!(weather.lookups(), 1);
    assert_eq!(state(&pool, TRIP).await, "done", "the yes ran its steps");
    assert_eq!(step(&pool, TRIP, "ooo").await.0, "done");
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_receipts WHERE action = 'calendar.add'").await, 1);
    assert_the_weather_is_there(&env).await;
    assert_eq!(model.calls(), 3);
}

#[tokio::test]
async fn a_card_after_the_yes_gets_its_weather_and_nothing_runs_again() {
    let (env, pool) = on().await;
    let (model, weather) = (Model::plain(), Weather::fine());
    let now = ready_trip(&env, &pool, &model, &weather).await;
    say_yes(&env, &pool).await;
    let before = all_but_weather(&pool).await;
    let receipts = count(&pool, "SELECT COUNT(*) FROM life_receipts").await;
    let reminders = count(&pool, "SELECT COUNT(*) FROM life_reminders").await;

    assert_eq!(look_up(&env, &model, &weather, now + Duration::days(21)).await, [TRIP]);
    assert_the_weather_is_there(&env).await;
    assert_eq!((weather.lookups(), model.calls()), (1, 3));
    assert_eq!(all_but_weather(&pool).await, before);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_receipts").await, receipts);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_reminders").await, reminders);
}

#[tokio::test]
async fn ten_to_fourteen_days_ahead_nothing_is_said_about_the_weather() {
    let (env, pool) = on().await;
    // As the real service answers for a day it doesn't reach
    let weather = Weather::after(usize::MAX, "the forecast doesn't cover that day");
    let ids = ["lmom_10", "lmom_11", "lmom_12", "lmom_14"];
    for (id, days) in ids.into_iter().zip([10, 11, 12, 14]) {
        trip(&pool, HOME, id, days).await;
    }

    let mut ready = look_up(&env, &Model::plain(), &weather, Utc::now()).await;
    ready.sort();
    assert_eq!(ready, ids);
    for id in ids {
        let card = details(&env, id).await;
        assert!(!card.to_string().contains("get the weather"), "{card}");
        assert_eq!(weather_row(&pool, id).await, None);
    }
    assert_eq!(weather.lookups(), 0, "a day the forecast can't reach isn't asked about");
}

#[tokio::test]
async fn a_forecast_that_ends_just_before_the_day_is_waited_for_without_a_line() {
    let (env, pool) = on().await;
    let (model, weather) = (Model::plain(), Weather::after(2, "the forecast doesn't cover that day"));
    trip(&pool, HOME, TRIP, 9).await;
    let now = Utc::now();

    assert_eq!(look_up(&env, &model, &weather, now).await, [TRIP]);
    assert_eq!((weather.lookups(), weather_row(&pool, TRIP).await), (1, None));
    // The same waits as a service that is down: 1 minute, then 10
    assert!(look_up(&env, &model, &weather, now + Duration::seconds(20)).await.is_empty());
    assert_eq!(weather.lookups(), 1);
    assert!(look_up(&env, &model, &weather, now + Duration::minutes(2)).await.is_empty(), "nothing changed on the card");
    assert_eq!((weather.lookups(), weather_row(&pool, TRIP).await), (2, None));
    assert!(look_up(&env, &model, &weather, now + Duration::minutes(8)).await.is_empty());
    assert_eq!(weather.lookups(), 2);

    assert_eq!(look_up(&env, &model, &weather, now + Duration::minutes(14)).await, [TRIP]);
    assert_the_weather_is_there(&env).await;
    assert_eq!((weather.lookups(), model.calls()), (3, 3));
}

#[tokio::test]
async fn weather_that_does_not_answer_says_so_and_is_asked_again_after_the_wait() {
    let (env, pool) = on().await;
    let (model, weather) = (Model::plain(), Weather::after(2, "the weather service didn't answer"));
    let now = ready_trip(&env, &pool, &model, &weather).await;
    let before = all_but_weather(&pool).await;
    let nine = now + Duration::days(21);

    assert_eq!(look_up(&env, &model, &weather, nine).await, [TRIP]);
    let couldnt = Some("I couldn't get the weather: the weather service didn't answer.".to_string());
    assert_eq!(step(&pool, TRIP, "weather").await, ("failed".to_string(), couldnt.clone()));

    // Never a lookup every minute: 1 minute, then 10
    assert!(look_up(&env, &model, &weather, nine + Duration::seconds(20)).await.is_empty());
    assert_eq!(weather.lookups(), 1);
    assert!(look_up(&env, &model, &weather, nine + Duration::minutes(2)).await.is_empty(), "the same line is no news");
    assert_eq!((weather.lookups(), step(&pool, TRIP, "weather").await.1), (2, couldnt));
    assert!(look_up(&env, &model, &weather, nine + Duration::minutes(8)).await.is_empty());
    assert_eq!(weather.lookups(), 2);

    // The answer takes the line's place
    assert_eq!(look_up(&env, &model, &weather, nine + Duration::minutes(14)).await, [TRIP]);
    assert_the_weather_is_there(&env).await;
    assert_eq!(step(&pool, TRIP, "weather").await.1, None);
    assert_eq!((weather.lookups(), model.calls()), (3, 3));
    assert_eq!(all_but_weather(&pool).await, before, "the card was never prepared again");
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_step_retries WHERE step_key = 'weather'").await, 0);
}

/// An old "I couldn't get the weather" doesn't stay while the forecast is only not there yet.
#[tokio::test]
async fn a_forecast_that_is_not_there_yet_takes_the_old_error_away() {
    for yes in [false, true] {
        let (env, pool) = on().await;
        let model = Model::plain();
        let weather = Weather::new(Box::new(|i| {
            Box::pin(async move {
                match i {
                    1 => Err("the weather service didn't answer".to_string()),
                    2 | 3 => Err("the forecast doesn't cover that day".to_string()),
                    _ => Ok(21.0),
                }
            })
        }));
        let now = ready_trip(&env, &pool, &model, &weather).await;
        if yes {
            say_yes(&env, &pool).await;
        }
        let before = all_but_weather(&pool).await;
        let nine = now + Duration::days(21);
        assert_eq!(look_up(&env, &model, &weather, nine).await, [TRIP]);
        assert_eq!(weather_row(&pool, TRIP).await.as_deref(), Some("failed"));

        // An open Today hears that the line went, once
        assert_eq!(look_up(&env, &model, &weather, nine + Duration::minutes(2)).await, [TRIP]);
        assert_eq!((weather.lookups(), weather_row(&pool, TRIP).await), (2, None));
        let card = details(&env, TRIP).await;
        assert!(!card.to_string().contains("get the weather"), "{card}");
        assert!(look_up(&env, &model, &weather, nine + Duration::minutes(14)).await.is_empty());
        assert_eq!((weather.lookups(), weather_row(&pool, TRIP).await), (3, None));

        // It is still waited for
        assert_eq!(look_up(&env, &model, &weather, nine + Duration::minutes(80)).await, [TRIP]);
        assert_the_weather_is_there(&env).await;
        assert_eq!((weather.lookups(), model.calls()), (4, 3));
        assert_eq!(all_but_weather(&pool).await, before, "nothing else on the card changed");
    }
}

#[tokio::test]
async fn a_card_prepared_while_the_weather_was_silent_gets_it_later() {
    let (env, pool) = on().await;
    let (model, weather) = (Model::plain(), Weather::after(1, "the weather service didn't answer"));
    trip(&pool, HOME, TRIP, 5).await;
    let now = Utc::now();
    assert_eq!(look_up(&env, &model, &weather, now).await, [TRIP]);
    assert_eq!(step(&pool, TRIP, "weather").await.0, "failed");
    let before = all_but_weather(&pool).await;

    assert_eq!(look_up(&env, &model, &weather, now + Duration::minutes(2)).await, [TRIP]);
    assert_the_weather_is_there(&env).await;
    assert_eq!((weather.lookups(), model.calls()), (2, 3));
    assert_eq!(all_but_weather(&pool).await, before);
}

#[tokio::test]
async fn an_appointments_umbrella_is_asked_about_again_too() {
    let (env, pool) = on().await;
    let id = "lmom_dentist";
    let (model, weather, now) = (Model::plain(), Weather::after(1, "the weather service didn't answer"), Utc::now());
    signal(&pool, HOME, &format!("lsig_{id}")).await;
    moment(&pool, HOME, id, "appointment", "Dentist", "noticed", now + Duration::hours(20)).await;
    fact(&pool, id, "event.title", "Dentist").await;
    fact(&pool, id, "place.address", "Main Street 1").await;

    assert_eq!(look_up(&env, &model, &weather, now).await, [id]);
    assert_eq!(step(&pool, id, "umbrella").await.0, "failed");
    let calls = model.calls();
    assert_eq!(look_up(&env, &model, &weather, now + Duration::minutes(2)).await, [id]);
    assert_eq!(step(&pool, id, "umbrella").await.0, "ready");
    assert_eq!((weather.lookups(), model.calls()), (2, calls));
}

#[tokio::test]
async fn weather_the_person_left_out_stays_out() {
    let (env, pool) = on().await;
    let (model, weather) = (Model::plain(), Weather::fine());
    let now = ready_trip(&env, &pool, &model, &weather).await;
    env.state.db.life_leave_out(&SpaceId::default_space(), TRIP, &[("weather", "auto")], now).await.unwrap();

    assert!(look_up(&env, &model, &weather, now + Duration::days(21)).await.is_empty());
    assert_eq!((weather.lookups(), weather_row(&pool, TRIP).await.as_deref()), (0, Some("left_out")));
}

#[tokio::test]
async fn with_lookups_or_life_off_the_weather_waits_until_they_are_on() {
    let (env, pool) = on().await;
    let (model, weather) = (Model::plain(), Weather::fine());
    let now = ready_trip(&env, &pool, &model, &weather).await;
    let (db, home) = (&env.state.db, SpaceId::default_space());
    let nine = now + Duration::days(21);

    let maps_off = LifeSettings { on: true, geo_on: false, ..Default::default() };
    for off in [maps_off, LifeSettings::default()] {
        db.set_life_settings(&home, &off, &[]).await.unwrap();
        assert!(look_up(&env, &model, &weather, nine).await.is_empty());
        assert_eq!((weather.lookups(), weather_row(&pool, TRIP).await), (0, None));
    }

    db.set_life_settings(&home, &LifeSettings { on: true, ..Default::default() }, &[]).await.unwrap();
    assert_eq!(look_up(&env, &model, &weather, nine).await, [TRIP]);
    assert_the_weather_is_there(&env).await;
}

#[tokio::test]
async fn a_trip_that_started_or_is_over_gets_no_weather() {
    let (env, pool) = on().await;
    let (model, weather) = (Model::plain(), Weather::fine());
    let now = ready_trip(&env, &pool, &model, &weather).await;

    for later in [Duration::days(30) + Duration::hours(1), Duration::days(32)] {
        assert!(look_up(&env, &model, &weather, now + later).await.is_empty());
    }
    assert_eq!((weather.lookups(), weather_row(&pool, TRIP).await), (0, None));
}

/// The person changes their mind while the lookup is out: what it brings is thrown away.
#[tokio::test]
async fn weather_nobody_wants_any_more_is_thrown_away() {
    let maps_off = LifeSettings { on: true, geo_on: false, ..Default::default() };
    for (what, off, left) in [
        ("left out", None, Some("left_out")),
        ("maps off", Some(maps_off), None),
        ("Life off", Some(LifeSettings::default()), None),
    ] {
        let (env, pool) = on().await;
        let (model, db) = (Model::plain(), env.state.db.clone());
        let weather = Weather::new(Box::new(move |_| {
            let (db, off) = (db.clone(), off.clone());
            Box::pin(async move {
                let home = SpaceId::default_space();
                match off {
                    Some(settings) => {
                        db.set_life_settings(&home, &settings, &[]).await.unwrap();
                    }
                    None => db.life_leave_out(&home, TRIP, &[("weather", "auto")], Utc::now()).await.unwrap(),
                }
                Ok(21.0)
            })
        }));
        let now = ready_trip(&env, &pool, &model, &weather).await;

        assert!(look_up(&env, &model, &weather, now + Duration::days(21)).await.is_empty(), "{what}");
        assert_eq!((weather.lookups(), weather_row(&pool, TRIP).await.as_deref()), (1, left), "{what}");
    }
}

#[tokio::test]
async fn forgetting_life_while_the_weather_is_looked_up_leaves_nothing_behind() {
    let (env, pool) = on().await;
    let (model, db) = (Model::plain(), env.state.db.clone());
    let weather = Weather::new(Box::new(move |_| {
        let db = db.clone();
        Box::pin(async move {
            db.life_forget(&SpaceId::default_space()).await.unwrap();
            Ok(21.0)
        })
    }));
    let now = ready_trip(&env, &pool, &model, &weather).await;

    assert!(look_up(&env, &model, &weather, now + Duration::days(21)).await.is_empty());
    assert_eq!(weather.lookups(), 1);
    for table in ["life_moments", "life_steps", "life_step_retries"] {
        assert_eq!(count(&pool, &format!("SELECT COUNT(*) FROM {table}")).await, 0, "{table}");
    }
}

/// The person did it all themselves: no weather comes later, whether the forecast didn't reach the
/// day yet or was just being waited for.
#[tokio::test]
async fn no_weather_is_looked_up_once_the_person_is_done() {
    let (env, pool) = on().await;
    let (model, weather) = (Model::plain(), Weather::fine());
    let now = ready_trip(&env, &pool, &model, &weather).await;
    only_the_yes(&pool, TRIP).await;
    env.state.db.life_apply(&SpaceId::default_space(), TRIP, Event::PersonDone).await.unwrap().unwrap();
    assert!(look_up(&env, &model, &weather, now + Duration::days(21)).await.is_empty());
    assert_eq!((weather.lookups(), weather_row(&pool, TRIP).await), (0, None));

    let (env, pool) = on().await;
    let id = "lmom_done_waiting";
    let weather = Weather::after(1, "the forecast doesn't cover that day");
    trip(&pool, HOME, id, 9).await;
    let now = Utc::now();
    assert_eq!(look_up(&env, &model, &weather, now).await, [id]);
    only_the_yes(&pool, id).await;
    env.state.db.life_apply(&SpaceId::default_space(), id, Event::PersonDone).await.unwrap().unwrap();
    assert!(look_up(&env, &model, &weather, now + Duration::minutes(3)).await.is_empty());
    assert_eq!(weather.lookups(), 1);
}

/// A map and a weather service, each with its own answers.
struct Both(Arc<Map>, Arc<Weather>);

#[async_trait]
impl LifeData for Both {
    async fn fetch(&self, space: &SpaceId, ask: &DataAsk) -> Result<DataAnswer, String> {
        match ask {
            DataAsk::Weather { .. } => self.1.fetch(space, ask).await,
            _ => self.0.fetch(space, ask).await,
        }
    }
}

/// The drive and the weather of one card each keep their own wait: neither holds the other up, and
/// neither is asked for again because the other is.
#[tokio::test]
async fn a_missing_drive_and_missing_weather_do_not_wait_for_each_other() {
    for (id, no_drive, no_weather) in [("lmom_both", 1, 1), ("lmom_drive_first", 1, 2), ("lmom_weather_first", 2, 1)] {
        let (env, pool) = on().await;
        flying(&pool, id, 8).await;
        let (model, map) = (Model::plain(), Map::silent_for(no_drive));
        let weather = Weather::after(no_weather, "the weather service didn't answer");
        let deps = helpers_with(&env, &model, Arc::new(Both(map.clone(), weather.clone())));
        let now = Utc::now();

        // Tried at once, after 1 minute, then after 10; a line that is there isn't asked for again
        for (tries, minutes) in [(1, 0), (2, 2), (2, 3), (3, 14), (3, 90)] {
            let at = now + Duration::minutes(minutes);
            *weather.now.lock().unwrap() = at;
            look_with(&env, &deps, at).await;
            let row = |missing| if tries > missing { "ready" } else { "failed" };
            let seen = (map.asked(), step(&pool, id, "leave").await.0, weather.lookups(), step(&pool, id, "weather").await.0);
            let want = (tries.min(no_drive + 1), row(no_drive).to_string(), tries.min(no_weather + 1), row(no_weather).to_string());
            assert_eq!(seen, want, "{id} after {minutes} minutes");
        }
        assert_eq!((state(&pool, id).await.as_str(), model.calls()), ("ready", 3), "{id}: the card is never prepared again");
    }
}

// ---------------------------------------------------------------- the server's own helpers

#[tokio::test]
async fn the_server_reads_looks_up_and_shares_with_its_real_helpers() {
    let (env, pool) = on().await;
    let deps = life_runner_routes::deps(&env.state);
    // The stand-ins answer all three with "comes in a later kwant"
    assert_eq!(deps.pockets.guests_acted(&SpaceId::default_space(), "nope").await, Ok(0));
    // Lookups switched off for the space: the real ones say so, and nothing is sent
    let maps_off = LifeSettings { on: true, geo_on: false, ..Default::default() };
    env.state.db.set_life_settings(&SpaceId::default_space(), &maps_off, &[]).await.unwrap();
    let ask = DataAsk::Weather { place: "Lisbon".into(), at: Utc::now() + Duration::days(3) };
    assert_eq!(deps.data.fetch(&SpaceId::default_space(), &ask).await.err().as_deref(), Some(GEO_OFF));
    // Today's spending stop is reached: the server's reader says so before it asks anyone
    env.state.db.set_setting(spend_stop::SETTING_TOKENS, "1").await.unwrap();
    spend_stop::book(&env.state, 10, None).await;
    let list = ReadRequest {
        space_id: HOME.into(),
        started: Started::Background,
        ask: Ask::Gen { shape: GenShape::List, template: "packing".into() },
        text: "Lisbon, five days".into(),
        facts: BTreeMap::new(),
    };
    let answer = deps.reader.read(&list).await;
    assert!(matches!(answer, Err(ReadError::SpendStop(_))), "{answer:?}");
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_reads").await, 0, "nothing was asked");
}

async fn say_yes(env: &Env, pool: &SqlitePool) {
    yes_to(env, pool, TRIP, &[]).await;
}

async fn yes_to(env: &Env, pool: &SqlitePool, id: &str, left_out: &[&str]) {
    let version: i64 = sqlx::query_scalar("SELECT version FROM life_moments WHERE id = ?").bind(id).fetch_one(pool).await.unwrap();
    let body = json!({"version": version, "left_out": left_out});
    let (s, v) = call(&env.app, "POST", &format!("/api/life/moments/{id}/accept"), Some(body)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
}

#[tokio::test]
async fn the_shared_page_is_made_after_the_yes_and_undo_ends_it() {
    let (env, pool) = on().await;
    env.state.db.set_setting(kwnt::pocket::address::PUBLIC_URL_SETTING, "https://trips.example.com").await.unwrap();
    trip(&pool, HOME, TRIP, 30).await;
    fact(&pool, TRIP, "people", "Anna, Ben").await;
    assert_eq!(look(&env, &Model::plain(), Utc::now()).await, [TRIP]);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM pocket_apps").await, 0, "not before the yes");

    say_yes(&env, &pool).await;
    let (receipt, detail): (String, String) =
        sqlx::query_as("SELECT id, detail FROM life_receipts WHERE action = 'pocket.create'").fetch_one(&pool).await.unwrap();
    let (code, kit, page): (String, String, String) = sqlx::query_as("SELECT code, kit, state FROM pocket_apps").fetch_one(&pool).await.unwrap();
    assert_eq!((kit.as_str(), page.as_str()), ("split", "open"));
    let detail: Value = serde_json::from_str(&detail).unwrap();
    assert_eq!(detail["link"], format!("https://trips.example.com/p/{code}"));

    let (s, v) = call(&env.app, "POST", &format!("/api/life/receipts/{receipt}/undo"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM pocket_apps WHERE state = 'open'").await, 0);
}

#[tokio::test]
async fn a_page_nobody_could_open_is_not_left_behind() {
    let (env, pool) = on().await;
    trip(&pool, HOME, TRIP, 30).await;
    fact(&pool, TRIP, "people", "Anna, Ben").await;
    assert_eq!(look(&env, &Model::plain(), Utc::now()).await, [TRIP]);

    say_yes(&env, &pool).await;
    let (made, error) = step(&pool, TRIP, "split").await;
    assert_eq!(made, "failed");
    assert_eq!(error.as_deref(), Some("I couldn't make the split link: kwant has no address yet that other people can open."));
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_receipts WHERE action = 'pocket.create'").await, 0);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM pocket_apps WHERE state = 'open'").await, 0);
}

// ---------------------------------------------------------------- a yes at the wrong moment
//
// Each trip here has its own id: a card is held by one pass at a time in the whole process.

/// A trip with a flight, so its card has a drive to the airport and both reminders.
async fn flying(pool: &SqlitePool, id: &str, days: i64) {
    trip(pool, HOME, id, days).await;
    fact(pool, id, "flight.out.departure_airport", "Berlin Airport").await;
    fact(pool, id, "flight.out.departure", &(Utc::now() + Duration::days(days)).to_rfc3339()).await;
}

/// The travel note's model is busy the first time: the loop takes the ready card again later.
fn note_fails_once() -> Arc<Model> {
    let once = Arc::new(AtomicBool::new(false));
    Model::new(Box::new(move |template| {
        let busy = template == "travel_note" && !once.swap(true, Ordering::SeqCst);
        Box::pin(async move { busy.then_some(ReadError::Unavailable) })
    }))
}

/// The reminders that are set, by name.
async fn armed(pool: &SqlitePool, id: &str) -> Vec<String> {
    sqlx::query_scalar("SELECT at_key FROM life_reminders WHERE moment_id = ? ORDER BY at_key").bind(id).fetch_all(pool).await.unwrap()
}

async fn receipts(pool: &SqlitePool, id: &str, action: &str) -> Vec<(String, String)> {
    sqlx::query_as("SELECT id, summary FROM life_receipts WHERE moment_id = ? AND action = ?").bind(id).bind(action).fetch_all(pool).await.unwrap()
}

async fn leave_at(pool: &SqlitePool, id: &str) -> Value {
    let result: Option<String> =
        sqlx::query_scalar("SELECT result FROM life_steps WHERE moment_id = ? AND step_key = 'leave'").bind(id).fetch_one(pool).await.unwrap();
    serde_json::from_str::<Value>(&result.unwrap_or_else(|| "null".into())).unwrap()["leave_at"].clone()
}

/// The person says yes while a pass holds the card. The pass goes on only once the yes is in and
/// its steps had time to start.
async fn yes_while_held(env: &Env, pool: &SqlitePool, id: &str, held: Held) {
    tokio::time::timeout(PATIENCE, held.reached()).await.expect("no pass got there");
    let let_go = async {
        let yes_is_in = async {
            while state(pool, id).await != "accepted" {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        };
        tokio::time::timeout(PATIENCE, yes_is_in).await.expect("the yes never came in");
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        held.go();
    };
    tokio::join!(yes_to(env, pool, id, &[]), let_go);
}

#[tokio::test]
async fn a_yes_just_as_a_failed_step_is_retried_still_sets_the_reminders() {
    let (env, pool) = on().await;
    let id = "lmom_yes_at_retry";
    flying(&pool, id, 10).await;
    let deps = helpers_with(&env, &note_fails_once(), Map::silent_for(0));
    let now = Utc::now();
    assert_eq!(look_with(&env, &deps, now).await, [id]);

    let held = hold::next(id, At::Taken);
    tokio::join!(look_with(&env, &deps, now + Duration::minutes(3)), yes_while_held(&env, &pool, id, held));
    assert_eq!(armed(&pool, id).await, ["checkin_opens", "leave"]);
    assert_eq!(step(&pool, id, "remind").await.0, "done");

    // The next look finds nothing left to do
    assert!(look_with(&env, &deps, now + Duration::minutes(5)).await.is_empty());
    assert_eq!(armed(&pool, id).await, ["checkin_opens", "leave"]);
    assert_eq!(receipts(&pool, id, "reminder.arm").await.len(), 1);
    assert_eq!(receipts(&pool, id, "calendar.add").await.len(), 1);
}

#[tokio::test]
async fn a_yes_while_a_pass_looks_at_the_ready_card_still_sets_the_reminders() {
    let (env, pool) = on().await;
    let (id, space) = ("lmom_yes_at_look", SpaceId::default_space());
    flying(&pool, id, 10).await;
    let deps = helpers_with(&env, &Model::plain(), Map::silent_for(0));
    runner::prepare(&env.state.db, &deps, &space, id, Utc::now()).await.unwrap();
    assert_eq!(state(&pool, id).await, "ready");

    let held = hold::next(id, At::Taken);
    let (pass, ()) = tokio::join!(runner::prepare(&env.state.db, &deps, &space, id, Utc::now()), yes_while_held(&env, &pool, id, held));
    pass.unwrap();
    assert_eq!(armed(&pool, id).await, ["checkin_opens", "leave"]);
    assert_eq!(receipts(&pool, id, "reminder.arm").await.len(), 1);
}

#[tokio::test]
async fn a_yes_the_moment_the_card_is_ready_still_sets_the_reminders() {
    let (env, pool) = on().await;
    let (id, space) = ("lmom_yes_at_end", SpaceId::default_space());
    flying(&pool, id, 10).await;
    let deps = helpers_with(&env, &Model::plain(), Map::silent_for(0));

    let held = hold::next(id, At::Settled);
    let (pass, ()) = tokio::join!(runner::prepare(&env.state.db, &deps, &space, id, Utc::now()), yes_while_held(&env, &pool, id, held));
    pass.unwrap();
    assert_eq!(armed(&pool, id).await, ["checkin_opens", "leave"]);
    assert_eq!(receipts(&pool, id, "reminder.arm").await.len(), 1);
}

/// The person's yes is stored, and kwant stops before any of its steps.
async fn only_the_yes(pool: &SqlitePool, id: &str) {
    let now = Utc::now();
    sqlx::query("UPDATE life_moments SET state = 'accepted', accepted_by = 'person', accepted_at = ? WHERE id = ?")
        .bind(now)
        .bind(id)
        .execute(pool)
        .await
        .unwrap();
}

async fn set_step(pool: &SqlitePool, id: &str, key: &str, to: &str) {
    let set = sqlx::query("UPDATE life_steps SET state = ? WHERE moment_id = ? AND step_key = ?").bind(to).bind(id).bind(key).execute(pool).await;
    assert_eq!(set.unwrap().rows_affected(), 1, "no {key} step");
}

#[tokio::test]
async fn a_restart_right_after_the_yes_runs_its_steps_once() {
    let (env, pool) = on().await;
    let id = "lmom_yes_then_restart";
    flying(&pool, id, 10).await;
    let deps = helpers_with(&env, &Model::plain(), Map::silent_for(0));
    let now = Utc::now();
    assert_eq!(look_with(&env, &deps, now).await, [id]);
    set_step(&pool, id, "calendar", "left_out").await;
    only_the_yes(&pool, id).await;

    assert_eq!(look_with(&env, &deps, now + Duration::minutes(1)).await, [id]);
    assert_eq!(armed(&pool, id).await, ["checkin_opens", "leave"]);
    assert_eq!(state(&pool, id).await, "done");
    assert_eq!(receipts(&pool, id, "calendar.add").await.len(), 0, "what the person left out stays out");

    assert!(look_with(&env, &deps, now + Duration::minutes(2)).await.is_empty());
    assert_eq!(armed(&pool, id).await, ["checkin_opens", "leave"]);
    assert_eq!(receipts(&pool, id, "reminder.arm").await.len(), 1);
}

#[tokio::test]
async fn a_restart_between_two_steps_goes_on_and_repeats_none() {
    let (env, pool) = on().await;
    let id = "lmom_half_done";
    flying(&pool, id, 10).await;
    let deps = helpers_with(&env, &Model::plain(), Map::silent_for(0));
    let now = Utc::now();
    assert_eq!(look_with(&env, &deps, now).await, [id]);
    only_the_yes(&pool, id).await;
    sqlx::query("UPDATE life_moments SET state = 'doing' WHERE id = ?").bind(id).execute(&pool).await.unwrap();
    set_step(&pool, id, "ooo", "done").await;
    // Nobody knows whether this one finished
    set_step(&pool, id, "calendar", "doing").await;

    assert_eq!(look_with(&env, &deps, now + Duration::minutes(1)).await, [id]);
    assert_eq!(armed(&pool, id).await, ["checkin_opens", "leave"]);
    let (calendar, says) = step(&pool, id, "calendar").await;
    assert!(calendar == "failed" && says.as_deref().is_some_and(|s| s.contains("stopped part way")), "{calendar} {says:?}");
    for ran_before in ["calendar.add", "draft.text"] {
        assert_eq!(receipts(&pool, id, ran_before).await.len(), 0, "{ran_before} ran again");
    }
    assert!(look_with(&env, &deps, now + Duration::minutes(2)).await.is_empty());
    assert_eq!(receipts(&pool, id, "reminder.arm").await.len(), 1);
}

#[tokio::test]
async fn a_space_that_moved_away_is_not_worked_on_here() {
    let (env, pool) = on().await;
    let id = "lmom_moved";
    flying(&pool, id, 10).await;
    let deps = helpers_with(&env, &Model::plain(), Map::silent_for(0));
    let now = Utc::now();
    assert_eq!(look_with(&env, &deps, now).await, [id]);
    only_the_yes(&pool, id).await;

    env.state.db.set_space_moved(&SpaceId::default_space(), "https://other.example.com", "spc_there").await.unwrap();
    assert!(look_with(&env, &deps, now + Duration::minutes(1)).await.is_empty());
    assert!(armed(&pool, id).await.is_empty(), "the other server sets them");

    assert!(env.state.db.clear_space_moved(&SpaceId::default_space()).await.unwrap());
    assert_eq!(look_with(&env, &deps, now + Duration::minutes(2)).await, [id]);
    assert_eq!(armed(&pool, id).await, ["checkin_opens", "leave"]);
}

// ---------------------------------------------------------------- the drive

#[tokio::test]
async fn a_good_leave_time_stays_when_the_map_fails_later() {
    let (env, pool) = on().await;
    let id = "lmom_keeps_leave";
    flying(&pool, id, 10).await;
    let map = Map::new(Box::new(|asked| if asked == 0 { Ok(40) } else { Err(MAP_SILENT) }));
    let deps = helpers_with(&env, &note_fails_once(), map.clone());
    let now = Utc::now();
    assert_eq!(look_with(&env, &deps, now).await, [id]);
    let known = leave_at(&pool, id).await;
    assert!(known.is_string(), "{known}");

    // The note's retry comes 70 minutes later, too late to use the drive as it is
    assert_eq!(look_with(&env, &deps, now + Duration::minutes(70)).await, [id]);
    assert_eq!((map.asked(), step(&pool, id, "travel").await.0.as_str()), (2, "ready"));
    assert_eq!(step(&pool, id, "leave").await, ("ready".to_string(), None));
    assert_eq!(leave_at(&pool, id).await, known);
}

#[tokio::test]
async fn a_newer_drive_replaces_the_old_one() {
    let (env, pool) = on().await;
    let id = "lmom_newer_drive";
    flying(&pool, id, 10).await;
    let map = Map::new(Box::new(|asked| Ok(if asked == 0 { 40 } else { 55 })));
    let deps = helpers_with(&env, &note_fails_once(), map.clone());
    let now = Utc::now();
    assert_eq!(look_with(&env, &deps, now).await, [id]);
    let at = |v: Value| DateTime::parse_from_rfc3339(v.as_str().unwrap()).unwrap();
    let first = at(leave_at(&pool, id).await);

    assert_eq!(look_with(&env, &deps, now + Duration::minutes(70)).await, [id]);
    assert_eq!(first - at(leave_at(&pool, id).await), Duration::minutes(15));
}

#[tokio::test]
async fn a_drive_that_failed_is_asked_again_and_nothing_else_is() {
    let (env, pool) = on().await;
    let id = "lmom_drive_again";
    flying(&pool, id, 10).await;
    let (model, map) = (Model::plain(), Map::silent_for(1));
    let deps = helpers_with(&env, &model, map.clone());
    let now = Utc::now();
    assert_eq!(look_with(&env, &deps, now).await, [id]);
    assert_eq!((step(&pool, id, "leave").await.0.as_str(), map.asked()), ("failed", 1));

    // A minute later, never earlier
    assert!(look_with(&env, &deps, now + Duration::seconds(20)).await.is_empty());
    assert_eq!(map.asked(), 1);

    assert_eq!(look_with(&env, &deps, now + Duration::minutes(3)).await, [id]);
    assert_eq!((step(&pool, id, "leave").await.0.as_str(), map.asked(), model.calls()), ("ready", 2, 3));
    assert_eq!(state(&pool, id).await, "ready");
    assert!(armed(&pool, id).await.is_empty(), "nothing is set before the yes");

    assert!(look_with(&env, &deps, now + Duration::hours(3)).await.is_empty());
    assert_eq!(map.asked(), 2);
    yes_to(&env, &pool, id, &[]).await;
    assert_eq!(armed(&pool, id).await, ["checkin_opens", "leave"]);
}

#[tokio::test]
async fn a_drive_that_comes_after_the_yes_sets_the_reminder_and_one_undo_takes_both() {
    let (env, pool) = on().await;
    let id = "lmom_drive_after_yes";
    flying(&pool, id, 10).await;
    let deps = helpers_with(&env, &Model::plain(), Map::silent_for(1));
    let now = Utc::now();
    assert_eq!(look_with(&env, &deps, now).await, [id]);
    yes_to(&env, &pool, id, &[]).await;
    assert_eq!(armed(&pool, id).await, ["checkin_opens"]);

    assert_eq!(look_with(&env, &deps, now + Duration::minutes(3)).await, [id]);
    assert_eq!(armed(&pool, id).await, ["checkin_opens", "leave"]);
    // Never older than the yes: the nudge would drop it
    let old = "SELECT COUNT(*) FROM life_reminders r JOIN life_moments m ON m.id = r.moment_id WHERE r.created_at < m.accepted_at";
    assert_eq!(count(&pool, old).await, 0);
    let set = receipts(&pool, id, "reminder.arm").await;
    assert_eq!((set.len(), set[0].1.as_str()), (1, "2 reminders set"));
    assert!(look_with(&env, &deps, now + Duration::minutes(5)).await.is_empty());
    assert_eq!(armed(&pool, id).await, ["checkin_opens", "leave"]);

    let (s, v) = call(&env.app, "POST", &format!("/api/life/receipts/{}/undo", set[0].0), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(armed(&pool, id).await.is_empty());
}

#[tokio::test]
async fn a_late_drive_sets_no_reminder_the_person_did_not_want() {
    let (env, pool) = on().await;
    let (without, undone) = ("lmom_no_reminder", "lmom_undone_reminder");
    flying(&pool, without, 10).await;
    flying(&pool, undone, 11).await;
    let deps = helpers_with(&env, &Model::plain(), Map::silent_for(2));
    let now = Utc::now();
    assert_eq!(look_with(&env, &deps, now).await.len(), 2);
    yes_to(&env, &pool, without, &["remind"]).await;
    yes_to(&env, &pool, undone, &[]).await;
    let set = receipts(&pool, undone, "reminder.arm").await;
    let (s, v) = call(&env.app, "POST", &format!("/api/life/receipts/{}/undo", set[0].0), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");

    look_with(&env, &deps, now + Duration::minutes(3)).await;
    for id in [without, undone] {
        assert_eq!(step(&pool, id, "leave").await.0, "ready", "{id}: the card still says when to leave");
        assert!(armed(&pool, id).await.is_empty(), "{id}");
    }
}

#[tokio::test]
async fn nothing_is_looked_up_once_the_person_is_done() {
    let (env, pool) = on().await;
    let id = "lmom_done_by_hand";
    flying(&pool, id, 10).await;
    let map = Map::silent_for(1);
    let deps = helpers_with(&env, &Model::plain(), map.clone());
    let now = Utc::now();
    assert_eq!(look_with(&env, &deps, now).await, [id]);
    only_the_yes(&pool, id).await;
    env.state.db.life_apply(&SpaceId::default_space(), id, Event::PersonDone).await.unwrap().unwrap();

    assert!(look_with(&env, &deps, now + Duration::minutes(3)).await.is_empty());
    assert_eq!((map.asked(), step(&pool, id, "leave").await.0.as_str()), (1, "failed"));
    assert!(armed(&pool, id).await.is_empty());
}

#[tokio::test]
async fn the_drive_is_not_asked_for_once_it_is_too_late_to_leave() {
    let (env, pool) = on().await;
    let id = "lmom_too_late";
    let now = Utc::now();
    // At the airport in an hour, two hours before the flight
    trip(&pool, HOME, id, 0).await;
    sqlx::query("UPDATE life_moments SET starts_at = ? WHERE id = ?").bind(now + Duration::hours(3)).bind(id).execute(&pool).await.unwrap();
    fact(&pool, id, "flight.out.departure_airport", "Berlin Airport").await;
    fact(&pool, id, "flight.out.departure", &(now + Duration::hours(3)).to_rfc3339()).await;
    let map = Map::silent_for(usize::MAX);
    let deps = helpers_with(&env, &Model::plain(), map.clone());
    assert_eq!(look_with(&env, &deps, now).await, [id]);

    // Its tries: after 1 minute, then 10, then hourly
    for (minutes, asked) in [(3, 2), (8, 2), (20, 3), (50, 3), (95, 3), (170, 3)] {
        look_with(&env, &deps, now + Duration::minutes(minutes)).await;
        assert_eq!(map.asked(), asked, "after {minutes} minutes");
    }
}

#[tokio::test]
async fn a_place_the_map_does_not_know_is_asked_about_once() {
    let (env, pool) = on().await;
    let id = "lmom_unknown_place";
    // Two days later the forecast still doesn't reach it: only the drive is looked at here
    flying(&pool, id, 12).await;
    let map = Map::new(Box::new(|_| Err("kwant couldn't find that place on the map")));
    let deps = helpers_with(&env, &Model::plain(), map.clone());
    let now = Utc::now();
    assert_eq!(look_with(&env, &deps, now).await, [id]);
    for hours in [1, 5, 48] {
        assert!(look_with(&env, &deps, now + Duration::hours(hours)).await.is_empty());
    }
    assert_eq!((map.asked(), step(&pool, id, "leave").await.0.as_str()), (1, "failed"));
}

#[tokio::test]
async fn switching_lookups_on_gets_the_missing_drive() {
    let (env, pool) = on().await;
    let id = "lmom_lookups_on";
    flying(&pool, id, 10).await;
    let lookups = |geo_on| LifeSettings { on: true, geo_on, ..Default::default() };
    env.state.db.set_life_settings(&SpaceId::default_space(), &lookups(false), &[]).await.unwrap();
    let map = Map::silent_for(0);
    let deps = helpers_with(&env, &Model::plain(), map.clone());
    let now = Utc::now();
    assert_eq!(look_with(&env, &deps, now).await, [id]);
    assert!(look_with(&env, &deps, now + Duration::minutes(3)).await.is_empty());
    assert_eq!((map.asked(), step(&pool, id, "leave").await.0.as_str()), (0, "failed"));

    env.state.db.set_life_settings(&SpaceId::default_space(), &lookups(true), &[]).await.unwrap();
    assert_eq!(look_with(&env, &deps, now + Duration::minutes(4)).await, [id]);
    assert_eq!((map.asked(), step(&pool, id, "leave").await.0.as_str()), (1, "ready"));
}
