//! The Moment state machine (spec §1.3, §13.3) and the keys that make "one trip, many emails"
//! one Moment (§1.4). Pure: no database, no clock. [`crate::db::life`] stores what this decides.

use chrono::{DateTime, NaiveDate, Timelike, Utc};

/// Where a Moment is. `accepted` and `doing` need the person's yes, which SQLite checks too
/// (`db::life` triggers); this function only says which moves exist.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum State {
    Noticed,
    Preparing,
    Ready,
    Accepted,
    Doing,
    Done,
    Snoozed,
    /// Never for this kind (the person said so).
    Never,
    /// Cancelled at the source, or past.
    Gone,
}

impl State {
    pub const ALL: [State; 9] = [
        State::Noticed,
        State::Preparing,
        State::Ready,
        State::Accepted,
        State::Doing,
        State::Done,
        State::Snoozed,
        State::Never,
        State::Gone,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            State::Noticed => "noticed",
            State::Preparing => "preparing",
            State::Ready => "ready",
            State::Accepted => "accepted",
            State::Doing => "doing",
            State::Done => "done",
            State::Snoozed => "snoozed",
            State::Never => "never",
            State::Gone => "gone",
        }
    }

    pub fn parse(s: &str) -> Option<State> {
        State::ALL.into_iter().find(|st| st.as_str() == s)
    }

    /// Done, never and gone: no more preparing, and Never for this kind no longer applies.
    pub fn is_terminal(self) -> bool {
        matches!(self, State::Done | State::Never | State::Gone)
    }

    /// Past the person's yes: a fact change here needs a new yes (§1.3 "What changed").
    pub fn after_yes(self) -> bool {
        matches!(self, State::Accepted | State::Doing | State::Done)
    }
}

/// What happened to a Moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The playbook's `lead_days` were reached: start the auto steps.
    LeadReached,
    /// Every auto step is ready, failed or left out.
    StepsSettled,
    /// Person: Looks good. Written only by `Database::life_accept`, never by `life_apply`.
    Accept,
    /// Person: Change (the text becomes a chat signal, then a re-prep).
    Change,
    /// Person: Not now, until then.
    NotNow { until: DateTime<Utc> },
    /// The snooze ran out; `prepped` says whether the card had been prepared.
    SnoozeEnded { prepped: bool },
    /// Person: Never for this kind.
    NeverForKind,
    /// The runner starts the after-yes steps.
    AfterYesStarted,
    /// Every after-yes step is done or failed.
    AfterYesFinished,
    /// A fact changed at the source (a version bump).
    FactChanged,
    /// A cancel signal (`ReservationCancelled`, ICS `STATUS:CANCELLED`).
    Cancelled,
    /// `ends_at` passed.
    Ended,
    /// Person: Cancelled it, Returned it, Found my car (§13.3 `/done`).
    PersonDone,
}

impl Event {
    pub fn name(&self) -> &'static str {
        match self {
            Event::LeadReached => "lead_reached",
            Event::StepsSettled => "steps_settled",
            Event::Accept => "accept",
            Event::Change => "change",
            Event::NotNow { .. } => "not_now",
            Event::SnoozeEnded { .. } => "snooze_ended",
            Event::NeverForKind => "never_for_kind",
            Event::AfterYesStarted => "after_yes_started",
            Event::AfterYesFinished => "after_yes_finished",
            Event::FactChanged => "fact_changed",
            Event::Cancelled => "cancelled",
            Event::Ended => "ended",
            Event::PersonDone => "person_done",
        }
    }

    /// Events only the person's own routes may cause (§5's person-only arm).
    pub fn is_person(&self) -> bool {
        matches!(self, Event::Accept | Event::Change | Event::NotNow { .. } | Event::NeverForKind | Event::PersonDone)
    }
}

/// A move the state machine doesn't have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// `event` can't happen in state `from`.
    NotFrom { from: State, event: &'static str },
    /// Only the person's accept route says yes.
    PersonOnly,
    /// No such Moment in this space.
    Missing,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::NotFrom { from, event } => write!(f, "a {} moment can't take '{event}'", from.as_str()),
            Refused::PersonOnly => f.write_str("only the person says yes to a moment"),
            Refused::Missing => f.write_str("no such moment"),
        }
    }
}

/// The one transition function (§1.3, plus §13.3's Done). Every pair is unit-tested.
pub fn next(from: State, event: &Event) -> Result<State, Refused> {
    use State::*;
    let to = match (from, event) {
        (Noticed, Event::LeadReached) => Some(Preparing),
        (Preparing, Event::StepsSettled) => Some(Ready),
        (Ready, Event::Accept) => Some(Accepted),
        (Ready, Event::Change) => Some(Preparing),
        (Ready | Noticed, Event::NotNow { .. }) => Some(Snoozed),
        (Snoozed, Event::SnoozeEnded { prepped }) => Some(if *prepped { Ready } else { Noticed }),
        (s, Event::NeverForKind) if !s.is_terminal() => Some(Never),
        (Accepted, Event::AfterYesStarted) => Some(Doing),
        (Doing, Event::AfterYesFinished) => Some(Done),
        (Accepted | Doing | Done, Event::FactChanged) => Some(Ready),
        (Noticed | Preparing | Ready | Snoozed, Event::FactChanged) => Some(from),
        (s, Event::Cancelled | Event::Ended) if s != Gone => Some(Gone),
        (Ready | Snoozed | Accepted | Doing, Event::PersonDone) => Some(Done),
        _ => None,
    };
    to.ok_or(Refused::NotFrom { from, event: event.name() })
}

/// One real-world thing (§13.3: 4 kinds in L1a, 3 more in L1b; all in the schema now).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MomentKind {
    Trip,
    BirthdayMine,
    BirthdayTheirs,
    Appointment,
    Renewal,
    ReturnBy,
    Parked,
}

impl MomentKind {
    pub const ALL: [MomentKind; 7] = [
        MomentKind::Trip,
        MomentKind::BirthdayMine,
        MomentKind::BirthdayTheirs,
        MomentKind::Appointment,
        MomentKind::Renewal,
        MomentKind::ReturnBy,
        MomentKind::Parked,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            MomentKind::Trip => "trip",
            MomentKind::BirthdayMine => "birthday_mine",
            MomentKind::BirthdayTheirs => "birthday_theirs",
            MomentKind::Appointment => "appointment",
            MomentKind::Renewal => "renewal",
            MomentKind::ReturnBy => "return_by",
            MomentKind::Parked => "parked",
        }
    }

    pub fn parse(s: &str) -> Option<MomentKind> {
        MomentKind::ALL.into_iter().find(|k| k.as_str() == s)
    }
}

/// What one source fact bundle is about (§1.2 `life_signals.kind`, §13.3's four more).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SignalKind {
    Flight,
    Lodging,
    Event,
    Appointment,
    Birthday,
    Deadline,
    Mention,
    Cancel,
    Subscription,
    Order,
    Delivery,
    Parked,
}

impl SignalKind {
    pub const ALL: [SignalKind; 12] = [
        SignalKind::Flight,
        SignalKind::Lodging,
        SignalKind::Event,
        SignalKind::Appointment,
        SignalKind::Birthday,
        SignalKind::Deadline,
        SignalKind::Mention,
        SignalKind::Cancel,
        SignalKind::Subscription,
        SignalKind::Order,
        SignalKind::Delivery,
        SignalKind::Parked,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            SignalKind::Flight => "flight",
            SignalKind::Lodging => "lodging",
            SignalKind::Event => "event",
            SignalKind::Appointment => "appointment",
            SignalKind::Birthday => "birthday",
            SignalKind::Deadline => "deadline",
            SignalKind::Mention => "mention",
            SignalKind::Cancel => "cancel",
            SignalKind::Subscription => "subscription",
            SignalKind::Order => "order",
            SignalKind::Delivery => "delivery",
            SignalKind::Parked => "parked",
        }
    }

    pub fn parse(s: &str) -> Option<SignalKind> {
        SignalKind::ALL.into_iter().find(|k| k.as_str() == s)
    }

    /// The Moment a new signal of this kind makes. `None`: it is kept as a signal only (a letter's
    /// deadline stays in Coming up, §2.5; a chat mention waits for the reader; a cancel only ends a
    /// Moment that already exists). `birthday_mine` is set by the caller (Settings › Life › My birthday).
    pub fn moment_kind(self) -> Option<MomentKind> {
        match self {
            SignalKind::Flight | SignalKind::Lodging => Some(MomentKind::Trip),
            SignalKind::Event | SignalKind::Appointment => Some(MomentKind::Appointment),
            SignalKind::Birthday => Some(MomentKind::BirthdayTheirs),
            SignalKind::Subscription => Some(MomentKind::Renewal),
            SignalKind::Order | SignalKind::Delivery => Some(MomentKind::ReturnBy),
            SignalKind::Parked => Some(MomentKind::Parked),
            SignalKind::Deadline | SignalKind::Mention | SignalKind::Cancel => None,
        }
    }
}

/// Lowercase letters and digits, everything else one dash: "  Lisboa, PT" → "lisboa-pt".
/// Letters stay as they are ("münchen"), so two spellings of a city are two keys.
pub fn normalize(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

/// `trip:<dest city>:<yyyy-mm-dd start>` (§1.4). Joining an existing trip goes by city and
/// overlapping dates, not by this key.
pub fn trip_key(city: &str, start: NaiveDate) -> String {
    format!("trip:{}:{start}", normalize(city))
}

/// The prefix every trip to `city` shares, for the overlap search.
pub fn trip_prefix(city: &str) -> String {
    format!("trip:{}:", normalize(city))
}

/// `bday:<contact uid or name>:<year>`.
pub fn birthday_key(contact: &str, year: i32) -> String {
    format!("bday:{}:{year}", normalize(contact))
}

/// The calendar UID when there is one, otherwise `appt:<start rounded to 15 min>:<location>`.
pub fn appointment_key(uid: Option<&str>, start: DateTime<Utc>, location: &str) -> String {
    match uid.map(str::trim).filter(|u| !u.is_empty()) {
        Some(uid) => format!("appt:uid:{uid}"),
        None => {
            let secs = i64::from(start.minute() * 60 + start.second());
            let rounded = start - chrono::Duration::seconds(secs) + chrono::Duration::minutes(((secs + 450) / 900) * 15);
            format!("appt:{}:{}", rounded.format("%Y-%m-%dT%H:%M"), normalize(location))
        }
    }
}

/// `renew:<service>:<date>` (§13.3).
pub fn renewal_key(service: &str, date: NaiveDate) -> String {
    format!("renew:{}:{date}", normalize(service))
}

/// `return:<shop>:<order or item>` (§13.3).
pub fn return_key(shop: &str, order_or_item: &str) -> String {
    format!("return:{}:{}", normalize(shop), normalize(order_or_item))
}

/// `parked:<created_at>` (§13.3).
pub fn parked_key(created_at: DateTime<Utc>) -> String {
    format!("parked:{}", created_at.format("%Y-%m-%dT%H:%M:%S%.3fZ"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn keys() {
        assert_eq!(normalize("  Lisboa, PT "), "lisboa-pt");
        assert_eq!(normalize("München"), "münchen");
        let d = NaiveDate::from_ymd_opt(2027, 5, 3).unwrap();
        assert_eq!(trip_key("Lisbon", d), "trip:lisbon:2027-05-03");
        let t = Utc.with_ymd_and_hms(2027, 1, 12, 14, 52, 0).unwrap();
        // 14:52 is 7 min past 14:45 and 8 min before 15:00: nearest quarter is 14:45
        assert_eq!(appointment_key(None, t, "Main St 1"), "appt:2027-01-12T14:45:main-st-1");
        assert_eq!(appointment_key(Some("u1"), t, "x"), "appt:uid:u1");
        let t = Utc.with_ymd_and_hms(2027, 1, 12, 14, 53, 0).unwrap();
        assert_eq!(appointment_key(None, t, "Main St 1"), "appt:2027-01-12T15:00:main-st-1");
        let t = Utc.with_ymd_and_hms(2027, 1, 12, 23, 53, 0).unwrap();
        assert_eq!(appointment_key(None, t, "x"), "appt:2027-01-13T00:00:x");
        let t = Utc.with_ymd_and_hms(2027, 1, 12, 14, 7, 0).unwrap();
        assert_eq!(appointment_key(None, t, "x"), "appt:2027-01-12T14:00:x");
    }
}
