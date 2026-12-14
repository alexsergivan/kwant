//! kwant Life S3 (autonomy/kwant-life/spec.md §2.2–§2.4, §11 S3, Lin review R1): the calendar
//! (ICS), contacts (vCard) and booking email (schema.org JSON-LD) parsers. Pure: no network, no
//! database. The fixtures in `tests/fixtures/life/` are synthetic, with made-up people and
//! `.example` domains.

use chrono::{DateTime, Duration, NaiveDate, TimeZone, Utc};
use kwnt::life::{ics, vcard};
use kwnt::mail::jsonld;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/life");

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!("{FIXTURES}/{name}")).unwrap()
}

fn utc(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap()
}

/// The window a sync uses is [now − 1 day, now + 120 days]; "now" here is 2 Apr 2027.
fn window() -> (DateTime<Utc>, DateTime<Utc>) {
    let from = utc(2027, 4, 1, 0, 0);
    (from, from + Duration::days(121))
}

fn feed(name: &str, person_tz: &str) -> ics::Feed {
    let (from, to) = window();
    ics::parse(&fixture(name), from, to, person_tz)
}

fn by_uid<'a>(f: &'a ics::Feed, uid: &str) -> Vec<&'a ics::Event> {
    let mut v: Vec<&ics::Event> = f.events.iter().filter(|e| e.uid.as_deref() == Some(uid)).collect();
    v.sort_by_key(|e| e.start);
    v
}

// ---- booking email JSON-LD (§2.3) ----

#[test]
fn flight_reservation_fields_with_quotes() {
    let raw = std::fs::read(format!("{FIXTURES}/inbox/01-tap-booking.eml")).unwrap();
    let found = jsonld::reservations_in_mail(&raw, true);
    // The Organization block and the plain script are not reservations
    assert_eq!(found.len(), 1, "{found:#?}");
    let r = &found[0];
    assert_eq!(r.kind, "FlightReservation");
    assert_eq!(r.number.as_deref(), Some("QX7RTP"));
    assert!(!r.cancelled);
    let f = |k: &str| r.fields.get(k).unwrap_or_else(|| panic!("no field {k}: {:#?}", r.fields));
    assert_eq!(f("reservationNumber").value, "QX7RTP");
    assert_eq!(f("reservationFor.flightNumber").value, "573");
    assert_eq!(f("reservationFor.airline.iataCode").value, "TJ");
    assert_eq!(f("reservationFor.departureAirport.iataCode").value, "BER");
    assert_eq!(f("reservationFor.arrivalAirport.iataCode").value, "LIS");
    let dep = f("reservationFor.departureTime");
    assert_eq!(dep.value, "2027-05-03T07:10:00+02:00");
    // The quote is the JSON path and the value, so the card can show where it came from
    assert_eq!(dep.quote, "reservationFor.departureTime: 2027-05-03T07:10:00+02:00");
    assert!(!dep.uncertain, "DMARC passed, so the facts are certain");
    // `@type` and `@context` are not facts
    assert!(r.fields.keys().all(|k| !k.contains('@')), "{:?}", r.fields.keys().collect::<Vec<_>>());
}

#[test]
fn untrusted_dmarc_makes_every_field_uncertain() {
    let raw = std::fs::read(format!("{FIXTURES}/inbox/01-tap-booking.eml")).unwrap();
    let found = jsonld::reservations_in_mail(&raw, false);
    assert_eq!(found.len(), 1);
    assert!(!found[0].fields.is_empty());
    for (k, f) in &found[0].fields {
        assert!(f.uncertain, "{k} must wait for the person when DMARC didn't pass");
    }
}

#[test]
fn cancelled_reservation_status() {
    let html = r#"<html><head><script type="application/ld+json">
      {"@context":"https://schema.org","@graph":[
        {"@type":"LodgingReservation","reservationNumber":"H-88","reservationStatus":"https://schema.org/ReservationCancelled",
         "reservationFor":{"@type":"LodgingBusiness","name":"Casa Azul Lisboa","address":"Rua Example 1, Lisboa"},
         "checkinTime":"2027-05-03T15:00:00+01:00","checkoutTime":"2027-05-07T11:00:00+01:00"},
        {"@type":"schema:EventReservation","reservationNumber":"E-1","reservationStatus":"ReservationConfirmed",
         "reservationFor":{"@type":"Event","name":"Fado night","startDate":"2027-05-05T21:00:00+01:00"}}
      ]}</script></head><body>x</body></html>"#;
    let found = jsonld::reservations(html, true);
    assert_eq!(found.len(), 2, "{found:#?}");
    let hotel = found.iter().find(|r| r.kind == "LodgingReservation").unwrap();
    assert!(hotel.cancelled);
    assert_eq!(hotel.fields["checkinTime"].value, "2027-05-03T15:00:00+01:00");
    assert_eq!(hotel.fields["reservationFor.name"].value, "Casa Azul Lisboa");
    let event = found.iter().find(|r| r.kind == "EventReservation").unwrap();
    assert!(!event.cancelled);
    assert_eq!(event.fields["reservationFor.startDate"].value, "2027-05-05T21:00:00+01:00");
}

#[test]
fn at_most_ten_jsonld_blocks_of_64kb() {
    let mut html = String::from("<html><head>");
    // One block over 64 KB is skipped whole, even though it is a valid reservation
    let pad = "x".repeat(jsonld::MAX_BLOCK_BYTES);
    html.push_str(&format!(
        r#"<script type="application/ld+json">{{"@type":"FlightReservation","reservationNumber":"BIG","pad":"{pad}"}}</script>"#
    ));
    for i in 0..12 {
        html.push_str(&format!(
            r#"<script type="application/ld+json">{{"@type":"FlightReservation","reservationNumber":"R{i}"}}</script>"#
        ));
    }
    html.push_str("</head></html>");
    let found = jsonld::reservations(&html, true);
    assert_eq!(found.len(), jsonld::MAX_BLOCKS);
    assert_eq!(jsonld::MAX_BLOCKS, 10);
    assert!(found.iter().all(|r| r.number.as_deref() != Some("BIG")));
    assert_eq!(found.last().unwrap().number.as_deref(), Some("R9"));
}

// ---- calendar (§2.2, R1) ----

#[test]
fn tzid_event_resolves_through_local_instant() {
    let f = feed("calendar.ics", "Europe/Ljubljana");
    let dentist = by_uid(&f, "dentist-1@cal.example");
    assert_eq!(dentist.len(), 1);
    let d = dentist[0];
    // 14:55 in Berlin in May is CEST (+2)
    assert_eq!(d.start, utc(2027, 5, 12, 12, 55));
    assert_eq!(d.end, Some(utc(2027, 5, 12, 13, 30)));
    assert_eq!(d.tz, "Europe/Berlin");
    assert!(!d.tz_uncertain);
    assert!(!d.all_day);
    assert_eq!(d.summary.as_deref(), Some("Dentist Dr. Novak"));
    // Unfolded and unescaped
    assert_eq!(d.location.as_deref(), Some("Hauptstraße 5, 10827 Berlin"));
    // The quote is the line as the feed wrote it (unfolded)
    assert_eq!(d.summary_line.as_deref(), Some("SUMMARY:Dentist Dr. Novak"));
    assert_eq!(d.location_line.as_deref(), Some("LOCATION:Hauptstraße 5\\, 10827 Berlin"));
    assert_eq!(d.source_ref, "dentist-1@cal.example");
    assert_eq!(ics::classify(d), Some(ics::Candidate::Appointment));
}

#[test]
fn outlook_windows_tzid_maps_to_berlin() {
    assert_eq!(ics::windows_zone("W. Europe Standard Time"), Some("Europe/Berlin"));
    assert_eq!(ics::windows_zone("GMT Standard Time"), Some("Europe/London"));
    assert_eq!(ics::windows_zone("Pacific Standard Time"), Some("America/Los_Angeles"));
    let f = feed("outlook.ics", "Europe/Ljubljana");
    let e = by_uid(&f, "040000008200E00074C5B7101A82E00800000000outlook1");
    assert_eq!(e.len(), 1);
    assert_eq!(e[0].start, utc(2027, 5, 10, 7, 15));
    assert_eq!(e[0].tz, "Europe/Berlin");
    assert!(!e[0].tz_uncertain);
}

#[test]
fn unknown_tzid_is_read_in_the_person_zone_and_uncertain() {
    // America/New_York in May is EDT (−4): 10:00 there is 14:00 UTC
    let f = feed("outlook.ics", "America/New_York");
    let e = by_uid(&f, "040000008200E00074C5B7101A82E00800000000outlook2");
    assert_eq!(e.len(), 1);
    assert_eq!(e[0].start, utc(2027, 5, 11, 14, 0));
    assert_eq!(e[0].tz, "America/New_York");
    assert!(e[0].tz_uncertain);
    // A quoted TZID with a colon inside is one parameter, not the value
    let q = by_uid(&f, "040000008200E00074C5B7101A82E00800000000outlook3");
    assert_eq!(q.len(), 1);
    assert_eq!(q[0].start, utc(2027, 5, 12, 14, 0));
    assert!(q[0].tz_uncertain);
    assert_eq!(q[0].summary.as_deref(), Some("Vet check-up"));
}

#[test]
fn yearly_birthday_expands_inside_the_window() {
    let f = feed("calendar.ics", "Europe/Berlin");
    let mara = by_uid(&f, "bday-mara@cal.example");
    assert_eq!(mara.len(), 1, "one birthday in a 121-day window: {mara:#?}");
    let m = mara[0];
    assert!(m.all_day);
    assert_eq!(m.date, Some(NaiveDate::from_ymd_opt(2027, 6, 14).unwrap()));
    assert!(m.yearly);
    assert_eq!(m.source_ref, "bday-mara@cal.example#2027-06-14");
    assert_eq!(ics::classify(m), Some(ics::Candidate::Birthday { name: "Mara Lindqvist".into() }));
    // November is outside the window
    assert!(by_uid(&f, "bday-jonas@cal.example").is_empty());
    // A wider window has it, with the German title
    let jonas = ics::parse(&fixture("calendar.ics"), utc(2027, 10, 1, 0, 0), utc(2027, 12, 1, 0, 0), "Europe/Berlin");
    let j = by_uid(&jonas, "bday-jonas@cal.example");
    assert_eq!(j.len(), 1);
    assert_eq!(j[0].date, Some(NaiveDate::from_ymd_opt(2027, 11, 2).unwrap()));
    assert_eq!(ics::classify(j[0]), Some(ics::Candidate::Birthday { name: "Jonas Brandt".into() }));
}

#[test]
fn weekly_count_and_recurrence_id_override() {
    let f = feed("calendar.ics", "Europe/Berlin");
    let yoga = by_uid(&f, "yoga-1@cal.example");
    let starts: Vec<DateTime<Utc>> = yoga.iter().map(|e| e.start).collect();
    // COUNT=4 from 5 Apr 18:00 Berlin (CEST): 5, [12 → moved to 13 Apr 19:00], 19, 26 Apr
    assert_eq!(
        starts,
        vec![utc(2027, 4, 5, 16, 0), utc(2027, 4, 13, 17, 0), utc(2027, 4, 19, 16, 0), utc(2027, 4, 26, 16, 0)]
    );
    let moved = yoga[1];
    assert_eq!(moved.summary.as_deref(), Some("Yoga class (moved)"));
    assert_eq!(moved.recurrence_id, Some(utc(2027, 4, 12, 16, 0)));
    // The override and the instance it replaces share a source_ref, so a re-sync is idempotent
    assert_eq!(moved.source_ref, "yoga-1@cal.example#2027-04-12T16:00:00Z");
    assert_eq!(yoga[0].source_ref, "yoga-1@cal.example#2027-04-05T16:00:00Z");
    assert_eq!(yoga[2].end, Some(utc(2027, 4, 19, 17, 0)));
}

#[test]
fn status_cancelled_is_marked() {
    let f = feed("calendar.ics", "Europe/Berlin");
    let p = by_uid(&f, "physio-1@cal.example");
    assert_eq!(p.len(), 1);
    assert!(p[0].cancelled);
    assert_eq!(p[0].status.as_deref(), Some("CANCELLED"));
    assert!(!by_uid(&f, "dentist-1@cal.example")[0].cancelled);
    // The multi-day all-day event is a trip candidate
    let trip = by_uid(&f, "trip-lisbon@cal.example");
    assert_eq!(trip.len(), 1);
    assert!(trip[0].all_day);
    assert_eq!(trip[0].location.as_deref(), Some("Lisbon, Portugal"));
    assert_eq!(ics::classify(trip[0]), Some(ics::Candidate::Trip));
}

#[test]
fn unknown_properties_are_skipped() {
    let f = feed("calendar.ics", "Europe/Berlin");
    assert!(!f.truncated);
    let d = by_uid(&f, "dentist-1@cal.example")[0];
    // VALARM's DESCRIPTION belongs to the alarm, not the event
    assert_eq!(d.description.as_deref(), Some("Bring the insurance card"));
    // Garbage, an empty feed and a feed with no calendar are no error: just no events
    let (from, to) = window();
    assert!(ics::parse("", from, to, "UTC").events.is_empty());
    assert!(ics::parse("hello\r\nworld", from, to, "UTC").events.is_empty());
    let odd = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:x\r\nDTSTART:garbage\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:y\r\nDTSTART:20270410T100000Z\r\nRRULE:FREQ=DAILY;COUNT=3\r\nX-Y:1\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let o = ics::parse(odd, from, to, "UTC");
    // A bad DTSTART drops that event only; an unsupported RRULE keeps the first instance
    assert_eq!(o.events.len(), 1, "{:#?}", o.events);
    assert_eq!(o.events[0].uid.as_deref(), Some("y"));
    assert_eq!(o.events[0].start, utc(2027, 4, 10, 10, 0));
}

#[test]
fn hostile_feed_limits() {
    let (from, to) = window();
    assert_eq!(ics::MAX_LINE_BYTES, 8 * 1024);
    assert_eq!(ics::MAX_LINES, 20_000);
    assert_eq!(ics::MAX_COUNT, 500);
    assert_eq!(ics::MAX_EVENTS, 2_000);

    // A line over 8 KB (after unfolding) is skipped; the rest of the event stays
    let long = format!(
        "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:long\r\nDTSTART:20270410T100000Z\r\nSUMMARY:{}\r\n {}\r\nLOCATION:Somewhere\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
        "a".repeat(5000),
        "b".repeat(5000)
    );
    let l = ics::parse(&long, from, to, "UTC");
    assert_eq!(l.events.len(), 1);
    assert_eq!(l.events[0].summary, None);
    assert_eq!(l.events[0].location.as_deref(), Some("Somewhere"));
    assert_eq!(l.skipped_lines, 1);

    // Past 20,000 lines the rest of the feed is ignored
    let mut many = String::from("BEGIN:VCALENDAR\r\n");
    for i in 0..30_000 {
        many.push_str(&format!("X-PAD:{i}\r\n"));
    }
    many.push_str("BEGIN:VEVENT\r\nUID:late\r\nDTSTART:20270410T100000Z\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n");
    let m = ics::parse(&many, from, to, "UTC");
    assert!(m.truncated);
    assert!(m.events.is_empty());

    // COUNT is capped at 500: a weekly series from 2010 with COUNT=100000 ends in 2019, before the window
    let count = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:count\r\nDTSTART:20100104T100000Z\r\nRRULE:FREQ=WEEKLY;COUNT=100000\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    assert!(ics::parse(count, from, to, "UTC").events.is_empty());
    // With no COUNT it still reaches the window, clipped to it
    let open = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:open\r\nDTSTART:20100104T100000Z\r\nRRULE:FREQ=WEEKLY\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let o = ics::parse(open, from, to, "UTC");
    assert!((17..=18).contains(&o.events.len()), "{}", o.events.len());
    assert!(o.events.iter().all(|e| e.start >= from && e.start <= to));

    // At most 2,000 events per feed
    let mut lots = String::from("BEGIN:VCALENDAR\r\n");
    for i in 0..2_500 {
        lots.push_str(&format!("BEGIN:VEVENT\r\nUID:e{i}\r\nDTSTART:20270410T100000Z\r\nEND:VEVENT\r\n"));
    }
    lots.push_str("END:VCALENDAR\r\n");
    let lo = ics::parse(&lots, from, to, "UTC");
    assert_eq!(lo.events.len(), ics::MAX_EVENTS);
    assert!(lo.capped);
}

// ---- contacts (§2.4) ----

#[test]
fn vcard_bday_forms() {
    let c = vcard::parse(&fixture("contacts.vcf"));
    assert_eq!(c.cards.len(), 6);
    let card = |name: &str| c.cards.iter().find(|k| k.name.as_deref() == Some(name)).unwrap();
    let mara = card("Mara Lindqvist");
    assert_eq!(mara.bday, Some(vcard::Bday { year: None, month: 6, day: 14 }));
    assert_eq!(mara.uid.as_deref(), Some("urn:uuid:7d1c0b52-0000-4000-8000-00000000mara"));
    assert_eq!(mara.note.as_deref(), Some("Likes ceramics and green tea"));
    assert_eq!(mara.bday_line.as_deref(), Some("BDAY:--0614"));
    assert_eq!(card("Jonas Brandt").bday, Some(vcard::Bday { year: Some(1985), month: 11, day: 2 }));
    assert_eq!(card("Lea Example").bday, Some(vcard::Bday { year: Some(1979), month: 3, day: 9 }));
    assert_eq!(card("Ivo Example").bday, Some(vcard::Bday { year: None, month: 3, day: 21 }));
    assert_eq!(card("No Birthday Person").bday, None);
    // Month 13 is not a date
    assert_eq!(card("Bad Date").bday, None);
    // The next birthday on or after a date, for the dedupe key's year
    assert_eq!(
        mara.bday.unwrap().next_on_or_after(NaiveDate::from_ymd_opt(2027, 6, 15).unwrap()),
        NaiveDate::from_ymd_opt(2028, 6, 14)
    );
    // A huge file is bounded too
    let mut big = String::new();
    for i in 0..6_000 {
        big.push_str(&format!("BEGIN:VCARD\nFN:P{i}\nEND:VCARD\n"));
    }
    let b = vcard::parse(&big);
    assert!(b.truncated);
    assert!(b.cards.len() <= vcard::MAX_CARDS);
}

#[test]
fn multibyte_titles_and_birthdays_never_panic() {
    // QA wave 1 (Rigel): "İ" lowercases to 3 bytes, which used to put the slice off a char
    // boundary in birthday_name; a BDAY with multi-byte letters used to pass the 8-byte check.
    let (from, to) = window();
    let title = format!("{} hat Geburtstag", "İ".repeat(20));
    let cal = format!(
        "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:u1\r\nDTSTART;VALUE=DATE:20270414\r\nRRULE:FREQ=YEARLY\r\nSUMMARY:{title}\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:u2\r\nDTSTART;VALUE=DATE:20270415\r\nRRULE:FREQ=YEARLY\r\nSUMMARY:Öžİİİ's birthday\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
    );
    let f = ics::parse(&cal, from, to, "UTC");
    let one = by_uid(&f, "u1");
    assert_eq!(one.len(), 1);
    assert_eq!(ics::classify(one[0]), Some(ics::Candidate::Birthday { name: "İ".repeat(20) }));
    let two = by_uid(&f, "u2");
    assert_eq!(ics::classify(two[0]), Some(ics::Candidate::Birthday { name: "Öžİİİ".into() }));

    let cards = vcard::parse(
        "BEGIN:VCARD\r\nVERSION:4.0\r\nFN:A\r\nBDAY:1ééé1\r\nEND:VCARD\r\nBEGIN:VCARD\r\nVERSION:4.0\r\nFN:B\r\nBDAY:１９８５１１０２\r\nEND:VCARD\r\nBEGIN:VCARD\r\nVERSION:4.0\r\nFN:C\r\nBDAY:19851102\r\nEND:VCARD\r\n",
    );
    assert_eq!(cards.cards.len(), 3);
    assert_eq!(cards.cards[0].bday, None);
    assert_eq!(cards.cards[1].bday, None, "full-width digits are not a date");
    assert_eq!(cards.cards[2].bday, Some(vcard::Bday { year: Some(1985), month: 11, day: 2 }));
}
