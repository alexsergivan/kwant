//! kwant Life's map and weather answers on the cards (`life/data.rs`): the exact values the runner
//! and Today read, plain error words, no storm of retries, and only a place ever leaves.
//!
//! Every provider points at one local stub, which records each request. Nothing here reaches the
//! internet, and every address is made up.

use axum::{
    http::{HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
    Router,
};
use chrono::{DateTime, Duration, NaiveTime, TimeZone, Utc};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{life_switch::LifeSettings, spaces::SpaceId, Database, DbError},
    life::{
        data::{data_with, server_data},
        deps::{DataAnswer, DataAsk, Deps, LifeData, NotYet},
        geo::{Gates, Geo, GeoConfig, Providers},
        runner::{self, Prepared},
    },
    router::LayaRouter,
    server::AppState,
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use tempfile::{tempdir, TempDir};
use tokio::sync::Semaphore;

/// The address in Settings, and what a map is asked for it (no house number).
const HOME: &str = "Musterstrasse 5, 12345 Musterstadt";
const HOME_SENT: &str = "Musterstrasse, 12345 Musterstadt";
const HOME_EXACT: (f64, f64) = (52.52437, 13.40912);
/// Already at 2 decimals, so nothing is added for the leg to the rounded start.
const HOME_ROUND: (f64, f64) = (52.52, 13.41);
const PLACE: &str = "Beispielallee 7, 12345 Beispielstadt";
const PLACE_AT: (f64, f64) = (52.50123, 13.38456);
const OTHER: &str = "Andereweg 1, 54321 Anderstadt";
const NOWHERE: &str = "Nirgendwo 9, 99999 Nirgendwo";
/// Without a postcode, and about 600 km from [`HOME`].
const FAR: &str = "Fernweg 3, Fernstadt";

#[derive(Clone, Debug)]
struct Seen {
    path: String,
    query: String,
    headers: HeaderMap,
}

impl Seen {
    fn param(&self, name: &str) -> String {
        url::form_urlencoded::parse(self.query.as_bytes()).find(|(k, _)| k == name).map(|(_, v)| v.to_string()).unwrap_or_default()
    }
}

struct Stub {
    seen: Mutex<Vec<Seen>>,
    home: Mutex<(f64, f64)>,
    /// Temperatures by time, as MET Norway lists them.
    temps: Mutex<Vec<(DateTime<Utc>, f64)>>,
    /// Answer a forecast that is asked again with 304.
    unchanged: Mutex<bool>,
    route_secs: Mutex<f64>,
    parks: Mutex<Value>,
    /// Paths that answer with this status instead.
    broken: Mutex<Vec<(&'static str, u16)>>,
    /// Paths whose answer waits until the test lets it go.
    held: Mutex<Option<(&'static str, Arc<Semaphore>)>>,
}

impl Stub {
    fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }
    fn hits(&self, prefix: &str) -> Vec<Seen> {
        self.seen().into_iter().filter(|s| s.path.starts_with(prefix)).collect()
    }
    fn break_with(&self, prefix: &'static str, status: u16) {
        self.broken.lock().unwrap().push((prefix, status));
    }
    /// Holds every answer under `prefix` until the returned gate is closed.
    fn hold(&self, prefix: &'static str) -> Arc<Semaphore> {
        let gate = Arc::new(Semaphore::new(0));
        *self.held.lock().unwrap() = Some((prefix, gate.clone()));
        gate
    }
}

/// The map's first match, in the fields Nominatim gives. Like the real one, it has a match for
/// nearly everything.
fn on_the_map(q: &str, home: (f64, f64)) -> Value {
    let town = |name: &str, at| (at, "boundary", "administrative", "city", name.to_string(), 0.6, format!("{name}, Deutschland"));
    let house = |label: &str, at| (at, "place", "house", "place", String::new(), 0.00005, label.to_string());
    let ((lat, lon), category, kind, address, name, importance, label) = match q {
        "Musterstadt" => town(q, home),
        "Beispielstadt" => town(q, PLACE_AT),
        q if q.contains("Musterstadt") => {
            (home, "highway", "residential", "road", "Musterstrasse".into(), 0.05, "Musterstrasse, Altviertel, Musterstadt, 12345, Deutschland".into())
        }
        q if q.contains("Beispielstadt") || q == "Beispielallee 7" => house("7, Beispielallee, Mitte, Beispielstadt, 12345, Deutschland", PLACE_AT),
        q if q.contains("Anderstadt") => house("1, Andereweg, Anderstadt, 54321, Deutschland", (48.1, 11.5)),
        q if q.contains("Fernstadt") => house("3, Fernweg, Fernstadt, 77777, Deutschland", (47.2, 12.0)),
        q if q.contains("Nirgendwo") => return json!([]),
        // Some spot on earth that happens to fit a word
        q => ((43.6, 3.9), "building", "yes", "building", q.to_string(), 0.08, format!("{q}, 2, Rue Exemple, Exempleville, 34000, France")),
    };
    json!([{
        "lat": lat.to_string(), "lon": lon.to_string(), "category": category, "type": kind, "addresstype": address,
        "name": name, "importance": importance, "display_name": label,
    }])
}

fn answer(stub: &Stub, uri: &Uri, headers: HeaderMap) -> Response {
    let seen = Seen { path: uri.path().into(), query: uri.query().unwrap_or("").into(), headers };
    stub.seen.lock().unwrap().push(seen.clone());
    if let Some((_, status)) = stub.broken.lock().unwrap().iter().find(|(p, _)| seen.path.starts_with(*p)) {
        return StatusCode::from_u16(*status).unwrap().into_response();
    }
    let json = |v: Value| ([("content-type", "application/json")], v.to_string()).into_response();
    if seen.path.starts_with("/nominatim/search") || seen.path.starts_with("/proxy/search") {
        json(on_the_map(&seen.param("q"), *stub.home.lock().unwrap()))
    } else if seen.path.starts_with("/met/") {
        if *stub.unchanged.lock().unwrap() && seen.headers.contains_key("if-modified-since") {
            return StatusCode::NOT_MODIFIED.into_response();
        }
        let series: Vec<Value> = stub
            .temps
            .lock()
            .unwrap()
            .iter()
            .map(|(t, c)| json!({"time": t.to_rfc3339(), "data": {"instant": {"details": {"air_temperature": c}}}}))
            .collect();
        let http_date = |t: DateTime<Utc>| t.format("%a, %d %b %Y %H:%M:%S GMT").to_string();
        let now = Utc::now();
        let head = [
            ("content-type", "application/json".to_string()),
            ("last-modified", http_date(now)),
            ("expires", http_date(now + Duration::hours(2))),
        ];
        (head, json!({"properties": {"timeseries": series}}).to_string()).into_response()
    } else if seen.path.starts_with("/overpass/") {
        json(json!({"elements": *stub.parks.lock().unwrap()}))
    } else if seen.path.starts_with("/osrm/") {
        json(json!({"code": "Ok", "routes": [{"duration": *stub.route_secs.lock().unwrap(), "distance": 8000.0}]}))
    } else {
        StatusCode::NOT_FOUND.into_response()
    }
}

struct Env {
    stub: Arc<Stub>,
    base: String,
    db: Database,
    data: Arc<dyn LifeData>,
    tmp: TempDir,
}

/// A self-hosted kwant with the person's address in Settings.
async fn env() -> Env {
    let stub = Arc::new(Stub {
        seen: Mutex::default(),
        home: Mutex::new(HOME_EXACT),
        temps: Mutex::new(vec![(noon_tomorrow(), 4.4)]),
        unchanged: Mutex::new(false),
        route_secs: Mutex::new(2400.0),
        parks: Mutex::new(json!([])),
        broken: Mutex::default(),
        held: Mutex::default(),
    });
    let s = stub.clone();
    let app = Router::new().fallback(move |u: Uri, h: HeaderMap| {
        let s = s.clone();
        async move {
            let gate = s.held.lock().unwrap().as_ref().filter(|(p, _)| u.path().starts_with(*p)).map(|(_, g)| g.clone());
            let out = answer(&s, &u, h);
            if let Some(gate) = gate {
                // Waits until the gate is closed, which is an error here
                let _ = gate.acquire().await;
            }
            out
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let tmp = tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    db.set_setting("location", HOME).await.unwrap();
    let cfg = GeoConfig::default();
    let providers = Providers::with_base(&cfg, &base).unwrap();
    let geo = Geo::new(db.clone(), cfg, providers, Arc::new(Gates::default()));
    Env { stub, base, data: data_with(db.clone(), geo), db, tmp }
}

impl Env {
    async fn ask(&self, ask: DataAsk) -> Result<DataAnswer, String> {
        self.data.fetch(&space(), &ask).await
    }
}

fn space() -> SpaceId {
    SpaceId::default_space()
}

fn noon_tomorrow() -> DateTime<Utc> {
    (Utc::now() + Duration::days(1)).date_naive().and_time(NaiveTime::from_hms_opt(12, 0, 0).unwrap()).and_utc()
}

fn weather(place: &str) -> DataAsk {
    DataAsk::Weather { place: place.into(), at: noon_tomorrow() }
}

fn route(to: &str, arrive_by: DateTime<Utc>) -> DataAsk {
    DataAsk::Route { to: to.into(), arrive_by, travel: "driving".into() }
}

fn parking(near: &str) -> DataAsk {
    DataAsk::Nearby { what: "parking".into(), near: near.into() }
}

/// Tuesday Jan 12 2027.
fn tuesday(h: u32, m: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2027, 1, 12, h, m, 0).unwrap()
}

/// Fetched just now, and usable for about `secs`.
fn assert_fresh(a: &DataAnswer, secs: i64) {
    assert!((Utc::now() - a.fetched_at).num_seconds().abs() < 60, "fetched just now: {a:?}");
    assert!((a.ttl_secs - secs).abs() <= 5, "usable for about {secs} s: {a:?}");
}

/// A sentence a card can show: short, no code, no web address, no service's name, not the place.
fn assert_plain(e: &str) {
    assert!(!e.is_empty() && e.chars().count() <= 90, "{e}");
    assert!(!e.chars().any(|c| c.is_ascii_digit()), "no code: {e}");
    let low = e.to_lowercase();
    for word in ["http", "/", "nominatim", "osrm", "overpass", "met norway", "beispiel", "muster", "ander", "nirgendwo"] {
        assert!(!low.contains(word), "{word} in: {e}");
    }
}

// ------------------------------------------------------------------ what the card reads

#[tokio::test]
async fn weather_gives_that_days_high_and_low_with_credit_and_time() {
    let e = env().await;
    let noon = noon_tomorrow();
    *e.stub.temps.lock().unwrap() =
        vec![(noon - Duration::hours(24), 25.0), (noon - Duration::hours(6), 1.2), (noon, 4.4), (noon + Duration::hours(6), 3.0), (noon + Duration::hours(12), -9.0)];
    let a = e.ask(weather(PLACE)).await.unwrap();
    assert_eq!(a.value, json!({"high": 4.4, "low": 1.2}));
    assert_eq!(a.credit.as_deref(), Some("Data from MET Norway · © OpenStreetMap contributors"));
    assert_fresh(&a, 2 * 3600);
}

#[tokio::test]
async fn the_weathers_day_is_the_persons_day() {
    let e = env().await;
    // Noon UTC is 21:00 in Tokyo, whose day ends at 15:00 UTC: the 18:00 step is the next day there
    e.db.set_setting("timezone", "Asia/Tokyo").await.unwrap();
    let noon = noon_tomorrow();
    *e.stub.temps.lock().unwrap() = vec![(noon - Duration::hours(6), 1.0), (noon, 4.0), (noon + Duration::hours(6), 8.0)];
    assert_eq!(e.ask(weather(PLACE)).await.unwrap().value, json!({"high": 4.0, "low": 1.0}));
}

#[tokio::test]
async fn route_gives_the_drive_minutes_with_credit_and_time() {
    let e = env().await;
    *e.stub.home.lock().unwrap() = HOME_ROUND;
    let a = e.ask(route(PLACE, tuesday(12, 0))).await.unwrap();
    // 40 min on the road, and a tenth more in the daytime
    assert_eq!(a.value, json!({"minutes": 44}));
    assert_eq!(a.credit.as_deref(), Some("© OpenStreetMap contributors"));
    assert_fresh(&a, 30 * 60);
    assert_eq!(e.stub.hits("/osrm/").len(), 1);
}

#[tokio::test]
async fn nearby_gives_the_three_nearest_places_open_to_everyone() {
    let e = env().await;
    let park = |id: i64, up: f64, tags: Value| json!({"type": "node", "id": id, "lat": PLACE_AT.0 + up, "lon": PLACE_AT.1, "tags": tags});
    *e.stub.parks.lock().unwrap() = json!([
        park(1, 0.004, json!({"amenity": "parking", "name": "P Far"})),
        park(2, 0.0005, json!({"amenity": "parking", "name": "Staff only", "access": "private"})),
        park(3, 0.002, json!({"amenity": "parking", "name": "P Nord"})),
        park(4, 0.001, json!({"amenity": "parking"})),
        park(5, 0.003, json!({"amenity": "parking", "name": "P Sued", "access": "yes"})),
    ]);
    let a = e.ask(parking(PLACE)).await.unwrap();
    assert_eq!(
        a.value,
        json!({"places": [
            {"name": "Car park", "walk_min": 2},
            {"name": "P Nord", "walk_min": 3},
            {"name": "P Sued", "walk_min": 5},
        ]})
    );
    assert_eq!(a.credit.as_deref(), Some("© OpenStreetMap contributors"));
    assert_fresh(&a, 7 * 24 * 3600);
}

#[tokio::test]
async fn nothing_nearby_is_an_answer_not_a_failure() {
    let e = env().await;
    assert_eq!(e.ask(parking(PLACE)).await.unwrap().value, json!({"places": []}));
}

// ------------------------------------------------------------------ when it is asked again

#[tokio::test]
async fn an_old_forecast_is_asked_again_and_a_fresh_one_is_not() {
    let e = env().await;
    let first = e.ask(weather(PLACE)).await.unwrap();
    *e.stub.temps.lock().unwrap() = vec![(noon_tomorrow(), 9.5)];
    assert_eq!(e.ask(weather(PLACE)).await.unwrap(), first);
    assert_eq!(e.stub.hits("/met/").len(), 1, "a fresh forecast isn't asked again");

    e.db.life_geo_cache_expire("met:").await.unwrap();
    assert_eq!(e.ask(weather(PLACE)).await.unwrap().value, json!({"high": 9.5, "low": 9.5}));
    assert_eq!(e.stub.hits("/met/").len(), 2);

    // "Nothing changed" makes the one we have good again, also for the runner's age check
    *e.stub.unchanged.lock().unwrap() = true;
    e.db.life_geo_cache_expire("met:").await.unwrap();
    let kept = e.ask(weather(PLACE)).await.unwrap();
    assert_eq!(kept.value, json!({"high": 9.5, "low": 9.5}));
    assert!(kept.fetched_at + Duration::seconds(kept.ttl_secs) > Utc::now() + Duration::hours(1), "{kept:?}");
    assert_eq!(e.stub.hits("/met/").len(), 3);
}

#[tokio::test]
async fn an_unknown_place_is_a_short_sentence_and_is_asked_once() {
    let e = env().await;
    for ask in [weather(NOWHERE), route(NOWHERE, tuesday(12, 0)), parking(NOWHERE), weather(NOWHERE)] {
        let err = e.ask(ask).await.unwrap_err();
        assert_eq!(err, "the map doesn't know this place");
        assert_plain(&err);
    }
    assert_eq!(e.stub.seen().len(), 1);
}

#[tokio::test]
async fn a_service_that_fails_is_a_short_sentence_and_no_storm() {
    let e = env().await;
    e.stub.break_with("/met/", 500);
    e.stub.break_with("/osrm/", 503);
    for _ in 0..5 {
        let err = e.ask(weather(PLACE)).await.unwrap_err();
        assert_eq!(err, "the weather service didn't answer");
        assert_plain(&err);
        let err = e.ask(route(PLACE, tuesday(12, 0))).await.unwrap_err();
        assert_eq!(err, "the map service didn't answer");
        assert_plain(&err);
    }
    assert_eq!(e.stub.hits("/met/").len(), 1, "it rests before it is asked again");
    assert_eq!(e.stub.hits("/osrm/").len(), 1);
    // One lookup that failed doesn't hold back another place
    e.ask(weather(OTHER)).await.unwrap_err();
    assert_eq!(e.stub.hits("/met/").len(), 2);
}

#[tokio::test]
async fn a_service_that_turns_us_away_rests_for_every_place() {
    let e = env().await;
    e.stub.break_with("/osrm/", 503);
    for place in [PLACE, OTHER] {
        assert_eq!(e.ask(route(place, tuesday(12, 0))).await.unwrap_err(), "the map service didn't answer");
    }
    assert_eq!(e.stub.hits("/osrm/").len(), 1);
}

#[tokio::test]
async fn an_answer_that_cannot_be_read_is_not_kept_for_a_month() {
    let e = env().await;
    // 200 with an empty page
    e.stub.break_with("/nominatim/", 200);
    e.ask(weather(PLACE)).await.unwrap_err();
    let until: DateTime<Utc> = sqlx::query_scalar("SELECT expires_at FROM life_geo_cache").fetch_one(&raw(&e).await).await.unwrap();
    assert!(until < Utc::now() + Duration::minutes(30), "{until}");
}

#[tokio::test]
async fn too_many_requests_rests_that_service_for_every_place() {
    let e = env().await;
    e.stub.break_with("/nominatim/", 429);
    for place in [PLACE, OTHER, PLACE, NOWHERE] {
        let err = e.ask(parking(place)).await.unwrap_err();
        assert_eq!(err, "the map service is busy right now");
        assert_plain(&err);
    }
    assert_eq!(e.stub.seen().len(), 1);
}

#[tokio::test]
async fn a_busy_weather_service_is_a_short_sentence() {
    let e = env().await;
    e.stub.break_with("/met/", 429);
    for place in [PLACE, OTHER] {
        let err = e.ask(weather(place)).await.unwrap_err();
        assert_eq!(err, "the weather service is busy right now");
        assert_plain(&err);
    }
    assert_eq!(e.stub.hits("/met/").len(), 1);
}

// ------------------------------------------------------------------ "Forget my Life data" meanwhile

/// The keys of every answer that is kept.
async fn kept(e: &Env) -> Vec<String> {
    sqlx::query_scalar("SELECT key FROM life_geo_cache ORDER BY key").fetch_all(&raw(e).await).await.unwrap()
}

/// Asks, presses Forget while the service at `prefix` still holds its answer, then lets the
/// answer go. Returns what the card got and how Forget went.
async fn forget_during(e: &Env, prefix: &'static str, ask: DataAsk) -> (DataAnswer, Result<(), DbError>) {
    let gate = e.stub.hold(prefix);
    let data = e.data.clone();
    let asked = tokio::spawn(async move { data.fetch(&space(), &ask).await });
    let sent = async {
        while e.stub.hits(prefix).is_empty() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(8), sent).await.expect("the lookup went out");
    let forgot = e.db.life_forget(&space()).await.map(|_| ());
    assert!(!asked.is_finished(), "the answer is still on its way");
    gate.close();
    (asked.await.unwrap().unwrap(), forgot)
}

#[tokio::test]
async fn an_address_on_its_way_during_forget_is_not_kept() {
    let e = env().await;
    // The forecast is asked for after the Forget, with the place the map gave before it
    let (a, forgot) = forget_during(&e, "/nominatim/", weather(PLACE)).await;
    forgot.unwrap();
    assert_eq!(a.value, json!({"high": 4.4, "low": 4.4}), "the card still gets its answer");
    assert_eq!(kept(&e).await, Vec::<String>::new());
}

#[tokio::test]
async fn a_drive_on_its_way_during_forget_is_not_kept() {
    let e = env().await;
    *e.stub.home.lock().unwrap() = HOME_ROUND;
    let (a, forgot) = forget_during(&e, "/osrm/", route(PLACE, tuesday(12, 0))).await;
    forgot.unwrap();
    assert_eq!(a.value, json!({"minutes": 44}), "the card still gets its answer");
    assert_eq!(kept(&e).await, Vec::<String>::new());
    assert_eq!(e.stub.hits("/osrm/").len(), 1, "working it out twice still asks once");
    assert_eq!(e.stub.hits("/nominatim/").len(), 2, "the place and home, once each");
}

#[tokio::test]
async fn nearby_places_on_their_way_during_forget_are_not_kept() {
    let e = env().await;
    let (a, forgot) = forget_during(&e, "/overpass/", parking(PLACE)).await;
    forgot.unwrap();
    assert_eq!(a.value, json!({"places": []}), "the card still gets its answer");
    assert_eq!(kept(&e).await, Vec::<String>::new());
}

#[tokio::test]
async fn a_forecast_on_its_way_during_forget_is_not_kept() {
    let e = env().await;
    let (a, forgot) = forget_during(&e, "/met/", weather(PLACE)).await;
    forgot.unwrap();
    assert_eq!(a.value, json!({"high": 4.4, "low": 4.4}), "the card still gets its answer");
    assert_eq!(kept(&e).await, Vec::<String>::new());
}

#[tokio::test]
async fn the_next_lookup_after_a_forget_is_kept_as_usual() {
    let e = env().await;
    e.ask(weather(PLACE)).await.unwrap();
    e.db.life_forget(&space()).await.unwrap();
    assert_eq!(kept(&e).await, Vec::<String>::new());
    for _ in 0..2 {
        e.ask(weather(PLACE)).await.unwrap();
    }
    assert_eq!(kept(&e).await.len(), 2, "the place and its forecast");
    assert_eq!(e.stub.seen().len(), 4, "asked again once, then kept: {:?}", e.stub.seen());
}

#[tokio::test]
async fn a_forget_that_is_refused_keeps_the_answers() {
    let e = env().await;
    // The person said yes to a mail and it goes out in a moment, so Forget has to wait
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO life_sends (id, space_id, moment_id, step_key, kind, payload, hash, state, expires_at, created_at, updated_at) \
         VALUES ('lsend_test', ?, 'lmom_test', 'ooo', 'email.new', '{}', ?, 'held', ?, ?, ?)",
    )
    .bind(space().as_str())
    .bind("0".repeat(64))
    .bind(now + Duration::hours(1))
    .bind(now)
    .bind(now)
    .execute(&raw(&e).await)
    .await
    .unwrap();
    let (_, forgot) = forget_during(&e, "/met/", weather(PLACE)).await;
    assert!(matches!(forgot, Err(DbError::Conflict(_))), "{forgot:?}");
    assert_eq!(kept(&e).await.len(), 2, "the place from before and the forecast from after");
}

// ------------------------------------------------------------------ what leaves this computer

#[tokio::test]
async fn lookups_off_sends_nothing() {
    let e = env().await;
    e.db.set_life_settings(&space(), &LifeSettings { on: true, geo_on: false, ..Default::default() }, &[]).await.unwrap();
    for ask in [weather(PLACE), route(PLACE, tuesday(12, 0)), parking(PLACE)] {
        assert_eq!(e.ask(ask).await.unwrap_err(), runner::GEO_OFF);
    }
    assert!(e.stub.seen().is_empty(), "{:?}", e.stub.seen());
}

#[tokio::test]
async fn only_the_coarse_home_and_the_place_go_out() {
    let e = env().await;
    e.ask(route(PLACE, tuesday(12, 0))).await.unwrap();
    let mut asked: Vec<String> = e.stub.hits("/nominatim/").iter().map(|s| s.param("q")).collect();
    asked.sort();
    assert_eq!(asked, vec![PLACE.to_string(), HOME_SENT.to_string()]);
    let osrm = e.stub.hits("/osrm/");
    assert!(osrm[0].path.ends_with("/13.41,52.52;13.385,52.501"), "{}", osrm[0].path);

    // The person's own address on a card is still home
    e.ask(weather(HOME)).await.unwrap();
    let met = &e.stub.hits("/met/")[0];
    assert_eq!((met.param("lat"), met.param("lon")), ("52.520".into(), "13.410".into()));
    e.ask(DataAsk::Nearby { what: "parcel_dropoff".into(), near: HOME.into() }).await.unwrap();
    let around = e.stub.hits("/overpass/")[0].param("data");
    assert!(around.contains(",52.52,13.41)"), "{around}");

    for s in e.stub.seen() {
        let text = format!("{}?{}", s.path, s.query);
        assert!(!text.contains("52.524") && !text.contains("13.409"), "the exact home point left: {text}");
    }
}

#[tokio::test]
async fn homes_house_number_stays_here_wherever_it_is() {
    let e = env().await;
    e.db.set_setting("location", "Musterstadt, Musterstrasse 5").await.unwrap();
    e.ask(route(PLACE, tuesday(12, 0))).await.unwrap();
    let asked: Vec<String> = e.stub.hits("/nominatim/").iter().map(|s| s.param("q")).collect();
    assert_eq!(asked, [PLACE, "Musterstadt, Musterstrasse"]);
}

#[tokio::test]
async fn a_link_or_an_email_address_is_never_sent() {
    let e = env().await;
    for place in ["https://meet.example.com/room?pwd=secret", "www.example.com/room", "Anna <anna@example.com>"] {
        for ask in [weather(place), route(place, tuesday(12, 0)), parking(place)] {
            let err = e.ask(ask).await.unwrap_err();
            assert_eq!(err, "that isn't a full address");
            assert_plain(&err);
        }
    }
    assert!(e.stub.seen().is_empty(), "{:?}", e.stub.seen());
}

/// No lookup of any kind for `places`: one plain sentence, and nothing leaves.
async fn never_sent(places: &[&str]) {
    let e = env().await;
    for place in places {
        for ask in [weather(place), route(place, tuesday(12, 0)), parking(place)] {
            let err = e.ask(ask).await.unwrap_err();
            assert_eq!(err, "that isn't a full address", "{place}");
            assert_plain(&err);
        }
    }
    assert!(e.stub.seen().is_empty(), "{:?}", e.stub.seen());
}

#[tokio::test]
async fn a_meeting_link_without_https_is_never_sent() {
    never_sent(&["zoom.us/j/81234567890?pwd=secret", "zoom.us/j/81234567890", "Beispielstadt, meet.example.com/room", "abc-defg-hij"]).await;
}

#[tokio::test]
async fn a_meeting_id_is_never_sent() {
    never_sent(&["Meeting ID: 812 3456 7890", "Beispielstadt 812 3456 7890", "Beispielstadt +49 30 1234567"]).await;
}

#[tokio::test]
async fn a_passcode_is_never_sent() {
    never_sent(&["Passcode: k4mel", "Beispielstadt, Passwort geheim", "Beispielstadt, Kenncode 4711"]).await;
}

#[tokio::test]
async fn online_is_no_place() {
    never_sent(&["Online", "online (link follows)"]).await;
}

#[tokio::test]
async fn a_room_is_no_place() {
    never_sent(&["Room 4", "Raum 4, 2. Stock"]).await;
}

#[tokio::test]
async fn a_street_without_a_town_is_no_place() {
    never_sent(&["Beispielallee 7"]).await;
}

// ------------------------------------------------------------------ whether the match is the place

#[tokio::test]
async fn a_match_that_is_not_sure_gives_no_line() {
    let e = env().await;
    // The map finds a building called so in another country
    for ask in [weather("Haus Sonnenblick"), route("Haus Sonnenblick", tuesday(12, 0)), parking("Haus Sonnenblick")] {
        let err = e.ask(ask).await.unwrap_err();
        assert_eq!(err, "the map has no sure match for this place");
        assert_plain(&err);
    }
    assert_eq!(e.stub.hits("/nominatim/").len(), 1);
    assert_eq!(e.stub.seen().len(), 1, "nothing is asked about that spot: {:?}", e.stub.seen());
}

#[tokio::test]
async fn a_match_far_from_home_needs_its_postcode() {
    let e = env().await;
    for ask in [weather(FAR), route(FAR, tuesday(12, 0)), parking(FAR)] {
        let err = e.ask(ask).await.unwrap_err();
        assert_eq!(err, "the only match is far from your home");
        assert_plain(&err);
    }
    let a = e.ask(weather("Fernweg 3, 77777 Fernstadt")).await.unwrap();
    assert_eq!(a.credit.as_deref(), Some("Data from MET Norway · © OpenStreetMap contributors"));
}

#[tokio::test]
async fn without_a_postcode_the_card_names_the_place() {
    let e = env().await;
    let a = e.ask(weather("Beispielallee 7, Beispielstadt")).await.unwrap();
    assert_eq!(a.credit.as_deref(), Some("For Beispielstadt, Deutschland · Data from MET Norway · © OpenStreetMap contributors"));
    let a = e.ask(route("Beispielallee 7, Beispielstadt", tuesday(12, 0))).await.unwrap();
    assert_eq!(a.credit.as_deref(), Some("For Beispielstadt, Deutschland · © OpenStreetMap contributors"));
}

#[tokio::test]
async fn a_whole_town_has_weather_but_no_drive_time() {
    let e = env().await;
    let a = e.ask(weather("Beispielstadt")).await.unwrap();
    assert_eq!(a.credit.as_deref(), Some("For Beispielstadt, Deutschland · Data from MET Norway · © OpenStreetMap contributors"));
    for ask in [route("Beispielstadt", tuesday(12, 0)), parking("Beispielstadt")] {
        let err = e.ask(ask).await.unwrap_err();
        assert_eq!(err, "that's a whole town, not an address");
        assert_plain(&err);
    }
}

#[tokio::test]
async fn a_drive_from_just_a_city_says_so() {
    let e = env().await;
    e.db.set_setting("location", "Musterstadt").await.unwrap();
    let a = e.ask(route(PLACE, tuesday(12, 0))).await.unwrap();
    assert_eq!(a.credit.as_deref(), Some("From your city center · © OpenStreetMap contributors"));
}

#[tokio::test]
async fn a_day_the_forecast_cannot_reach_sends_nothing() {
    let e = env().await;
    for days in [-2, 13] {
        let ask = DataAsk::Weather { place: PLACE.into(), at: Utc::now() + Duration::days(days) };
        let err = e.ask(ask).await.unwrap_err();
        assert_eq!(err, "the forecast doesn't cover that day");
        assert_plain(&err);
    }
    assert!(e.stub.seen().is_empty(), "{:?}", e.stub.seen());
}

#[tokio::test]
async fn without_a_city_in_settings_a_drive_sends_nothing() {
    let e = env().await;
    e.db.set_setting("location", " ").await.unwrap();
    let err = e.ask(route(PLACE, tuesday(12, 0))).await.unwrap_err();
    assert_eq!(err, "add your city in Settings, so kwant knows where you start");
    assert_plain(&err);
    assert!(e.stub.seen().is_empty(), "{:?}", e.stub.seen());
}

// ------------------------------------------------------------------ the leave-by time

#[tokio::test]
async fn a_drive_that_crosses_midnight_counts_rush_hour_when_they_leave() {
    let e = env().await;
    *e.stub.home.lock().unwrap() = HOME_ROUND;
    *e.stub.route_secs.lock().unwrap() = 6.0 * 3600.0;
    e.db.set_setting("timezone", "Europe/Berlin").await.unwrap();
    // Arriving Wednesday 00:30 in Berlin means leaving on Tuesday in the evening rush, not at night
    let arrive_by = tuesday(23, 30);
    let a = e.ask(route(PLACE, arrive_by)).await.unwrap();
    assert_eq!(a.value, json!({"minutes": 450}));
    assert_eq!(arrive_by - Duration::minutes(450), tuesday(16, 0), "leave by Tuesday 17:00 in Berlin");
    assert_eq!(e.stub.hits("/osrm/").len(), 1, "working it out twice asks once");
}

#[tokio::test]
async fn rush_hour_is_in_the_persons_time_zone() {
    let e = env().await;
    *e.stub.home.lock().unwrap() = HOME_ROUND;
    for (tz, minutes) in [("Europe/Berlin", 50), ("America/New_York", 40)] {
        // 08:30 in Berlin, 02:30 in New York
        e.db.set_setting("timezone", tz).await.unwrap();
        assert_eq!(e.ask(route(PLACE, tuesday(7, 30))).await.unwrap().value, json!({ "minutes": minutes }), "{tz}");
    }
}

// ------------------------------------------------------------------ a whole card

async fn raw(e: &Env) -> sqlx::SqlitePool {
    sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect(&format!("sqlite://{}", e.tmp.path().join("kwnt.db").display()))
        .await
        .unwrap()
}

/// An appointment in 20 hours at [`PLACE`], prepared by the real runner with these lookups.
async fn prepared(e: &Env) -> (String, Prepared) {
    let start = Utc::now() + Duration::hours(20);
    let now = Utc::now();
    let id = "lmom_test".to_string();
    let pool = raw(e).await;
    sqlx::query(
        "INSERT INTO life_moments (id, space_id, kind, dedupe_key, title, starts_at, tz, state, state_at, playbook, \
         playbook_version, created_at, updated_at) \
         VALUES (?, ?, 'appointment', ?, 'Checkup with Zoe', ?, 'Europe/Berlin', 'noticed', ?, 'appointment', 1, ?, ?)",
    )
    .bind(&id)
    .bind(space().as_str())
    .bind(&id)
    .bind(start)
    .bind(now)
    .bind(now)
    .bind(now)
    .execute(&pool)
    .await
    .unwrap();
    for (key, value) in [("event.title", "Checkup with Zoe"), ("event.notes", "Ask about the knee"), ("place.address", PLACE)] {
        sqlx::query(
            "INSERT INTO life_facts (id, space_id, moment_id, key, value, signal_id, quote, uncertain, confirmed) \
             VALUES (?, ?, ?, ?, ?, 'lsig_test', ?, 0, 0)",
        )
        .bind(format!("lfact_{key}"))
        .bind(space().as_str())
        .bind(&id)
        .bind(key)
        .bind(value)
        .bind(value)
        .execute(&pool)
        .await
        .unwrap();
    }
    *e.stub.temps.lock().unwrap() = (0..48).map(|h| (now + Duration::hours(h), 5.0)).collect();
    let deps = Deps { data: e.data.clone(), reader: Arc::new(NotYet), pockets: Arc::new(NotYet) };
    let done = runner::prepare(&e.db, &deps, &space(), &id, Utc::now()).await.unwrap();
    (id, done)
}

/// A step's state, result and error.
async fn step(e: &Env, id: &str, key: &str) -> (String, Value, String) {
    let s = e.db.life_steps(&space(), id).await.unwrap().into_iter().find(|s| s.step_key == key).unwrap();
    (s.state, s.result.map_or(Value::Null, |r| serde_json::from_str(&r).unwrap()), s.error.unwrap_or_default())
}

fn time(v: &Value) -> DateTime<Utc> {
    serde_json::from_value(v.clone()).unwrap()
}

#[tokio::test]
async fn a_prepared_card_has_its_lines_and_costs_five_requests() {
    let e = env().await;
    let (id, done) = prepared(&e).await;
    assert!(matches!(done, Prepared::Ready { .. }), "{done:?}");
    let (state, leave, _) = step(&e, &id, "leave").await;
    assert_eq!(state, "ready");
    let minutes = leave["value"]["minutes"].as_i64().unwrap();
    assert!(minutes >= 40, "{leave}");
    assert_eq!(time(&leave["leave_at"]), time(&leave["arrive_by"]) - Duration::minutes(minutes));
    assert_eq!(leave["note"], "© OpenStreetMap contributors");
    let (state, umbrella, _) = step(&e, &id, "umbrella").await;
    assert_eq!((state.as_str(), &umbrella["value"]), ("ready", &json!({"high": 5.0, "low": 5.0})));
    assert_eq!(step(&e, &id, "parking").await.0, "ready");

    // The place, home, parking, the route and the weather: once each, and nothing about the event
    let seen = e.stub.seen();
    assert_eq!(seen.len(), 5, "{seen:?}");
    for s in &seen {
        let text = format!("{}?{} {:?}", s.path, s.query, s.headers).to_lowercase();
        for private in ["zoe", "checkup", "knee", "lmom_"] {
            assert!(!text.contains(private), "{private} left this computer: {text}");
        }
    }
}

#[tokio::test]
async fn a_card_is_ready_without_the_line_that_failed() {
    let e = env().await;
    e.stub.break_with("/met/", 500);
    let (id, done) = prepared(&e).await;
    assert!(matches!(done, Prepared::Ready { .. }), "{done:?}");
    let (state, _, error) = step(&e, &id, "umbrella").await;
    assert_eq!((state.as_str(), error.as_str()), ("failed", "I couldn't get the weather: the weather service didn't answer."));
    assert_eq!(step(&e, &id, "leave").await.0, "ready");
}

// ------------------------------------------------------------------ this server's own setup

/// The only test here that sets the environment: the others pass their own setup in.
#[tokio::test]
async fn on_kwant_cloud_the_shared_queue_is_used_and_a_drive_says_it_is_an_estimate() {
    let e = env().await;
    std::env::set_var("KWNT_LIFE_GEO_BASE", &e.base);
    std::env::set_var("KWNT_GEO_PROXY_URL", format!("{}/proxy", e.base));
    std::env::set_var("KWNT_CLOUD_TOKEN", "kct_test_token");
    let dir = e.tmp.path().to_path_buf();
    let config = Config { data_dir: dir.clone(), browser_cdp_url: Some("http://127.0.0.1:9".into()), hosted: true, ..Config::default() };
    let laya = LayaRouter::new(config.laya_url.clone());
    let state = AppState::new(config, e.db.clone(), ToolRunner::new(dir.join("workspace")), PermissionBroker::new(), laya);
    let data = server_data(&state);

    let a = data.fetch(&space(), &route(PLACE, tuesday(12, 0))).await.unwrap();
    assert!(a.value["minutes"].as_u64().unwrap() > 0, "{a:?}");
    assert_eq!(a.credit.as_deref(), Some("Estimate, not a route · © OpenStreetMap contributors"));
    let err = data.fetch(&space(), &parking(PLACE)).await.unwrap_err();
    assert_eq!(err, "kwant can't look for nearby places here yet");
    assert_plain(&err);

    let seen = e.stub.seen();
    assert_eq!(seen.len(), 2, "the place and home, nothing else: {seen:?}");
    for s in &seen {
        assert!(s.path.starts_with("/proxy/search"), "{}", s.path);
        assert_eq!(s.headers.get("authorization").unwrap(), "Bearer kct_test_token");
    }
}
