//! kwant Life S8: free map and weather data (spec autonomy/kwant-life/spec.md §7, §13.2, §13.5b
//! and Lin review R2, which wins).
//!
//! - **No keys of ours and no spend.** Weather is MET Norway in both modes. Self-hosted uses
//!   Nominatim, Overpass and the OSRM demo. kwant Cloud (`GeoConfig::hosted`) uses none of the
//!   last two, and reaches Nominatim only through the fleet limiter (`KWNT_GEO_PROXY_URL`,
//!   kwant-cloud spec §1.8). With the person's own free openrouteservice key, geocoding, drive time
//!   and nearby places go to `https://api.heigit.org` in both modes. Without anything, drive time is
//!   a straight-line estimate and parking is a "Find parking" Maps link.
//! - **Nothing personal leaves the box.** Only coordinates and an address string are sent, never a
//!   name, a title or an id. A public place is sent at 3 decimals (about 100 m). A point at or near
//!   home is sent at 2 decimals; a search around it widens by at least 700 m ([`home_widen_m`]) and its answers are filtered
//!   here by their true distance, and the leg from the true home to the rounded start is added here
//!   (R2). openrouteservice never gets a house number.
//! - **Every answer is cached** in `life_geo_cache` (db/life_geo.rs) and every provider has its
//!   limit, held per server by [`Gates`] (one per process, [`Gates::server`]).
//! - **Forget wins.** An answer that comes back after "Forget my Life data" is used but not saved.
//!   A card's question can take several lookups: [`Geo::for_one_ask`] counts them all from its start.
//! - **A failed lookup rests** for [`backoff`] before it is sent again; until then the same error
//!   comes back without a request. "Too many requests", 403 and 503 rest the whole provider.
//!
//! The caller checks the space's `life_spaces.geo_on` switch before asking anything here (the
//! cards' lookups do it in [`crate::life::data`]). Errors are typed: the runner marks the step
//! failed with "I couldn't …".

use crate::db::{life_geo::GeoCacheRow, Database};
use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, Timelike, Utc, Weekday};
use reqwest::{header, StatusCode};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex, OnceLock},
    time::Duration as StdDuration,
};
use tokio::time::Instant;

/// MET Norway answers 403 without a real User-Agent; Nominatim's policy asks for one too.
pub const USER_AGENT: &str = concat!("kwnt/", env!("CARGO_PKG_VERSION"), " (+https://kwant.si)");

pub const NOMINATIM_BASE: &str = "https://nominatim.openstreetmap.org";
pub const MET_BASE: &str = "https://api.met.no";
pub const OVERPASS_BASE: &str = "https://overpass-api.de";
pub const OSRM_DEMO_BASE: &str = "https://router.project-osrm.org";
/// openrouteservice's only host since its old one shut down on Sep 28 2026 (spec §13.1).
pub const ORS_BASE: &str = "https://api.heigit.org";

/// Test seam: every provider's base at one stub, read only in a `test-seams` build.
pub const BASE_ENV: &str = "KWNT_LIFE_GEO_BASE";
/// kwant Cloud's fleet-wide Nominatim limiter, e.g. `https://cloud.kwant.si/api/tenant/v1/geo`
/// (kwant-cloud spec §1.8, §8.6). Life asks `<url>/search?format=jsonv2&limit=1&q=…` with the
/// tenant's `KWNT_CLOUD_TOKEN` as a bearer token.
pub const PROXY_ENV: &str = "KWNT_GEO_PROXY_URL";
pub const CLOUD_TOKEN_ENV: &str = "KWNT_CLOUD_TOKEN";

/// Hosts kwant Cloud never calls: their terms don't allow a paid hosted service (spec §13.5b).
pub const HOSTED_FORBIDDEN: [&str; 4] =
    ["router.project-osrm.org", "routing.openstreetmap.de", "overpass-api.de", "open-meteo.com"];

const TIMEOUT: StdDuration = StdDuration::from_secs(10);
/// The most any one answer may weigh.
const MAX_BODY: usize = 2 * 1024 * 1024;
/// A request waits at most this long for its provider's next free slot; longer is a limit.
const MAX_WAIT: StdDuration = StdDuration::from_secs(30);

const GEOCODE_TTL_DAYS: i64 = 30;
const NEARBY_TTL_DAYS: i64 = 7;
const ROUTE_TTL_MIN: i64 = 30;
const WEATHER_MIN_TTL_MIN: i64 = 60;
/// An answer that can't be read is kept only this long, so it is asked again soon but not at once.
const UNREADABLE_TTL_MIN: i64 = 10;

const MET_PER_DAY: u32 = 200;
const OVERPASS_PER_DAY: u32 = 50;

/// openrouteservice POI category ids (its `pois` category list): parking, post office, parcel
/// locker. Checked against the list once a real key is at hand (S8 open question).
const ORS_PARKING: &[u32] = &[601];
const ORS_DROPOFF: &[u32] = &[570, 578];
/// openrouteservice's POI search takes a buffer of at most 2,000 m.
const ORS_MAX_BUFFER_M: u32 = 2000;
/// The most places asked of a provider for one nearby search. Providers don't sort by distance,
/// so this is set well above [`NEARBY_SHOWN`]: the cut to the nearest happens here, after the
/// true-distance filter, or a dense area could wrongly look empty (QA wave 1, S8-1).
const NEARBY_FETCH_CAP: u32 = 500;
/// The nearest places kept after the true-distance filter.
const NEARBY_SHOWN: usize = 10;
/// The R2 minimum widening of a search around home, in metres.
const HOME_WIDEN_MIN_M: u32 = 700;

/// What Life knows about this kwant's map setup. Built once at boot from the space's settings.
#[derive(Clone, Default)]
pub struct GeoConfig {
    /// kwant Cloud (Lin's M0b hosted flag). Nothing else in Life branches on hosting.
    pub hosted: bool,
    /// The person's own free openrouteservice key, from the space's vault. Blank = no key.
    pub ors_key: Option<String>,
    /// The person's own OSRM server (self-hosted only; Cloud hides the field).
    pub osrm_url: Option<String>,
    /// The fleet limiter's address ([`PROXY_ENV`]).
    pub proxy_url: Option<String>,
    pub proxy_token: Option<String>,
}

impl std::fmt::Debug for GeoConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GeoConfig")
            .field("hosted", &self.hosted)
            .field("ors_key", &self.ors_key.as_ref().map(|_| "…"))
            .field("osrm_url", &self.osrm_url)
            .field("proxy_url", &self.proxy_url)
            .field("proxy_token", &self.proxy_token.as_ref().map(|_| "…"))
            .finish()
    }
}

fn non_blank(v: Option<String>) -> Option<String> {
    v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

impl GeoConfig {
    /// The config with the operator's fleet limiter from [`PROXY_ENV`] and [`CLOUD_TOKEN_ENV`]
    /// (both unset on a self-hosted kwant, which keeps calling Nominatim itself).
    pub fn from_env(hosted: bool, ors_key: Option<String>, osrm_url: Option<String>) -> Self {
        Self {
            hosted,
            ors_key: non_blank(ors_key),
            osrm_url: non_blank(osrm_url),
            proxy_url: non_blank(std::env::var(PROXY_ENV).ok()).map(|u| u.trim_end_matches('/').to_string()),
            proxy_token: non_blank(std::env::var(CLOUD_TOKEN_ENV).ok()),
        }
    }

    fn key(&self) -> Option<&str> {
        self.ors_key.as_deref().map(str::trim).filter(|k| !k.is_empty())
    }
}

/// Where each provider lives. `None` = never called.
#[derive(Debug, Clone)]
pub struct Providers {
    pub nominatim: Option<String>,
    pub met: String,
    pub overpass: Option<String>,
    pub osrm: Option<String>,
    pub ors: String,
}

impl Providers {
    /// Every public service, as a self-hosted kwant uses them.
    pub fn public() -> Self {
        Self {
            nominatim: Some(NOMINATIM_BASE.into()),
            met: MET_BASE.into(),
            overpass: Some(OVERPASS_BASE.into()),
            osrm: Some(OSRM_DEMO_BASE.into()),
            ors: ORS_BASE.into(),
        }
    }

    /// Every provider under one base, at `/nominatim`, `/met`, `/overpass`, `/osrm` and `/ors`.
    fn stub(base: &str) -> Self {
        let b = base.trim_end_matches('/');
        Self {
            nominatim: Some(format!("{b}/nominatim")),
            met: format!("{b}/met"),
            overpass: Some(format!("{b}/overpass")),
            osrm: Some(format!("{b}/osrm")),
            ors: format!("{b}/ors"),
        }
    }

    /// The table this kwant runs with. [`BASE_ENV`] moves every provider to a stub only in a
    /// `test-seams` build.
    pub fn boot(cfg: &GeoConfig) -> Result<Self, GeoError> {
        let base = if crate::clock::TEST_SEAMS { non_blank(std::env::var(BASE_ENV).ok()) } else { None };
        Self::table(cfg, base.as_deref())
    }

    /// [`Self::boot`] with every provider under `base` (tests).
    pub fn with_base(cfg: &GeoConfig, base: &str) -> Result<Self, GeoError> {
        Self::table(cfg, Some(base))
    }

    fn table(cfg: &GeoConfig, base: Option<&str>) -> Result<Self, GeoError> {
        let mut p = base.map(Self::stub).unwrap_or_else(Self::public);
        if cfg.hosted {
            // Cloud: no Overpass, no OSRM demo, and Nominatim only through the fleet limiter
            if let Some(own) = &cfg.osrm_url {
                return Err(GeoError::NotAllowed(format!(
                    "kwant Cloud doesn't take an own routing server ({own}); add a free openrouteservice key instead"
                )));
            }
            p.overpass = None;
            p.osrm = None;
            p.nominatim = None;
        } else if let Some(own) = &cfg.osrm_url {
            p.osrm = Some(own.trim_end_matches('/').to_string());
        }
        p.check(cfg.hosted)?;
        Ok(p)
    }

    /// Refuses a hosted table that lists a service whose terms don't allow it (spec §13.5b rule 5).
    pub fn check(&self, hosted: bool) -> Result<(), GeoError> {
        if !hosted {
            return Ok(());
        }
        let bases = [self.nominatim.as_deref(), Some(self.met.as_str()), self.overpass.as_deref(), self.osrm.as_deref(), Some(self.ors.as_str())];
        let mut bad: Vec<&str> = Vec::new();
        for base in bases.into_iter().flatten() {
            let host = url::Url::parse(base).ok().and_then(|u| u.host_str().map(str::to_ascii_lowercase)).unwrap_or_default();
            for f in HOSTED_FORBIDDEN {
                if (host == f || host.ends_with(&format!(".{f}"))) && !bad.contains(&f) {
                    bad.push(f);
                }
            }
        }
        if bad.is_empty() {
            Ok(())
        } else {
            Err(GeoError::NotAllowed(format!("kwant Cloud can't call {}", bad.join(", "))))
        }
    }
}

/// Why a lookup gave no answer. The card says "I couldn't …: the map service didn't answer".
#[derive(Debug, Clone, PartialEq)]
pub enum GeoError {
    /// The provider failed, timed out, or isn't available in this mode.
    Unavailable { provider: &'static str, why: String },
    /// Our own limit for the provider (per second or per day) is used up.
    Limited { provider: &'static str },
    /// The provider table breaks a rule (boot only).
    NotAllowed(String),
}

impl std::fmt::Display for GeoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GeoError::Unavailable { provider, why } => write!(f, "{provider} didn't answer: {why}"),
            GeoError::Limited { provider } => write!(f, "{provider}'s limit is used up for now"),
            GeoError::NotAllowed(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for GeoError {}

impl GeoError {
    /// The plain end of the card's "I couldn't …" line.
    pub fn line(&self) -> &'static str {
        match self {
            GeoError::Limited { .. } => "the map service is busy, I'll try again soon",
            _ => "the map service didn't answer",
        }
    }
}

/// When to try a failed lookup again: 1 min, then 10 min, then every hour (spec §7).
pub fn backoff(attempt: u32) -> StdDuration {
    match attempt {
        0 => StdDuration::from_secs(60),
        1 => StdDuration::from_secs(600),
        _ => StdDuration::from_secs(3600),
    }
}

/// Requests spaced at least `every` apart. A caller reserves the next slot and sleeps until it.
struct Spacing {
    every: StdDuration,
    next: Mutex<Option<Instant>>,
}

impl Spacing {
    fn new(every: StdDuration) -> Self {
        Self { every, next: Mutex::new(None) }
    }

    async fn wait(&self, provider: &'static str) -> Result<(), GeoError> {
        let slot = {
            let mut next = self.next.lock().unwrap_or_else(|e| e.into_inner());
            let now = Instant::now();
            let slot = next.map_or(now, |n| n.max(now));
            if slot.duration_since(now) > MAX_WAIT {
                return Err(GeoError::Limited { provider });
            }
            *next = Some(slot + self.every);
            slot
        };
        tokio::time::sleep_until(slot).await;
        Ok(())
    }
}

/// At most `max` requests per UTC day.
struct DayCap {
    max: u32,
    used: Mutex<(NaiveDate, u32)>,
}

impl DayCap {
    fn new(max: u32) -> Self {
        Self { max, used: Mutex::new((NaiveDate::MIN, 0)) }
    }

    fn take(&self, provider: &'static str) -> Result<(), GeoError> {
        let today = crate::clock::now().date_naive();
        let mut used = self.used.lock().unwrap_or_else(|e| e.into_inner());
        if used.0 != today {
            *used = (today, 0);
        }
        if used.1 >= self.max {
            return Err(GeoError::Limited { provider });
        }
        used.1 += 1;
        Ok(())
    }
}

/// A failed lookup, and when it may be sent again.
struct Miss {
    attempts: u32,
    until: DateTime<Utc>,
    error: GeoError,
}

/// The lookups that are resting after a failure, by cache key, and the providers that said "too
/// many requests", by name. In memory only: a restart asks again.
#[derive(Default)]
struct Misses(Mutex<HashMap<String, Miss>>);

impl Misses {
    /// More than this many at once and the list starts over.
    const MAX: usize = 1000;

    /// The error to answer with instead of asking, while the provider or this lookup rests.
    fn check(&self, provider: &str, key: &str, now: DateTime<Utc>) -> Result<(), GeoError> {
        let misses = self.0.lock().unwrap_or_else(|e| e.into_inner());
        for k in [provider, key] {
            if let Some(m) = misses.get(k).filter(|m| m.until > now) {
                return Err(m.error.clone());
            }
        }
        Ok(())
    }

    fn note(&self, provider: &str, key: &str, error: Option<&GeoError>, now: DateTime<Utc>) {
        let mut misses = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let Some(error) = error else {
            misses.remove(provider);
            misses.remove(key);
            return;
        };
        misses.retain(|_, m| m.until + Duration::days(1) > now);
        if misses.len() >= Self::MAX {
            misses.clear();
        }
        // 403 and 503 turn this server away, not this one lookup
        let turned_away = match error {
            GeoError::Limited { .. } => true,
            GeoError::Unavailable { why, .. } => why == "HTTP 403" || why == "HTTP 503",
            GeoError::NotAllowed(_) => false,
        };
        let who = if turned_away { provider } else { key };
        let attempts = misses.get(who).map_or(0, |m| m.attempts);
        let until = now + Duration::from_std(backoff(attempts)).unwrap_or_else(|_| Duration::hours(1));
        misses.insert(who.to_string(), Miss { attempts: attempts + 1, until, error: error.clone() });
    }
}

/// Our limits per provider (spec §7): Nominatim and OSRM 1 a second, Overpass 1 every 10 s and 50
/// a day, MET 200 a day. One set per server: [`Gates::server`].
pub struct Gates {
    nominatim: Spacing,
    osrm: Spacing,
    overpass: Spacing,
    overpass_day: DayCap,
    met_day: DayCap,
    misses: Misses,
}

impl Default for Gates {
    fn default() -> Self {
        Self {
            nominatim: Spacing::new(StdDuration::from_secs(1)),
            osrm: Spacing::new(StdDuration::from_secs(1)),
            overpass: Spacing::new(StdDuration::from_secs(10)),
            overpass_day: DayCap::new(OVERPASS_PER_DAY),
            met_day: DayCap::new(MET_PER_DAY),
            misses: Misses::default(),
        }
    }
}

impl Gates {
    /// The one set of limits for this server.
    pub fn server() -> Arc<Gates> {
        static GATES: OnceLock<Arc<Gates>> = OnceLock::new();
        GATES.get_or_init(|| Arc::new(Gates::default())).clone()
    }
}

/// A place on the map, in degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub lat: f64,
    pub lon: f64,
}

impl Point {
    /// `None` outside [−90, 90] × [−180, 180].
    pub fn new(lat: f64, lon: f64) -> Option<Self> {
        (lat.is_finite() && lon.is_finite() && (-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon))
            .then_some(Self { lat, lon })
    }

    pub fn rounded(self, decimals: u32) -> Self {
        let f = 10f64.powi(decimals as i32);
        Self { lat: (self.lat * f).round() / f, lon: (self.lon * f).round() / f }
    }
}

/// Where a point is: home (or near it) is personal data and goes out at 2 decimals (R2); a public
/// place (a dentist, an airport, a hotel) at 3.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spot {
    Home,
    Place,
}

impl Spot {
    fn decimals(self) -> usize {
        match self {
            Spot::Home => 2,
            Spot::Place => 3,
        }
    }
}

/// `lat,lon` at `d` decimals, as sent.
fn latlon(p: Point, d: usize) -> (String, String) {
    (format!("{:.*}", d, p.lat), format!("{:.*}", d, p.lon))
}

/// Which service an answer came from: it decides the card's credit line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Source {
    Nominatim,
    Overpass,
    Osrm,
    Ors,
    Met,
    /// The straight-line drive estimate (no service).
    Estimate,
    /// The person's own "it usually takes me N min".
    Person,
}

pub const CREDIT_MET: &str = "Data from MET Norway";
pub const CREDIT_OSM: &str = "© OpenStreetMap contributors";
pub const CREDIT_ORS: &str = "© openrouteservice by HeiGIT | Data from OpenStreetMap";

/// The card footer's credits: exactly the sources used, each once (spec §13.5b rule 7).
pub fn credits(used: &[Source]) -> Vec<&'static str> {
    let mut out = Vec::new();
    for credit in [CREDIT_MET, CREDIT_OSM, CREDIT_ORS] {
        let wanted = used.iter().any(|s| match s {
            Source::Met => credit == CREDIT_MET,
            Source::Nominatim | Source::Overpass | Source::Osrm => credit == CREDIT_OSM,
            Source::Ors => credit == CREDIT_ORS,
            Source::Estimate | Source::Person => false,
        });
        if wanted {
            out.push(credit);
        }
    }
    out
}

/// When an answer was fetched, and until when it may be shown without asking again.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fetched {
    pub at: DateTime<Utc>,
    pub until: DateTime<Utc>,
}

impl Fetched {
    fn of(row: &GeoCacheRow) -> Self {
        Self { at: row.fetched_at, until: row.expires_at }
    }

    /// Worked out here, not looked up: as good as a route.
    fn here() -> Self {
        let at = crate::clock::now();
        Self { at, until: at + Duration::minutes(ROUTE_TTL_MIN) }
    }
}

/// The map's best match for an address. It may be somewhere else entirely:
/// [`super::places::judge`] says whether it is the place that was asked for.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub point: Point,
    pub source: Source,
    pub found: Found,
}

/// What the map says it matched. Blank fields when the answer doesn't tell.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Found {
    /// "Name, 5, Street, Quarter, Town, 12345, Country".
    pub label: String,
    /// `label` starts with the name of a building, a shop, a park …, before its street.
    pub named: bool,
    /// A whole town, quarter, region or postcode area, not one spot in it.
    pub area: bool,
    pub airport: bool,
    pub station: bool,
    /// How well-known it is, 0 to 1.
    pub weight: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ForecastPoint {
    pub time: DateTime<Utc>,
    pub temp_c: Option<f64>,
    /// MET's symbol code ("rain", "clearsky_day", …) for the next hour (or 6 or 12 hours).
    pub symbol: Option<String>,
    pub precip_mm: Option<f64>,
}

/// MET Norway's forecast for one point, up to 9 days ahead.
#[derive(Debug, Clone, PartialEq)]
pub struct Forecast {
    pub points: Vec<ForecastPoint>,
    pub source: Source,
    pub fetched: Fetched,
}

/// What to look for around a point (`data.nearby`, spec §13.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Nearby {
    Parking,
    ParcelDropoff,
}

impl Nearby {
    /// How far a result may be from the true point.
    pub fn radius_m(self) -> u32 {
        match self {
            Nearby::Parking => 600,
            Nearby::ParcelDropoff => 1500,
        }
    }

    fn slug(self) -> &'static str {
        match self {
            Nearby::Parking => "parking",
            Nearby::ParcelDropoff => "parcel_dropoff",
        }
    }
}

/// One place from the map. Everything on its line comes from its own tags (spec §13.2).
#[derive(Debug, Clone, PartialEq)]
pub struct NearbyPlace {
    pub point: Point,
    pub name: Option<String>,
    pub tags: BTreeMap<String, String>,
    /// The source chip: `osm:node/123 name=…`.
    pub quote: String,
    /// From the true point that was asked about.
    pub distance_m: f64,
}

impl NearbyPlace {
    /// Straight-line walk at 80 m a minute, rounded up.
    pub fn walk_min(&self) -> u32 {
        ((self.distance_m / 80.0).ceil() as u32).max(1)
    }

    /// Its name on the map, or what it is when it has none.
    pub fn label(&self) -> String {
        self.name.clone().unwrap_or_else(|| {
            match self.tags.get("amenity").map(String::as_str) {
                Some("post_office") => "Post office",
                Some("parcel_locker") => "Parcel locker",
                _ => "Car park",
            }
            .to_string()
        })
    }

    /// The map doesn't say it is closed to the public.
    fn open_to_all(&self) -> bool {
        !matches!(self.tags.get("access").map(String::as_str), Some("private" | "no" | "permit" | "residents"))
    }

    /// The card line, built only from the element's tags and a fixed list of words: never a car
    /// park, a price or an opening time the map doesn't hold.
    pub fn line(&self) -> String {
        let tag = |k: &str| self.tags.get(k).map(String::as_str);
        let mut parts = vec![self.label(), format!("about {} min walk", self.walk_min())];
        if tag("amenity") == Some("parking") {
            if matches!(tag("parking"), Some("multi-storey" | "underground")) {
                parts.push("covered".into());
            }
            if tag("opening_hours") == Some("24/7") {
                parts.push("open 24 h".into());
            }
            match tag("fee") {
                Some("yes") => parts.push("paid".into()),
                Some("no") => parts.push("free".into()),
                _ if tag("charge").is_none() => parts.push("Price not listed on the map".into()),
                _ => {}
            }
        }
        parts.join(" · ")
    }
}

/// Google and Apple Maps links. They open on the person's phone; the box never calls them.
#[derive(Debug, Clone, PartialEq)]
pub struct Links {
    pub google: String,
    pub apple: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Driving,
    Walking,
}

/// Go: directions to `to` (spec §7 "Go", §13.3 `maps.link` mode).
pub fn maps_links(to: Point, mode: Mode) -> Links {
    let (lat, lon) = latlon(to, 6);
    let (g, a) = match mode {
        Mode::Driving => ("driving", "d"),
        Mode::Walking => ("walking", "w"),
    };
    Links {
        google: format!("https://www.google.com/maps/dir/?api=1&destination={lat},{lon}&travelmode={g}"),
        apple: format!("https://maps.apple.com/?daddr={lat},{lon}&dirflg={a}"),
    }
}

/// "Find parking" (or a drop-off) near a point, for when the map has nothing or can't be asked.
pub fn find_links(what: Nearby, near: Point) -> Links {
    let (lat, lon) = latlon(near, 3);
    let (q, aq) = match what {
        Nearby::Parking => ("parking", "parking"),
        Nearby::ParcelDropoff => ("parcel+locker", "parcel%20locker"),
    };
    Links {
        google: format!("https://www.google.com/maps/search/?api=1&query={q}+near+{lat},{lon}"),
        apple: format!("https://maps.apple.com/?q={aq}&sll={lat},{lon}"),
    }
}

/// The answer to "what's around here".
#[derive(Debug, Clone, PartialEq)]
pub struct NearbyResult {
    pub what: Nearby,
    /// False when this mode has nothing to ask (Cloud without the person's key): the card shows only
    /// the Find links. True with no places = the map answered and has nothing (a real answer).
    pub looked_up: bool,
    /// Nearest first, all within [`Nearby::radius_m`] of the true point, at most 10.
    pub places: Vec<NearbyPlace>,
    pub find: Links,
    pub source: Option<Source>,
    /// `None` when nothing was looked up.
    pub fetched: Option<Fetched>,
}

impl NearbyResult {
    /// The card line when there are no places.
    pub fn empty_line(&self) -> &'static str {
        match self.what {
            Nearby::Parking => "No parking info found nearby",
            Nearby::ParcelDropoff => "No drop-off info found nearby",
        }
    }
}

/// A drive-time question. `leave_local` is the person's wall-clock time (their
/// `TIMEZONE_SETTING`, never the server's), for the time-of-day factor.
#[derive(Debug, Clone, PartialEq)]
pub struct DriveAsk {
    pub from: Point,
    /// `from` is the person's home (`LOCATION_SETTING`): sent at 2 decimals (R2).
    pub from_home: bool,
    pub to: Point,
    pub leave_local: NaiveDateTime,
    /// "It usually takes me N min": wins over everything, and nothing is asked.
    pub usual_min: Option<u32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Drive {
    /// Including the time-of-day factor (spec §6.3).
    pub minutes: u32,
    /// The straight-line estimate, not a route: the card says so.
    pub estimate: bool,
    pub source: Option<Source>,
    pub line: String,
    pub fetched: Fetched,
}

/// Great-circle distance in km.
/// How much a search around home widens: the most a point can move when rounded to 2 decimals
/// (half a step each way, so the diagonal of 0.005° of latitude by 0.005° of longitude), never
/// under R2's 700 m. That's about 650 m in Berlin and 787 m at the equator, where 700 m was short.
pub fn home_widen_m(lat: f64) -> u32 {
    const HALF_STEP_M: f64 = 0.005 * 111_320.0;
    let lon_m = HALF_STEP_M * lat.to_radians().cos().abs();
    let worst = (HALF_STEP_M * HALF_STEP_M + lon_m * lon_m).sqrt().ceil();
    // `worst` is at most ~788, so the cast is exact
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let worst = worst as u32;
    worst.max(HOME_WIDEN_MIN_M)
}

pub fn haversine_km(a: Point, b: Point) -> f64 {
    let (la1, la2) = (a.lat.to_radians(), b.lat.to_radians());
    let dlat = la2 - la1;
    let dlon = (b.lon - a.lon).to_radians();
    let h = (dlat / 2.0).sin().powi(2) + la1.cos() * la2.cos() * (dlon / 2.0).sin().powi(2);
    2.0 * 6371.0088 * h.sqrt().asin()
}

/// The time-of-day factor (spec §6.3): 1.25 on weekdays 07–09 and 16–19, 1.0 at night (22–06),
/// 1.1 at other hours. There is no free live-traffic source, so this is "with traffic" in L1.
pub fn time_factor(local: NaiveDateTime) -> f64 {
    let h = local.hour();
    let weekday = !matches!(local.weekday(), Weekday::Sat | Weekday::Sun);
    if weekday && ((7..9).contains(&h) || (16..19).contains(&h)) {
        1.25
    } else if !(6..22).contains(&h) {
        1.0
    } else {
        1.1
    }
}

/// Straight-line minutes without the factor: × 1.35 for roads, at 30 km/h under 15 km, else 60.
fn straight_minutes(km: f64) -> f64 {
    let speed = if km < 15.0 { 30.0 } else { 60.0 };
    km * 1.35 / speed * 60.0
}

/// The straight-line drive estimate (spec §13.5b rule 2), rounded up to 5 min.
pub fn estimate_minutes(km: f64, local: NaiveDateTime) -> u32 {
    let m = straight_minutes(km) * time_factor(local);
    (((m - 1e-9) / 5.0).ceil().max(1.0) * 5.0) as u32
}

/// Drops the house number from the street part of an address ("Kastanienallee 9, 10435 Berlin"
/// → "Kastanienallee, 10435 Berlin"), and one that ends a later part ("Berlin, Kastanienallee 9"):
/// openrouteservice and the home address get street level only.
pub fn street_level(address: &str) -> String {
    let mut parts: Vec<String> = address.split(',').map(|s| s.trim().to_string()).collect();
    if let Some(first) = parts.first_mut() {
        *first = first.split_whitespace().filter(|w| !is_house_number(w)).collect::<Vec<_>>().join(" ");
    }
    for part in parts.iter_mut().skip(1) {
        if let Some((street, _)) = part.rsplit_once(' ').filter(|(_, last)| is_house_number(last)) {
            *part = street.trim_end().to_string();
        }
    }
    parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(", ")
}

/// "9", "12a", "12-14", "3/1": up to 4 digits, an optional letter, an optional range.
pub(super) fn is_house_number(word: &str) -> bool {
    let w = word.trim_matches(|c: char| c == '.' || c == ';');
    let one = |s: &str| {
        let digits = s.chars().take_while(char::is_ascii_digit).count();
        let rest = &s[digits..];
        (1..=4).contains(&digits) && (rest.is_empty() || (rest.chars().count() == 1 && rest.chars().all(|c| c.is_ascii_alphabetic())))
    };
    match w.split_once(['-', '/']) {
        Some((a, b)) => one(a) && one(b),
        None => one(w),
    }
}

/// One line, no control characters, at most 200 characters.
fn clean_query(q: &str) -> String {
    let flat: String = q.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    flat.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect()
}

/// One question of a card, which may take several lookups.
struct Ask {
    /// [`Database::life_forgets`] from before it started.
    forgets: u64,
    /// What was looked up for it, by cache key, so it asks nobody twice even when a Forget
    /// empties the cache in the middle. Gone with the question.
    got: Mutex<HashMap<String, GeoCacheRow>>,
}

/// Life's one door to public map and weather data. Clone it freely; build it once per server.
#[derive(Clone)]
pub struct Geo {
    db: Database,
    cfg: GeoConfig,
    providers: Providers,
    gates: Arc<Gates>,
    client: reqwest::Client,
    ask: Option<Arc<Ask>>,
}

impl Geo {
    pub fn new(db: Database, cfg: GeoConfig, providers: Providers, gates: Arc<Gates>) -> Self {
        let client = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(TIMEOUT)
            .redirect(reqwest::redirect::Policy::limited(3))
            .build()
            .unwrap_or_default();
        Self { db, cfg, providers, gates, client, ask: None }
    }

    /// The same door for the lookups of one question. `forgets` is [`Database::life_forgets`] from
    /// before anything about it was read: after a Forget, none of its answers is saved.
    pub fn for_one_ask(&self, forgets: u64) -> Self {
        Self { ask: Some(Arc::new(Ask { forgets, got: Mutex::default() })), ..self.clone() }
    }

    /// Read before a lookup starts, and given to the write of its answer.
    fn forgets(&self) -> u64 {
        self.ask.as_ref().map_or_else(|| self.db.life_forgets(), |a| a.forgets)
    }

    /// Coordinates for an address. `Ok(None)` when the map has no match.
    pub async fn geocode(&self, address: &str, spot: Spot) -> Result<Option<Place>, GeoError> {
        let forgets = self.forgets();
        let mut q = clean_query(address);
        if spot == Spot::Home {
            q = street_level(&q);
        }
        if q.is_empty() {
            return Ok(None);
        }
        if let Some(key) = self.cfg.key() {
            let text = street_level(&q);
            let cache_key = format!("ors-geocode:{}", text.to_lowercase());
            let body = match self.fresh(&cache_key).await {
                Some(row) => row.body,
                None => {
                    let url = format!("{}/pelias/v1/search", self.providers.ors);
                    let req = self.client.get(url).query(&[("text", text.as_str()), ("size", "1")]).header(header::AUTHORIZATION, key);
                    let (_, _, body) = self.send("openrouteservice", &cache_key, req).await?;
                    let ttl = keep_for(is_list(&body, "/features"), GEOCODE_TTL_DAYS);
                    self.store(forgets, &cache_key, "ors", body, ttl).await.body
                }
            };
            return Ok(parse_ors_geocode(&body).map(|(point, found)| Place { point, source: Source::Ors, found }));
        }
        let (url, token) = match (&self.cfg.proxy_url, &self.providers.nominatim) {
            (Some(proxy), _) => (format!("{}/search", proxy.trim_end_matches('/')), self.cfg.proxy_token.clone()),
            (None, Some(base)) => (format!("{base}/search"), None),
            (None, None) => {
                return Err(GeoError::Unavailable {
                    provider: "nominatim",
                    why: "map lookups here need the fleet limiter or your own free map key".into(),
                })
            }
        };
        let cache_key = format!("nominatim:{}", q.to_lowercase());
        let body = match self.fresh(&cache_key).await {
            Some(row) => row.body,
            None => {
                self.may_ask("nominatim", &cache_key)?;
                self.gates.nominatim.wait("nominatim").await?;
                let mut req = self.client.get(url).query(&[("format", "jsonv2"), ("limit", "1"), ("q", q.as_str())]);
                if let Some(t) = token {
                    req = req.bearer_auth(t);
                }
                let (_, _, body) = self.send("nominatim", &cache_key, req).await?;
                let ttl = keep_for(is_list(&body, ""), GEOCODE_TTL_DAYS);
                self.store(forgets, &cache_key, "nominatim", body, ttl).await.body
            }
        };
        Ok(parse_nominatim(&body).map(|(point, found)| Place { point, source: Source::Nominatim, found }))
    }

    /// MET Norway's forecast at `at` (3 decimals), revalidated with `If-Modified-Since` once it
    /// expires, never asked again before `Expires` (and at least an hour).
    pub async fn weather(&self, at: Point) -> Result<Forecast, GeoError> {
        let forgets = self.forgets();
        let (lat, lon) = latlon(at, 3);
        let key = format!("met:{lat},{lon}");
        let cached = self.db.life_geo_cache_get(&key).await.ok().flatten();
        let now = crate::clock::now();
        if let Some(row) = cached.as_ref().filter(|r| r.fresh_at(now)) {
            return Ok(forecast(row));
        }
        self.may_ask("MET Norway", &key)?;
        self.gates.met_day.take("MET Norway")?;
        let url = format!("{}/weatherapi/locationforecast/2.0/compact", self.providers.met);
        let mut req = self.client.get(url).query(&[("lat", lat.as_str()), ("lon", lon.as_str())]);
        if let Some(lm) = cached.as_ref().and_then(|r| r.last_modified.clone()) {
            req = req.header(header::IF_MODIFIED_SINCE, lm);
        }
        let (status, headers, body) = self.send("MET Norway", &key, req).await?;
        let expires = met_expiry(&headers, now);
        if status == StatusCode::NOT_MODIFIED {
            if let Some(mut row) = cached {
                row.expires_at = expires;
                if let Err(e) = self.db.life_geo_cache_touch(&key, expires).await {
                    tracing::warn!("life geo cache: {e}");
                }
                return Ok(forecast(&row));
            }
            return Err(GeoError::Unavailable { provider: "MET Norway", why: "304 with nothing cached".into() });
        }
        let last_modified = headers.get(header::LAST_MODIFIED).and_then(|v| v.to_str().ok()).map(str::to_string);
        let row = GeoCacheRow { provider: "met".into(), body, fetched_at: now, expires_at: expires, last_modified, etag: None };
        if let Err(e) = self.db.life_geo_cache_put(&key, &row, forgets).await {
            tracing::warn!("life geo cache: {e}");
        }
        Ok(forecast(&row))
    }

    /// Car parks or parcel drop-offs around `center`. Around home the search is sent at 2 decimals,
    /// at least 700 m wider ([`home_widen_m`]), and filtered here by the true distance (R2).
    pub async fn nearby(&self, what: Nearby, center: Point, spot: Spot) -> Result<NearbyResult, GeoError> {
        let forgets = self.forgets();
        let radius = what.radius_m();
        let d = spot.decimals();
        let sent_radius = if spot == Spot::Home { radius + home_widen_m(center.lat) } else { radius };
        let (lat, lon) = latlon(center, d);
        let find = find_links(what, center);
        let (source, raw, fetched) = if let Some(key) = self.cfg.key() {
            let buffer = sent_radius.min(ORS_MAX_BUFFER_M);
            let ids = match what {
                Nearby::Parking => ORS_PARKING,
                Nearby::ParcelDropoff => ORS_DROPOFF,
            };
            let ids = ids.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
            let cache_key = format!("ors-pois:{}:{buffer}:{lat},{lon}", what.slug());
            let row = match self.fresh(&cache_key).await {
                Some(row) => row,
                None => {
                    let json = format!(
                        r#"{{"request":"pois","geometry":{{"geojson":{{"type":"Point","coordinates":[{lon},{lat}]}},"buffer":{buffer}}},"filters":{{"category_ids":[{ids}]}},"limit":{NEARBY_FETCH_CAP}}}"#
                    );
                    let req = self
                        .client
                        .post(format!("{}/pois", self.providers.ors))
                        .header(header::AUTHORIZATION, key)
                        .header(header::CONTENT_TYPE, "application/json")
                        .body(json);
                    let (_, _, body) = self.send("openrouteservice", &cache_key, req).await?;
                    let ttl = keep_for(is_list(&body, "/features"), NEARBY_TTL_DAYS);
                    self.store(forgets, &cache_key, "ors", body, ttl).await
                }
            };
            (Source::Ors, parse_ors_pois(&row.body), Fetched::of(&row))
        } else if let Some(base) = &self.providers.overpass {
            let around = format!("around:{sent_radius},{lat},{lon}");
            let query = match what {
                Nearby::Parking => format!("[out:json][timeout:25];nwr[amenity=parking]({around});out tags center {NEARBY_FETCH_CAP};"),
                Nearby::ParcelDropoff => format!(
                    "[out:json][timeout:25];(nwr[amenity=post_office]({around});nwr[amenity=parcel_locker]({around}););out tags center {NEARBY_FETCH_CAP};"
                ),
            };
            let cache_key = format!("overpass:{}:{sent_radius}:{lat},{lon}", what.slug());
            let row = match self.fresh(&cache_key).await {
                Some(row) => row,
                None => {
                    self.may_ask("Overpass", &cache_key)?;
                    self.gates.overpass_day.take("Overpass")?;
                    self.gates.overpass.wait("Overpass").await?;
                    let req = self.client.get(format!("{base}/api/interpreter")).query(&[("data", query.as_str())]);
                    let (_, _, body) = self.send("Overpass", &cache_key, req).await?;
                    let ttl = keep_for(is_list(&body, "/elements"), NEARBY_TTL_DAYS);
                    self.store(forgets, &cache_key, "overpass", body, ttl).await
                }
            };
            (Source::Overpass, parse_overpass(&row.body), Fetched::of(&row))
        } else {
            return Ok(NearbyResult { what, looked_up: false, places: Vec::new(), find, source: None, fetched: None });
        };
        let raw = raw.ok_or_else(|| GeoError::Unavailable {
            provider: if source == Source::Ors { "openrouteservice" } else { "Overpass" },
            why: "an answer that isn't map data".into(),
        })?;
        let mut places: Vec<NearbyPlace> = raw
            .into_iter()
            .map(|mut p| {
                p.distance_m = haversine_km(center, p.point) * 1000.0;
                p
            })
            .filter(|p| p.distance_m <= f64::from(radius) && p.open_to_all())
            .collect();
        places.sort_by(|a, b| a.distance_m.total_cmp(&b.distance_m));
        places.truncate(NEARBY_SHOWN);
        Ok(NearbyResult { what, looked_up: true, places, find, source: Some(source), fetched: Some(fetched) })
    }

    /// Drive minutes, with the time-of-day factor. The person's usual time wins; then their own
    /// openrouteservice key; then their own OSRM or the OSRM demo (self-hosted); otherwise the
    /// straight-line estimate, which sends nothing.
    pub async fn drive(&self, ask: DriveAsk) -> Result<Drive, GeoError> {
        if let Some(n) = ask.usual_min.filter(|n| (1..=600).contains(n)) {
            return Ok(Drive { minutes: n, estimate: false, source: Some(Source::Person), line: format!("About {n} min (your usual time)"), fetched: Fetched::here() });
        }
        let forgets = self.forgets();
        let factor = time_factor(ask.leave_local);
        let (start, start_d, leg_min) = if ask.from_home {
            let r = ask.from.rounded(2);
            (r, 2, straight_minutes(haversine_km(ask.from, r)))
        } else {
            (ask.from, 3, 0.0)
        };
        let (slat, slon) = latlon(start, start_d);
        let (tlat, tlon) = latlon(ask.to, 3);
        let routed = if let Some(key) = self.cfg.key() {
            let cache_key = format!("ors-route:{slon},{slat};{tlon},{tlat}");
            let row = match self.fresh(&cache_key).await {
                Some(row) => row,
                None => {
                    let json = format!(r#"{{"coordinates":[[{slon},{slat}],[{tlon},{tlat}]]}}"#);
                    let req = self
                        .client
                        .post(format!("{}/openrouteservice/v2/directions/driving-car", self.providers.ors))
                        .header(header::AUTHORIZATION, key)
                        .header(header::CONTENT_TYPE, "application/json")
                        .body(json);
                    let (_, _, body) = self.send("openrouteservice", &cache_key, req).await?;
                    self.store(forgets, &cache_key, "ors", body, Duration::minutes(ROUTE_TTL_MIN)).await
                }
            };
            let secs = serde_json::from_str::<Value>(&row.body).ok().and_then(|v| v["routes"][0]["summary"]["duration"].as_f64());
            Some((secs, Source::Ors, Fetched::of(&row)))
        } else if let Some(base) = &self.providers.osrm {
            let coords = format!("{slon},{slat};{tlon},{tlat}");
            let cache_key = format!("osrm:{coords}");
            let row = match self.fresh(&cache_key).await {
                Some(row) => row,
                None => {
                    self.may_ask("OSRM", &cache_key)?;
                    self.gates.osrm.wait("OSRM").await?;
                    let req = self.client.get(format!("{base}/route/v1/driving/{coords}")).query(&[("overview", "false")]);
                    let (_, _, body) = self.send("OSRM", &cache_key, req).await?;
                    self.store(forgets, &cache_key, "osrm", body, Duration::minutes(ROUTE_TTL_MIN)).await
                }
            };
            let secs = serde_json::from_str::<Value>(&row.body)
                .ok()
                .filter(|v| v["code"] == "Ok")
                .and_then(|v| v["routes"][0]["duration"].as_f64());
            Some((secs, Source::Osrm, Fetched::of(&row)))
        } else {
            None
        };
        match routed {
            Some((Some(secs), source, fetched)) if secs.is_finite() && secs >= 0.0 => {
                let n = (((secs / 60.0 + leg_min) * factor - 1e-9).ceil().max(1.0)) as u32;
                Ok(Drive { minutes: n, estimate: false, source: Some(source), line: format!("About {n} min by car"), fetched })
            }
            Some((_, source, _)) => Err(GeoError::Unavailable {
                provider: if source == Source::Ors { "openrouteservice" } else { "OSRM" },
                why: "no route in the answer".into(),
            }),
            None => {
                let n = estimate_minutes(haversine_km(ask.from, ask.to), ask.leave_local);
                Ok(Drive { minutes: n, estimate: true, source: Some(Source::Estimate), line: format!("About {n} min (estimate, not a route)"), fetched: Fetched::here() })
            }
        }
    }

    async fn fresh(&self, key: &str) -> Option<GeoCacheRow> {
        let got = self.ask.as_ref().and_then(|a| a.got.lock().unwrap_or_else(|e| e.into_inner()).get(key).cloned());
        let row = match got {
            Some(row) => row,
            None => self.db.life_geo_cache_get(key).await.ok().flatten()?,
        };
        row.fresh_at(crate::clock::now()).then_some(row)
    }

    /// The answer as a row, saved unless there was a Forget since `forgets` was read.
    async fn store(&self, forgets: u64, key: &str, provider: &str, body: String, ttl: Duration) -> GeoCacheRow {
        let now = crate::clock::now();
        let row = GeoCacheRow { provider: provider.into(), body, fetched_at: now, expires_at: now + ttl, last_modified: None, etag: None };
        if let Err(e) = self.db.life_geo_cache_put(key, &row, forgets).await {
            tracing::warn!("life geo cache: {e}");
        }
        if let Some(ask) = &self.ask {
            ask.got.lock().unwrap_or_else(|e| e.into_inner()).insert(key.to_string(), row.clone());
        }
        row
    }

    /// Before a lookup takes a slot: the last error again while it, or its provider, rests.
    fn may_ask(&self, provider: &str, key: &str) -> Result<(), GeoError> {
        self.gates.misses.check(provider, key, crate::clock::now())
    }

    /// [`Self::send_once`] unless this lookup is resting, remembering how it went.
    async fn send(&self, provider: &'static str, key: &str, req: reqwest::RequestBuilder) -> Result<(StatusCode, header::HeaderMap, String), GeoError> {
        self.may_ask(provider, key)?;
        let out = self.send_once(provider, req).await;
        self.gates.misses.note(provider, key, out.as_ref().err(), crate::clock::now());
        out
    }

    /// Sends `req`; a 2xx or a 304 comes back with its headers and at most [`MAX_BODY`] of body.
    async fn send_once(&self, provider: &'static str, req: reqwest::RequestBuilder) -> Result<(StatusCode, header::HeaderMap, String), GeoError> {
        let fail = |why: String| GeoError::Unavailable { provider, why };
        let mut resp = req.send().await.map_err(|e| fail(if e.is_timeout() { "timed out".into() } else { "no connection".into() }))?;
        let status = resp.status();
        if status == StatusCode::TOO_MANY_REQUESTS {
            return Err(GeoError::Limited { provider });
        }
        if !(status.is_success() || status == StatusCode::NOT_MODIFIED) {
            return Err(fail(format!("HTTP {}", status.as_u16())));
        }
        let headers = resp.headers().clone();
        let mut body = Vec::new();
        while let Some(chunk) = resp.chunk().await.map_err(|_| fail("the answer broke off".into()))? {
            if body.len() + chunk.len() > MAX_BODY {
                return Err(fail("the answer is too big".into()));
            }
            body.extend_from_slice(&chunk);
        }
        Ok((status, headers, String::from_utf8_lossy(&body).into_owned()))
    }
}

/// MET's `Expires`, but never under an hour from now.
fn met_expiry(headers: &header::HeaderMap, now: DateTime<Utc>) -> DateTime<Utc> {
    let floor = now + Duration::minutes(WEATHER_MIN_TTL_MIN);
    headers
        .get(header::EXPIRES)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| DateTime::parse_from_rfc2822(v).ok())
        .map(|t| t.with_timezone(&Utc).max(floor))
        .unwrap_or(floor)
}

fn point_of(lat: Option<f64>, lon: Option<f64>) -> Option<Point> {
    Point::new(lat?, lon?)
}

fn num(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}

/// Whether `body` has a list at `path`, so it is an answer (an empty one too) and not an error page.
fn is_list(body: &str, path: &str) -> bool {
    serde_json::from_str::<Value>(body).is_ok_and(|v| v.pointer(path).is_some_and(Value::is_array))
}

fn keep_for(readable: bool, days: i64) -> Duration {
    if readable {
        Duration::days(days)
    } else {
        Duration::minutes(UNREADABLE_TTL_MIN)
    }
}

fn parse_nominatim(body: &str) -> Option<(Point, Found)> {
    let v: Value = serde_json::from_str(body).ok()?;
    let first = v.as_array()?.first()?;
    let point = point_of(num(&first["lat"]), num(&first["lon"]))?;
    let text = |key: &str| first[key].as_str().unwrap_or_default();
    let (category, kind) = (text("category"), text("type"));
    let found = Found {
        label: text("display_name").to_string(),
        named: !text("name").trim().is_empty() && !matches!(category, "highway" | "place" | "boundary"),
        area: matches!(category, "place" | "boundary")
            && matches!(
                text("addresstype"),
                "city" | "town" | "village" | "hamlet" | "municipality" | "borough" | "city_district" | "district" | "suburb" | "quarter"
                    | "neighbourhood" | "county" | "state_district" | "state" | "province" | "region" | "country" | "island" | "archipelago" | "postcode"
            ),
        airport: category == "aeroway" && matches!(kind, "aerodrome" | "terminal"),
        station: matches!(category, "railway" | "public_transport") && matches!(kind, "station" | "halt" | "stop"),
        weight: num(&first["importance"]).unwrap_or(0.0),
    };
    Some((point, found))
}

fn parse_ors_geocode(body: &str) -> Option<(Point, Found)> {
    let v: Value = serde_json::from_str(body).ok()?;
    let first = &v["features"][0];
    let c = &first["geometry"]["coordinates"];
    let point = point_of(num(&c[1]), num(&c[0]))?;
    let text = |key: &str| first["properties"][key].as_str().unwrap_or_default();
    let area = matches!(
        text("layer"),
        "locality" | "localadmin" | "borough" | "neighbourhood" | "county" | "macrocounty" | "region" | "macroregion" | "country" | "postalcode"
    );
    // It has no measure of how well-known a place is. An unknown street falls back to its town.
    let weight = if area && text("match_type") == "exact" { 0.5 } else { 0.0 };
    Some((point, Found { label: text("label").to_string(), area, weight, ..Found::default() }))
}

fn tags_of(v: &Value) -> BTreeMap<String, String> {
    v.as_object()
        .map(|m| m.iter().filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string()))).collect())
        .unwrap_or_default()
}

fn place_from(kind: &str, id: i64, point: Point, tags: BTreeMap<String, String>) -> NearbyPlace {
    let name = tags.get("name").map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
    let quote = match &name {
        Some(n) => format!("osm:{kind}/{id} name={n}"),
        None => format!("osm:{kind}/{id}"),
    };
    NearbyPlace { point, name, tags, quote, distance_m: 0.0 }
}

/// `None` when the body isn't an Overpass answer; an empty list when it has no elements.
fn parse_overpass(body: &str) -> Option<Vec<NearbyPlace>> {
    let v: Value = serde_json::from_str(body).ok()?;
    let elements = v["elements"].as_array()?;
    Some(
        elements
            .iter()
            .filter_map(|e| {
                let point = point_of(num(&e["lat"]), num(&e["lon"])).or_else(|| point_of(num(&e["center"]["lat"]), num(&e["center"]["lon"])))?;
                let kind = e["type"].as_str().filter(|k| matches!(*k, "node" | "way" | "relation"))?;
                Some(place_from(kind, e["id"].as_i64()?, point, tags_of(&e["tags"])))
            })
            .collect(),
    )
}

fn parse_ors_pois(body: &str) -> Option<Vec<NearbyPlace>> {
    let v: Value = serde_json::from_str(body).ok()?;
    let features = v["features"].as_array()?;
    Some(
        features
            .iter()
            .filter_map(|f| {
                let c = &f["geometry"]["coordinates"];
                let point = point_of(num(&c[1]), num(&c[0]))?;
                let p = &f["properties"];
                let kind = match p["osm_type"].as_i64() {
                    Some(2) => "way",
                    Some(3) => "relation",
                    _ => "node",
                };
                Some(place_from(kind, p["osm_id"].as_i64()?, point, tags_of(&p["osm_tags"])))
            })
            .collect(),
    )
}

/// MET's compact forecast, at most 300 points. An unreadable body is an empty forecast.
fn forecast(row: &GeoCacheRow) -> Forecast {
    let v: Value = serde_json::from_str(&row.body).unwrap_or(Value::Null);
    let points = v["properties"]["timeseries"]
        .as_array()
        .map(|ts| {
            ts.iter()
                .take(300)
                .filter_map(|t| {
                    let time = DateTime::parse_from_rfc3339(t["time"].as_str()?).ok()?.with_timezone(&Utc);
                    let data = &t["data"];
                    let next = ["next_1_hours", "next_6_hours", "next_12_hours"].iter().map(|k| &data[*k]).find(|n| n.is_object());
                    Some(ForecastPoint {
                        time,
                        temp_c: data["instant"]["details"]["air_temperature"].as_f64(),
                        symbol: next.and_then(|n| n["summary"]["symbol_code"].as_str()).map(str::to_string),
                        precip_mm: next.and_then(|n| n["details"]["precipitation_amount"].as_f64()),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Forecast { points, source: Source::Met, fetched: Fetched::of(row) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn house_numbers_are_dropped_from_the_street_part_only() {
        assert_eq!(street_level("Kastanienallee 9, 10435 Berlin"), "Kastanienallee, 10435 Berlin");
        assert_eq!(street_level("12a Main Street, Springfield"), "Main Street, Springfield");
        assert_eq!(street_level("Torstraße 12-14"), "Torstraße");
        assert_eq!(street_level("Berlin"), "Berlin");
        assert_eq!(street_level("Musterstadt, Musterstrasse 5"), "Musterstadt, Musterstrasse");
        assert_eq!(street_level("Musterstrasse 5, 12345 Musterstadt, Deutschland"), "Musterstrasse, 12345 Musterstadt, Deutschland");
    }

    #[test]
    fn rounding_and_ranges() {
        assert!(Point::new(91.0, 0.0).is_none());
        assert!(Point::new(0.0, f64::NAN).is_none());
        assert_eq!(latlon(Point::new(52.52437, 13.40912).unwrap(), 2), ("52.52".into(), "13.41".into()));
    }

    #[test]
    fn backoff_steps() {
        assert_eq!(backoff(0).as_secs(), 60);
        assert_eq!(backoff(1).as_secs(), 600);
        assert_eq!(backoff(7).as_secs(), 3600);
    }

    #[test]
    fn a_failed_lookup_rests_longer_each_time_and_a_good_answer_clears_it() {
        let misses = Misses::default();
        let t0 = DateTime::<Utc>::UNIX_EPOCH;
        let down = GeoError::Unavailable { provider: "OSRM", why: "timed out".into() };
        misses.note("OSRM", "osrm:a", Some(&down), t0);
        assert_eq!(misses.check("OSRM", "osrm:a", t0 + Duration::seconds(59)), Err(down.clone()));
        assert_eq!(misses.check("OSRM", "osrm:b", t0), Ok(()), "another lookup isn't held back");
        let t1 = t0 + Duration::seconds(61);
        assert_eq!(misses.check("OSRM", "osrm:a", t1), Ok(()));
        misses.note("OSRM", "osrm:a", Some(&down), t1);
        assert!(misses.check("OSRM", "osrm:a", t1 + Duration::minutes(9)).is_err(), "10 min the second time");
        let t2 = t1 + Duration::minutes(11);
        misses.note("OSRM", "osrm:a", None, t2);
        misses.note("OSRM", "osrm:a", Some(&down), t2);
        assert_eq!(misses.check("OSRM", "osrm:a", t2 + Duration::seconds(61)), Ok(()), "back to 1 min after a good answer");
    }

    #[test]
    fn too_many_requests_rests_the_whole_provider() {
        let misses = Misses::default();
        let t0 = DateTime::<Utc>::UNIX_EPOCH;
        let busy = GeoError::Limited { provider: "nominatim" };
        misses.note("nominatim", "nominatim:a", Some(&busy), t0);
        assert_eq!(misses.check("nominatim", "nominatim:b", t0), Err(busy));
        assert_eq!(misses.check("OSRM", "osrm:a", t0), Ok(()));
        assert_eq!(misses.check("nominatim", "nominatim:b", t0 + Duration::seconds(61)), Ok(()));
    }

    #[test]
    fn a_service_that_turns_us_away_rests_for_every_lookup() {
        let t0 = DateTime::<Utc>::UNIX_EPOCH;
        for (why, all) in [("HTTP 403", true), ("HTTP 503", true), ("HTTP 500", false), ("timed out", false)] {
            let misses = Misses::default();
            let error = GeoError::Unavailable { provider: "OSRM", why: why.into() };
            misses.note("OSRM", "osrm:a", Some(&error), t0);
            assert_eq!(misses.check("OSRM", "osrm:b", t0).is_err(), all, "{why}");
        }
    }

    /// Pins Nominatim's 1 s spacing on the gate itself, not on arrival times at a stub (those jitter, so the live
    /// test in tests/life_geo_test.rs allows one late arrival). `sleep_until` never wakes early, so three waits take
    /// at least 2 s on any runner; a 0.8 s gate gives about 1.6 s and fails. Real time: the test takes about 2 s.
    #[tokio::test]
    async fn nominatim_gate_spaces_three_sends_over_two_seconds() {
        let gates = Gates::default();
        let t0 = Instant::now();
        for _ in 0..3 {
            gates.nominatim.wait("nominatim").await.unwrap();
        }
        let took = t0.elapsed();
        assert!(took >= StdDuration::from_secs(2), "3 Nominatim sends need 2 one-second slots, took {took:?}");
    }
}
