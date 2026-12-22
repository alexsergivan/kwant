//! `life-playbook/1` (kwant Life spec §3, with Lin's review R5b): what kwant prepares for one
//! kind of moment, as a JSON spec, and the checker that turns it into a typed [`Playbook`].
//!
//! The safety of Life rests on this checker, not on the runner:
//! - **The verb allowlist is the guard.** A step's `do` must be one of [`SAFE_VERBS`] (inside
//!   kwant, no effect outside, so it may run `auto`) or [`OUTWARD_VERBS`] (must be `ask`: it only
//!   runs after the person's own yes). There is no verb that sends, pays, books or buys.
//! - **The blocklist is a second net.** Even an allowlisted verb is refused if its name holds one
//!   of [`BLOCKED_WORDS`], and `"sends": true` / `"spends": true` / any `"critical"` key is refused
//!   anywhere in the spec. So a future verb added by mistake can't open a way to send or spend.
//! - **`bot.task` is refused in v1** (R5b.2): a bot turn runs with the bot's own tools at its own
//!   approval level, so "even after a yes, v1 only drafts" would not hold. It comes in L2.
//!
//! Built-ins are compiled in ([`BUILTIN_SOURCES`]) and checked on first use by [`builtins`]: an
//! invalid one panics in debug builds and is skipped with an error log in release.
//!
//! Errors are numbered plain sentences, like the kits' (`src/kits/mod.rs` `Problem`). A sentence
//! about a step starts with `step "<key>"`, and [`Problem::step`] names that key, so the runner
//! (S7) and a bot can point at the line.

use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::fmt;
use std::sync::OnceLock;

pub const FORMAT: &str = "life-playbook/1";
/// The biggest playbook, serialized.
pub const MAX_SPEC_BYTES: usize = 32 * 1024;
pub const MAX_LEAD_DAYS: u64 = 180;
pub const MAX_STEPS: usize = 20;
pub const STEP_KEY_MAX: usize = 24;
/// A title line, before its placeholders are filled.
pub const LINE_MAX: usize = 140;
pub const MAX_REQUIRES: usize = 10;
pub const MAX_USES: usize = 10;
pub const MAX_AT: usize = 5;
pub const ICON_MAX: usize = 8;
pub const IF_MAX: usize = 80;
/// `when.days_before_lte` and an `if` number are at most these.
pub const DAYS_BEFORE_MAX: u64 = 365;
pub const IF_NUMBER_MAX: u64 = 1_000;
pub const ARRIVE_BEFORE_MAX: u64 = 360;

/// The v1 kinds (spec §13.3: L1a's four, then L1b's three).
pub const KINDS: [&str; 7] = ["trip", "birthday_mine", "birthday_theirs", "appointment", "renewal", "return_by", "parked"];

/// Inside kwant, no effect outside: may run `auto`, while the moment is being prepared.
pub const SAFE_VERBS: [&str; 9] = [
    "facts.show",
    "facts.check",
    "data.weather",
    "data.route",
    "data.nearby",
    "maps.link",
    "gen.list",
    "gen.note",
    "draft.text",
];
/// Changes something outside the card: must be `ask`, and runs only after the person's yes.
pub const OUTWARD_VERBS: [&str; 3] = ["calendar.add", "reminder.arm", "pocket.create"];
/// Send through kwant's send door (onboarding spec §5.7): only as `ask`, at most one per
/// playbook, and the step itself never sends. Preparing the card writes a draft; only the
/// person's Send tap holds it, and only the send worker sends it. An exact match only: the
/// blocklist below still refuses every other verb with "send" in it.
pub const SEND_VERBS: [&str; 2] = ["email.send", "calendar.invite"];
/// Where an `email.send` goes: the person's own typed email (`life_people.email`), or a reply on
/// the mail thread that made the moment (its Reply-To, else its From).
pub const SEND_TO: [&str; 2] = ["person.email", "thread"];
/// Known, but refused in v1 (Lin review R5b.2).
pub const LATER_VERBS: [&str; 1] = ["bot.task"];
/// The second net: no `do` may hold one of these, even an allowlisted one.
pub const BLOCKED_WORDS: [&str; 7] = ["send", "pay", "buy", "book", "order", "purchase", "transfer"];
/// Keys refused anywhere in a spec: a playbook never sends on its own, spends, or decides what
/// is urgent (spec §3.3 rule 5 and §6.2: only kwant's own nudge rules can mark something
/// critical). Sending is a [`SEND_VERBS`] step, and only the person's Send tap sends it.
pub const REFUSED_FLAGS: [&str; 2] = ["sends", "spends"];

/// Prompt templates for `gen.list`, `gen.note` and `draft.text` (one no-tools reader call each,
/// with a fixed prompt per id; the prompts live with the reader, S5/S7).
pub const TEMPLATES: [&str; 10] = [
    "packing",
    "travel_note",
    "out_of_office",
    "wishlist",
    "gift_ideas",
    "card_message",
    "bring_and_ask",
    "reschedule",
    "how_to_cancel",
    "cancel_subscription",
];
/// Rules a `facts.check` step can run. Each is deterministic code in the runner (S7).
pub const CHECK_RULES: [&str; 3] = ["valid_6_months_after_end", "five_working_days_before", "no_overlap"];
/// Pocket kits Life may create (the person shares the link themselves).
pub const POCKET_KITS: [&str; 3] = ["wishlist", "gather", "split"];
/// What `data.nearby` looks for (spec §13.3: `data.parking` became `data.nearby`).
pub const NEARBY: [&str; 2] = ["parking", "parcel_dropoff"];
/// How a `maps.link` travels. It is `travel`, not `mode`, because `mode` is auto/ask.
pub const TRAVEL: [&str; 2] = ["driving", "walking"];

/// The fact vocabulary: every path a playbook may name in `requires`, `uses`, `to`, `fact`,
/// `at`, `if` or a `{placeholder}`. `group.*` in `uses` names every fact in that group.
/// Facts come from `life_facts` (each with a source and a quote) or are computed from the
/// moment's own dates (`start`, `end`, `dates`, `nights`).
pub const FACTS: &[&str] = &[
    // the moment itself
    "start",
    "end",
    "dates",
    "nights",
    "people",
    "people_count",
    "checkin_opens",
    // trip
    "dest.city",
    "dest.country",
    "flight.out.number",
    "flight.out.airline",
    "flight.out.departure",
    "flight.out.departure_airport",
    "flight.out.arrival",
    "flight.out.arrival_airport",
    "flight.out.booking_ref",
    "flight.back.number",
    "flight.back.airline",
    "flight.back.departure",
    "flight.back.departure_airport",
    "flight.back.arrival",
    "flight.back.arrival_airport",
    "flight.back.booking_ref",
    "hotel.name",
    "hotel.address",
    "hotel.checkin",
    "hotel.checkout",
    "hotel.booking_ref",
    // appointment
    "event.title",
    "event.with",
    "event.notes",
    "place.name",
    "place.address",
    "place.lat",
    "place.lon",
    // birthdays
    "person.name",
    "person.relation",
    "person.age",
    "person.birthday",
    "me.name",
    "me.birthday",
    "me.passport_valid_until",
    "me.gift_budget",
    // L1b (spec §13.3)
    "sub.service",
    "sub.plan",
    "sub.price",
    "sub.currency",
    "sub.renews_on",
    "sub.trial_ends_on",
    "sub.cancel_url",
    "order.shop",
    "order.number",
    "order.item",
    "order.delivered_on",
    "order.return_days",
    "order.return_by",
    "car.lat",
    "car.lon",
    "car.accuracy_m",
    "car.note",
    "car.ticket_until",
];

const TOP_KEYS: [&str; 7] = ["format", "kind", "version", "title", "notice", "steps", "card"];
const NOTICE_KEYS: [&str; 3] = ["lead_days", "ready_by_days", "requires"];
const CARD_KEYS: [&str; 2] = ["icon", "lines"];
const WHEN_KEYS: [&str; 1] = ["days_before_lte"];
/// Every step takes these; each verb adds its own ([`verb_keys`]).
const STEP_KEYS: [&str; 6] = ["key", "mode", "do", "uses", "when", "if"];

/// One thing wrong with a playbook, numbered so a bot can fix them one by one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
    /// 1-based position in the list.
    pub n: usize,
    /// The step key the sentence is about, when it is about one step.
    pub step: Option<String>,
    /// One plain sentence. About a step, it starts with `step "<key>"`.
    pub message: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}. {}", self.n, self.message)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Trip,
    BirthdayMine,
    BirthdayTheirs,
    Appointment,
    Renewal,
    ReturnBy,
    Parked,
}

impl Kind {
    pub const ALL: [Kind; 7] = [Kind::Trip, Kind::BirthdayMine, Kind::BirthdayTheirs, Kind::Appointment, Kind::Renewal, Kind::ReturnBy, Kind::Parked];

    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Trip => "trip",
            Kind::BirthdayMine => "birthday_mine",
            Kind::BirthdayTheirs => "birthday_theirs",
            Kind::Appointment => "appointment",
            Kind::Renewal => "renewal",
            Kind::ReturnBy => "return_by",
            Kind::Parked => "parked",
        }
    }

    pub fn parse(s: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.as_str() == s)
    }
}

/// `auto` runs while the moment is prepared; `ask` runs only after the person's yes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Auto,
    Ask,
}

/// What a step does, with the settings its verb takes. Serialized with `do` as the tag, so it
/// reads back like the spec.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "do")]
pub enum Verb {
    #[serde(rename = "facts.show")]
    FactsShow,
    #[serde(rename = "facts.check")]
    FactsCheck { fact: String, rule: String },
    #[serde(rename = "data.weather")]
    DataWeather,
    #[serde(rename = "data.route")]
    DataRoute { to: String, arrive_before_min: Option<u32> },
    #[serde(rename = "data.nearby")]
    DataNearby { what: String, near: Option<String> },
    #[serde(rename = "maps.link")]
    MapsLink { to: String, travel: String },
    #[serde(rename = "gen.list")]
    GenList { template: String },
    #[serde(rename = "gen.note")]
    GenNote { template: String },
    #[serde(rename = "draft.text")]
    DraftText { template: String },
    #[serde(rename = "calendar.add")]
    CalendarAdd,
    #[serde(rename = "reminder.arm")]
    ReminderArm { at: Vec<String> },
    #[serde(rename = "pocket.create")]
    PocketCreate { kit: String },
    /// A mail written by the template, to `to` (one of [`SEND_TO`]). Sent only by the send door.
    #[serde(rename = "email.send")]
    EmailSend { to: String, template: String },
    /// The moment as a calendar event with guests: the People whose names the `guests` fact
    /// lists and who have an email. Sent only by the send door.
    #[serde(rename = "calendar.invite")]
    CalendarInvite { guests: Option<String> },
}

impl Verb {
    /// Whether the step goes out through the send door (§5.7.10's two send verbs).
    pub fn sends(&self) -> bool {
        matches!(self.name(), "email.send" | "calendar.invite")
    }

    pub fn name(&self) -> &'static str {
        match self {
            Verb::FactsShow => "facts.show",
            Verb::FactsCheck { .. } => "facts.check",
            Verb::DataWeather => "data.weather",
            Verb::DataRoute { .. } => "data.route",
            Verb::DataNearby { .. } => "data.nearby",
            Verb::MapsLink { .. } => "maps.link",
            Verb::GenList { .. } => "gen.list",
            Verb::GenNote { .. } => "gen.note",
            Verb::DraftText { .. } => "draft.text",
            Verb::CalendarAdd => "calendar.add",
            Verb::ReminderArm { .. } => "reminder.arm",
            Verb::PocketCreate { .. } => "pocket.create",
            Verb::EmailSend { .. } => "email.send",
            Verb::CalendarInvite { .. } => "calendar.invite",
        }
    }

    /// True for the verbs that change something outside the card (must be `ask`).
    pub fn outward(&self) -> bool {
        OUTWARD_VERBS.contains(&self.name()) || self.sends()
    }

    /// True for the verbs that make one no-tools model call (spec §3.2).
    pub fn reads_with_model(&self) -> bool {
        matches!(self, Verb::GenList { .. } | Verb::GenNote { .. } | Verb::DraftText { .. } | Verb::EmailSend { .. })
    }
}

/// `when`: a step runs only this close to the moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct When {
    pub days_before_lte: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Op {
    #[serde(rename = ">=")]
    Ge,
    #[serde(rename = "<=")]
    Le,
    #[serde(rename = "==")]
    Eq,
}

/// `if`: the tiny grammar of spec §3.3 rule 8. There is no eval.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "test", rename_all = "snake_case")]
pub enum Cond {
    /// `<fact> exists`
    Exists { fact: String },
    /// `<fact> >= n`, `<= n`, `== n`
    Compare { fact: String, op: Op, n: u32 },
    /// `<step> flagged`: an earlier `facts.check` step found something (a clash, a passport
    /// that runs out).
    Flagged { step: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Step {
    pub key: String,
    pub mode: Mode,
    #[serde(flatten)]
    pub verb: Verb,
    /// Facts (`group.*` allowed) and earlier step keys this step reads.
    pub uses: Vec<String>,
    pub when: Option<When>,
    #[serde(rename = "if")]
    pub cond: Option<Cond>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Notice {
    pub lead_days: u32,
    pub ready_by_days: u32,
    pub requires: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Card {
    pub icon: String,
    /// Step keys, in the order the card shows them.
    pub lines: Vec<String>,
}

/// The card's "After your yes" counts (spec §3.1, §5.1 `after_yes`), from the `ask` steps alone.
/// `sends` is the one send step, if it is still in; `spends` is always 0: no verb spends.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct AfterYes {
    pub calendar: u32,
    pub reminders: u32,
    pub pockets: u32,
    pub drafts: u32,
    pub sends: u32,
    pub spends: u32,
}

/// A checked playbook. Only [`validate`] makes one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Playbook {
    pub kind: Kind,
    pub version: u32,
    pub title: String,
    pub notice: Notice,
    pub steps: Vec<Step>,
    pub card: Card,
}

impl Playbook {
    pub fn step(&self, key: &str) -> Option<&Step> {
        self.steps.iter().find(|s| s.key == key)
    }

    /// The steps that run while the moment is prepared, in order.
    pub fn auto_steps(&self) -> impl Iterator<Item = &Step> {
        self.steps.iter().filter(|s| s.mode == Mode::Auto)
    }

    /// The steps that run only after the person's yes, in order.
    pub fn ask_steps(&self) -> impl Iterator<Item = &Step> {
        self.steps.iter().filter(|s| s.mode == Mode::Ask)
    }

    /// The keys of the ask steps that send (`email.send`, `calendar.invite`, §5.7.10): at most
    /// one, the validator refuses a second.
    pub fn send_step_keys(&self) -> Vec<String> {
        self.ask_steps().filter(|s| s.verb.sends()).map(|s| s.key.clone()).collect()
    }

    /// "After your yes" counts for the steps that are still in (`left_out` names the steps the
    /// person tapped out with Change).
    pub fn after_yes(&self, left_out: &[&str]) -> AfterYes {
        let mut a = AfterYes::default();
        for s in self.ask_steps().filter(|s| !left_out.contains(&s.key.as_str())) {
            match &s.verb {
                Verb::CalendarAdd => a.calendar += 1,
                Verb::ReminderArm { at } => a.reminders += at.len() as u32,
                Verb::PocketCreate { .. } => a.pockets += 1,
                Verb::DraftText { .. } => a.drafts += 1,
                Verb::EmailSend { .. } | Verb::CalendarInvite { .. } => a.sends += 1,
                _ => {}
            }
        }
        a
    }
}

/// The send step keys of a Moment's playbook (`playbook`, else `kind`, as
/// `runner::playbook_for` picks it): what a space move's S7 pass checks.
pub fn send_step_keys(playbook: &str, kind: &str) -> Vec<String> {
    Kind::parse(playbook).or_else(|| Kind::parse(kind)).and_then(builtin).map(Playbook::send_step_keys).unwrap_or_default()
}

/// The built-in playbooks, by kind (spec §3.2). L1b's three kinds come with S13.
pub const BUILTIN_SOURCES: [(&str, &str); 4] = [
    ("trip", include_str!("playbooks/trip.json")),
    ("birthday_mine", include_str!("playbooks/birthday_mine.json")),
    ("birthday_theirs", include_str!("playbooks/birthday_theirs.json")),
    ("appointment", include_str!("playbooks/appointment.json")),
];

/// The checked built-ins, checked once. An invalid built-in panics in a debug build and is
/// skipped with an error log in a release build, so one bad file can't stop kwant starting.
pub fn builtins() -> &'static [Playbook] {
    static BUILTINS: OnceLock<Vec<Playbook>> = OnceLock::new();
    BUILTINS.get_or_init(|| {
        let mut out = Vec::new();
        for (name, src) in BUILTIN_SOURCES {
            match validate_str(src) {
                Ok(p) => out.push(p),
                Err(problems) => {
                    let all = problems.iter().map(ToString::to_string).collect::<Vec<_>>().join(" ");
                    if cfg!(debug_assertions) {
                        panic!("the built-in Life playbook {name} is invalid: {all}");
                    }
                    tracing::error!("kwant Life: skipped the built-in playbook {name}: {all}");
                }
            }
        }
        out
    })
}

/// The built-in playbook for a kind, if there is a valid one.
pub fn builtin(kind: Kind) -> Option<&'static Playbook> {
    builtins().iter().find(|p| p.kind == kind)
}

/// [`validate`] for JSON text.
pub fn validate_str(text: &str) -> Result<Playbook, Vec<Problem>> {
    if text.len() > MAX_SPEC_BYTES {
        return Err(numbered(vec![(None, too_big())]));
    }
    match serde_json::from_str::<Value>(text) {
        Ok(v) => validate(&v),
        Err(e) => Err(numbered(vec![(None, format!("The playbook isn't valid JSON: {e}."))])),
    }
}

/// Checks a `life-playbook/1` spec. `Err` holds every problem found, numbered.
pub fn validate(spec: &Value) -> Result<Playbook, Vec<Problem>> {
    let mut c = Checker::default();
    let Some(o) = spec.as_object() else {
        return Err(numbered(vec![(None, "The playbook must be a JSON object.".into())]));
    };
    if serde_json::to_string(spec).map_or(usize::MAX, |s| s.len()) > MAX_SPEC_BYTES {
        return Err(numbered(vec![(None, too_big())]));
    }
    if o.get("format").and_then(Value::as_str) != Some(FORMAT) {
        return Err(numbered(vec![(None, format!("The playbook needs \"format\": \"{FORMAT}\"."))]));
    }
    for k in o.keys().filter(|k| !TOP_KEYS.contains(&k.as_str())) {
        c.top(format!("The playbook has a key {} that {FORMAT} doesn't know. Known keys: {}.", q(k), TOP_KEYS.join(", ")));
    }
    // The second net, over the whole spec: wherever it hides, a playbook never says it sends,
    // spends, or is critical.
    refused_flags(spec, "", &mut c);

    let kind = match o.get("kind").and_then(Value::as_str) {
        Some(s) => {
            let k = Kind::parse(s);
            if k.is_none() {
                c.top(format!("\"kind\" {} is not a kwant Life kind. Kinds: {}.", q(s), KINDS.join(", ")));
            }
            k
        }
        None => {
            c.top(format!("The playbook needs a \"kind\": one of {}.", KINDS.join(", ")));
            None
        }
    };
    let version = match o.get("version").and_then(Value::as_u64) {
        Some(n) if (1..=u64::from(u32::MAX)).contains(&n) => Some(n as u32),
        _ => {
            c.top("\"version\" must be a whole number, 1 or more.".into());
            None
        }
    };
    let notice = check_notice(o.get("notice"), &mut c);
    let (steps, named) = check_steps(o.get("steps"), &mut c);
    let title = check_title(o.get("title"), &mut c);
    // every step with a good key counts here, even one with a problem of its own, so a bad
    // step gets one sentence, not one more for each line that names it
    let keys: Vec<&str> = named.iter().map(|(k, _)| k.as_str()).collect();
    let card = check_card(o.get("card"), &keys, &mut c);

    if !c.problems.is_empty() {
        return Err(numbered(c.problems));
    }
    match (kind, version, title, notice, card) {
        (Some(kind), Some(version), Some(title), Some(notice), Some(card)) => Ok(Playbook { kind, version, title, notice, steps, card }),
        // every None above pushed a problem
        _ => Err(numbered(vec![(None, "The playbook is incomplete.".into())])),
    }
}

#[derive(Default)]
struct Checker {
    problems: Vec<(Option<String>, String)>,
}

impl Checker {
    fn top(&mut self, m: String) {
        self.problems.push((None, m));
    }
    fn step(&mut self, key: &str, m: String) {
        self.problems.push((Some(key.to_string()), m));
    }
}

fn numbered(list: Vec<(Option<String>, String)>) -> Vec<Problem> {
    list.into_iter().enumerate().map(|(i, (step, message))| Problem { n: i + 1, step, message }).collect()
}

fn too_big() -> String {
    format!("The playbook is bigger than {} KB.", MAX_SPEC_BYTES / 1024)
}

/// A value quoted for a sentence, cut short so an attacker's 30 KB key doesn't fill the error.
fn q(s: &str) -> String {
    let cut: String = s.chars().take(40).collect();
    if cut.len() < s.len() {
        format!("\"{cut}…\"")
    } else {
        format!("\"{cut}\"")
    }
}

pub fn is_fact(p: &str) -> bool {
    FACTS.contains(&p)
}

/// `group.*`, where at least one fact starts with `group.`.
pub fn is_fact_group(p: &str) -> bool {
    p.strip_suffix('*').is_some_and(|g| g.ends_with('.') && g.len() > 1 && FACTS.iter().any(|f| f.starts_with(g)))
}

fn valid_step_key(k: &str) -> bool {
    !k.is_empty() && k.len() <= STEP_KEY_MAX && k.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
}

fn refused_flags(v: &Value, at: &str, c: &mut Checker) {
    match v {
        Value::Object(o) => {
            for (k, val) in o {
                let here = if at.is_empty() { k.clone() } else { format!("{at}.{k}") };
                if REFUSED_FLAGS.contains(&k.as_str()) && val.as_bool() == Some(true) {
                    c.top(format!("\"{k}\": true is refused (at {here}): a kwant Life playbook never sends or spends."));
                } else if k == "critical" {
                    c.top(format!("\"critical\" is refused (at {here}): only kwant itself decides what is urgent."));
                }
                refused_flags(val, &here, c);
            }
        }
        Value::Array(a) => {
            for (i, val) in a.iter().enumerate() {
                refused_flags(val, &format!("{at}[{i}]"), c);
            }
        }
        _ => {}
    }
}

fn check_notice(v: Option<&Value>, c: &mut Checker) -> Option<Notice> {
    let Some(o) = v.and_then(Value::as_object) else {
        c.top("The playbook needs a \"notice\" object with \"lead_days\".".into());
        return None;
    };
    for k in o.keys().filter(|k| !NOTICE_KEYS.contains(&k.as_str())) {
        c.top(format!("\"notice\" has a key {} it doesn't know. Known keys: {}.", q(k), NOTICE_KEYS.join(", ")));
    }
    let lead = match o.get("lead_days").and_then(Value::as_u64) {
        Some(n) if n <= MAX_LEAD_DAYS => Some(n as u32),
        _ => {
            c.top(format!("\"notice.lead_days\" must be a whole number from 0 to {MAX_LEAD_DAYS}."));
            None
        }
    };
    let ready = match o.get("ready_by_days") {
        None | Some(Value::Null) => Some(0),
        Some(v) => match (v.as_u64(), lead) {
            (Some(n), Some(l)) if n <= u64::from(l) => Some(n as u32),
            (Some(n), None) if n <= MAX_LEAD_DAYS => Some(n as u32),
            _ => {
                c.top("\"notice.ready_by_days\" must be a whole number no bigger than \"lead_days\".".into());
                None
            }
        },
    };
    let mut requires = Vec::new();
    match o.get("requires") {
        None | Some(Value::Null) => {}
        Some(Value::Array(a)) if a.len() <= MAX_REQUIRES => {
            for item in a {
                match item.as_str() {
                    Some(p) if is_fact(p) => requires.push(p.to_string()),
                    Some(p) => c.top(format!("\"notice.requires\" names {}, which is not a kwant Life fact.", q(p))),
                    None => c.top("\"notice.requires\" holds fact names, as text.".into()),
                }
            }
        }
        Some(_) => c.top(format!("\"notice.requires\" must be a list of at most {MAX_REQUIRES} fact names.")),
    }
    Some(Notice { lead_days: lead?, ready_by_days: ready?, requires })
}

fn check_title(v: Option<&Value>, c: &mut Checker) -> Option<String> {
    let Some(t) = v.and_then(Value::as_str).filter(|t| !t.trim().is_empty()) else {
        c.top("The playbook needs a \"title\".".into());
        return None;
    };
    let before = c.problems.len();
    check_line("\"title\"", t, c);
    (c.problems.len() == before).then(|| t.to_string())
}

/// A text line with `{fact.path}` placeholders: no HTML, no control characters, ≤ 140 chars.
fn check_line(what: &str, t: &str, c: &mut Checker) {
    if t.chars().count() > LINE_MAX {
        c.top(format!("{what} is at most {LINE_MAX} characters."));
    }
    if t.contains('<') || t.contains('>') || t.chars().any(char::is_control) {
        c.top(format!("{what} is plain text: no HTML and no control characters."));
    }
    let mut rest = t;
    while let Some(open) = rest.find(['{', '}']) {
        if rest.as_bytes()[open] == b'}' {
            c.top(format!("{what} has a \"}}\" with no \"{{\" before it."));
            return;
        }
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else {
            c.top(format!("{what} has a \"{{\" that is never closed."));
            return;
        };
        let name = &after[..close];
        if !is_fact(name) {
            c.top(format!("{what} uses {{{name}}}, which is not a kwant Life fact."));
        }
        rest = &after[close + 1..];
    }
}

fn check_card(v: Option<&Value>, keys: &[&str], c: &mut Checker) -> Option<Card> {
    let Some(o) = v.and_then(Value::as_object) else {
        c.top("The playbook needs a \"card\" object with \"icon\" and \"lines\".".into());
        return None;
    };
    for k in o.keys().filter(|k| !CARD_KEYS.contains(&k.as_str())) {
        c.top(format!("\"card\" has a key {} it doesn't know. Known keys: {}.", q(k), CARD_KEYS.join(", ")));
    }
    let icon = match o.get("icon").and_then(Value::as_str) {
        Some(i) if !i.is_empty() && i.chars().count() <= ICON_MAX && !i.contains(['<', '>']) && !i.chars().any(char::is_control) => Some(i.to_string()),
        _ => {
            c.top(format!("\"card.icon\" must be a short text of 1 to {ICON_MAX} characters, like an emoji."));
            None
        }
    };
    let mut lines = Vec::new();
    match o.get("lines").and_then(Value::as_array) {
        Some(a) if !a.is_empty() && a.len() <= MAX_STEPS => {
            let mut seen = HashSet::new();
            for item in a {
                match item.as_str() {
                    Some(k) if keys.contains(&k) => {
                        if seen.insert(k) {
                            lines.push(k.to_string());
                        } else {
                            c.top(format!("\"card.lines\" names step {} twice.", q(k)));
                        }
                    }
                    Some(k) => c.top(format!("\"card.lines\" names {}, which is not a step of this playbook.", q(k))),
                    None => c.top("\"card.lines\" holds step keys, as text.".into()),
                }
            }
        }
        _ => c.top(format!("\"card.lines\" must list 1 to {MAX_STEPS} step keys.")),
    }
    Some(Card { icon: icon?, lines })
}

/// The checked steps, and every (key, do) with a good, unique key in order: later steps and the
/// card may name a step that has a problem of its own without a second sentence about it.
fn check_steps(v: Option<&Value>, c: &mut Checker) -> (Vec<Step>, Vec<(String, String)>) {
    let Some(a) = v.and_then(Value::as_array).filter(|a| !a.is_empty() && a.len() <= MAX_STEPS) else {
        c.top(format!("\"steps\" must be a list of 1 to {MAX_STEPS} steps."));
        return (Vec::new(), Vec::new());
    };
    let mut out: Vec<Step> = Vec::new();
    let mut named: Vec<(String, String)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for (i, s) in a.iter().enumerate() {
        let Some(o) = s.as_object() else {
            c.top(format!("step {} must be an object.", i + 1));
            continue;
        };
        let key = match o.get("key").and_then(Value::as_str) {
            Some(k) if valid_step_key(k) => k.to_string(),
            other => {
                let shown = other.map(q).unwrap_or_else(|| "no key".into());
                c.top(format!("step {} has {shown}: a step \"key\" is 1 to {STEP_KEY_MAX} lowercase letters or _.", i + 1));
                continue;
            }
        };
        if !seen.insert(key.clone()) {
            c.step(&key, format!("step {} is there twice: each step key is used once.", q(&key)));
            continue;
        }
        let verb = o.get("do").and_then(Value::as_str).unwrap_or_default();
        if SEND_VERBS.contains(&verb) {
            if let Some((first, _)) = named.iter().find(|(_, v)| SEND_VERBS.contains(&v.as_str())) {
                c.step(&key, format!("step {}: a playbook has at most one step that sends, and {} already does", q(&key), q(first)));
                named.push((key, verb.to_string()));
                continue;
            }
        }
        if let Some(step) = check_step(&key, o, &named, c) {
            out.push(step);
        }
        named.push((key, o.get("do").and_then(Value::as_str).unwrap_or_default().to_string()));
    }
    (out, named)
}

/// The `do` check, with the allowlist passed in so the blocklist (the second net) is testable
/// on its own. `None` means the verb may be used.
fn check_do(key: &str, verb: &str, allowed: &[&str]) -> Option<String> {
    let k = q(key);
    if LATER_VERBS.contains(&verb) {
        return Some(format!("step {k}: \"{verb}\" comes in a later kwant"));
    }
    if !allowed.contains(&verb) {
        return Some(format!("step {k}: {} is not a kwant Life step", q(verb)));
    }
    if SEND_VERBS.contains(&verb) {
        // Allowed by name only; the step's mode and count are checked in `check_step`/`check_steps`
        return None;
    }
    let lower = verb.to_ascii_lowercase();
    if BLOCKED_WORDS.iter().any(|w| lower.contains(w)) {
        return Some(format!("step {k}: {} would send, pay or buy, and kwant Life never does", q(verb)));
    }
    None
}

/// The settings a verb takes on top of [`STEP_KEYS`].
fn verb_keys(verb: &str) -> &'static [&'static str] {
    match verb {
        "facts.check" => &["fact", "rule"],
        "data.route" => &["to", "arrive_before_min"],
        "data.nearby" => &["what", "near"],
        "maps.link" => &["to", "travel"],
        "gen.list" | "gen.note" | "draft.text" => &["template"],
        "reminder.arm" => &["at"],
        "pocket.create" => &["kit"],
        "email.send" => &["to", "template"],
        "calendar.invite" => &["guests"],
        _ => &[],
    }
}

fn check_step(key: &str, o: &Map<String, Value>, earlier: &[(String, String)], c: &mut Checker) -> Option<Step> {
    let k = q(key);
    let before = c.problems.len();
    let Some(verb) = o.get("do").and_then(Value::as_str) else {
        c.step(key, format!("step {k} needs a \"do\"."));
        return None;
    };
    let allowed: Vec<&str> = SAFE_VERBS.iter().chain(OUTWARD_VERBS.iter()).chain(SEND_VERBS.iter()).copied().collect();
    if let Some(m) = check_do(key, verb, &allowed) {
        c.step(key, m);
        return None;
    }
    let mode = match o.get("mode").and_then(Value::as_str) {
        Some("auto") => Some(Mode::Auto),
        Some("ask") => Some(Mode::Ask),
        _ => {
            c.step(key, format!("step {k}: \"mode\" must be \"auto\" or \"ask\"."));
            None
        }
    };
    if mode == Some(Mode::Auto) && SEND_VERBS.contains(&verb) {
        c.step(key, format!("step {k}: \"{verb}\" only goes out after the person taps Send, so it must be \"ask\""));
    }
    if mode == Some(Mode::Auto) && OUTWARD_VERBS.contains(&verb) {
        if verb == "pocket.create" {
            c.step(key, format!("step {k} reaches other people, so it must be \"ask\""));
        } else {
            c.step(key, format!("step {k}: \"{verb}\" only runs after the person's yes, so it must be \"ask\""));
        }
    }
    let extra = verb_keys(verb);
    for x in o.keys().filter(|x| !STEP_KEYS.contains(&x.as_str()) && !extra.contains(&x.as_str())) {
        let mut known: Vec<&str> = STEP_KEYS.to_vec();
        known.extend_from_slice(extra);
        c.step(key, format!("step {k}: {} is not a setting of \"{verb}\". It takes: {}.", q(x), known.join(", ")));
    }
    let is_earlier = |r: &str| earlier.iter().any(|(k, _)| k == r);

    // uses: facts, fact groups and earlier steps
    let mut uses = Vec::new();
    match o.get("uses") {
        None | Some(Value::Null) => {}
        Some(Value::Array(a)) if a.len() <= MAX_USES => {
            for item in a {
                match item.as_str() {
                    Some(r) if is_fact(r) || is_fact_group(r) || is_earlier(r) => uses.push(r.to_string()),
                    Some(r) => c.step(key, format!("step {k}: \"uses\" names {}, which is not a kwant Life fact or an earlier step.", q(r))),
                    None => c.step(key, format!("step {k}: \"uses\" holds names, as text.")),
                }
            }
        }
        Some(_) => c.step(key, format!("step {k}: \"uses\" must be a list of at most {MAX_USES} names.")),
    }
    if verb == "facts.show" && !o.get("uses").and_then(Value::as_array).is_some_and(|a| !a.is_empty()) {
        c.step(key, format!("step {k}: \"facts.show\" needs \"uses\": the facts it shows."));
    }

    let when = match o.get("when") {
        None | Some(Value::Null) => None,
        Some(Value::Object(w)) => {
            for x in w.keys().filter(|x| !WHEN_KEYS.contains(&x.as_str())) {
                c.step(key, format!("step {k}: \"when\" only takes days_before_lte, not {}.", q(x)));
            }
            match w.get("days_before_lte").and_then(Value::as_u64) {
                Some(n) if n <= DAYS_BEFORE_MAX => Some(When { days_before_lte: n as u32 }),
                _ => {
                    c.step(key, format!("step {k}: \"when.days_before_lte\" must be a whole number from 0 to {DAYS_BEFORE_MAX}."));
                    None
                }
            }
        }
        Some(_) => {
            c.step(key, format!("step {k}: \"when\" must be an object like {{\"days_before_lte\": 14}}."));
            None
        }
    };

    let cond = match o.get("if") {
        None | Some(Value::Null) => None,
        Some(v) => match v.as_str().filter(|s| s.len() <= IF_MAX).map(|s| parse_cond(s, earlier)) {
            Some(Ok(cond)) => Some(cond),
            Some(Err(why)) => {
                c.step(key, format!("step {k}: \"if\" {why}"));
                None
            }
            None => {
                c.step(key, format!("step {k}: \"if\" must be a short text like \"people_count >= 2\"."));
                None
            }
        },
    };

    let text = |name: &str| o.get(name).and_then(Value::as_str);
    let mut need = |name: &str, ok: bool, what: &str| {
        if !ok {
            c.step(key, format!("step {k}: \"{verb}\" needs \"{name}\": {what}."));
        }
    };
    let one_of = |name: &str, list: &[&str]| text(name).filter(|v| list.contains(v)).map(str::to_string);
    let fact = |name: &str| text(name).filter(|v| is_fact(v)).map(str::to_string);

    let verb = match verb {
        "facts.show" => Some(Verb::FactsShow),
        "facts.check" => {
            let f = fact("fact");
            need("fact", f.is_some(), "a kwant Life fact");
            let r = one_of("rule", &CHECK_RULES);
            need("rule", r.is_some(), &format!("one of {}", CHECK_RULES.join(", ")));
            Some(Verb::FactsCheck { fact: f.unwrap_or_default(), rule: r.unwrap_or_default() })
        }
        "data.weather" => Some(Verb::DataWeather),
        "data.route" => {
            let to = fact("to");
            need("to", to.is_some(), "the kwant Life fact it goes to");
            let arrive = match o.get("arrive_before_min") {
                None | Some(Value::Null) => None,
                Some(v) => {
                    let n = v.as_u64().filter(|n| *n <= ARRIVE_BEFORE_MAX);
                    need("arrive_before_min", n.is_some(), &format!("a whole number of minutes from 0 to {ARRIVE_BEFORE_MAX}"));
                    n.map(|n| n as u32)
                }
            };
            Some(Verb::DataRoute { to: to.unwrap_or_default(), arrive_before_min: arrive })
        }
        "data.nearby" => {
            let what = one_of("what", &NEARBY);
            need("what", what.is_some(), &format!("one of {}", NEARBY.join(", ")));
            let near = match o.get("near") {
                None | Some(Value::Null) => None,
                Some(_) => {
                    let n = fact("near");
                    need("near", n.is_some(), "a kwant Life fact (a place)");
                    n
                }
            };
            Some(Verb::DataNearby { what: what.unwrap_or_default(), near })
        }
        "maps.link" => {
            let to = fact("to");
            need("to", to.is_some(), "the kwant Life fact it goes to");
            let travel = match o.get("travel") {
                None | Some(Value::Null) => Some("driving".to_string()),
                Some(_) => {
                    let t = one_of("travel", &TRAVEL);
                    need("travel", t.is_some(), &format!("one of {}", TRAVEL.join(", ")));
                    t
                }
            };
            Some(Verb::MapsLink { to: to.unwrap_or_default(), travel: travel.unwrap_or_default() })
        }
        "gen.list" | "gen.note" | "draft.text" => {
            let t = one_of("template", &TEMPLATES);
            need("template", t.is_some(), &format!("one of {}", TEMPLATES.join(", ")));
            let template = t.unwrap_or_default();
            Some(match verb {
                "gen.list" => Verb::GenList { template },
                "gen.note" => Verb::GenNote { template },
                _ => Verb::DraftText { template },
            })
        }
        "calendar.add" => Some(Verb::CalendarAdd),
        "reminder.arm" => {
            let mut at = Vec::new();
            let mut ok = false;
            if let Some(a) = o.get("at").and_then(Value::as_array).filter(|a| !a.is_empty() && a.len() <= MAX_AT) {
                ok = true;
                for item in a {
                    match item.as_str() {
                        Some(r) if is_fact(r) || is_earlier(r) => at.push(r.to_string()),
                        _ => ok = false,
                    }
                }
            }
            need("at", ok, &format!("1 to {MAX_AT} kwant Life facts or earlier steps that give a time"));
            Some(Verb::ReminderArm { at })
        }
        "pocket.create" => {
            let kit = one_of("kit", &POCKET_KITS);
            need("kit", kit.is_some(), &format!("one of {}", POCKET_KITS.join(", ")));
            Some(Verb::PocketCreate { kit: kit.unwrap_or_default() })
        }
        "email.send" => {
            let to = one_of("to", &SEND_TO);
            need("to", to.is_some(), &format!("one of {}", SEND_TO.join(", ")));
            let t = one_of("template", &TEMPLATES);
            need("template", t.is_some(), &format!("one of {}", TEMPLATES.join(", ")));
            Some(Verb::EmailSend { to: to.unwrap_or_default(), template: t.unwrap_or_default() })
        }
        "calendar.invite" => {
            let guests = match o.get("guests") {
                None | Some(Value::Null) => None,
                Some(_) => {
                    let g = fact("guests");
                    need("guests", g.is_some(), "the kwant Life fact that names the guests");
                    g
                }
            };
            Some(Verb::CalendarInvite { guests })
        }
        _ => None,
    };

    if c.problems.len() != before {
        return None;
    }
    Some(Step { key: key.to_string(), mode: mode?, verb: verb?, uses, when, cond })
}

/// `<fact> exists`, `<fact> >= n` (also `<=`, `==`), or `<earlier facts.check step> flagged`.
fn parse_cond(s: &str, earlier: &[(String, String)]) -> Result<Cond, String> {
    let parts: Vec<&str> = s.split_whitespace().collect();
    match parts.as_slice() {
        [f, "exists"] if is_fact(f) => Ok(Cond::Exists { fact: f.to_string() }),
        [st, "flagged"] => match earlier.iter().find(|(k, _)| k == st) {
            Some((_, verb)) if verb == "facts.check" => Ok(Cond::Flagged { step: st.to_string() }),
            _ => Err(format!("can only say \"flagged\" of an earlier facts.check step, and {} isn't one.", q(st))),
        },
        [f, op, n] if is_fact(f) => {
            let op = match *op {
                ">=" => Op::Ge,
                "<=" => Op::Le,
                "==" => Op::Eq,
                _ => return Err(format!("compares with >=, <= or ==, not {}.", q(op))),
            };
            match n.parse::<u64>() {
                Ok(n) if n <= IF_NUMBER_MAX => Ok(Cond::Compare { fact: f.to_string(), op, n: n as u32 }),
                _ => Err(format!("compares with a whole number from 0 to {IF_NUMBER_MAX}.")),
            }
        }
        [f, ..] if !is_fact(f) && !earlier.iter().any(|(k, _)| k == f) => Err(format!("names {}, which is not a kwant Life fact.", q(f))),
        _ => Err("must be \"<fact> exists\", \"<fact> >= <n>\" or \"<check step> flagged\".".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn no_allowed_verb_holds_a_blocked_word() {
        for v in SAFE_VERBS.iter().chain(OUTWARD_VERBS.iter()) {
            assert!(check_do("k", v, &[v]).is_none(), "{v} trips the blocklist");
        }
    }

    #[test]
    fn the_blocklist_catches_a_verb_the_allowlist_let_through() {
        // the second net: if someone ever adds a paying verb to the allowlist, it is still refused
        for v in ["wallet.pay", "ticket.book", "shop.order", "mail.send", "bank.transfer", "store.buy", "app.purchase"] {
            let m = check_do("x", v, &[v]).unwrap_or_default();
            assert_eq!(m, format!("step \"x\": \"{v}\" would send, pay or buy, and kwant Life never does"));
        }
    }

    #[test]
    fn every_builtin_is_valid_and_counts_its_after_yes() {
        assert_eq!(builtins().len(), BUILTIN_SOURCES.len());
        let trip = builtin(Kind::Trip).expect("trip");
        let a = trip.after_yes(&[]);
        assert_eq!((a.calendar, a.reminders, a.pockets, a.drafts, a.sends, a.spends), (1, 2, 1, 1, 1, 0));
        assert_eq!(trip.after_yes(&["split"]).pockets, 0);
        assert_eq!(trip.after_yes(&["invite"]).sends, 0);
        for p in builtins() {
            assert!(p.auto_steps().all(|s| !s.verb.outward()), "{:?} has an outward auto step", p.kind);
        }
    }

    #[test]
    fn a_fact_group_needs_a_real_group() {
        assert!(is_fact_group("flight.*"));
        assert!(is_fact_group("flight.out.*"));
        assert!(!is_fact_group("*"));
        assert!(!is_fact_group(".*"));
        assert!(!is_fact_group("wallet.*"));
    }

    #[test]
    fn a_hidden_spends_flag_is_refused_anywhere() {
        let mut v: Value = serde_json::from_str(BUILTIN_SOURCES[0].1).unwrap();
        v["notice"]["x"] = json!({"deep": [{"spends": true}]});
        let errs = validate(&v).unwrap_err();
        assert!(errs.iter().any(|p| p.message.starts_with("\"spends\": true is refused (at notice.x.deep[0].spends)")), "{errs:?}");
    }
}
