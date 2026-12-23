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
    Ask, DataAnswer, DataAsk, Deps, GenItem, GenShape, LifeData, LifeReader, ReadError, ReadOutput, ReadRequest, Started,
};
use kwnt::life::nudge::{self, Push, Sent};
use kwnt::life::prepare::{self, CardReady, Today};
use kwnt::life::runner::GEO_OFF;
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

/// The server's own helpers, with this model and no maps.
fn helpers(env: &Env, model: &Arc<Model>) -> Deps {
    Deps { data: Arc::new(NoMap), reader: model.clone(), pockets: life_runner_routes::deps(&env.state).pockets }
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
    let heard = Heard::default();
    prepare::pass(&env.state.db, &helpers(env, model), &heard, now).await.unwrap();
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
    trip(&pool, HOME, TRIP, 10).await;
    fact(&pool, TRIP, "flight.out.departure_airport", "Berlin Airport").await;
    fact(&pool, TRIP, "flight.out.departure", &(Utc::now() + Duration::days(10)).to_rfc3339()).await;

    assert_eq!(look(&env, &Model::plain(), Utc::now()).await, [TRIP]);
    assert_eq!(ready_on_today(&env).await, [TRIP]);
    let card = details(&env, TRIP).await;
    for (key, says) in [("weather", "I couldn't get the weather"), ("leave", "I couldn't get the drive time")] {
        let l = line(&card, key);
        assert!(l["state"] == "failed" && l["text"].as_str().is_some_and(|t| t.starts_with(says)), "{l}");
    }
    assert_eq!(line(&card, "packing")["state"], "ready", "{card}");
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
        asked: Default::default(),
    };
    let answer = deps.reader.read(&list).await;
    assert!(matches!(answer, Err(ReadError::SpendStop(_))), "{answer:?}");
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM life_reads").await, 0, "nothing was asked");
}

async fn say_yes(env: &Env, pool: &SqlitePool) {
    let version: i64 = sqlx::query_scalar("SELECT version FROM life_moments WHERE id = ?").bind(TRIP).fetch_one(pool).await.unwrap();
    let body = json!({"version": version, "left_out": []});
    let (s, v) = call(&env.app, "POST", &format!("/api/life/moments/{TRIP}/accept"), Some(body)).await;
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
