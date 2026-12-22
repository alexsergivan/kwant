//! Mail into Life (spec §2.3, Lin review §4): booking JSON-LD is read without a model; a mail with
//! none goes to the reader only when it comes from a booking sender and isn't bulk mail. A
//! newsletter or a personal mail never reaches a model. Without an aligned DMARC pass from a
//! server kwant trusts, every fact is uncertain, so a spoofed "your flight changed" mail can't
//! move a trip on its own.

use super::{hint_of, person_tz, NewSignal, SignalField};
use crate::db::life::Ingested;
use crate::db::spaces::SpaceId;
use crate::db::DbError;
use crate::life::moments::SignalKind;
use crate::life::reader::{Ask, LifeReader, ReadError, ReadOutput, ReadRequest, Started};
use crate::mail::jsonld::Reservation;
use crate::server::AppState;
use std::collections::BTreeMap;

/// Senders whose mail may hold a booking: airlines, rail, hotels and booking sites, doctor
/// booking. A subdomain counts (`mail.flytap.com`).
pub const BOOKING_DOMAINS: &[&str] = &[
    // Booking sites and hotels
    "booking.com", "airbnb.com", "expedia.com", "hotels.com", "agoda.com", "trip.com", "vrbo.com",
    "marriott.com", "hilton.com", "ihg.com", "accor.com", "all.accor.com", "hyatt.com",
    // Airlines
    "flytap.com", "lufthansa.com", "ryanair.com", "easyjet.com", "britishairways.com", "ba.com", "klm.com",
    "airfrance.fr", "airfrance.com", "iberia.com", "vueling.com", "wizzair.com", "norwegian.com", "flysas.com",
    "swiss.com", "austrian.com", "turkishairlines.com", "emirates.com", "qatarairways.com", "united.com",
    "delta.com", "aa.com", "aircanada.com", "eurowings.com", "transavia.com", "lot.com", "aegeanair.com",
    // Rail and coach
    "bahn.de", "sncf-connect.com", "trainline.com", "eurostar.com", "oebb.at", "sbb.ch", "trenitalia.com",
    "renfe.com", "ns.nl", "flixbus.com", "slo-zeleznice.si",
    // Events and restaurants
    "eventbrite.com", "ticketmaster.com", "opentable.com", "thefork.com",
    // Doctor booking
    "doctolib.de", "doctolib.fr", "doctolib.it", "zocdoc.com", "jameda.de",
];

/// The longest mail text sent to the reader.
const MAX_MAIL_TEXT_CHARS: usize = 20_000;

/// Which way a mail went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Way {
    /// Booking JSON-LD, read without a model.
    JsonLd,
    /// A booking sender without JSON-LD: the reader read it.
    Reader,
    /// Not for Life: nothing was read.
    Skipped(&'static str),
}

#[derive(Debug, Clone)]
pub struct MailOutcome {
    pub way: Way,
    pub ingested: Vec<Ingested>,
    /// The reader's refusal (daily cap, paused…), for the source's status line.
    pub read_error: Option<ReadError>,
}

impl MailOutcome {
    fn skipped(why: &'static str) -> Self {
        Self { way: Way::Skipped(why), ingested: Vec::new(), read_error: None }
    }
}

/// The single From address, lowercased.
pub(crate) fn from_address(header: &str) -> Option<String> {
    let h = header.trim();
    if h.is_empty() || h.matches('@').count() != 1 {
        return None;
    }
    let addr = match (h.rfind('<'), h.rfind('>')) {
        (Some(a), Some(b)) if a < b => &h[a + 1..b],
        _ => h,
    };
    let addr = addr.trim().to_lowercase();
    (addr.contains('@') && !addr.contains(char::is_whitespace)).then_some(addr)
}

pub(crate) fn domain_of(addr: &str) -> &str {
    addr.rsplit_once('@').map(|(_, d)| d.trim_end_matches('.')).unwrap_or("")
}

/// Whether `addr` is on [`BOOKING_DOMAINS`].
pub fn is_booking_sender(addr: &str) -> bool {
    let d = domain_of(addr);
    !d.is_empty() && BOOKING_DOMAINS.iter().any(|b| d == *b || d.ends_with(&format!(".{b}")))
}

/// Bulk mail: a list, a newsletter, an offer. Never read by the model, even from a booking site.
pub fn is_bulk(mail: &crate::mail::safety::Mail, from: &str) -> bool {
    let precedence = mail.header("precedence").to_lowercase();
    let local = from.split('@').next().unwrap_or("");
    !mail.header("list-unsubscribe").trim().is_empty()
        || !mail.header("list-id").trim().is_empty()
        || ["bulk", "list", "junk"].iter().any(|p| precedence.contains(p))
        || ["newsletter", "news", "marketing", "promo", "promotions", "offers", "deals", "inspiration"].contains(&local)
}

/// The schema.org reservation type as a signal kind.
fn kind_of(r: &Reservation) -> SignalKind {
    match r.kind.as_str() {
        "LodgingReservation" => SignalKind::Lodging,
        "EventReservation" => SignalKind::Event,
        "FoodEstablishmentReservation" => SignalKind::Appointment,
        _ => SignalKind::Flight,
    }
}

pub(super) fn first<'a>(fields: &'a BTreeMap<String, SignalField>, keys: &[&str]) -> Option<&'a SignalField> {
    keys.iter().find_map(|k| fields.get(*k).filter(|f| !f.value.trim().is_empty()))
}

pub(super) const START_KEYS: &[&str] = &[
    "reservationFor.departureTime", "checkinTime", "reservationFor.startDate", "startTime", "pickupTime",
    "reservationFor.checkinTime", "depart_at", "check_in", "start", "date", "when",
];
pub(super) const END_KEYS: &[&str] = &["reservationFor.arrivalTime", "checkoutTime", "reservationFor.endDate", "dropoffTime", "arrive_at", "check_out", "end"];
pub(super) const PLACE_KEYS: &[&str] = &[
    "reservationFor.arrivalAirport.address.addressLocality", "reservationFor.arrivalAirport.name", "reservationFor.arrivalAirport.iataCode",
    "reservationFor.arrivalStation.name", "reservationFor.arrivalBusStop.name", "reservationFor.address.addressLocality",
    "reservationFor.location.address.addressLocality", "reservationFor.location.name", "reservationFor.name",
    "to", "place", "address", "person",
];
const NAME_KEYS: &[&str] = &["reservationFor.name", "title"];
const NUMBER_KEYS: &[&str] =
    &["reservationFor.flightNumber", "reservationFor.trainName", "reservationFor.trainNumber", "reservationFor.busName", "reservationFor.busNumber"];
const CARRIER_KEYS: &[&str] = &["reservationFor.airline.name", "reservationFor.provider.name", "carrier"];
const TO_KEYS: &[&str] = &[
    "reservationFor.arrivalAirport.address.addressLocality", "reservationFor.arrivalAirport.name", "reservationFor.arrivalAirport.iataCode",
    "reservationFor.arrivalStation.name", "reservationFor.arrivalBusStop.name", "to",
];
const FROM_KEYS: &[&str] = &[
    "reservationFor.departureAirport.address.addressLocality", "reservationFor.departureAirport.name", "reservationFor.departureAirport.iataCode",
    "reservationFor.departureStation.name", "reservationFor.departureBusStop.name", "from",
];

/// What the card is called: the booking's own name, else a journey by its number and where it
/// goes ("TP 1234 to Berlin"). A journey is never called by a bare number. `None` when the
/// fields name nothing.
pub(super) fn title_of(fields: &BTreeMap<String, SignalField>, kind: SignalKind) -> Option<String> {
    let name = first(fields, NAME_KEYS).map(|f| f.value.trim());
    // An event or a hotel may well be called "1984"; a flight, train or bus may not
    let journey = matches!(kind, SignalKind::Flight | SignalKind::Cancel);
    match name {
        Some(n) if !journey || has_letter(n) => Some(n.to_string()),
        _ if journey => journey_title(fields, name),
        _ => None,
    }
}

fn has_letter(s: &str) -> bool {
    s.chars().any(char::is_alphabetic)
}

/// A flight, train or bus from the parts that are there; `number` is a name that was only a number.
fn journey_title(fields: &BTreeMap<String, SignalField>, number: Option<&str>) -> Option<String> {
    let value = |keys: &[&str]| first(fields, keys).map(|f| f.value.trim());
    let has = |parts: &[&str]| fields.keys().filter_map(|k| k.strip_prefix("reservationFor.")).any(|k| parts.iter().any(|p| k.starts_with(*p)));
    let what = if has(&["train", "arrivalStation", "departureStation"]) {
        "Train"
    } else if has(&["bus", "arrivalBusStop", "departureBusStop"]) {
        "Bus"
    } else if has(&["flightNumber", "airline", "arrivalAirport", "departureAirport"]) || !has(&[""]) {
        "Flight"
    } else {
        return None; // a rental car
    };
    let (code, carrier) = (value(&["reservationFor.airline.iataCode"]), value(CARRIER_KEYS));
    let number = value(NUMBER_KEYS).or(number);
    let lead = match number {
        Some(n) if has_letter(n) => n.to_string(), // "TP1234", "ICE 599"
        Some(n) => format!("{} {n}", code.or(carrier).unwrap_or(what)),
        None => carrier.or(code).unwrap_or(what).to_string(),
    };
    match (value(TO_KEYS), value(FROM_KEYS)) {
        (Some(to), _) => Some(format!("{lead} to {to}")),
        (None, Some(from)) => Some(format!("{lead} from {from}")),
        (None, None) if lead == what => None,
        (None, None) => Some(lead),
    }
}

/// One reservation as a signal. `None` when it has no date (a cancel still counts: it finds its
/// Moment by the booking number).
fn reservation_signal(r: &Reservation, source_id: &str, source_ref: &str, label: &str, tz: &str, observed: chrono::DateTime<chrono::Utc>) -> Option<NewSignal> {
    let mut fields: BTreeMap<String, SignalField> =
        r.fields.iter().map(|(k, f)| (k.clone(), SignalField { value: f.value.clone(), quote: f.quote.clone(), uncertain: f.uncertain })).collect();
    if r.cancelled {
        // `is_cancel` reads a `…status` key; schema.org's is `reservationStatus`
        let quote = fields.get("reservationStatus").map(|f| f.quote.clone()).unwrap_or_else(|| "reservationStatus: ReservationCancelled".into());
        let uncertain = fields.get("reservationStatus").is_some_and(|f| f.uncertain);
        fields.insert("status".into(), SignalField { value: "cancelled".into(), quote, uncertain });
    }
    let kind = if r.cancelled { SignalKind::Cancel } else { kind_of(r) };
    let moment = hint_of(&fields, kind, tz, observed, r.cancelled)?;
    Some(NewSignal {
        source_id: source_id.into(),
        source_ref: match &r.number {
            Some(n) => format!("{source_ref}#{n}"),
            None => source_ref.into(),
        },
        kind,
        strong_key: r.number.clone(),
        fields,
        source_label: label.into(),
        parsed_by: "jsonld".into(),
        observed_at: observed,
        moment,
    })
}

/// Reads one raw mail into Life. `trusted` names the authentication servers whose DMARC verdict
/// counts; `reader` is asked only for a booking sender's mail without JSON-LD.
#[allow(clippy::too_many_arguments)]
pub async fn ingest(
    state: &AppState,
    space: &SpaceId,
    source_id: &str,
    raw: &[u8],
    trusted: &[String],
    reader: &dyn LifeReader,
    started: Started,
) -> Result<MailOutcome, DbError> {
    // A mail read once is never sent to the reader again (each sync reads a day back)
    let seen_ref = {
        use sha2::Digest;
        format!("sha256:{}", sha2::Sha256::digest(raw).iter().map(|b| format!("{b:02x}")).collect::<String>())
    };
    if state.db.life_mail_seen(source_id, &seen_ref).await? {
        return Ok(MailOutcome::skipped("already read"));
    }
    let out = ingest_new(state, space, source_id, raw, trusted, reader, started).await?;
    // A read that has to wait (daily limit, light, paused) is tried again on a later sync
    if out.read_error.is_none() {
        state.db.life_mail_mark_seen(space.as_str(), source_id, &seen_ref, crate::clock::now()).await?;
    }
    Ok(out)
}

async fn ingest_new(
    state: &AppState,
    space: &SpaceId,
    source_id: &str,
    raw: &[u8],
    trusted: &[String],
    reader: &dyn LifeReader,
    started: Started,
) -> Result<MailOutcome, DbError> {
    let Some(parsed) = crate::mail::parse::parse(raw, trusted) else { return Ok(MailOutcome::skipped("unreadable")) };
    let mail = &parsed.mail;
    let Some(from) = from_address(&mail.header("from")) else { return Ok(MailOutcome::skipped("no single sender")) };
    let dmarc_ok = mail.dmarc.as_ref().is_some_and(|d| d.result == "pass" && d.aligned);
    let source_ref = parsed.message_id.clone().unwrap_or_else(|| {
        use sha2::Digest;
        let h = sha2::Sha256::digest(raw);
        format!("sha256:{}", h.iter().take(12).map(|b| format!("{b:02x}")).collect::<String>())
    });
    let observed = crate::clock::now();
    let tz = person_tz(state).await;
    let domain = domain_of(&from).to_string();
    let label = format!("your email from {domain}");

    let reservations = crate::mail::jsonld::reservations_in_mail(raw, dmarc_ok);
    if !reservations.is_empty() {
        let mut ingested = Vec::new();
        for r in &reservations {
            if let Some(signal) = reservation_signal(r, source_id, &source_ref, &label, &tz, observed) {
                ingested.push(state.db.life_ingest_signal_from_source(space, signal).await?);
            }
        }
        return Ok(MailOutcome { way: Way::JsonLd, ingested, read_error: None });
    }

    if !is_booking_sender(&from) {
        return Ok(MailOutcome::skipped("not a booking sender"));
    }
    if is_bulk(mail, &from) {
        return Ok(MailOutcome::skipped("bulk mail"));
    }
    let body = if mail.text.trim().is_empty() { mail.html.as_deref().map(crate::mail::html::html_to_text).unwrap_or_default() } else { mail.text.clone() };
    if body.trim().is_empty() {
        return Ok(MailOutcome::skipped("no text"));
    }
    let text: String = format!("Subject: {}\n\n{}", mail.subject, body).chars().take(MAX_MAIL_TEXT_CHARS).collect();
    let req = ReadRequest { space_id: space.as_str().to_string(), started, ask: Ask::Signals, text, facts: BTreeMap::new() };
    let proposals = match reader.read(&req).await {
        Ok(ReadOutput::Signals(p)) => p,
        Ok(ReadOutput::Items(_)) => Vec::new(),
        Err(e) => return Ok(MailOutcome { way: Way::Reader, ingested: Vec::new(), read_error: Some(e) }),
    };
    let mut ingested = Vec::new();
    for (i, p) in proposals.into_iter().enumerate() {
        let mut fields = p.fields;
        if !dmarc_ok {
            for f in fields.values_mut() {
                f.uncertain = true;
            }
        }
        let cancel = p.kind == SignalKind::Cancel;
        let Some(moment) = hint_of(&fields, p.kind, &tz, observed, cancel) else { continue };
        let strong_key = first(&fields, &["booking_ref", "reservationNumber"]).map(|f| f.value.clone());
        let signal = NewSignal {
            source_id: source_id.into(),
            source_ref: format!("{source_ref}#{i}"),
            kind: p.kind,
            strong_key,
            fields,
            source_label: label.clone(),
            parsed_by: "model".into(),
            observed_at: observed,
            moment,
        };
        ingested.push(state.db.life_ingest_signal_from_source(space, signal).await?);
    }
    Ok(MailOutcome { way: Way::Reader, ingested, read_error: None })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn booking_senders_match_by_domain_and_subdomain() {
        assert!(is_booking_sender("noreply@flytap.com"));
        assert!(is_booking_sender("booking@mail.flytap.com"));
        assert!(!is_booking_sender("noreply@notflytap.com"));
        assert!(!is_booking_sender("friend@gmail.com"));
    }

    #[test]
    fn the_from_address_is_one_address() {
        assert_eq!(from_address("TAP Air Portugal <NoReply@FlyTap.com>").as_deref(), Some("noreply@flytap.com"));
        assert_eq!(from_address("a@x.com, b@y.com"), None);
        assert_eq!(from_address(""), None);
    }

    /// The title of a booking with these fields.
    fn title(kind: SignalKind, fields: &[(&str, &str)]) -> Option<String> {
        let fields: BTreeMap<String, SignalField> = fields
            .iter()
            .map(|(k, v)| (k.to_string(), SignalField { value: v.to_string(), quote: format!("{k}: {v}"), uncertain: false }))
            .collect();
        title_of(&fields, kind)
    }

    #[test]
    fn a_flight_is_never_called_by_a_bare_number() {
        const NUMBER: (&str, &str) = ("reservationFor.flightNumber", "1234");
        const CODE: (&str, &str) = ("reservationFor.airline.iataCode", "TP");
        const AIRLINE: (&str, &str) = ("reservationFor.airline.name", "TAP Air Portugal");
        const TO: (&str, &str) = ("reservationFor.arrivalAirport.name", "Berlin Brandenburg");
        const CITY: (&str, &str) = ("reservationFor.arrivalAirport.address.addressLocality", "Berlin");
        const FROM: (&str, &str) = ("reservationFor.departureAirport.iataCode", "LIS");
        for (fields, want) in [
            (vec![NUMBER, CODE, AIRLINE, FROM, TO, CITY], "TP 1234 to Berlin"),
            (vec![NUMBER, CODE, AIRLINE, FROM, TO], "TP 1234 to Berlin Brandenburg"),
            // A part is missing: what is there, never "1234"
            (vec![NUMBER, AIRLINE, CITY], "TAP Air Portugal 1234 to Berlin"),
            (vec![NUMBER, CITY], "Flight 1234 to Berlin"),
            (vec![NUMBER, CODE, FROM], "TP 1234 from LIS"),
            (vec![NUMBER, CODE], "TP 1234"),
            (vec![NUMBER], "Flight 1234"),
            (vec![AIRLINE, CODE, CITY], "TAP Air Portugal to Berlin"),
            (vec![CITY], "Flight to Berlin"),
            // The number already has its airline, or the booking's name is only the number
            (vec![("reservationFor.flightNumber", "TP1234"), CODE, CITY], "TP1234 to Berlin"),
            (vec![("reservationFor.name", "1234"), CODE, CITY], "TP 1234 to Berlin"),
            (vec![("title", "1234"), ("carrier", "TAP"), ("to", "Berlin")], "TAP 1234 to Berlin"),
        ] {
            assert_eq!(title(SignalKind::Flight, &fields).as_deref(), Some(want), "{fields:?}");
        }
    }

    #[test]
    fn trains_buses_and_named_bookings_keep_a_title_that_says_what_they_are() {
        for (kind, fields, want) in [
            (SignalKind::Flight, vec![("reservationFor.trainNumber", "599"), ("reservationFor.arrivalStation.name", "Berlin Hbf")], Some("Train 599 to Berlin Hbf")),
            (SignalKind::Flight, vec![("reservationFor.trainNumber", "ICE 599")], Some("ICE 599")),
            (SignalKind::Flight, vec![("reservationFor.busNumber", "042"), ("reservationFor.arrivalBusStop.name", "ZOB")], Some("Bus 042 to ZOB")),
            // The booking's own name wins; an event may be called by a number
            (SignalKind::Flight, vec![("title", "Flight home"), ("to", "Lisbon")], Some("Flight home")),
            (SignalKind::Event, vec![("reservationFor.name", "1984")], Some("1984")),
            // Nothing to say, or a rental car without a name: the caller falls back to the place
            (SignalKind::Flight, vec![("depart_at", "2027-01-10")], None),
            (SignalKind::Flight, vec![("reservationFor.model", "208")], None),
        ] {
            assert_eq!(title(kind, &fields).as_deref(), want, "{fields:?}");
        }
    }
}
