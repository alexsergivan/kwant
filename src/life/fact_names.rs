//! The names a playbook reads facts by (`playbook::FACTS`, such as `dest.city`), for facts a
//! source stored under its own names (`reservationFor.arrivalAirport.name` in a booking mail,
//! `title` in a calendar).
//!
//! Nothing is guessed and nothing is stored: a fact is shown under a second name with the same
//! value, source, quote and doubt. A name a source or the person wrote already always wins, and
//! a fact nobody disputes comes before one kwant isn't sure of.

use crate::db::life::{LifeFact, LifeMoment};
use crate::db::spaces::SpaceId;
use crate::db::{Database, DbError};

/// A playbook name, and the source names that mean the same, best first.
type Name = (&'static str, &'static [&'static str]);

const TRIP: [Name; 1] = [(
    "dest.city",
    &[
        "reservationFor.arrivalAirport.address.addressLocality",
        "reservationFor.arrivalStation.address.addressLocality",
        "reservationFor.arrivalBusStop.address.addressLocality",
        "reservationFor.address.addressLocality",
        "reservationFor.location.address.addressLocality",
        "to",
        "reservationFor.arrivalAirport.name",
        "reservationFor.arrivalStation.name",
        "reservationFor.arrivalBusStop.name",
        "reservationFor.arrivalAirport.iataCode",
        "place",
    ],
)];

/// Only with a flight number: a train or a bus has the same time names.
const FLIGHT: [Name; 5] = [
    ("flight.out.number", &["reservationFor.flightNumber"]),
    ("flight.out.departure", &["reservationFor.departureTime"]),
    ("flight.out.arrival", &["reservationFor.arrivalTime"]),
    ("flight.out.departure_airport", &["reservationFor.departureAirport.name", "reservationFor.departureAirport.iataCode"]),
    ("flight.out.arrival_airport", &["reservationFor.arrivalAirport.name", "reservationFor.arrivalAirport.iataCode"]),
];

/// Only with a check-in: a dinner or a concert has a `reservationFor.name` too.
const HOTEL: [Name; 3] = [
    ("hotel.name", &["reservationFor.name"]),
    ("hotel.checkin", &["checkinTime", "check_in"]),
    ("hotel.checkout", &["checkoutTime", "check_out"]),
];

const APPOINTMENT: [Name; 2] = [
    ("event.title", &["title", "reservationFor.name"]),
    (
        "place.address",
        &["address", "reservationFor.location.address.streetAddress", "reservationFor.address.streetAddress", "place", "reservationFor.location.name"],
    ),
];

/// A link is where a video call is, never a place to drive to.
fn usable(name: &str, value: &str) -> bool {
    !value.trim().is_empty() && !(name == "place.address" && value.contains("://"))
}

/// `facts` with every playbook name its Moment kind can fill from them.
pub fn named(kind: &str, mut facts: Vec<LifeFact>) -> Vec<LifeFact> {
    let has = |key: &str| facts.iter().any(|f| f.key == key && !f.value.trim().is_empty());
    let mut names: Vec<Name> = vec![];
    match kind {
        "trip" => {
            names.extend(TRIP);
            if has("reservationFor.flightNumber") {
                names.extend(FLIGHT);
            }
            if has("checkinTime") || has("check_in") {
                names.extend(HOTEL);
            }
        }
        "appointment" => names.extend(APPOINTMENT),
        _ => {}
    }
    let mut more = vec![];
    for (name, sources) in names {
        if facts.iter().any(|f| f.key == name) {
            continue;
        }
        let found: Vec<&LifeFact> =
            sources.iter().filter_map(|key| facts.iter().find(|f| f.key == *key && usable(name, &f.value))).collect();
        if let Some(fact) = found.iter().find(|f| !f.uncertain || f.confirmed).or_else(|| found.first()) {
            more.push(LifeFact { key: name.to_string(), ..(*fact).clone() });
        }
    }
    facts.extend(more);
    facts
}

/// A Moment's stored facts, by both names.
pub async fn facts_of(db: &Database, space: &SpaceId, m: &LifeMoment) -> Result<Vec<LifeFact>, DbError> {
    Ok(named(&m.kind, db.life_facts(space, &m.id).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fact(key: &str, value: &str) -> LifeFact {
        LifeFact {
            id: format!("f-{key}"),
            space_id: "s".into(),
            moment_id: "m".into(),
            key: key.into(),
            value: value.into(),
            signal_id: "sig".into(),
            quote: format!("quote of {value}"),
            uncertain: false,
            confirmed: false,
            conflict: None,
        }
    }

    fn value<'a>(facts: &'a [LifeFact], key: &str) -> Option<&'a str> {
        facts.iter().find(|f| f.key == key).map(|f| f.value.as_str())
    }

    #[test]
    fn a_flight_mail_fills_the_trip_names_with_the_same_source() {
        let raw = vec![
            fact("reservationFor.flightNumber", "TP 571"),
            fact("reservationFor.departureTime", "2027-03-01T09:10:00+01:00"),
            fact("reservationFor.departureAirport.name", "Berlin Airport"),
            fact("reservationFor.arrivalAirport.name", "Lisbon Airport"),
        ];
        let got = named("trip", raw.clone());
        assert_eq!(value(&got, "dest.city"), Some("Lisbon Airport"));
        assert_eq!(value(&got, "flight.out.number"), Some("TP 571"));
        assert_eq!(value(&got, "flight.out.departure"), Some("2027-03-01T09:10:00+01:00"));
        assert_eq!(value(&got, "flight.out.departure_airport"), Some("Berlin Airport"));
        assert_eq!(value(&got, "hotel.name"), None);
        let city = got.iter().find(|f| f.key == "dest.city").unwrap();
        assert_eq!((city.id.as_str(), city.quote.as_str()), ("f-reservationFor.arrivalAirport.name", "quote of Lisbon Airport"));
        // What was stored is all still there, unchanged
        assert_eq!(got[..raw.len()].iter().map(|f| f.key.clone()).collect::<Vec<_>>(), raw.iter().map(|f| f.key.clone()).collect::<Vec<_>>());
    }

    #[test]
    fn a_train_is_never_called_a_flight_and_a_dinner_never_a_hotel() {
        let got = named("trip", vec![
            fact("reservationFor.trainNumber", "ICE 1"),
            fact("reservationFor.departureTime", "2027-03-01T09:10:00+01:00"),
            fact("reservationFor.arrivalStation.name", "Porto Campanha"),
            fact("reservationFor.name", "A dinner"),
        ]);
        assert_eq!(value(&got, "dest.city"), Some("Porto Campanha"));
        assert!(!got.iter().any(|f| f.key.starts_with("flight.") || f.key.starts_with("hotel.")), "{got:?}");
    }

    #[test]
    fn a_name_already_there_wins_and_a_doubt_stays_a_doubt() {
        let got = named("trip", vec![fact("dest.city", "Lisbon"), fact("to", "Porto")]);
        assert_eq!(got.iter().filter(|f| f.key == "dest.city").map(|f| f.value.as_str()).collect::<Vec<_>>(), ["Lisbon"]);

        let unsure = LifeFact { uncertain: true, ..fact("to", "Porto") };
        let got = named("trip", vec![unsure.clone()]);
        assert!(got.iter().any(|f| f.key == "dest.city" && f.uncertain && !f.confirmed));
        // Another source nobody disputes comes first
        let got = named("trip", vec![unsure, fact("place", "Lisbon")]);
        assert_eq!(value(&got, "dest.city"), Some("Lisbon"));
    }

    #[test]
    fn a_calendar_entry_fills_the_appointment_names_but_a_call_link_is_no_place() {
        let got = named("appointment", vec![fact("title", "Dentist"), fact("place", "Main Street 1")]);
        assert_eq!((value(&got, "event.title"), value(&got, "place.address")), (Some("Dentist"), Some("Main Street 1")));
        let got = named("appointment", vec![fact("title", "Call"), fact("place", "https://meet.example.com/abc")]);
        assert_eq!(value(&got, "place.address"), None);
        // Another kind reads its own names only
        assert_eq!(named("birthday_theirs", vec![fact("title", "x")]).len(), 1);
    }
}
