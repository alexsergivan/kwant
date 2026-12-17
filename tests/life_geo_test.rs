//! kwant Life S8 (life-geo): free map and weather data, with a coarse home point.
//! Spec: autonomy/kwant-life/spec.md §7, §13.2, §13.5b and Lin review R2.
//!
//! Every provider points at one local stub (`Providers::with_base`), which records each request.
//! Nothing here reaches the internet, and no key is real.

use axum::{
    body::Bytes,
    http::{HeaderMap, Method, StatusCode, Uri},
    response::{IntoResponse, Response},
    Router,
};
use chrono::NaiveDate;
use kwnt::{
    db::Database,
    life::geo::{
        credits, estimate_minutes, haversine_km, home_widen_m, maps_links, DriveAsk, Gates, Geo, GeoConfig, GeoError, Mode,
        Nearby, Point, Providers, Source, Spot,
    },
};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tempfile::{tempdir, TempDir};

#[derive(Clone, Debug)]
struct Seen {
    method: String,
    path: String,
    query: String,
    headers: HeaderMap,
    body: String,
    at: Instant,
}

#[derive(Default)]
struct Stub {
    seen: Mutex<Vec<Seen>>,
    overpass: Mutex<String>,
}

impl Stub {
    fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }
    fn hits(&self, prefix: &str) -> Vec<Seen> {
        self.seen().into_iter().filter(|s| s.path.starts_with(prefix)).collect()
    }
}

const NOMINATIM: &str = r#"[{"lat":"52.5300","lon":"13.4100","display_name":"Somewhere"}]"#;
const ORS_GEOCODE: &str = r#"{"features":[{"geometry":{"type":"Point","coordinates":[13.41,52.53]}}]}"#;
const ORS_ROUTE: &str = r#"{"routes":[{"summary":{"duration":900.0,"distance":9000.0}}]}"#;
const OSRM_ROUTE: &str = r#"{"code":"Ok","routes":[{"duration":600.0,"distance":8000.0}]}"#;
const ORS_POIS: &str = r#"{"type":"FeatureCollection","features":[{"type":"Feature","geometry":{"type":"Point","coordinates":[13.3851,52.5016]},"properties":{"osm_id":77,"osm_type":1,"osm_tags":{"name":"P Nord"}}}]}"#;
const MET: &str = r#"{"properties":{"timeseries":[
  {"time":"2026-12-15T09:00:00Z","data":{"instant":{"details":{"air_temperature":3.4}},
   "next_1_hours":{"summary":{"symbol_code":"rain"},"details":{"precipitation_amount":0.6}}}},
  {"time":"2026-12-15T10:00:00Z","data":{"instant":{"details":{"air_temperature":4.1}},
   "next_6_hours":{"summary":{"symbol_code":"cloudy"},"details":{"precipitation_amount":0.0}}}}]}}"#;
const OVERPASS_EMPTY: &str = r#"{"elements":[]}"#;

async fn answer(stub: Arc<Stub>, method: Method, uri: Uri, headers: HeaderMap, body: Bytes) -> Response {
    let path = uri.path().to_string();
    stub.seen.lock().unwrap().push(Seen {
        method: method.to_string(),
        path: path.clone(),
        query: uri.query().unwrap_or("").to_string(),
        headers: headers.clone(),
        body: String::from_utf8_lossy(&body).to_string(),
        at: Instant::now(),
    });
    let json = |s: &str| ([("content-type", "application/json")], s.to_string()).into_response();
    if path.starts_with("/nominatim/search") || path.starts_with("/proxy/search") {
        json(NOMINATIM)
    } else if path.starts_with("/met/") {
        if headers.contains_key("if-modified-since") {
            return StatusCode::NOT_MODIFIED.into_response();
        }
        (
            [
                ("content-type", "application/json"),
                ("last-modified", "Mon, 14 Dec 2026 09:00:00 GMT"),
                ("expires", "Mon, 14 Dec 2026 09:30:00 GMT"),
            ],
            MET.to_string(),
        )
            .into_response()
    } else if path.starts_with("/overpass/") {
        let body = stub.overpass.lock().unwrap().clone();
        json(if body.is_empty() { OVERPASS_EMPTY } else { &body })
    } else if path.starts_with("/osrm/") {
        json(OSRM_ROUTE)
    } else if path.starts_with("/ors/pelias/") {
        json(ORS_GEOCODE)
    } else if path.starts_with("/ors/openrouteservice/v2/directions/") {
        json(ORS_ROUTE)
    } else if path.starts_with("/ors/pois") {
        json(ORS_POIS)
    } else {
        StatusCode::NOT_FOUND.into_response()
    }
}

struct Env {
    stub: Arc<Stub>,
    base: String,
    db: Database,
    _tmp: TempDir,
}

async fn env() -> Env {
    let stub = Arc::new(Stub::default());
    let s = stub.clone();
    let app = Router::new().fallback(move |m: Method, u: Uri, h: HeaderMap, b: Bytes| answer(s.clone(), m, u, h, b));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let tmp = tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    Env { stub, base, db, _tmp: tmp }
}

impl Env {
    fn geo(&self, cfg: GeoConfig) -> Geo {
        let providers = Providers::with_base(&cfg, &self.base).expect("the stub table is allowed");
        Geo::new(self.db.clone(), cfg, providers, Arc::new(Gates::default()))
    }
}

fn pt(lat: f64, lon: f64) -> Point {
    Point::new(lat, lon).unwrap()
}

fn weekday_8am() -> chrono::NaiveDateTime {
    // Tuesday
    NaiveDate::from_ymd_opt(2026, 12, 15).unwrap().and_hms_opt(8, 0, 0).unwrap()
}

/// The decimals of every number in `text` that looks like a coordinate (has a dot).
fn decimals(text: &str) -> Vec<usize> {
    text.split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
        .filter(|t| t.contains('.') && t.chars().any(|c| c.is_ascii_digit()))
        .map(|t| t.split('.').nth(1).unwrap_or("").len())
        .collect()
}

fn query_param(s: &Seen, name: &str) -> Option<String> {
    url::form_urlencoded::parse(s.query.as_bytes()).find(|(k, _)| k == name).map(|(_, v)| v.to_string())
}

const HOME: (f64, f64) = (52.52437, 13.40912);
const DENTIST: (f64, f64) = (52.50123, 13.38456);

#[tokio::test]
async fn a_cache_hit_makes_no_second_call() {
    let e = env().await;
    let geo = e.geo(GeoConfig::default());
    let a = geo.geocode("Alexanderplatz, Berlin", Spot::Place).await.unwrap().unwrap();
    let b = geo.geocode("Alexanderplatz, Berlin", Spot::Place).await.unwrap().unwrap();
    assert_eq!(a.point, b.point);
    assert_eq!(e.stub.hits("/nominatim/").len(), 1, "the second lookup is served from life_geo_cache");

    let w1 = geo.weather(pt(DENTIST.0, DENTIST.1)).await.unwrap();
    let w2 = geo.weather(pt(DENTIST.0, DENTIST.1)).await.unwrap();
    assert_eq!(w1.points.len(), 2);
    assert_eq!(w1.points, w2.points);
    assert_eq!(e.stub.hits("/met/").len(), 1, "fresh weather is not fetched again");

    let to = pt(DENTIST.0, DENTIST.1);
    let ask = DriveAsk { from: pt(52.53, 13.41), from_home: false, to, leave_local: weekday_8am(), usual_min: None };
    geo.drive(ask.clone()).await.unwrap();
    geo.drive(ask).await.unwrap();
    assert_eq!(e.stub.hits("/osrm/").len(), 1, "a route is cached for 30 min");
}

#[tokio::test]
async fn nominatim_gate_one_request_per_second() {
    let e = env().await;
    let geo = Arc::new(e.geo(GeoConfig::default()));
    let mut jobs = Vec::new();
    for q in ["Kastanienallee, Berlin", "Torstrasse, Berlin", "Invalidenstrasse, Berlin"] {
        let g = geo.clone();
        jobs.push(tokio::spawn(async move { g.geocode(q, Spot::Place).await }));
    }
    for j in jobs {
        j.await.unwrap().unwrap();
    }
    let at: Vec<Instant> = e.stub.hits("/nominatim/").iter().map(|s| s.at).collect();
    assert_eq!(at.len(), 3);
    if let Err(why) = nominatim_spaced(at) {
        panic!("{why}");
    }
}

/// The check on when the three gated Nominatim requests reached the stub. The gate hands out send slots
/// exactly 1 s apart, but an arrival can lag its slot on a busy runner (first connection, scheduler): on
/// Dec 17 (run 50139556750) the first one landed about 170 ms late and the gap read 830 ms against the old
/// 900 ms floor. So each gap needs half a slot and first-to-last needs 1.5 slots, which one late arrival of
/// up to 500 ms passes. Without the gate all three land within a few ms and both checks fail.
fn nominatim_spaced(mut at: Vec<Instant>) -> Result<(), String> {
    at.sort();
    for w in at.windows(2) {
        let gap = w[1].duration_since(w[0]).as_millis();
        if gap < 500 {
            return Err(format!("Nominatim allows 1 request a second for the whole server, gap was {gap} ms"));
        }
    }
    let span = at[at.len() - 1].duration_since(at[0]).as_millis();
    if span < 1500 {
        return Err(format!("3 Nominatim requests take 2 one-second slots, but they spanned {span} ms"));
    }
    Ok(())
}

#[test]
fn nominatim_gate_check_allows_one_late_arrival() {
    let t0 = Instant::now();
    let at = |ms: [u64; 3]| ms.iter().map(|m| t0 + Duration::from_millis(*m)).collect::<Vec<_>>();
    // On time, and one arrival late: the first by 170 ms (the Dec 17 run) or 400 ms, the middle, the last.
    for ok in [[0, 1000, 2000], [170, 1000, 2000], [400, 1000, 2000], [0, 1400, 2000], [0, 1000, 2450]] {
        assert_eq!(nominatim_spaced(at(ok)), Ok(()), "arrivals at {ok:?} ms are the gate's 1 s slots");
    }
    // No gate (all within a few ms), two in one slot, slots half as long as the limit, or two sends 400 ms apart
    // inside a 2 s span ([0, 400, 2000]: only the gap half of the check catches that one).
    for bad in [[0, 2, 5], [0, 0, 1000], [0, 1000, 1000], [0, 500, 1000], [0, 400, 2000]] {
        assert!(nominatim_spaced(at(bad)).is_err(), "arrivals at {bad:?} ms break 1 request a second");
    }
}

#[tokio::test]
async fn geo_proxy_url_is_used_when_set() {
    let e = env().await;
    // Production reads KWNT_GEO_PROXY_URL (kwant-cloud spec §1.8/§8.6); this is the only test that sets it.
    std::env::set_var("KWNT_GEO_PROXY_URL", format!("{}/proxy", e.base));
    std::env::set_var("KWNT_CLOUD_TOKEN", "kct_test_token");
    let cfg = GeoConfig::from_env(true, None, None);
    std::env::remove_var("KWNT_GEO_PROXY_URL");
    std::env::remove_var("KWNT_CLOUD_TOKEN");
    assert_eq!(cfg.proxy_url.as_deref(), Some(format!("{}/proxy", e.base).as_str()));
    let geo = e.geo(cfg);
    let place = geo.geocode("Kastanienallee 9, 10435 Berlin", Spot::Place).await.unwrap().unwrap();
    assert_eq!(place.source, Source::Nominatim);
    let proxy = e.stub.hits("/proxy/search");
    assert_eq!(proxy.len(), 1, "geocoding goes through the fleet limiter");
    assert_eq!(proxy[0].headers.get("authorization").unwrap(), "Bearer kct_test_token");
    assert_eq!(query_param(&proxy[0], "format").as_deref(), Some("jsonv2"));
    assert!(e.stub.hits("/nominatim/").is_empty(), "never straight to Nominatim when the proxy is set");

    // Hosted with no proxy and no key: no Nominatim call at all, a plain failure instead
    let geo = e.geo(GeoConfig { hosted: true, ..GeoConfig::default() });
    let err = geo.geocode("Torstrasse, Berlin", Spot::Place).await.unwrap_err();
    assert!(matches!(err, GeoError::Unavailable { .. }), "{err:?}");
    assert!(e.stub.hits("/nominatim/").is_empty());
}

#[tokio::test]
async fn coordinates_are_rounded() {
    let e = env().await;
    let geo = e.geo(GeoConfig::default());
    geo.weather(pt(52.520008, 13.404954)).await.unwrap();
    let met = &e.stub.hits("/met/")[0];
    assert_eq!(query_param(met, "lat").as_deref(), Some("52.520"));
    assert_eq!(query_param(met, "lon").as_deref(), Some("13.405"));

    geo.nearby(Nearby::Parking, pt(DENTIST.0, DENTIST.1), Spot::Place).await.unwrap();
    let data = query_param(&e.stub.hits("/overpass/")[0], "data").unwrap();
    assert!(data.contains("around:600,52.501,13.385"), "a public place keeps 3 decimals: {data}");

    let ask = DriveAsk {
        from: pt(52.53111, 13.41222),
        from_home: false,
        to: pt(DENTIST.0, DENTIST.1),
        leave_local: weekday_8am(),
        usual_min: None,
    };
    geo.drive(ask).await.unwrap();
    let osrm = &e.stub.hits("/osrm/")[0];
    assert!(osrm.path.ends_with("/13.412,52.531;13.385,52.501"), "{}", osrm.path);
    for s in e.stub.seen() {
        assert!(decimals(&format!("{}?{}", s.path, s.query)).iter().all(|d| *d <= 3), "{s:?}");
    }
}

#[tokio::test]
async fn home_point_is_coarse() {
    let e = env().await;
    // Two lockers: one 0.6 km from the true home, one 1.7 km away (inside the widened search, outside 1,500 m)
    *e.stub.overpass.lock().unwrap() = r#"{"elements":[
        {"type":"node","id":11,"lat":52.5300,"lon":13.4091,"tags":{"amenity":"parcel_locker","name":"Locker Near"}},
        {"type":"node","id":12,"lat":52.5400,"lon":13.4091,"tags":{"amenity":"parcel_locker","name":"Locker Far"}}
    ]}"#
    .to_string();
    let geo = e.geo(GeoConfig::default());
    let home = pt(HOME.0, HOME.1);
    let found = geo.nearby(Nearby::ParcelDropoff, home, Spot::Home).await.unwrap();
    let data = query_param(&e.stub.hits("/overpass/")[0], "data").unwrap();
    assert!(data.contains("around:2200,52.52,13.41"), "home is sent at 2 decimals and the radius widens by 700 m: {data}");
    assert!(found.looked_up);
    let names: Vec<_> = found.places.iter().map(|p| p.name.clone().unwrap_or_default()).collect();
    assert_eq!(names, vec!["Locker Near".to_string()], "filtered by the true distance from home");
    for p in &found.places {
        assert!(haversine_km(home, p.point) <= 1.5);
    }

    // A route from home sends the 2-decimal start, the destination keeps 3 decimals
    let ask = DriveAsk { from: home, from_home: true, to: pt(DENTIST.0, DENTIST.1), leave_local: weekday_8am(), usual_min: None };
    let drive = geo.drive(ask).await.unwrap();
    let osrm = &e.stub.hits("/osrm/")[0];
    let coords = osrm.path.rsplit('/').next().unwrap();
    let (start, dest) = coords.split_once(';').unwrap();
    assert_eq!(start, "13.41,52.52");
    assert_eq!(dest, "13.385,52.501");
    // OSRM said 10 min; the leg from the true home to the rounded start is added on the box
    assert!(drive.minutes > 13, "10 min × 1.25 plus the local leg, got {}", drive.minutes);

    for s in e.stub.seen() {
        let text = format!("{}?{}", s.path, s.query);
        assert!(!text.contains("52.524") && !text.contains("13.409"), "the precise home never leaves the box: {text}");
    }
}

#[tokio::test]
async fn hosted_mode_makes_no_paid_or_forbidden_calls() {
    let e = env().await;
    let cfg = GeoConfig { hosted: true, proxy_url: Some(format!("{}/proxy", e.base)), ..GeoConfig::default() };
    let geo = e.geo(cfg);
    let dentist = pt(DENTIST.0, DENTIST.1);
    geo.geocode("Kastanienallee, Berlin", Spot::Place).await.unwrap();
    let w = geo.weather(dentist).await.unwrap();
    assert_eq!(w.source, Source::Met);

    let parking = geo.nearby(Nearby::Parking, dentist, Spot::Place).await.unwrap();
    assert!(!parking.looked_up, "no Overpass on Cloud without the person's key");
    assert!(parking.places.is_empty());
    assert!(parking.find.google.contains("parking"), "the card still has Find parking: {}", parking.find.google);

    let ask = DriveAsk { from: pt(52.53, 13.41), from_home: true, to: dentist, leave_local: weekday_8am(), usual_min: None };
    let drive = geo.drive(ask).await.unwrap();
    assert!(drive.estimate, "straight-line estimate, not a route");
    assert!(drive.line.contains("estimate, not a route"), "{}", drive.line);
    let go = maps_links(dentist, Mode::Driving);
    assert!(go.google.starts_with("https://www.google.com/maps/dir/?api=1&destination="));

    for s in e.stub.seen() {
        for banned in ["/osrm/", "/overpass/", "/open-meteo", "/nominatim/"] {
            assert!(!s.path.starts_with(banned), "hosted mode called {}", s.path);
        }
    }
}

#[tokio::test]
async fn hosted_table_refuses_forbidden_hosts() {
    // The public table holds the OSRM demo and Overpass: fine self-hosted, refused on Cloud
    assert!(Providers::public().check(false).is_ok());
    let err = Providers::public().check(true).unwrap_err().to_string();
    assert!(err.contains("router.project-osrm.org") && err.contains("overpass-api.de"), "{err}");
    // The hosted boot table leaves them out
    let hosted = GeoConfig { hosted: true, ..GeoConfig::default() };
    assert!(Providers::boot(&hosted).unwrap().check(true).is_ok());
    // Neither an own OSRM URL on the demo host nor FOSSGIS gets in on Cloud
    for osrm in ["https://router.project-osrm.org", "https://routing.openstreetmap.de/routed-car"] {
        let cfg = GeoConfig { hosted: true, osrm_url: Some(osrm.into()), ..GeoConfig::default() };
        assert!(Providers::boot(&cfg).is_err(), "{osrm}");
    }
    // Self-hosted may use them
    let cfg = GeoConfig { osrm_url: Some("https://routing.openstreetmap.de/routed-car".into()), ..GeoConfig::default() };
    assert!(Providers::boot(&cfg).is_ok());
}

#[tokio::test]
async fn ors_key_routes_to_heigit() {
    let e = env().await;
    let cfg = GeoConfig { hosted: true, ors_key: Some("ors-test-key".into()), ..GeoConfig::default() };
    let geo = e.geo(cfg);
    let place = geo.geocode("Kastanienallee 9, 10435 Berlin", Spot::Place).await.unwrap().unwrap();
    assert_eq!(place.source, Source::Ors);
    let g = &e.stub.hits("/ors/pelias/v1/search")[0];
    assert_eq!(g.headers.get("authorization").unwrap(), "ors-test-key", "the key goes in a header, not the URL");
    assert_eq!(query_param(g, "text").as_deref(), Some("Kastanienallee, 10435 Berlin"), "no house number");
    assert!(!g.query.contains("ors-test-key"));

    let dentist = pt(DENTIST.0, DENTIST.1);
    let ask = DriveAsk { from: pt(HOME.0, HOME.1), from_home: true, to: dentist, leave_local: weekday_8am(), usual_min: None };
    let drive = geo.drive(ask).await.unwrap();
    assert_eq!(drive.source, Some(Source::Ors));
    assert!(!drive.estimate);
    let r = &e.stub.hits("/ors/openrouteservice/v2/directions/driving-car")[0];
    assert!(r.body.contains("[13.41,52.52]"), "home start at 2 decimals: {}", r.body);

    let parking = geo.nearby(Nearby::Parking, dentist, Spot::Place).await.unwrap();
    assert!(parking.looked_up);
    assert_eq!(parking.places.len(), 1);
    let pois = e.stub.hits("/ors/pois");
    assert_eq!(pois.len(), 1);
    assert_eq!(pois[0].method, "POST");
    assert!(pois[0].body.contains("[13.385,52.501]"), "a public place keeps 3 decimals: {}", pois[0].body);

    assert!(e.stub.hits("/osrm/").is_empty() && e.stub.hits("/overpass/").is_empty() && e.stub.hits("/nominatim/").is_empty());
    // The shut-down host is gone from the code (spec §13.1)
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/life/geo.rs")).unwrap();
    assert!(!src.contains(&["api.openrouteservice", ".org"].concat()));
    assert!(src.contains("https://api.heigit.org"));
}

#[tokio::test]
async fn met_request_shape() {
    let e = env().await;
    let geo = e.geo(GeoConfig::default());
    let p = pt(59.91273, 10.74609);
    let first = geo.weather(p).await.unwrap();
    let m = &e.stub.hits("/met/")[0];
    let ua = m.headers.get("user-agent").unwrap().to_str().unwrap();
    assert!(ua.starts_with("kwnt/") && ua.ends_with("(+https://kwant.si)"), "{ua}");
    assert!(decimals(&m.query).iter().all(|d| *d <= 4));
    assert!(m.headers.get("if-modified-since").is_none());

    // Past its expiry the next call revalidates; the stub's 304 is served from the cache
    e.db.life_geo_cache_expire("met:").await.unwrap();
    let second = geo.weather(p).await.unwrap();
    let hits = e.stub.hits("/met/");
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[1].headers.get("if-modified-since").unwrap(), "Mon, 14 Dec 2026 09:00:00 GMT");
    assert_eq!(first.points, second.points);
    assert_eq!(credits(&[second.source]), vec!["Data from MET Norway"]);
}

#[tokio::test]
async fn straight_line_estimate() {
    // 10 km × 1.35 ÷ 30 km/h = 27 min, × 1.25 (weekday 08:00) = 33.75, up to 35
    assert_eq!(estimate_minutes(10.0, weekday_8am()), 35);
    // Night: × 1.0 → 27 → 30; 20 km at 60 km/h: 27 min at noon × 1.1 → 29.7 → 30
    let night = NaiveDate::from_ymd_opt(2026, 12, 15).unwrap().and_hms_opt(23, 0, 0).unwrap();
    assert_eq!(estimate_minutes(10.0, night), 30);
    let noon = NaiveDate::from_ymd_opt(2026, 12, 15).unwrap().and_hms_opt(12, 0, 0).unwrap();
    assert_eq!(estimate_minutes(20.0, noon), 30);

    let e = env().await;
    let geo = e.geo(GeoConfig { hosted: true, ..GeoConfig::default() });
    let from = pt(52.0, 13.0);
    let to = pt(52.0 + 10.0 / 111.195, 13.0);
    assert!((haversine_km(from, to) - 10.0).abs() < 0.01);
    let ask = DriveAsk { from, from_home: false, to, leave_local: weekday_8am(), usual_min: None };
    let drive = geo.drive(ask.clone()).await.unwrap();
    assert_eq!(drive.minutes, 35);
    assert!(drive.estimate);
    assert_eq!(drive.line, "About 35 min (estimate, not a route)");
    // "It usually takes me 25 min" wins
    let mine = geo.drive(DriveAsk { usual_min: Some(25), ..ask }).await.unwrap();
    assert_eq!(mine.minutes, 25);
    assert_eq!(mine.source, Some(Source::Person));
    assert!(e.stub.seen().is_empty(), "no routing call on Cloud without a key");
}

#[tokio::test]
async fn parking_may_be_missing() {
    let e = env().await;
    let geo = e.geo(GeoConfig::default());
    let physio = pt(52.53789, 13.41234);
    let r = geo.nearby(Nearby::Parking, physio, Spot::Place).await.unwrap();
    assert!(r.looked_up, "an empty answer is a real answer, not a failure");
    assert!(r.places.is_empty());
    assert_eq!(r.empty_line(), "No parking info found nearby");
    assert_eq!(r.find.google, "https://www.google.com/maps/search/?api=1&query=parking+near+52.538,13.412");
    assert_eq!(r.find.apple, "https://maps.apple.com/?q=parking&sll=52.538,13.412");
    assert_eq!(r.source, Some(Source::Overpass));
}

#[tokio::test]
async fn a_car_park_line_comes_only_from_its_tags() {
    let e = env().await;
    *e.stub.overpass.lock().unwrap() = r#"{"elements":[
        {"type":"way","id":5,"center":{"lat":52.5017,"lon":13.3850},"tags":{"amenity":"parking","parking":"multi-storey","opening_hours":"24/7","fee":"yes","name":"Q-Park Mitte"}},
        {"type":"node","id":6,"lat":52.5020,"lon":13.3846,"tags":{"amenity":"parking"}}
    ]}"#
    .to_string();
    let geo = e.geo(GeoConfig::default());
    let r = geo.nearby(Nearby::Parking, pt(DENTIST.0, DENTIST.1), Spot::Place).await.unwrap();
    assert_eq!(r.places.len(), 2);
    assert_eq!(r.places[0].quote, "osm:way/5 name=Q-Park Mitte");
    let first = r.places[0].line();
    assert!(first.starts_with("Q-Park Mitte · about "), "{first}");
    assert!(first.contains("covered") && first.contains("open 24 h") && first.contains("paid"), "{first}");
    let second = r.places[1].line();
    assert!(second.starts_with("Car park · about ") && second.ends_with("Price not listed on the map"), "{second}");
    // Every word is a tag value or from the fixed list
    let fixed = ["Car", "park", "about", "min", "walk", "covered", "open", "24", "h", "paid", "free", "Price", "not", "listed", "on", "the", "map", "·", "Q-Park", "Mitte"];
    for line in [first, second] {
        for w in line.split_whitespace() {
            assert!(fixed.contains(&w) || w.parse::<u32>().is_ok(), "{w} in {line}");
        }
    }
}

#[tokio::test]
async fn credits_match_sources() {
    assert_eq!(credits(&[Source::Met]), vec!["Data from MET Norway"]);
    assert_eq!(credits(&[Source::Nominatim, Source::Overpass, Source::Osrm]), vec!["© OpenStreetMap contributors"]);
    assert_eq!(
        credits(&[Source::Met, Source::Ors, Source::Met]),
        vec!["Data from MET Norway", "© openrouteservice by HeiGIT | Data from OpenStreetMap"]
    );
    assert!(credits(&[Source::Estimate, Source::Person]).is_empty());
    assert!(credits(&[]).is_empty());
}

#[test]
fn home_widening_covers_the_rounding_at_every_latitude() {
    // R2's 700 m holds in Berlin; near the equator the 2-decimal rounding can move a point ~787 m
    assert_eq!(home_widen_m(52.52), 700);
    assert_eq!(home_widen_m(-52.52), 700);
    let eq = home_widen_m(0.0);
    assert!((787..=790).contains(&eq), "{eq}");
    for lat in [-89.0, -40.0, -10.0, 0.0, 10.0, 25.0, 40.0, 60.0, 89.0] {
        let p = pt(lat + 0.004_99, 13.004_99);
        let moved_m = haversine_km(p, p.rounded(2)) * 1000.0;
        assert!(moved_m <= f64::from(home_widen_m(lat)), "lat {lat}: moved {moved_m} m");
    }
}

#[tokio::test]
async fn nearby_cuts_to_the_nearest_after_the_distance_filter() {
    let e = env().await;
    // 30 far parking places first, then 12 near ones: the provider order must not decide what's kept
    let home = pt(HOME.0, HOME.1);
    let mut els = Vec::new();
    for i in 0..30 {
        els.push(format!(r#"{{"type":"node","id":{},"lat":{},"lon":{},"tags":{{"amenity":"parking","name":"Far {i}"}}}}"#, 100 + i, HOME.0 + 0.009, HOME.1));
    }
    for i in 0..12 {
        els.push(format!(r#"{{"type":"node","id":{},"lat":{},"lon":{},"tags":{{"amenity":"parking","name":"Near {i}"}}}}"#, 200 + i, HOME.0 + 0.0001 * f64::from(i), HOME.1));
    }
    *e.stub.overpass.lock().unwrap() = format!(r#"{{"elements":[{}]}}"#, els.join(","));
    let geo = e.geo(GeoConfig::default());
    let found = geo.nearby(Nearby::Parking, home, Spot::Home).await.unwrap();
    let data = query_param(&e.stub.hits("/overpass/")[0], "data").unwrap();
    assert!(data.contains("out tags center 500;"), "{data}");
    assert_eq!(found.places.len(), 10);
    assert!(found.places.iter().all(|p| p.name.as_deref().unwrap_or("").starts_with("Near ")), "{:?}", found.places);
    assert!(found.places.windows(2).all(|w| w[0].distance_m <= w[1].distance_m));
}

/// PROBE ONLY (never merge): the gated scenario 30 times in a row on the CI runner, under the full suite's load.
/// Prints every run's arrival gaps and both checks' verdicts: the old one (each gap >= 900 ms) and the new one.
#[tokio::test]
async fn nominatim_gate_probe_30_runs() {
    let (mut old_ok, mut new_ok, mut lines) = (0, 0, Vec::new());
    for run in 1..=30 {
        let e = env().await;
        let geo = Arc::new(e.geo(GeoConfig::default()));
        let mut jobs = Vec::new();
        for q in ["Kastanienallee, Berlin", "Torstrasse, Berlin", "Invalidenstrasse, Berlin"] {
            let g = geo.clone();
            jobs.push(tokio::spawn(async move { g.geocode(q, Spot::Place).await }));
        }
        for j in jobs {
            j.await.unwrap().unwrap();
        }
        let mut at: Vec<Instant> = e.stub.hits("/nominatim/").iter().map(|s| s.at).collect();
        at.sort();
        let gaps: Vec<u128> = at.windows(2).map(|w| w[1].duration_since(w[0]).as_millis()).collect();
        let old = gaps.iter().all(|g| *g >= 900);
        let new = nominatim_spaced(at.clone());
        old_ok += old as u32;
        new_ok += new.is_ok() as u32;
        lines.push(format!("run {run:2}: gaps {gaps:?} ms, old {}, new {}", if old { "pass" } else { "FAIL" }, if new.is_ok() { "pass" } else { "FAIL" }));
    }
    println!("NOMINATIM PROBE\n{}\nold check passed {old_ok}/30, new check passed {new_ok}/30", lines.join("\n"));
    assert_eq!(new_ok, 30, "the new check failed on the gated scenario");
}
