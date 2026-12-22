//! kwant Life's map and weather answers for the cards: the real [`LifeData`] over [`geo`](super::geo).
//!
//! - **Only a place goes out**, never a title, a name or a note. The trip starts at the city in
//!   the person's Settings, which leaves this computer at 2 decimals. A place that is a link or an
//!   email address (an online meeting) isn't looked up at all.
//! - **The space's lookups switch** (`life_spaces.geo_on`) is read here before every lookup, so no
//!   caller can forget it.
//! - **An error is the end of the card's "I couldn't get …: " line**: a few plain words, never a
//!   provider's name, a code or an address.

use super::{
    deps::{DataAnswer, DataAsk, LifeData},
    geo::{credits, DriveAsk, Fetched, Forecast, Gates, Geo, GeoConfig, GeoError, Nearby, Place, Providers, Source, Spot},
    runner::GEO_OFF,
};
use crate::{
    db::{spaces::SpaceId, Database},
    routines::{local_date, local_datetime},
    server::{
        bot_actions::{LOCATION_SETTING, TIMEZONE_SETTING},
        AppState,
    },
};
use async_trait::async_trait;
use chrono::{DateTime, Duration, NaiveDateTime, Utc};
use serde_json::{json, Value};
use std::sync::{Arc, OnceLock};

const NO_SETTINGS: &str = "kwant couldn't read your settings";
const NO_HOME: &str = "add your city in Settings, so kwant knows where you start";
const HOME_UNKNOWN: &str = "the map doesn't know the city in your Settings";
const NOT_A_PLACE: &str = "that isn't a place on the map";
const PLACE_UNKNOWN: &str = "the map doesn't know this place";
const MAP_BUSY: &str = "the map service is busy right now";
const MAP_SILENT: &str = "the map service didn't answer";
const WEATHER_BUSY: &str = "the weather service is busy right now";
const WEATHER_SILENT: &str = "the weather service didn't answer";
const NO_FORECAST: &str = "the forecast doesn't cover that day";
const NO_NEARBY: &str = "kwant can't look for nearby places here yet";
const ONLY_DRIVES: &str = "kwant only works out drives for now";
const TOO_FAR: &str = "it's too far to drive";
/// In the credit of a drive time that isn't a route (spec §13.5b rule 2).
const ESTIMATE: &str = "Estimate, not a route";

/// MET Norway looks about 9 days ahead; a later time isn't asked about.
const FORECAST_DAYS: i64 = 10;
/// The forecast covers a time when it has a temperature this close to it (its steps are 1 h, then 6 h).
const FORECAST_NEAR_H: i64 = 3;
/// The same limit the leave-by check has.
const DRIVE_MAX_MIN: u32 = 24 * 60;
/// "A few places": the nearest ones.
const PLACES_MAX: usize = 3;
const PLACE_NAME_MAX: usize = 120;

/// The lookups for this server. Nothing is set up or sent until a card asks.
pub fn server_data(state: &AppState) -> Arc<dyn LifeData> {
    Arc::new(ServerLifeData { db: state.db.clone(), hosted: state.config.hosted, geo: OnceLock::new() })
}

/// [`server_data`] with a given [`Geo`] (tests).
pub fn data_with(db: Database, geo: Geo) -> Arc<dyn LifeData> {
    Arc::new(ServerLifeData { db, hosted: false, geo: OnceLock::from(Ok(geo)) })
}

struct ServerLifeData {
    db: Database,
    hosted: bool,
    geo: OnceLock<Result<Geo, GeoError>>,
}

#[async_trait]
impl LifeData for ServerLifeData {
    async fn fetch(&self, space: &SpaceId, ask: &DataAsk) -> Result<DataAnswer, String> {
        // An unreadable switch counts as off
        match self.db.life_geo_on(space).await {
            Ok(true) => {}
            Ok(false) => return Err(GEO_OFF.into()),
            Err(_) => return Err(NO_SETTINGS.into()),
        }
        match ask {
            DataAsk::Weather { place, at } => self.weather(place, *at).await,
            DataAsk::Route { to, arrive_by, travel } => self.route(to, *arrive_by, travel).await,
            DataAsk::Nearby { what, near } => self.nearby(what, near).await,
        }
        .map_err(String::from)
    }
}

impl ServerLifeData {
    fn geo(&self) -> Result<&Geo, &'static str> {
        let geo = self.geo.get_or_init(|| {
            let cfg = GeoConfig::from_env(self.hosted, None, None);
            let providers = Providers::boot(&cfg)?;
            Ok(Geo::new(self.db.clone(), cfg, providers, Gates::server()))
        });
        geo.as_ref().map_err(map_line)
    }

    async fn setting(&self, key: &str) -> Result<String, &'static str> {
        let value = self.db.get_setting(key).await.map_err(|_| NO_SETTINGS)?;
        Ok(value.unwrap_or_default().trim().to_string())
    }

    /// The person's zone, never the server's; UTC until they have one, as in the leave-by check.
    async fn tz(&self) -> Result<String, &'static str> {
        let tz = self.setting(TIMEZONE_SETTING).await?;
        Ok(if tz.is_empty() { "UTC".into() } else { tz })
    }

    /// A card's place on the map. The person's own city typed there is still home (coarse).
    async fn find(&self, text: &str) -> Result<(Place, Spot), &'static str> {
        if !is_place(text) {
            return Err(NOT_A_PLACE);
        }
        let home = self.setting(LOCATION_SETTING).await?;
        let spot = if same_text(text, &home) { Spot::Home } else { Spot::Place };
        let place = self.geo()?.geocode(text, spot).await.map_err(|e| map_line(&e))?.ok_or(PLACE_UNKNOWN)?;
        Ok((place, spot))
    }

    async fn weather(&self, place: &str, at: DateTime<Utc>) -> Result<DataAnswer, &'static str> {
        let now = crate::clock::now();
        if at > now + Duration::days(FORECAST_DAYS) || at < now - Duration::hours(FORECAST_NEAR_H) {
            return Err(NO_FORECAST);
        }
        let tz = self.tz().await?;
        let (found, spot) = self.find(place).await?;
        let point = if spot == Spot::Home { found.point.rounded(2) } else { found.point };
        let forecast = self.geo()?.weather(point).await.map_err(|e| match e {
            GeoError::Limited { .. } => WEATHER_BUSY,
            _ => WEATHER_SILENT,
        })?;
        let value = day_value(&forecast, at, &tz).ok_or(NO_FORECAST)?;
        Ok(answer(value, forecast.fetched, credits(&[forecast.source, found.source])))
    }

    async fn route(&self, to: &str, arrive_by: DateTime<Utc>, travel: &str) -> Result<DataAnswer, &'static str> {
        if travel != "driving" {
            return Err(ONLY_DRIVES);
        }
        let home = self.setting(LOCATION_SETTING).await?;
        if home.is_empty() {
            return Err(NO_HOME);
        }
        if !is_place(&home) {
            return Err(HOME_UNKNOWN);
        }
        let tz = self.tz().await?;
        let (to, _) = self.find(to).await?;
        let geo = self.geo()?;
        let from = geo.geocode(&home, Spot::Home).await.map_err(|e| map_line(&e))?.ok_or(HOME_UNKNOWN)?;
        let mut ask = DriveAsk { from: from.point, from_home: true, to: to.point, leave_local: wall_clock(&tz, arrive_by), usual_min: None };
        let first = geo.drive(ask.clone()).await.map_err(|e| map_line(&e))?;
        // Rush hour counts at the time they leave, which may be the evening before. The route
        // itself is in the cache by now, so this asks nobody again.
        ask.leave_local = wall_clock(&tz, arrive_by - Duration::minutes(i64::from(first.minutes)));
        let drive = geo.drive(ask).await.map_err(|e| map_line(&e))?;
        if drive.minutes > DRIVE_MAX_MIN {
            return Err(TOO_FAR);
        }
        let mut used = vec![from.source, to.source];
        used.extend(drive.source);
        let mut credit = credits(&used);
        if drive.estimate {
            credit.insert(0, ESTIMATE);
        }
        Ok(answer(json!({"minutes": drive.minutes}), drive.fetched, credit))
    }

    async fn nearby(&self, what: &str, near: &str) -> Result<DataAnswer, &'static str> {
        let kind = match what {
            "parking" => Nearby::Parking,
            "parcel_dropoff" => Nearby::ParcelDropoff,
            _ => return Err(NO_NEARBY),
        };
        let (center, spot) = self.find(near).await?;
        let found = self.geo()?.nearby(kind, center.point, spot).await.map_err(|e| map_line(&e))?;
        let Some(fetched) = found.fetched else { return Err(NO_NEARBY) };
        let places: Vec<Value> = found
            .places
            .iter()
            .take(PLACES_MAX)
            .map(|p| json!({"name": super::today::one_line(&p.label(), PLACE_NAME_MAX), "walk_min": p.walk_min()}))
            .collect();
        let used: Vec<Source> = found.source.into_iter().chain([center.source]).collect();
        // No places is an answer too: the map has none there
        Ok(answer(json!({ "places": places }), fetched, credits(&used)))
    }
}

/// A map lookup's error in plain words. Not [`GeoError::line`]: that one promises another try,
/// and nothing tries a card's lookup again by itself.
fn map_line(e: &GeoError) -> &'static str {
    match e {
        GeoError::Limited { .. } => MAP_BUSY,
        _ => MAP_SILENT,
    }
}

fn answer(value: Value, fetched: Fetched, credit: Vec<&str>) -> DataAnswer {
    // Rounded up, so an answer the cache still calls fresh is never called old by the runner
    let ttl_secs = (fetched.until - fetched.at).num_seconds().max(0) + 1;
    let credit = (!credit.is_empty()).then(|| credit.join(" · "));
    DataAnswer { value, fetched_at: fetched.at, ttl_secs, credit }
}

/// Something a map can know. An online meeting's link can hold its password, and an email
/// address is a person: neither is ever sent to a map.
fn is_place(text: &str) -> bool {
    let t = text.to_lowercase();
    t.chars().any(char::is_alphabetic) && !t.contains("://") && !t.contains("www.") && !t.contains('@')
}

fn same_text(a: &str, b: &str) -> bool {
    let flat = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    !b.is_empty() && flat(a) == flat(b)
}

/// The wall clock in `tz`; UTC when the zone is unknown.
fn wall_clock(tz: &str, at: DateTime<Utc>) -> NaiveDateTime {
    local_datetime(tz, at).ok().flatten().unwrap_or_else(|| at.naive_utc())
}

/// The card says "High 4°C, low 1°C", so this is the highest and lowest temperature forecast for
/// the person's day of `at`. `None` when the forecast doesn't reach `at`. The free forecast has no
/// chance of rain, so none is given.
fn day_value(forecast: &Forecast, at: DateTime<Utc>, tz: &str) -> Option<Value> {
    let day_of = |t: DateTime<Utc>| local_date(tz, t).ok().flatten().unwrap_or_else(|| t.date_naive());
    let near = Duration::hours(FORECAST_NEAR_H);
    let temps = || forecast.points.iter().filter_map(|p| p.temp_c.filter(|c| c.is_finite()).map(|c| (p.time, c)));
    if !temps().any(|(t, _)| (t - at).abs() <= near) {
        return None;
    }
    let day = day_of(at);
    let today: Vec<f64> = temps().filter(|(t, _)| day_of(*t) == day).map(|(_, c)| c).collect();
    let high = today.iter().copied().reduce(f64::max)?;
    let low = today.iter().copied().reduce(f64::min)?;
    Some(json!({"high": high, "low": low}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_or_an_email_address_is_not_a_place() {
        assert!(is_place("Musterstrasse 5, 12345 Musterstadt"));
        assert!(is_place("京都駅"));
        for no in ["https://meet.example.com/abc?pwd=1", "www.example.com/room", "anna@example.com", "12345", " "] {
            assert!(!is_place(no), "{no}");
        }
    }

    #[test]
    fn the_same_city_is_home_whatever_the_spacing() {
        assert!(same_text(" musterstadt ", "Musterstadt"));
        assert!(!same_text("Musterstadt", "Beispielstadt"));
        assert!(!same_text("", ""));
    }
}
