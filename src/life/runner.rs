//! The prep runner (spec §4, slice S7): it prepares a Moment, and after the person's yes it does
//! the after-yes steps, writes a receipt for each, and undoes them on request.
//!
//! - **Prepare** (`preparing`): every `auto` step runs here in the server, with no bot turn per
//!   step. `facts.*` read the Moment's sourced facts, `data.*` ask [`LifeData`] (S8), `gen.*` and
//!   `draft.text` make one no-tools call through [`LifeReader`] (S5). `ask` steps are prepared as
//!   far as they can be without touching anything (the draft text, a line saying what the yes will
//!   do). A step is `ready` only when its typed check passes; otherwise it is `failed` and its card
//!   line says what kwant couldn't do. It never shows a guess.
//! - **After the yes** (`accepted → doing → done`): the `ask` steps the person kept run in order.
//!   Before each one the runner re-reads the Moment, and stops if the yes no longer stands (a fact
//!   changed and cleared it). SQLite refuses an `ask` step reaching `doing`/`done` without the yes
//!   as well (S1's triggers), so this check is the second guard, not the only one.
//! - **Receipts and Undo**: each after-yes effect writes one `life_receipts` row. Undo reverses
//!   one; Undo all reverses every undoable one, newest first.
//!
//! `bot.task` has no hook here: the v1 playbook checker refuses it (Lin review R5b.2).
//! The prepare loop ([`super::prepare`]) calls [`prepare_due`] for what comes due, and only for
//! spaces with Life on; the accept and Send routes run [`after_yes`]. The loop also starts the
//! after-yes steps of a yes whose steps never ran ([`resume_yes`]), and asks again for a drive
//! time that couldn't be looked up ([`fill_drive`]).

use super::change;
use super::deps::{Ask, Asked, DataAnswer, DataAsk, Deps, GenItem, GenShape, ReadError, ReadOutput, ReadRequest, Started, PASSING};
use super::event_ics::{self, IcsEvent};
use super::fact_names::facts_of;
use super::moments::{Event, State};
use super::playbook::{self, Cond, Kind, Mode, Op, Playbook, Step, Verb};
use super::send;
use crate::db::life::{LifeFact, LifeMoment};
use crate::db::life_change::ChangeWords;
use crate::db::life_sends::{Drafted, NewSend};
use crate::db::life_runner::{LateLine, LateReminder, LifeStep};
use crate::db::spaces::SpaceId;
use crate::db::{Database, DbError};
use chrono::{DateTime, Datelike, Duration, Months, NaiveDate, NaiveTime, Utc, Weekday};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

/// Every failed step's card line starts with this (spec §1.3: "I couldn't …", never a guess).
pub const COULDNT: &str = "I couldn't";
/// The rest of that line for an after-yes step whose card changed while it ran.
const YES_ENDED: &str = "finish this: a detail changed after your yes. Check the card.";
/// §7: the card's words when the space turned map and weather lookups off.
pub const GEO_OFF: &str = "Maps lookups are off";
/// §4: at most this many Life model calls in flight, server-wide.
pub const MODEL_CALLS: usize = 2;
/// A step result bigger than this is refused (a provider answer the card can't use).
pub const RESULT_MAX: usize = 16 * 1024;
/// Items a `gen.list` keeps.
pub const LIST_MAX: usize = 20;
const ITEM_MAX: usize = 200;
const TEXT_MAX: usize = 2_000;
/// A lookup this fresh is kept when a pass starts again; an older one is asked for again.
const KEEP_LOOKUP_MIN: i64 = 60;
/// Minutes before an appointment the drive aims to arrive, when the playbook doesn't say.
pub const ARRIVE_BUFFER_MIN: u32 = 10;
/// S5's Unavailable ladder (Lin's contract: the runner owns it): 1 min, then 10 min, then hourly.
pub const UNAVAILABLE_LADDER_MIN: [i64; 3] = [1, 10, 60];
/// Who gave the yes, as S1 stores it. Kept off any `accepted_by` line: S1's source test allows
/// exactly one line in `src/` that writes the person's yes, `life_accept`.
const PERSON: &str = "person";
/// The words the receipt of a downloaded calendar file carries (missions' wording).
pub const NOT_UNDONE: &str = crate::server::missions::checkpoints::NOT_UNDONE;

#[derive(Debug)]
pub enum RunError {
    Db(DbError),
}

impl From<DbError> for RunError {
    fn from(e: DbError) -> Self {
        RunError::Db(e)
    }
}

impl From<sqlx::Error> for RunError {
    fn from(e: sqlx::Error) -> Self {
        RunError::Db(DbError::from(e))
    }
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RunError::Db(e) => write!(f, "kwant Life runner: {e}"),
        }
    }
}

/// What [`prepare`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Prepared {
    /// The playbook's lead time isn't reached yet.
    NotDue,
    /// The playbook needs these facts before it starts (`notice.requires`).
    NeedsFacts(Vec<String>),
    /// The Moment isn't being prepared (snoozed, accepted, gone, …).
    NotPreparing(State),
    /// No valid playbook for the Moment's kind.
    NoPlaybook,
    /// Another pass holds this Moment.
    Busy,
    Missing,
    /// Life was switched off, before the pass or in the middle of it: nothing more ran.
    Stopped,
    /// Every step settled; the Moment is `ready`.
    Ready { ready: usize, failed: usize },
}

/// What [`after_yes`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AfterYes {
    /// No yes to act on: nothing ran.
    NotAccepted(State),
    Busy,
    Missing,
    /// The yes stopped standing part way (a fact changed): nothing more ran.
    Stopped,
    /// `waiting`: send steps left `doing` while their send is held or going out (§5.7.10);
    /// the worker moves them on, and the Moment stays `doing` until then.
    Done { done: usize, failed: usize, waiting: usize },
}

/// What [`finish_if_settled`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Settled {
    /// `AfterYesFinished`: the Moment is `done`.
    Finished,
    /// A send is live (`draft`, `held` or `sending`) or a step is `doing`: the Moment stays.
    Waiting,
    /// The Moment couldn't finish (it isn't `doing` any more).
    Refused,
}

/// What one Undo did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Undo {
    Undone,
    AlreadyUndone,
    /// kwant can't reverse it; the sentence says why.
    NotUndoable(String),
    /// A newer change touched the same thing (409).
    Newer,
    /// The reversal itself failed; nothing was marked undone.
    Failed(String),
    Missing,
}

/// How long [`Lease::wait`] waits. A card that can be said yes to is only held for moments: one
/// that is really being prepared refuses the yes.
const LEASE_WAIT: std::time::Duration = std::time::Duration::from_secs(10);
const LEASE_LOOK: std::time::Duration = std::time::Duration::from_millis(25);

/// One pass per Moment at a time (§4, the missions runner's lease, in memory: one server).
struct Lease(String);

impl Lease {
    fn take(space: &SpaceId, id: &str) -> Option<Lease> {
        let key = format!("{}/{id}", space.as_str());
        let mut held = leases().lock().unwrap_or_else(|p| p.into_inner());
        // Built only when taken: a Lease that drops removes the key, so a refused one must not exist
        if held.insert(key.clone()) {
            Some(Lease(key))
        } else {
            None
        }
    }

    /// [`Lease::take`], once whoever has it is done. `None`: still taken after [`LEASE_WAIT`].
    async fn wait(space: &SpaceId, id: &str) -> Option<Lease> {
        let began = std::time::Instant::now();
        loop {
            if let Some(lease) = Lease::take(space, id) {
                return Some(lease);
            }
            if began.elapsed() >= LEASE_WAIT {
                return None;
            }
            tokio::time::sleep(LEASE_LOOK).await;
        }
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        leases().lock().unwrap_or_else(|p| p.into_inner()).remove(&self.0);
    }
}

fn leases() -> &'static Mutex<HashSet<String>> {
    static L: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    L.get_or_init(Default::default)
}

/// `now`, plus the time since `began`: a wait or a lookup may have come in between.
fn later(now: DateTime<Utc>, began: std::time::Instant) -> DateTime<Utc> {
    now + Duration::from_std(began.elapsed()).unwrap_or_else(|_| Duration::zero())
}

/// Tests only: holds a prepare pass at a named point, so a test can say yes exactly there. Never
/// in a release build: the feature is on only for the test builds.
#[cfg(feature = "test-seams")]
pub mod hold {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex, OnceLock};
    use tokio::sync::Semaphore;

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum At {
        /// The pass has the Moment's lease and hasn't looked at the card yet.
        Taken,
        /// The card is ready again, and the pass still has the lease.
        Settled,
    }

    struct Gate {
        reached: Semaphore,
        go: Semaphore,
    }

    /// One hold, for the next pass that gets there. Dropping it lets the pass go on.
    pub struct Held(Arc<Gate>);

    type Gates = Mutex<HashMap<(String, At), Arc<Gate>>>;

    fn gates() -> &'static Gates {
        static G: OnceLock<Gates> = OnceLock::new();
        G.get_or_init(Default::default)
    }

    /// Holds the next pass over Moment `id` at `at`.
    pub fn next(id: &str, at: At) -> Held {
        let gate = Arc::new(Gate { reached: Semaphore::new(0), go: Semaphore::new(0) });
        gates().lock().unwrap_or_else(|p| p.into_inner()).insert((id.to_string(), at), gate.clone());
        Held(gate)
    }

    impl Held {
        /// Returns once a pass is held here.
        pub async fn reached(&self) {
            if let Ok(permit) = self.0.reached.acquire().await {
                permit.forget();
            }
        }

        pub fn go(self) {}
    }

    impl Drop for Held {
        fn drop(&mut self) {
            self.0.go.add_permits(1);
        }
    }

    pub(super) async fn here(id: &str, at: At) {
        let gate = gates().lock().unwrap_or_else(|p| p.into_inner()).remove(&(id.to_string(), at));
        if let Some(gate) = gate {
            gate.reached.add_permits(1);
            let _go = gate.go.acquire().await;
        }
    }
}

fn model_gate() -> &'static tokio::sync::Semaphore {
    static G: OnceLock<tokio::sync::Semaphore> = OnceLock::new();
    G.get_or_init(|| tokio::sync::Semaphore::new(MODEL_CALLS))
}

/// The checked playbook for a Moment (the built-in of its kind).
pub fn playbook_for(m: &LifeMoment) -> Option<&'static Playbook> {
    playbook::builtin(Kind::parse(&m.playbook).or_else(|| Kind::parse(&m.kind))?)
}

fn clip(s: &str, max: usize) -> String {
    crate::mail::safety::clean_text(s).trim().chars().take(max).collect()
}

/// A date at the start of a fact value ("2027-08-01", "2027-08-01T09:00:00Z").
fn fact_date(v: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(v.get(..10)?, "%Y-%m-%d").ok()
}

fn fact_instant(v: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(v.trim()).ok().map(|d| d.with_timezone(&Utc))
}

/// A sourced fact nobody disputes: the only kind kwant works something out from.
pub fn known_fact<'a>(facts: &'a [LifeFact], key: &str) -> Option<&'a str> {
    facts.iter().find(|f| f.key == key && (!f.uncertain || f.confirmed)).map(|f| f.value.as_str())
}

/// What a `data.route` step has to be on time for: the departure of the leg it drives to
/// (`flight.out.departure_airport` → `flight.out.departure`), else the Moment's start. A trip's
/// start is its earliest booking, so it isn't always the flight.
pub fn route_start(m: &LifeMoment, facts: &[LifeFact], to: &str) -> DateTime<Utc> {
    let leg = to.rsplit_once('.').map(|(group, _)| group).unwrap_or("");
    known_fact(facts, &format!("{leg}.departure")).and_then(fact_instant).unwrap_or(m.starts_at)
}

/// When a `data.route` step wants the person there.
fn arrive_by(m: &LifeMoment, facts: &[LifeFact], to: &str, before_min: Option<u32>) -> DateTime<Utc> {
    route_start(m, facts, to) - Duration::minutes(i64::from(before_min.unwrap_or(ARRIVE_BUFFER_MIN)))
}

/// What a step can see: the Moment, its sourced facts, and the results of earlier steps.
struct Ctx<'a> {
    m: &'a LifeMoment,
    facts: Vec<LifeFact>,
    results: HashMap<String, Value>,
    now: DateTime<Utc>,
    /// Who started this pass, for the reader's daily budget (S5 `Started`).
    started: Started,
    /// The prepare loop's pass ([`prepare_due`]): it stops when Life is switched off.
    due: bool,
    /// What the person asked to change on this card, oldest first ([`change::words`]).
    words: Vec<String>,
    /// The text of the step being written as the card has it now. Only with `words`.
    old: Option<String>,
}

/// One pass over a Moment's steps.
struct Pass {
    now: DateTime<Utc>,
    began: std::time::Instant,
    started: Started,
    /// The prepare loop's: it stops when Life is switched off, keeps the steps an earlier pass
    /// finished, and tries a failed model step again at its time.
    due: bool,
}

impl Pass {
    fn new(now: DateTime<Utc>, started: Started, due: bool) -> Self {
        Pass { now, began: std::time::Instant::now(), started, due }
    }

    /// The time now. The loop's pass may wait minutes for a model, and a lookup after that must
    /// not look as if it came from the future.
    fn at(&self) -> DateTime<Utc> {
        if self.due {
            later(self.now, self.began)
        } else {
            self.now
        }
    }
}

impl<'a> Ctx<'a> {
    fn of(m: &'a LifeMoment, facts: Vec<LifeFact>, now: DateTime<Utc>, started: Started) -> Self {
        Ctx { m, facts, results: HashMap::new(), now, started, due: false, words: vec![], old: None }
    }
}

impl Ctx<'_> {
    /// A fact's value for computing with: the Moment's own dates, or a sourced fact nobody
    /// disputes. An uncertain fact is shown on the card but never used to work something out.
    fn fact(&self, key: &str) -> Option<String> {
        let m = self.m;
        let stored = || known_fact(&self.facts, key).map(String::from);
        match key {
            "start" => Some(m.starts_at.to_rfc3339()),
            "end" => m.ends_at.map(|e| e.to_rfc3339()),
            "dates" => Some(match m.ends_at {
                Some(e) if e.date_naive() != m.starts_at.date_naive() => format!("{} – {}", m.starts_at.date_naive(), e.date_naive()),
                _ => m.starts_at.date_naive().to_string(),
            }),
            "nights" => m.ends_at.map(|e| (e.date_naive() - m.starts_at.date_naive()).num_days().max(0).to_string()),
            "people_count" => stored().or_else(|| {
                self.facts
                    .iter()
                    .find(|f| f.key == "people" && !f.uncertain)
                    .map(|f| f.value.split(',').filter(|p| !p.trim().is_empty()).count().to_string())
            }),
            // A People or contacts birthday stores its person as `person` (G1d); the playbooks
            // name it `person.name`
            "person.name" => stored().or_else(|| known_fact(&self.facts, "person").map(String::from)),
            _ => stored(),
        }
    }

    /// The sourced facts a `uses` entry names (`flight.*` takes the whole group).
    fn matching(&self, pattern: &str) -> Vec<&LifeFact> {
        match pattern.strip_suffix('*') {
            Some(prefix) => self.facts.iter().filter(|f| f.key.starts_with(prefix)).collect(),
            None => self.facts.iter().filter(|f| f.key == pattern).collect(),
        }
    }

    /// Whole days until the Moment starts (rounded up), never below 0.
    fn days_before(&self) -> i64 {
        let secs = (self.m.starts_at - self.now).num_seconds().max(0);
        (secs + 86_399) / 86_400
    }

    /// The person's own words a generated item may quote: every fact's source text.
    fn source_text(&self) -> String {
        // One stored fact can be here under two names (`fact_names`): its words count once
        let mut seen = HashSet::new();
        self.facts.iter().filter(|f| seen.insert(f.id.as_str())).map(|f| format!("{}\n{}", f.quote, f.value)).collect::<Vec<_>>().join("\n")
    }

    fn local_date(&self, at: DateTime<Utc>) -> NaiveDate {
        crate::routines::local_date(&self.m.tz, at).ok().flatten().unwrap_or(at.date_naive())
    }
}

/// `when` and `if` (§3.3 rule 8). A step that isn't due has no row.
fn due(step: &Step, ctx: &Ctx) -> bool {
    if let Some(w) = step.when {
        if ctx.days_before() > i64::from(w.days_before_lte) {
            return false;
        }
    }
    match &step.cond {
        None => true,
        Some(Cond::Exists { fact }) => ctx.fact(fact).is_some_and(|v| !v.trim().is_empty()),
        Some(Cond::Compare { fact, op, n }) => match ctx.fact(fact).and_then(|v| v.trim().parse::<u32>().ok()) {
            Some(v) => match op {
                Op::Ge => v >= *n,
                Op::Le => v <= *n,
                Op::Eq => v == *n,
            },
            None => false,
        },
        Some(Cond::Flagged { step }) => ctx.results.get(step).and_then(|r| r.get("flagged")).and_then(Value::as_bool) == Some(true),
    }
}

/// One step's outcome: `ready` with a result, or `failed` with the card's "I couldn't" line.
#[derive(Debug, Clone, PartialEq)]
struct Outcome {
    ok: bool,
    result: Option<Value>,
    error: Option<String>,
    /// Model and drive steps only: what a failure means for the next pass.
    retry: Retry,
}

/// When a failed `gen.*` or drive step may ask again (at the same Moment version).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Retry {
    /// Neither a model nor a drive step, or it worked: no retry row.
    Clear,
    /// Not again until a fact changes (a checked answer failed, too long, no reader, spend stop,
    /// a place the map doesn't know).
    Never,
    /// The reader said when.
    At(DateTime<Utc>),
    /// The reader or the map was unreachable: the runner's 1 min, 10 min, 1 h ladder.
    Ladder,
}

impl Outcome {
    fn ready(result: Value) -> Self {
        Outcome { ok: true, result: Some(result), error: None, retry: Retry::Clear }
    }
    fn couldnt(what: impl std::fmt::Display) -> Self {
        Outcome { ok: false, result: None, error: Some(format!("{COULDNT} {what}")), retry: Retry::Clear }
    }
    fn retry(mut self, retry: Retry) -> Self {
        self.retry = retry;
        self
    }
}

/// The ladder step after `attempts` unreachable calls in a row (1-based), capped at an hour.
pub fn unavailable_wait(attempts: i64) -> Duration {
    let i = usize::try_from(attempts.max(1) - 1).unwrap_or(usize::MAX).min(UNAVAILABLE_LADDER_MIN.len() - 1);
    Duration::minutes(UNAVAILABLE_LADDER_MIN[i])
}

fn is_gen(verb: &Verb) -> bool {
    matches!(verb, Verb::GenList { .. } | Verb::GenNote { .. } | Verb::DraftText { .. } | Verb::EmailSend { .. })
}

fn is_drive(verb: &Verb) -> bool {
    matches!(verb, Verb::DataRoute { .. })
}

fn thing(verb: &Verb) -> &'static str {
    match verb {
        Verb::GenList { .. } => "make the list",
        Verb::GenNote { .. } => "write the note",
        _ => "write the draft",
    }
}

/// §4 data check: a non-empty answer, not older than its TTL.
fn check_data(ask: &DataAsk, a: &DataAnswer, now: DateTime<Utc>) -> Result<(), String> {
    let empty = match &a.value {
        Value::Null => true,
        Value::Object(o) => o.is_empty(),
        Value::Array(v) => v.is_empty(),
        Value::String(s) => s.trim().is_empty(),
        _ => false,
    };
    if empty {
        return Err(format!("get {}: the service gave no answer.", ask.what()));
    }
    if a.ttl_secs <= 0 || a.fetched_at + Duration::seconds(a.ttl_secs) < now || a.fetched_at > now + Duration::minutes(5) {
        return Err(format!("get {}: the answer I have is out of date.", ask.what()));
    }
    Ok(())
}

async fn run_data(deps: &Deps, space: &SpaceId, ask: DataAsk, geo_on: bool, now: DateTime<Utc>, extra: Value) -> Outcome {
    if !geo_on {
        return Outcome::couldnt(format!("get {}: {GEO_OFF}.", ask.what()));
    }
    let drive = matches!(ask, DataAsk::Route { .. });
    let answer = match deps.data.fetch(space, &ask).await {
        Ok(a) => a,
        Err(e) => {
            let retry = match drive {
                true if PASSING.contains(&e.as_str()) => Retry::Ladder,
                true => Retry::Never,
                false => Retry::Clear,
            };
            return Outcome::couldnt(format!("get {}: {}.", ask.what(), clip(&e, 160).trim_end_matches('.'))).retry(retry);
        }
    };
    if let Err(e) = check_data(&ask, &answer, now) {
        return Outcome::couldnt(e).retry(if drive { Retry::Ladder } else { Retry::Clear });
    }
    let mut result = json!({"type": "data", "value": answer.value, "fetched_at": answer.fetched_at});
    if let Some(credit) = answer.credit.as_deref().map(|c| clip(c, 120)).filter(|c| !c.is_empty()) {
        result["note"] = json!(credit);
    }
    if let (Value::Object(r), Value::Object(x)) = (&mut result, extra) {
        r.extend(x);
    }
    Outcome::ready(result)
}

fn shape_of(verb: &Verb) -> GenShape {
    match verb {
        Verb::GenList { .. } => GenShape::List,
        Verb::GenNote { .. } => GenShape::Note,
        _ => GenShape::Draft,
    }
}

/// §3.2/§4 gen check, again here: the reader's own check is never proof. A list item that
/// claims a fact quotes the person's own words word for word, or it is dropped; ideas are kept
/// and marked, and never become facts. A note or draft is exactly one idea item, or it fails.
fn check_gen(shape: GenShape, items: &[GenItem], source: &str) -> Result<Value, String> {
    if shape == GenShape::List {
        let mut kept = Vec::new();
        for item in items.iter().take(LIST_MAX * 2) {
            let text = clip(&item.text, ITEM_MAX);
            if text.is_empty() {
                continue;
            }
            let quote = item.quote.as_deref().map(|q| clip(q, 500)).filter(|q| !q.is_empty());
            match (&quote, item.idea) {
                (Some(q), _) if crate::zombie::quote_in(source, q) => kept.push(json!({"text": text, "quote": q, "idea": item.idea})),
                (None, true) => kept.push(json!({"text": text, "idea": true})),
                // A fact with no quote, or a quote that isn't in what the person said: dropped
                _ => {}
            }
            if kept.len() == LIST_MAX {
                break;
            }
        }
        if kept.is_empty() {
            return Err("nothing it wrote could be checked against what you told kwant.".into());
        }
        return Ok(json!({"type": "steps", "items": kept}));
    }
    let [only] = items else {
        return Err(format!("it gave {} answers instead of one.", items.len()));
    };
    if !only.idea {
        return Err("the answer wasn't marked as kwant's suggestion.".into());
    }
    let text = clip(&only.text, TEXT_MAX);
    match (shape, text.is_empty()) {
        (_, true) => Err("the answer was empty.".into()),
        (GenShape::Draft, false) => Ok(json!({"type": "draft", "text": text, "sent": false, "idea": true})),
        (_, false) => Ok(json!({"type": "note", "text": text, "idea": true})),
    }
}

/// What a reader error means for the next pass (Lin's contract: `retry_at` None = no retry).
fn retry_for(e: &ReadError, now: DateTime<Utc>) -> Retry {
    match (e, e.retry_at(now)) {
        (ReadError::Unavailable, _) => Retry::Ladder,
        (_, Some(at)) => Retry::At(at),
        (_, None) => Retry::Never,
    }
}

/// The card's line for a reader error: the reader's own sentence, always "I couldn't …".
fn reader_line(e: &ReadError) -> String {
    let line = clip(&e.line(), 200);
    match line.strip_prefix(COULDNT) {
        Some(rest) if !rest.trim().is_empty() => rest.trim_start().to_string(),
        _ => format!("write this: {}", line.trim_end_matches('.')),
    }
}

async fn run_gen(deps: &Deps, space: &SpaceId, step: &Step, template: &str, ctx: &Ctx<'_>) -> Outcome {
    let facts: BTreeMap<String, String> = step
        .uses
        .iter()
        .flat_map(|u| match u.strip_suffix('*') {
            Some(_) => ctx.matching(u).into_iter().filter(|f| !f.uncertain || f.confirmed).map(|f| (f.key.clone(), f.value.clone())).collect::<Vec<_>>(),
            // A fact, or an earlier step's checked result (`packing` uses `weather`)
            None => ctx
                .fact(u)
                .or_else(|| ctx.results.get(u).filter(|r| !r.is_null()).map(|r| clip(&r.to_string(), 1_000)))
                .map(|v| vec![(u.clone(), v)])
                .unwrap_or_default(),
        })
        .collect();
    let shape = shape_of(&step.verb);
    let req = ReadRequest {
        space_id: space.as_str().to_string(),
        started: ctx.started,
        ask: Ask::Gen { shape, template: template.to_string() },
        text: ctx.source_text(),
        facts,
        asked: Asked { words: ctx.words.clone(), draft: ctx.old.clone() },
    };
    let answer = {
        let _permit = model_gate().acquire().await;
        deps.reader.read(&req).await
    };
    match answer {
        Ok(ReadOutput::Items(items)) => match check_gen(shape, &items, &req.text) {
            Ok(result) => Outcome::ready(result),
            Err(why) => Outcome::couldnt(format!("{}: {why}", thing(&step.verb))).retry(Retry::Never),
        },
        Ok(ReadOutput::Signals(_)) => Outcome::couldnt(format!("{}: the answer was the wrong kind.", thing(&step.verb))).retry(Retry::Never),
        Err(e) => Outcome::couldnt(reader_line(&e)).retry(retry_for(&e, ctx.now)),
    }
}

/// The five working days (Mon–Fri) before `day`.
fn working_days_before(day: NaiveDate, n: u32) -> NaiveDate {
    let mut d = day;
    let mut left = n;
    while left > 0 {
        d -= Duration::days(1);
        if !matches!(d.weekday(), Weekday::Sat | Weekday::Sun) {
            left -= 1;
        }
    }
    d
}

async fn run_check(db: &Database, space: &SpaceId, fact: &str, rule: &str, ctx: &Ctx<'_>) -> Result<Outcome, RunError> {
    let m = ctx.m;
    Ok(match rule {
        "valid_6_months_after_end" => {
            let Some(valid) = ctx.fact(fact).as_deref().and_then(fact_date) else {
                return Ok(Outcome::couldnt("check your passport: kwant doesn't know when it runs out."));
            };
            let back = ctx.local_date(m.ends_at.unwrap_or(m.starts_at));
            let need = back.checked_add_months(Months::new(6)).unwrap_or(back);
            let ok = valid >= need;
            let text = if ok {
                format!("Valid until {valid}, more than 6 months after you're back.")
            } else {
                format!("Runs out on {valid}. Many countries want 6 months left after you're back.")
            };
            Outcome::ready(json!({"type": "check", "ok": ok, "flagged": !ok, "text": text}))
        }
        "five_working_days_before" => {
            let day = ctx.local_date(m.starts_at);
            let by = working_days_before(day, 5);
            let late = by < ctx.local_date(ctx.now);
            let text = if late { format!("Order-by day {by} has passed.") } else { format!("Order by {by}.") };
            Outcome::ready(json!({"type": "check", "ok": !late, "flagged": late, "date": by.to_string(), "text": text}))
        }
        "no_overlap" => {
            let end = m.ends_at.filter(|e| *e > m.starts_at).unwrap_or(m.starts_at + Duration::hours(1));
            let clashes = db.life_overlapping(space, &m.id, m.starts_at, end).await?;
            let text = match clashes.first() {
                Some((title, _)) => format!("Clashes with {}.", clip(title, 120)),
                None => "Nothing else at that time.".to_string(),
            };
            Outcome::ready(json!({"type": "check", "ok": clashes.is_empty(), "flagged": !clashes.is_empty(), "text": text}))
        }
        _ => Outcome::couldnt(format!("check this: \"{rule}\" isn't a check kwant knows.")),
    })
}

fn maps_links(place: &str, travel: &str) -> Value {
    let q: String = url::form_urlencoded::byte_serialize(place.as_bytes()).collect();
    let (g, a) = if travel == "walking" { ("walking", "w") } else { ("driving", "d") };
    json!({
        "type": "go",
        "google": format!("https://www.google.com/maps/dir/?api=1&destination={q}&travelmode={g}"),
        "apple": format!("https://maps.apple.com/?daddr={q}&dirflg={a}"),
    })
}

async fn run_auto(db: &Database, deps: &Deps, space: &SpaceId, step: &Step, ctx: &Ctx<'_>, geo_on: bool) -> Result<Outcome, RunError> {
    let m = ctx.m;
    let now = ctx.now;
    Ok(match &step.verb {
        Verb::FactsShow => {
            let items: Vec<Value> = step
                .uses
                .iter()
                .flat_map(|u| ctx.matching(u))
                .map(|f| json!({"key": f.key, "value": clip(&f.value, ITEM_MAX), "signal_id": f.signal_id, "uncertain": f.uncertain && !f.confirmed}))
                .collect();
            if items.is_empty() {
                Outcome::couldnt(format!("find the {} in what kwant read.", step.key.replace('_', " ")))
            } else {
                Outcome::ready(json!({"type": "facts", "items": items}))
            }
        }
        Verb::FactsCheck { fact, rule } => run_check(db, space, fact, rule, ctx).await?,
        Verb::DataWeather => {
            let place = step.uses.iter().find_map(|u| ctx.fact(u));
            match place {
                Some(place) => run_data(deps, space, DataAsk::Weather { place, at: m.starts_at }, geo_on, now, json!({})).await,
                None => Outcome::couldnt("get the weather: kwant doesn't know the place yet."),
            }
        }
        Verb::DataRoute { to, arrive_before_min } => {
            let Some(place) = ctx.fact(to) else {
                return Ok(Outcome::couldnt("work out the drive time: kwant doesn't know the address yet.").retry(Retry::Never));
            };
            let arrive_by = arrive_by(m, &ctx.facts, to, *arrive_before_min);
            let ask = DataAsk::Route { to: place, arrive_by, travel: "driving".into() };
            let mut out = run_data(deps, space, ask, geo_on, now, json!({"arrive_by": arrive_by})).await;
            if let Some(r) = out.result.as_mut() {
                if let Some(min) = r.get("value").and_then(|v| v.get("minutes")).and_then(Value::as_f64).filter(|n| *n >= 0.0) {
                    r["leave_at"] = json!(arrive_by - Duration::minutes(min.ceil() as i64));
                }
            }
            out
        }
        Verb::DataNearby { what, near } => {
            let near_key = near.as_deref().unwrap_or("place.address");
            match ctx.fact(near_key) {
                Some(near) => run_data(deps, space, DataAsk::Nearby { what: what.clone(), near }, geo_on, now, json!({})).await,
                None => Outcome::couldnt(format!("look for {}: kwant doesn't know the address yet.", DataAsk::Nearby { what: what.clone(), near: String::new() }.what())),
            }
        }
        Verb::MapsLink { to, travel } => match ctx.fact(to) {
            Some(place) => Outcome::ready(maps_links(&place, travel)),
            None => Outcome::couldnt("make the map link: kwant doesn't know the address yet."),
        },
        Verb::GenList { template } | Verb::GenNote { template } | Verb::DraftText { template } => run_gen(deps, space, step, template, ctx).await,
        // The checker makes these ask; never run outward work while preparing
        Verb::CalendarAdd | Verb::ReminderArm { .. } | Verb::PocketCreate { .. } | Verb::EmailSend { .. } | Verb::CalendarInvite { .. } => {
            Outcome::couldnt(format!("prepare \"{}\": it reaches outside kwant, so it waits for your yes.", step.key))
        }
    })
}

/// An `ask` step before the yes: prepared as far as it goes without touching anything. A send
/// step writes its draft through the send door ([`draft_send`]); nothing goes out.
async fn preview_ask(db: &Database, deps: &Deps, space: &SpaceId, step: &Step, ctx: &Ctx<'_>) -> Result<Outcome, RunError> {
    if step.verb.sends() {
        return draft_send(db, deps, space, step, ctx).await;
    }
    Ok(match &step.verb {
        Verb::DraftText { template } => run_gen(deps, space, step, template, ctx).await,
        Verb::CalendarAdd => Outcome::ready(json!({"type": "after_yes", "text": format!("Adds \"{}\" to your calendar.", clip(&ctx.m.title, 120))})),
        Verb::ReminderArm { at } => Outcome::ready(json!({"type": "after_yes", "text": format!("Reminds you: {}.", at.join(", ").replace('_', " "))})),
        Verb::PocketCreate { kit } => Outcome::ready(json!({"type": "after_yes", "text": format!("Makes a {kit} link for you to share yourself.")})),
        _ => Outcome::couldnt(format!("prepare \"{}\".", step.key)),
    })
}

/// One address a send draft goes to, as `life_sends.recipients` stores it.
fn recipient(addr: &str, origin: &str, new_to_you: bool) -> Value {
    json!({"addr": send::norm_addr(addr), "origin": origin, "new_to_you": new_to_you})
}

/// The space's enabled source of `kind` that can send, with the connected account it records:
/// `want` first when it is one, else the first one (`None` for a reply: it stays on its thread's
/// own account).
async fn send_source(db: &Database, space: &SpaceId, kind: &str, want: Option<&str>, any: bool) -> Result<Option<(String, Option<String>)>, RunError> {
    let sources = db.life_sources(space.as_str()).await?;
    let ok = |s: &&crate::db::life_sources::LifeSourceRow| s.enabled && s.kind == kind;
    let pick = match want {
        Some(id) => sources.iter().filter(ok).find(|s| s.id == id).or_else(|| if any { sources.iter().find(ok) } else { None }),
        None => sources.iter().find(ok),
    };
    Ok(pick.map(|s| {
        let account = serde_json::from_str::<Value>(&s.config).ok().and_then(|c| c.get("account_id").and_then(Value::as_str).map(String::from));
        (s.id.clone(), account)
    }))
}

/// A send step while the card is prepared (onboarding spec §5.7, G1n): the text, the address
/// and a draft written through the send door (`life_send_draft`), or the card line saying what
/// is missing. Nothing here sends: the person's Send tap holds the draft, and only the send
/// worker sends it. When this pass writes no draft ([`write_draft`] answers without a `send_id`),
/// the draft of an earlier pass ends and the step says `nothing_to_send`. Only when the person
/// asked for a change and it couldn't be written does the draft they had stay ([`draft_stands`]).
async fn draft_send(db: &Database, deps: &Deps, space: &SpaceId, step: &Step, ctx: &Ctx<'_>) -> Result<Outcome, RunError> {
    let mut out = write_draft(db, deps, space, step, ctx).await?;
    let drafted = out.result.as_ref().is_some_and(|r| r.get("send_id").is_some());
    let keep = !drafted && !out.ok && !ctx.words.is_empty() && draft_stands(db, space, step, ctx.m).await?;
    if !drafted && !keep && db.life_send_nothing(space, &ctx.m.id, &step.key, ctx.now).await? {
        out.result.get_or_insert_with(|| json!({}))["nothing_to_send"] = json!(true);
    }
    Ok(out)
}

/// Whether the draft the card already has may still go out as it is: a reply stays on its own
/// thread, an email only while it is addressed to the person's email in People. An invite is made
/// from the card's own day and place, never from an older one.
async fn draft_stands(db: &Database, space: &SpaceId, step: &Step, m: &LifeMoment) -> Result<bool, RunError> {
    let Verb::EmailSend { to, .. } = &step.verb else { return Ok(false) };
    let Some(row) = db.life_send_newest(space, &m.id, &step.key).await?.filter(|r| r.state == "draft") else { return Ok(false) };
    if to == "thread" {
        return Ok(true);
    }
    let email = db.life_person_of_moment(space.as_str(), &m.id).await?.and_then(|p| p.email).map(|e| send::norm_addr(&e));
    let payload: Option<send::Payload> = serde_json::from_str(&row.payload).ok();
    Ok(match (email, payload) {
        (Some(email), Some(p)) => p.to == [email],
        _ => false,
    })
}

/// The text of a step as the card shows it now, for a change that is about it.
fn text_now(result: &Value) -> Option<String> {
    let text = match result.get("items").and_then(Value::as_array) {
        Some(items) => items.iter().filter_map(|i| i.get("text").and_then(Value::as_str)).collect::<Vec<_>>().join("\n"),
        None => result.get("text").and_then(Value::as_str).unwrap_or("").to_string(),
    };
    (!text.trim().is_empty()).then_some(text)
}

/// A change that couldn't be written leaves what the card had, under the "I couldn't" line. A
/// draft that ended meanwhile keeps its words, but not its Send.
fn keep_old(before: &Value, out: Option<&Value>) -> Option<Value> {
    let mut old = before.as_object().filter(|o| !o.is_empty())?.clone();
    if out.and_then(|r| r.get("nothing_to_send")) == Some(&Value::Bool(true)) {
        old.remove("send_id");
        old.remove("to");
        old.insert("nothing_to_send".into(), json!(true));
    }
    Some(Value::Object(old))
}

/// [`draft_send`]'s draft, by the step's verb:
/// - `email.send` to `person.email`: the person's own typed email in People, never a guess. With
///   none, the text stays on the card with an offer to add the email, and no draft.
/// - `email.send` to `thread`: a reply on the mail thread that made the moment, to its Reply-To
///   (else its From), through that thread's own Gmail account.
/// - `calendar.invite`: the moment as an event, with the People named by its `guests` fact who
///   have an email. With none, it can't be prepared and says so.
async fn write_draft(db: &Database, deps: &Deps, space: &SpaceId, step: &Step, ctx: &Ctx<'_>) -> Result<Outcome, RunError> {
    let m = ctx.m;
    // Gone out, or going out now: never written again (and no model call)
    if let Some(row) = db.life_send_newest(space, &m.id, &step.key).await? {
        if matches!(row.state.as_str(), "sent" | "sending") {
            return Ok(Outcome::ready(json!({"type": "send", "send_id": row.id, "kind": row.kind, "state": row.state, "sent": row.state == "sent"})));
        }
    }
    let title = clip(&m.title, 120);
    let (payload, recipients, mut shown) = match &step.verb {
        Verb::EmailSend { to, template } => {
            let gen = run_gen(deps, space, step, template, ctx).await;
            let Some(text) = gen.result.as_ref().and_then(|r| r.get("text")).and_then(Value::as_str).map(String::from) else {
                return Ok(gen);
            };
            // Switched off or forgotten while the model wrote: no draft with an address is left behind
            if ctx.due && stopped(db, space, &m.id).await?.is_some() {
                return Ok(gen);
            }
            let mut shown = gen.result.clone().unwrap_or_else(|| json!({}));
            let mut p = send::Payload {
                v: 1,
                kind: send::SendKind::EmailNew.as_str().into(),
                source_id: None,
                account_id: None,
                to: vec![],
                cc: vec![],
                subject: String::new(),
                body: text,
                thread_id: None,
                in_reply_to: None,
                event: None,
            };
            let mut recipients = Vec::new();
            if to == "thread" {
                let Some((thread, source)) = db.life_mail_thread_of_moment(space.as_str(), &m.id).await? else {
                    shown["missing"] = json!("thread");
                    return Ok(Outcome::ready(shown));
                };
                let reply: Vec<_> = thread.reply_addrs.iter().filter(|a| a.via == "reply_to" && send::addr_ok(&send::norm_addr(&a.addr))).collect();
                let from: Vec<_> = thread.reply_addrs.iter().filter(|a| a.via == "from" && send::addr_ok(&send::norm_addr(&a.addr))).collect();
                let pick = if reply.is_empty() { from } else { reply };
                if pick.is_empty() {
                    shown["missing"] = json!("thread");
                    return Ok(Outcome::ready(shown));
                }
                for a in pick {
                    let addr = send::norm_addr(&a.addr);
                    let new_to_you = a.new_to_you || !db.life_addr_known(space.as_str(), &addr).await?;
                    recipients.push(recipient(&addr, "thread", new_to_you));
                    p.to.push(addr);
                }
                let src = match source.as_deref() {
                    Some(id) => send_source(db, space, "composio_gmail", Some(id), false).await?,
                    None => None,
                };
                (p.source_id, p.account_id) = src.map_or((None, None), |(id, acc)| (Some(id), acc));
                p.kind = send::SendKind::EmailReply.as_str().into();
                p.subject = if title.to_lowercase().starts_with("re:") { title.clone() } else { format!("Re: {title}") };
                p.thread_id = Some(thread.thread_id);
                p.in_reply_to = thread.message_id;
            } else {
                let Some(person) = db.life_person_of_moment(space.as_str(), &m.id).await? else {
                    shown["missing"] = json!("person");
                    return Ok(Outcome::ready(shown));
                };
                let email = person.email.as_deref().map(send::norm_addr).filter(|e| send::addr_ok(e));
                let Some(email) = email else {
                    shown["offer"] = json!({"add_email": {"person_id": person.id, "name": person.name}});
                    return Ok(Outcome::ready(shown));
                };
                recipients.push(recipient(&email, "people", false));
                p.to.push(email);
                (p.source_id, p.account_id) = send_source(db, space, "composio_gmail", None, true).await?.map_or((None, None), |(id, acc)| (Some(id), acc));
                p.subject = if template == "card_message" { "Happy birthday!".into() } else { title.clone() };
            }
            shown["to"] = json!(p.to);
            shown["subject"] = json!(p.subject);
            (p, recipients, shown)
        }
        Verb::CalendarInvite { guests } => {
            let names: Vec<String> = guests
                .as_deref()
                .and_then(|g| ctx.fact(g))
                .map(|v| v.split(',').map(|n| n.trim().to_lowercase()).filter(|n| !n.is_empty()).collect())
                .unwrap_or_default();
            let people = db.life_people(space.as_str()).await?;
            let mut recipients = Vec::new();
            let mut emails = Vec::new();
            for p in people.iter().filter(|p| names.contains(&p.name.trim().to_lowercase())) {
                if let Some(e) = p.email.as_deref().map(send::norm_addr).filter(|e| send::addr_ok(e)) {
                    if !emails.contains(&e) && emails.len() < send::MAX_GUESTS {
                        recipients.push(recipient(&e, "people", false));
                        emails.push(e);
                    }
                }
            }
            if emails.is_empty() {
                return Ok(Outcome::couldnt("make the invite: nobody on it has an email in People yet."));
            }
            let end = m.ends_at.filter(|e| *e > m.starts_at).unwrap_or(m.starts_at + Duration::hours(1));
            let event = send::EventPart {
                title: title.clone(),
                start: m.starts_at.to_rfc3339(),
                end: end.to_rfc3339(),
                tz: m.tz.clone(),
                place: ctx.fact("place.address").map(|a| clip(&a, 300)),
                guests: emails.clone(),
            };
            let (source_id, account_id) = send_source(db, space, "composio_calendar", None, true).await?.map_or((None, None), |(id, acc)| (Some(id), acc));
            let p = send::Payload {
                v: 1,
                kind: send::SendKind::CalendarInvite.as_str().into(),
                source_id,
                account_id,
                to: vec![],
                cc: vec![],
                subject: title.clone(),
                body: String::new(),
                thread_id: None,
                in_reply_to: None,
                event: Some(event),
            };
            let shown = json!({"type": "after_yes", "text": format!("Invites {} to \"{title}\" once you tap Send.", plural(emails.len() as u32, "guest"))});
            (p, recipients, shown)
        }
        _ => return Ok(Outcome::couldnt(format!("prepare \"{}\".", step.key))),
    };
    let canonical = match send::canonical(&payload) {
        Ok(c) => c,
        Err(e) => return Ok(Outcome::couldnt(format!("write what goes out: {}", e.message()))),
    };
    let recipients = Value::Array(recipients).to_string();
    let new = NewSend { moment_id: &m.id, step_key: &step.key, payload: &canonical, recipients: &recipients, dropped: 0 };
    let (id, state) = match db.life_send_draft(space, &new, ctx.now).await? {
        Drafted::Made(id) => (id, "draft"),
        Drafted::Sending(id) => (id, "sending"),
        Drafted::AlreadySent => match db.life_send_newest(space, &m.id, &step.key).await? {
            Some(row) => (row.id, "sent"),
            None => return Ok(Outcome::couldnt("write what goes out: it changed meanwhile.")),
        },
    };
    shown["type"] = json!("send");
    shown["send_id"] = json!(id);
    shown["kind"] = json!(payload.kind);
    shown["state"] = json!(state);
    shown["sent"] = json!(state == "sent");
    Ok(Outcome::ready(shown))
}

fn mode_str(mode: Mode) -> &'static str {
    match mode {
        Mode::Auto => "auto",
        Mode::Ask => "ask",
    }
}

fn result_text(out: &Outcome) -> (Option<String>, Option<String>, bool) {
    match out.result.as_ref().map(Value::to_string) {
        Some(r) if r.len() > RESULT_MAX => (None, Some(format!("{COULDNT} use the answer: it was too long.")), false),
        r => (r, out.error.clone(), out.ok),
    }
}

/// A failed model or drive step that a background pass doesn't ask about again yet, at this
/// Moment version. A pass the person started (Change) always tries once more: their action is
/// the cap there, and the reader's daily limit and light mode are for background reads only.
async fn waiting_to_retry(
    db: &Database,
    space: &SpaceId,
    m: &LifeMoment,
    step: &Step,
    row: Option<&LifeStep>,
    now: DateTime<Utc>,
    started: Started,
) -> Result<bool, RunError> {
    let asks_again = is_gen(&step.verb) || is_drive(&step.verb);
    if started == Started::Person || !asks_again || row.is_none_or(|r| r.state != "failed") {
        return Ok(false);
    }
    Ok(match db.life_step_retry(space, &m.id, &step.key).await? {
        Some((version, _, retry_at)) if version == m.version => retry_at.is_none_or(|at| at > now),
        _ => false,
    })
}

async fn note_retry(db: &Database, space: &SpaceId, m: &LifeMoment, step: &Step, retry: Retry, now: DateTime<Utc>) -> Result<(), RunError> {
    match retry_row(db, space, m, step, retry, now).await? {
        Some((attempts, at)) => db.life_step_retry_set(space, &m.id, &step.key, m.version, attempts, at, now).await?,
        None => db.life_step_retry_clear(space, &m.id, &step.key).await?,
    }
    Ok(())
}

/// The retry row a step's outcome leaves behind: the attempts and the next time. `None`: no row.
async fn retry_row(
    db: &Database,
    space: &SpaceId,
    m: &LifeMoment,
    step: &Step,
    retry: Retry,
    now: DateTime<Utc>,
) -> Result<Option<(i64, Option<DateTime<Utc>>)>, RunError> {
    Ok(match retry {
        Retry::Clear => None,
        Retry::Never => Some((1, None)),
        Retry::At(at) => Some((1, Some(at))),
        Retry::Ladder => {
            let before = match db.life_step_retry(space, &m.id, &step.key).await? {
                Some((version, attempts, _)) if version == m.version => attempts,
                _ => 0,
            };
            Some((before + 1, Some(now + unavailable_wait(before + 1))))
        }
    })
}

/// When the drive is asked about again after `out`; `ok` is [`result_text`]'s.
fn lookup_retry(out: &Outcome, ok: bool) -> Retry {
    match (ok, out.ok) {
        (true, _) => Retry::Clear,
        // An answer too long for the card would be the same again
        (false, true) => Retry::Never,
        (false, false) => out.retry,
    }
}

/// Why the loop's pass may not go on: Life is off, the Moment is gone, or it isn't being prepared
/// any more. `None`: go on.
async fn stopped(db: &Database, space: &SpaceId, id: &str) -> Result<Option<Prepared>, RunError> {
    if !db.life_space_on(space).await? {
        return Ok(Some(Prepared::Stopped));
    }
    Ok(match db.life_moment(space, id).await?.map(|m| m.state()) {
        Some(Some(State::Preparing)) => None,
        Some(Some(other)) => Some(Prepared::NotPreparing(other)),
        Some(None) | None => Some(Prepared::Missing),
    })
}

/// The result of a step an earlier pass finished for this Moment version, so a restart in the
/// middle or a later retry never asks a model or a map for it again. A check is always worked out
/// again: it is free, and it depends on today and on the other Moments. A lookup is asked for
/// again when it isn't [`fresh`], and stays when that fails.
fn saved(step: &Step, row: Option<&LifeStep>, ctx: &Ctx<'_>) -> Option<Value> {
    let row = row.filter(|r| r.state == "ready" && r.made_version == Some(ctx.m.version))?;
    let result: Value = serde_json::from_str(row.result.as_deref()?).ok()?;
    match &step.verb {
        Verb::FactsCheck { .. } => None,
        // A leave time counts only for the time it was worked out for
        Verb::DataRoute { to, arrive_before_min } => {
            let was = result.get("arrive_by").and_then(Value::as_str).and_then(fact_instant)?;
            let is = arrive_by(ctx.m, &ctx.facts, to, *arrive_before_min);
            ((was - is).num_seconds().abs() < 60).then_some(result)
        }
        _ => Some(result),
    }
}

/// Whether a [`saved`] result is used without asking again.
fn fresh(verb: &Verb, result: &Value, geo_on: bool, now: DateTime<Utc>) -> bool {
    if !matches!(verb, Verb::DataWeather | Verb::DataRoute { .. } | Verb::DataNearby { .. }) {
        return true;
    }
    let fetched = result.get("fetched_at").and_then(Value::as_str).and_then(fact_instant);
    geo_on && fetched.is_some_and(|at| now - at < Duration::minutes(KEEP_LOOKUP_MIN))
}

/// Runs the steps. `Ok(Err(why))`: the loop's pass had to stop ([`stopped`]), and what the last
/// step brought was thrown away.
async fn run_steps(
    db: &Database,
    deps: &Deps,
    space: &SpaceId,
    m: &LifeMoment,
    p: &Playbook,
    pass: &Pass,
    changes: &[ChangeWords],
) -> Result<Result<(usize, usize), Prepared>, RunError> {
    let rows: HashMap<String, LifeStep> = db.life_steps(space, &m.id).await?.into_iter().map(|s| (s.step_key.clone(), s)).collect();
    let geo_on = db.life_geo_on(space).await?;
    let mut ctx = Ctx { due: pass.due, ..Ctx::of(m, facts_of(db, space, m).await?, pass.at(), pass.started) };
    ctx.words = change::words(changes);
    // The person asked for this version of the card, whichever pass gets to it
    let asked_now = changes.iter().any(|c| c.version == m.version);
    let (mut ready, mut failed) = (0, 0);
    for step in &p.steps {
        ctx.now = pass.at();
        let row = rows.get(&step.key);
        if row.is_some_and(|r| matches!(r.state.as_str(), "left_out" | "doing" | "done" | "undone")) {
            continue;
        }
        if pass.due {
            if let Some(why) = stopped(db, space, &m.id).await? {
                return Ok(Err(why));
            }
        }
        if !due(step, &ctx) {
            db.life_step_drop(space, &m.id, &step.key, ctx.now).await?;
            continue;
        }
        let mut old = if pass.due { saved(step, row, &ctx) } else { None };
        if let Some(result) = old.take_if(|r| fresh(&step.verb, r, geo_on, ctx.now)) {
            ctx.results.insert(step.key.clone(), result);
            ready += 1;
            continue;
        }
        // Left: a lookup that is out of date. With lookups off, the card says so
        let old = old.filter(|_| geo_on);
        if waiting_to_retry(db, space, m, step, row, ctx.now, pass.started).await? {
            // Its "I couldn't" line stays on the card; nothing is asked until the retry time
            ctx.results.insert(step.key.clone(), Value::Null);
            failed += 1;
            continue;
        }
        let mode = mode_str(step.mode);
        // What the card has now: a change is written from it, and it stays when that can't be done
        let changing = !ctx.words.is_empty() && is_gen(&step.verb);
        let had = row.and_then(|r| r.result.as_deref()).filter(|_| changing);
        let before: Value = had.and_then(|r| serde_json::from_str(r).ok()).unwrap_or(Value::Null);
        ctx.old = text_now(&before);
        // The first try is the person's own; a later one on its own is a background read
        let tried = is_gen(&step.verb) && db.life_step_retry(space, &m.id, &step.key).await?.is_some_and(|(version, ..)| version == m.version);
        ctx.started = if asked_now && !tried { Started::Person } else { pass.started };
        // The out-of-date answer stays on the card until there is a newer one
        if old.is_none() && !db.life_step_put(space, &m.id, &step.key, mode, "running", had, None, ctx.now).await? {
            continue; // left out meanwhile
        }
        let out = match step.mode {
            Mode::Auto => run_auto(db, deps, space, step, &ctx, geo_on).await?,
            Mode::Ask => preview_ask(db, deps, space, step, &ctx).await?,
        };
        if pass.due {
            if let Some(why) = stopped(db, space, &m.id).await? {
                return Ok(Err(why));
            }
        }
        ctx.now = pass.at();
        let (mut result, error, ok) = result_text(&out);
        if let Some(old) = old.filter(|_| !ok) {
            ctx.results.insert(step.key.clone(), old);
            ready += 1;
            continue;
        }
        if !ok && changing {
            result = keep_old(&before, out.result.as_ref()).map(|v| v.to_string()).or(result);
        }
        if is_gen(&step.verb) {
            note_retry(db, space, m, step, if ok { Retry::Clear } else { out.retry }, ctx.now).await?;
        }
        if is_drive(&step.verb) {
            note_retry(db, space, m, step, lookup_retry(&out, ok), ctx.now).await?;
        }
        // A later step only builds on what this pass made, never on an older text
        ctx.results.insert(step.key.clone(), out.result.clone().unwrap_or(Value::Null));
        let state = if ok { "ready" } else { "failed" };
        let made = ok.then_some(m.version);
        db.life_step_put_made(space, &m.id, &step.key, mode, state, result.as_deref(), error.as_deref(), made, ctx.now).await?;
        if ok {
            ready += 1;
        } else {
            failed += 1;
        }
    }
    Ok(Ok((ready, failed)))
}

/// Prepares a Moment: `noticed` past its lead time starts preparing, then every step runs and
/// the Moment becomes `ready`. Safe to call on any Moment; it does nothing when there is nothing
/// to prepare. The scheduled pass: model calls count as background reads.
pub async fn prepare(db: &Database, deps: &Deps, space: &SpaceId, id: &str, now: DateTime<Utc>) -> Result<Prepared, RunError> {
    prepare_started(db, deps, space, id, now, Started::Background).await
}

/// The soonest retry of a failed model step. A drive step's own retry isn't one: its line comes
/// back without preparing the card again ([`fill_drive`]).
pub(super) async fn model_retry_at(db: &Database, space: &SpaceId, m: &LifeMoment) -> Result<Option<DateTime<Utc>>, DbError> {
    let Some(p) = playbook_for(m) else { return Ok(None) };
    let timed = db.life_step_retries_timed(space, &m.id, m.version).await?;
    Ok(timed.into_iter().find(|(key, _)| p.steps.iter().any(|s| s.key == *key && is_gen(&s.verb))).map(|(_, at)| at))
}

/// When a background pass should next try a failed model step again (the life loop applies
/// `Change` and calls [`prepare`] then). `None`: nothing waits for a retry.
pub async fn next_retry(db: &Database, space: &SpaceId, id: &str) -> Result<Option<DateTime<Utc>>, RunError> {
    let Some(m) = db.life_moment(space, id).await? else { return Ok(None) };
    Ok(model_retry_at(db, space, &m).await?)
}

/// [`prepare`], started by the person (Tell, Change): model calls are `Started::Person`.
pub async fn prepare_started(db: &Database, deps: &Deps, space: &SpaceId, id: &str, now: DateTime<Utc>, started: Started) -> Result<Prepared, RunError> {
    prepare_pass(db, deps, space, id, &Pass::new(now, started, false)).await
}

/// The prepare loop's [`prepare`] ([`super::prepare`]), for a Moment in a space with Life on:
/// - Life switched off, or the Moment forgotten, stops it before the next step, and what a call
///   under way then answers is thrown away.
/// - A pass that was cut off goes on where the saved steps end.
/// - A `ready` card with a failed model step whose retry time has come tries that step again,
///   and only that one.
pub async fn prepare_due(db: &Database, deps: &Deps, space: &SpaceId, id: &str, now: DateTime<Utc>) -> Result<Prepared, RunError> {
    prepare_pass(db, deps, space, id, &Pass::new(now, Started::Background, true)).await
}

/// The pass after the person typed under Change on a card: the prepare loop's, with the model
/// calls as theirs. When it is cut off, the loop finishes it.
pub async fn prepare_changed(db: &Database, deps: &Deps, space: &SpaceId, id: &str, now: DateTime<Utc>) -> Result<Prepared, RunError> {
    prepare_pass(db, deps, space, id, &Pass::new(now, Started::Person, true)).await
}

/// Reads the day and the place in the words typed on this card since the last pass, and keeps
/// them as the card's own confirmed details. Words that can't be read now stay, and the next pass
/// tries again; the texts are written with them either way. `tried`: the words this pass has been
/// through. `Some`: the pass has to stop.
async fn read_changes(db: &Database, deps: &Deps, space: &SpaceId, id: &str, pass: &Pass, tried: &mut HashSet<String>) -> Result<Option<Prepared>, RunError> {
    // One at a time from the database: more words may come in while the model reads
    while let Some(c) = db.life_changes(space, id).await?.into_iter().find(|c| !c.read && !tried.contains(&c.signal_id)) {
        tried.insert(c.signal_id.clone());
        let Some(m) = db.life_moment(space, id).await? else { return Ok(Some(Prepared::Missing)) };
        let found = match change::request(space.as_str(), &m, &c) {
            None => vec![],
            Some(req) => {
                let answer = {
                    let _permit = model_gate().acquire().await;
                    deps.reader.read(&req).await
                };
                // Life switched off, or the card forgotten or put away while the model read
                if let Some(why) = stopped(db, space, id).await? {
                    return Ok(Some(why));
                }
                match answer {
                    Ok(ReadOutput::Signals(found)) => found,
                    Ok(ReadOutput::Items(_)) => vec![],
                    // Asking again brings the same answer
                    Err(ReadError::TooLong) => vec![],
                    Err(e) => {
                        tracing::info!("kwant Life: the words typed on a card wait to be read: {}", e.line());
                        continue;
                    }
                }
            }
        };
        // As it is after the call: the person may have picked a detail meanwhile
        let Some(m) = db.life_moment(space, id).await? else { return Ok(Some(Prepared::Missing)) };
        let details = change::details(&m, &facts_of(db, space, &m).await?, &found, pass.at());
        db.life_change_read(space, id, &c, details.as_ref()).await?;
    }
    Ok(None)
}

/// The drive step of a prepared card that can be asked about again now: it failed, its next try has
/// come (or lookups were off), and there is still time to be somewhere. Also after the person's
/// yes: their card keeps its lines, and its reminder, until then.
pub(super) async fn drive_waits(db: &Database, space: &SpaceId, m: &LifeMoment, now: DateTime<Utc>) -> Result<Option<&'static Step>, DbError> {
    if !matches!(m.state(), Some(State::Ready | State::Accepted | State::Doing | State::Done)) {
        return Ok(None);
    }
    let Some(step) = playbook_for(m).and_then(|p| p.steps.iter().find(|s| is_drive(&s.verb))) else { return Ok(None) };
    let Verb::DataRoute { to, arrive_before_min } = &step.verb else { return Ok(None) };
    if !db.life_steps(space, &m.id).await?.iter().any(|r| r.step_key == step.key && r.state == "failed") || !db.life_geo_on(space).await? {
        return Ok(None);
    }
    if let Some((version, _, retry_at)) = db.life_step_retry(space, &m.id, &step.key).await? {
        if version == m.version && retry_at.is_none_or(|at| at > now) {
            return Ok(None);
        }
    }
    let ctx = Ctx::of(m, facts_of(db, space, m).await?, now, Started::Background);
    let in_time = arrive_by(m, &ctx.facts, to, *arrive_before_min) > now;
    Ok((in_time && due(step, &ctx)).then_some(step))
}

/// Asks again for the drive time of a prepared card that couldn't get it: one lookup, one step
/// row. No model is asked, nothing else is written again, and the card's state and version stay.
/// When the person's yes already set this card's reminders without a leave time, the reminder they
/// said yes to is set now ([`Database::life_late_line`]). Returns the card's state when its line
/// changed.
///
/// The lookup runs without the lease. The line is written with it, so the after-yes steps either
/// see it or have ended before it.
pub async fn fill_drive(db: &Database, deps: &Deps, space: &SpaceId, id: &str, now: DateTime<Utc>) -> Result<Option<State>, RunError> {
    let began = std::time::Instant::now();
    if !db.life_space_on(space).await? {
        return Ok(None);
    }
    let Some(m) = db.life_moment(space, id).await? else { return Ok(None) };
    let Some(step) = drive_waits(db, space, &m, now).await? else { return Ok(None) };
    let before = db.life_steps(space, id).await?.into_iter().find(|r| r.step_key == step.key).and_then(|r| r.error);
    let ctx = Ctx::of(&m, facts_of(db, space, &m).await?, now, Started::Background);
    let out = run_auto(db, deps, space, step, &ctx, true).await?;
    let (result, error, ok) = result_text(&out);
    // Still taken: the next look asks again
    let Some(_lease) = Lease::wait(space, id).await else { return Ok(None) };
    let now = later(now, began);
    let leave_at = out.result.as_ref().and_then(|r| r.get("leave_at")).and_then(Value::as_str).and_then(fact_instant);
    let arms = playbook_for(&m).and_then(|p| {
        p.ask_steps().find(|s| matches!(&s.verb, Verb::ReminderArm { at } if at.contains(&step.key)))
    });
    let remind = match (arms, leave_at) {
        (Some(arm), Some(fire_at)) if ok => Some(LateReminder { step_key: &arm.key, at_key: &step.key, fire_at }),
        _ => None,
    };
    let shown = Some((if ok { "ready" } else { "failed" }, result.as_deref(), error.as_deref()));
    let retry = retry_row(db, space, &m, step, lookup_retry(&out, ok), now).await?;
    let line = LateLine { key: &step.key, mode: mode_str(step.mode), version: m.version, shown, retry };
    if !db.life_late_line(space, id, &line, remind.as_ref(), now).await? || (!ok && error == before) {
        return Ok(None);
    }
    Ok(db.life_moment(space, id).await?.and_then(|m| m.state()))
}

/// Whether the playbook's lead time is reached, so a `noticed` Moment may be prepared.
pub fn lead_reached(m: &LifeMoment, now: DateTime<Utc>) -> bool {
    playbook_for(m).is_some_and(|p| now >= m.starts_at - Duration::days(i64::from(p.notice.lead_days)))
}

async fn prepare_pass(db: &Database, deps: &Deps, space: &SpaceId, id: &str, pass: &Pass) -> Result<Prepared, RunError> {
    let Some(_lease) = Lease::take(space, id) else { return Ok(Prepared::Busy) };
    #[cfg(feature = "test-seams")]
    hold::here(id, hold::At::Taken).await;
    if pass.due && !db.life_space_on(space).await? {
        return Ok(Prepared::Stopped);
    }
    let Some(m) = db.life_moment(space, id).await? else { return Ok(Prepared::Missing) };
    let Some(p) = playbook_for(&m) else { return Ok(Prepared::NoPlaybook) };
    let Some(mut state) = m.state() else { return Ok(Prepared::Missing) };
    if state == State::Noticed {
        if !lead_reached(&m, pass.now) {
            return Ok(Prepared::NotDue);
        }
        let ctx = Ctx::of(&m, facts_of(db, space, &m).await?, pass.now, Started::Background);
        let missing: Vec<String> = p.notice.requires.iter().filter(|k| ctx.fact(k).is_none()).cloned().collect();
        if !missing.is_empty() {
            return Ok(Prepared::NeedsFacts(missing));
        }
        state = match db.life_apply(space, id, Event::LeadReached).await? {
            Ok(s) => s,
            Err(_) => return Ok(Prepared::NotPreparing(state)),
        };
    }
    if pass.due && state == State::Ready && model_retry_at(db, space, &m).await?.is_some_and(|at| at <= pass.now) {
        state = match db.life_apply(space, id, Event::Change).await? {
            Ok(s) => s,
            // The person said yes, or put it away, just now: their card stays as it is
            Err(_) => return Ok(Prepared::NotPreparing(state)),
        };
    }
    if state != State::Preparing {
        return Ok(Prepared::NotPreparing(state));
    }
    // A fact that changes mid-pass means one more pass, so the card never settles on old facts
    let mut tried = HashSet::new();
    for _ in 0..2 {
        if let Some(why) = read_changes(db, deps, space, id, pass, &mut tried).await? {
            return Ok(why);
        }
        let Some(m) = db.life_moment(space, id).await? else { return Ok(Prepared::Missing) };
        match m.state() {
            Some(State::Preparing) => {}
            Some(s) => return Ok(Prepared::NotPreparing(s)),
            None => return Ok(Prepared::Missing),
        }
        // After the card: words newer than it move its version, and the pass runs again
        let changes = db.life_changes(space, id).await?;
        let (ready, failed) = match run_steps(db, deps, space, &m, p, pass, &changes).await? {
            Ok(counts) => counts,
            Err(why) => return Ok(why),
        };
        let after = db.life_moment(space, id).await?.map(|a| a.version);
        if after != Some(m.version) {
            continue;
        }
        // Only at this version: words typed in this very moment get their own pass
        if db.life_settle_at(space, id, m.version).await? {
            #[cfg(feature = "test-seams")]
            hold::here(id, hold::At::Settled).await;
            return Ok(Prepared::Ready { ready, failed });
        }
        match db.life_moment(space, id).await?.and_then(|m| m.state()).unwrap_or(State::Gone) {
            State::Preparing => continue,
            other => return Ok(Prepared::NotPreparing(other)),
        }
    }
    Ok(Prepared::Busy)
}

/// The yes still stands for the version it was given at.
fn yes_stands(m: &LifeMoment, version: i64) -> bool {
    matches!(m.state(), Some(State::Accepted | State::Doing)) && m.accepted_by.as_deref() == Some(PERSON) && m.version == version
}

/// When a reminder fires, by its `at` key: a step's `leave_at`/`date`, check-in opening, or a fact.
fn reminder_time(at: &str, ctx: &Ctx<'_>, rows: &HashMap<String, LifeStep>) -> Option<DateTime<Utc>> {
    let result = rows.get(at).and_then(|r| r.result.as_deref()).and_then(|r| serde_json::from_str::<Value>(r).ok());
    if let Some(r) = &result {
        if let Some(t) = r.get("leave_at").and_then(Value::as_str).and_then(fact_instant) {
            return Some(t);
        }
        if let Some(day) = r.get("date").and_then(Value::as_str).and_then(fact_date) {
            let nine = NaiveTime::from_hms_opt(9, 0, 0)?;
            return crate::routines::local_instant(&ctx.m.tz, day, nine).ok().flatten().or_else(|| Some(day.and_time(nine).and_utc()));
        }
    }
    if at == "checkin_opens" {
        if let Some(t) = ctx.fact("checkin_opens").or_else(|| ctx.fact("flight.out.checkin_opens")).as_deref().and_then(fact_instant) {
            return Some(t);
        }
        let departs = ctx.fact("flight.out.departure").as_deref().and_then(fact_instant).unwrap_or(ctx.m.starts_at);
        return Some(departs - Duration::hours(24));
    }
    ctx.fact(at).as_deref().and_then(fact_instant)
}

#[allow(clippy::too_many_arguments)]
async fn run_outward(
    db: &Database,
    deps: &Deps,
    space: &SpaceId,
    m: &LifeMoment,
    step: &Step,
    row: &LifeStep,
    rows: &HashMap<String, LifeStep>,
    ctx: &Ctx<'_>,
) -> Result<Outward, RunError> {
    let now = ctx.now;
    let title = clip(&m.title, 120);
    Ok(Outward::Ran(match &step.verb {
        Verb::CalendarAdd => {
            // No Composio calendar yet (S4b): the person adds the file to their own calendar
            let href = format!("/api/life/moments/{}/event.ics", m.id);
            let detail = json!({"href": href, "note": NOT_UNDONE}).to_string();
            db.life_receipt_add(space, &m.id, &step.key, "calendar.add", &format!("Calendar item ready to add: {title}"), &detail, "not_undoable", now)
                .await?;
            Outcome::ready(json!({"type": "calendar", "href": href, "label": "Add to calendar"}))
        }
        Verb::ReminderArm { at } => {
            let items: Vec<(String, DateTime<Utc>)> =
                at.iter().filter_map(|k| reminder_time(k, ctx, rows).filter(|t| *t > now).map(|t| (k.clone(), t))).collect();
            if items.is_empty() {
                // What there was to set already went off, at the time the card still says: nothing is left to do
                let set = db.life_reminders(space, &m.id).await?;
                let times: Vec<_> = at.iter().filter_map(|k| reminder_time(k, ctx, rows).map(|t| (k, t))).collect();
                let went_off =
                    |(k, t): &(&String, DateTime<Utc>)| set.iter().any(|r| r.step_key == step.key && r.at_key == **k && r.fire_at == *t && r.fired_at.is_some());
                if !times.is_empty() && times.iter().all(went_off) {
                    return Ok(Outward::Ran(Outcome::ready(json!({"type": "reminders", "items": []}))));
                }
                return Ok(Outward::Ran(Outcome::couldnt("set the reminders: kwant couldn't work out a time that's still ahead.")));
            }
            // The card may have changed since the check before this step
            if !db.life_reminders_arm(space, &m.id, m.version, &step.key, &items, now).await? {
                return Ok(Outward::Ran(Outcome::couldnt(YES_ENDED)));
            }
            Outcome::ready(json!({"type": "reminders", "items": items.iter().map(|(k, t)| json!({"at": k, "fire_at": t})).collect::<Vec<_>>()}))
        }
        Verb::PocketCreate { kit } => match deps.pockets.create(space, kit, &title, &m.id).await {
            Ok(made) if made.link.starts_with("https://") || made.link.starts_with('/') => {
                let detail = json!({"pocket_id": made.pocket_id, "link": made.link}).to_string();
                db.life_receipt_add(space, &m.id, &step.key, "pocket.create", &format!("Made a {kit} link for you to share"), &detail, "undoable", now)
                    .await?;
                Outcome::ready(json!({"type": "pocket", "kit": kit, "link": made.link}))
            }
            Ok(_) => Outcome::couldnt(format!("make the {kit} link: the link it gave wasn't safe to show.")),
            Err(e) => Outcome::couldnt(format!("make the {kit} link: {}.", clip(&e, 160).trim_end_matches('.'))),
        },
        Verb::DraftText { .. } => {
            let draft = row.result.as_deref().and_then(|r| serde_json::from_str::<Value>(r).ok());
            match draft.as_ref().and_then(|d| d.get("text")).and_then(Value::as_str) {
                Some(text) => {
                    // Saved on the card with a copy button. Never sent, never put in a mail drafts folder
                    let detail = json!({"text": text}).to_string();
                    db.life_receipt_add(space, &m.id, &step.key, "draft.text", "Draft saved on the card (not sent)", &detail, "undoable", now).await?;
                    Outcome::ready(json!({"type": "draft", "text": text, "sent": false}))
                }
                None => Outcome::couldnt("save the draft: there was no draft to save."),
            }
        }
        // A send step goes out only by the person's Send tap and the send worker (§5.7.10): this
        // arm reads where its draft stands, and never sends
        Verb::EmailSend { .. } | Verb::CalendarInvite { .. } => match db.life_send_newest(space, &m.id, &step.key).await? {
            Some(send) => match send.state.as_str() {
                "held" | "sending" => return Ok(Outward::Waiting),
                "sent" => Outcome::ready(json!({"type": "send", "send_id": send.id, "kind": send.kind, "state": "sent", "sent": true})),
                "draft" | "cancelled" => return Ok(Outward::Ready),
                _ => Outcome::couldnt("send it: it didn't go out. Check the card."),
            },
            None => {
                // No address, so no draft: the written text is saved on the card, never sent
                let draft = row.result.as_deref().and_then(|r| serde_json::from_str::<Value>(r).ok());
                match draft.as_ref().and_then(|d| d.get("text")).and_then(Value::as_str) {
                    Some(text) if matches!(step.verb, Verb::EmailSend { .. }) => {
                        let detail = json!({"text": text}).to_string();
                        db.life_receipt_add(space, &m.id, &step.key, "draft.text", "Draft saved on the card (not sent)", &detail, "undoable", now).await?;
                        Outcome::ready(json!({"type": "draft", "text": text, "sent": false}))
                    }
                    _ => Outcome::couldnt("send it: there was nothing to send."),
                }
            }
        },
        _ => Outcome::couldnt(format!("do \"{}\": it isn't an after-yes step.", step.key)),
    }))
}

/// What [`run_outward`] did with one kept step.
enum Outward {
    /// It ran: `done` or `failed`.
    Ran(Outcome),
    /// A send held or going out: the step stays `doing` for the send worker.
    Waiting,
    /// A send draft that waits for its Send tap: the step goes back to `ready`, not counted.
    Ready,
}

/// After the person's yes: the `ask` steps they kept, in playbook order, one receipt each; then
/// the Moment is `done`. Does nothing without a yes that still stands.
///
/// A yes can land while the prepare loop still holds the card, so this waits for it. `Busy`: it
/// was held all of [`LEASE_WAIT`]; the loop starts these steps then ([`resume_yes`]).
pub async fn after_yes(db: &Database, deps: &Deps, space: &SpaceId, id: &str, now: DateTime<Utc>) -> Result<AfterYes, RunError> {
    let began = std::time::Instant::now();
    let Some(_lease) = Lease::wait(space, id).await else { return Ok(AfterYes::Busy) };
    yes_steps(db, deps, space, id, later(now, began)).await
}

/// Whether the person said yes and its steps never ran, or stopped part way (kwant was closed
/// right then). A send step waits for its own Send tap, so it isn't one.
pub(super) async fn yes_waits(db: &Database, space: &SpaceId, m: &LifeMoment) -> Result<bool, DbError> {
    let Some(p) = playbook_for(m) else { return Ok(false) };
    if !yes_stands(m, m.version) {
        return Ok(false);
    }
    if m.state() == Some(State::Accepted) {
        return Ok(true);
    }
    let rows = db.life_steps(space, &m.id).await?;
    for step in p.ask_steps() {
        let open = rows.iter().any(|r| r.step_key == step.key && matches!(r.state.as_str(), "ready" | "pending" | "doing"));
        if open && db.life_send_newest(space, &m.id, &step.key).await?.is_none() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The prepare loop's [`after_yes`], for a yes whose steps are still to do ([`yes_waits`]). It is
/// the same yes: nothing the person left out runs, a step that ran doesn't run again, and nothing
/// is sent. `None`: nothing to do, or somebody is at it. Otherwise the card's state after it.
pub async fn resume_yes(db: &Database, deps: &Deps, space: &SpaceId, id: &str, now: DateTime<Utc>) -> Result<Option<State>, RunError> {
    let Some(_lease) = Lease::take(space, id) else { return Ok(None) };
    // A space that moved to another server does this there
    if !db.life_space_on(space).await? || db.space_moved_to(space).await?.is_some() {
        return Ok(None);
    }
    let Some(m) = db.life_moment(space, id).await? else { return Ok(None) };
    if !yes_waits(db, space, &m).await? {
        return Ok(None);
    }
    yes_steps(db, deps, space, id, now).await?;
    Ok(db.life_moment(space, id).await?.and_then(|m| m.state()))
}

/// The steps themselves. The caller has the lease.
async fn yes_steps(db: &Database, deps: &Deps, space: &SpaceId, id: &str, now: DateTime<Utc>) -> Result<AfterYes, RunError> {
    let Some(m) = db.life_moment(space, id).await? else { return Ok(AfterYes::Missing) };
    let Some(p) = playbook_for(&m) else { return Ok(AfterYes::NotAccepted(m.state().unwrap_or(State::Gone))) };
    let state = m.state().unwrap_or(State::Gone);
    let version = m.version;
    if !yes_stands(&m, version) {
        return Ok(AfterYes::NotAccepted(state));
    }
    // Nothing here is older than the yes: the nudge drops a reminder set before it
    let now = m.accepted_at.map_or(now, |yes| now.max(yes));
    if state == State::Accepted {
        if let Err(_refused) = db.life_apply(space, id, Event::AfterYesStarted).await? {
            return Ok(AfterYes::NotAccepted(state));
        }
    }
    let rows: HashMap<String, LifeStep> = db.life_steps(space, id).await?.into_iter().map(|s| (s.step_key.clone(), s)).collect();
    let ctx = Ctx::of(&m, facts_of(db, space, &m).await?, now, Started::Background);
    let (mut done, mut failed, mut waiting) = (0, 0, 0);
    for step in p.ask_steps() {
        let Some(row) = rows.get(&step.key) else { continue };
        // A step with `life_sends` rows is a send step: its rows say where it is, and only the
        // send worker sends (keyed on the rows, not the verb, so this lands before G1n's verbs)
        if let Some(send) = db.life_send_newest(space, id, &step.key).await? {
            match send_step(db, space, id, row, &send, version, now).await? {
                SendStep::Waiting => waiting += 1,
                SendStep::Done => done += 1,
                SendStep::Failed => failed += 1,
                SendStep::Skip => {}
                SendStep::Stopped => return Ok(AfterYes::Stopped),
            }
            continue;
        }
        if row.state == "doing" {
            // An earlier pass stopped part way: never run it twice (a second calendar item or
            // reminder), say so instead
            let msg = format!("{COULDNT} tell whether this finished: kwant stopped part way. Check it yourself.");
            db.life_step_put(space, id, &step.key, "ask", "failed", None, Some(&msg), now).await?;
            failed += 1;
            continue;
        }
        if !matches!(row.state.as_str(), "ready" | "pending") {
            continue; // left out, couldn't be prepared, or already done
        }
        // The yes must still stand right before anything outward
        match db.life_moment(space, id).await? {
            Some(cur) if yes_stands(&cur, version) => {}
            _ => return Ok(AfterYes::Stopped),
        }
        match db.life_step_put(space, id, &step.key, "ask", "doing", row.result.as_deref(), None, now).await {
            Ok(true) => {}
            Ok(false) => continue,
            Err(e) => {
                tracing::warn!("kwant Life: step {} of {id} refused: {e}", step.key);
                return Ok(AfterYes::Stopped);
            }
        }
        let out = match run_outward(db, deps, space, &m, step, row, &rows, &ctx).await? {
            Outward::Ran(out) => out,
            Outward::Waiting => {
                waiting += 1;
                continue;
            }
            Outward::Ready => {
                db.life_step_put(space, id, &step.key, "ask", "ready", row.result.as_deref(), None, now).await?;
                continue;
            }
        };
        let (result, error, ok) = result_text(&out);
        let state = if ok { "done" } else { "failed" };
        if let Err(e) = db.life_step_put(space, id, &step.key, "ask", state, result.as_deref(), error.as_deref(), now).await {
            // The yes was cleared while this step ran (SQLite refuses `done`): its receipt stays,
            // so Undo still works, and nothing after it runs
            tracing::warn!("kwant Life: step {} of {id} finished after the yes was cleared: {e}", step.key);
            let msg = format!("{COULDNT} {YES_ENDED}");
            db.life_step_put(space, id, &step.key, "ask", "failed", result.as_deref(), Some(&msg), now).await?;
            return Ok(AfterYes::Stopped);
        }
        if ok {
            done += 1;
        } else {
            failed += 1;
        }
    }
    Ok(match finish_if_settled(db, space, id).await? {
        Settled::Finished | Settled::Waiting => AfterYes::Done { done, failed, waiting },
        Settled::Refused => AfterYes::Stopped,
    })
}

/// The Moment's `AfterYesFinished`, once nothing is left to wait for: no live `life_sends` row
/// (`draft`, `held` or `sending`), no step `doing`, and no send the card still offers that ended
/// without going out (`failed`, `unknown` or `expired`): that one waits for "Try again" (rev 7).
/// `after_yes` ends with it, and the send worker, Undo and the sweeps call it after they move a
/// send step on (§5.7.10).
///
/// A card kept open by such a send still ends: with Done, with Never for this kind, or when the
/// Moment is over ([`crate::life::send_worker::sweep_drafts`]).
pub async fn finish_if_settled(db: &Database, space: &SpaceId, id: &str) -> Result<Settled, RunError> {
    if db.life_send_any_live(space, id).await?
        || db.life_send_any_not_out(space, id).await?
        || db.life_steps(space, id).await?.iter().any(|s| s.state == "doing")
    {
        return Ok(Settled::Waiting);
    }
    Ok(match db.life_apply(space, id, Event::AfterYesFinished).await? {
        Ok(_) => Settled::Finished,
        Err(_) => Settled::Refused,
    })
}

/// The boot sweep's S4 rule for one `doing` send step with no live row (§5.7.10): moved on from
/// its newest row as the send arm does (`sent` → `done`, or `failed` with the "went out" line
/// when the yes no longer stands, Q18; `failed`/`unknown`/`expired` → `failed`;
/// `draft`/`cancelled` → `ready`), then [`finish_if_settled`]. Run after the sweep's `COMMIT`.
pub async fn settle_send_step(db: &Database, space: &SpaceId, id: &str, step_key: &str, now: DateTime<Utc>) -> Result<Settled, RunError> {
    let Some(m) = db.life_moment(space, id).await? else { return Ok(Settled::Refused) };
    let row = db.life_steps(space, id).await?.into_iter().find(|s| s.step_key == step_key);
    let send = db.life_send_newest(space, id, step_key).await?;
    if let (Some(row), Some(send)) = (row, send) {
        if !matches!(send.state.as_str(), "held" | "sending") {
            send_step(db, space, id, &row, &send, m.version, now).await?;
        }
    }
    finish_if_settled(db, space, id).await
}

/// Where one send step stands after a pass of [`after_yes`].
enum SendStep {
    /// Held or going out: left `doing` for the worker.
    Waiting,
    Done,
    Failed,
    /// Nothing to do or count (a draft waits for its tap, the step is already settled).
    Skip,
    Stopped,
}

/// One send step in [`after_yes`], read from its newest `life_sends` row. Nothing here sends.
/// - `held`/`sending`: the step goes (or stays) `doing` and waits for the worker; a second pass
///   during the hold never turns it into "stopped part way".
/// - `sent`: the step is `done` (F1c: a `failed` step too, after a Change), or `failed` with
///   the "went out" line when the yes no longer stands (Q18).
/// - `failed`/`unknown`/`expired`: a `doing` or open step is `failed`.
/// - `draft`/`cancelled`: a `doing` step goes back to `ready` (Undo won, or a crash); it waits
///   for a new tap and isn't counted.
async fn send_step(
    db: &Database,
    space: &SpaceId,
    id: &str,
    row: &LifeStep,
    send: &crate::db::life_sends::LifeSendRow,
    version: i64,
    now: DateTime<Utc>,
) -> Result<SendStep, RunError> {
    let key = row.step_key.as_str();
    let open = matches!(row.state.as_str(), "ready" | "pending" | "doing");
    let stands = |m: Option<LifeMoment>| m.is_some_and(|m| yes_stands(&m, version));
    Ok(match send.state.as_str() {
        "held" | "sending" if row.state == "doing" => SendStep::Waiting,
        "held" | "sending" if open => {
            if !stands(db.life_moment(space, id).await?) {
                return Ok(SendStep::Stopped);
            }
            match db.life_step_put(space, id, key, "ask", "doing", row.result.as_deref(), None, now).await {
                Ok(true) => SendStep::Waiting,
                Ok(false) => SendStep::Skip,
                Err(e) => {
                    tracing::warn!("kwant Life: step {key} of {id} refused: {e}");
                    SendStep::Stopped
                }
            }
        }
        "sent" if open || row.state == "failed" => {
            let result = row.result.as_deref();
            if stands(db.life_moment(space, id).await?) && db.life_step_put(space, id, key, "ask", "done", result, None, now).await.is_ok() {
                SendStep::Done
            } else if row.state == "failed" {
                // F1c: the yes was cleared meanwhile; it stays failed
                return Ok(SendStep::Stopped);
            } else {
                db.life_step_put(space, id, key, "ask", "failed", result, Some(WENT_OUT_CHANGED), now).await?;
                SendStep::Failed
            }
        }
        "failed" | "unknown" | "expired" if open => {
            let line = send.result.as_deref().unwrap_or(NOT_SENT);
            db.life_step_put(space, id, key, "ask", "failed", None, Some(line), now).await?;
            SendStep::Failed
        }
        "draft" | "cancelled" if row.state == "doing" => {
            db.life_step_put(space, id, key, "ask", "ready", row.result.as_deref(), None, now).await?;
            SendStep::Skip
        }
        _ => SendStep::Skip,
    })
}

/// A send went out, but the yes no longer stands (Q18): the receipt stays, and the next yes
/// puts the step `done`.
const WENT_OUT_CHANGED: &str = crate::db::life_sends::LINE_WENT_OUT_CHANGED;
const NOT_SENT: &str = "Not sent. Check the card and try again.";

fn plural(n: u32, one: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {one}s")
    }
}

/// Undo of one receipt (`POST /api/life/receipts/:id/undo`).
pub async fn undo_receipt(db: &Database, deps: &Deps, space: &SpaceId, id: &str, now: DateTime<Utc>) -> Result<Undo, RunError> {
    let Some(r) = db.life_receipt(space, id).await? else { return Ok(Undo::Missing) };
    match r.undo.as_str() {
        "undone" => return Ok(Undo::AlreadyUndone),
        "not_undoable" => {
            let note = serde_json::from_str::<Value>(&r.detail).ok().and_then(|d| d.get("note").and_then(Value::as_str).map(str::to_string));
            return Ok(Undo::NotUndoable(note.unwrap_or_else(|| NOT_UNDONE.to_string())));
        }
        _ => {}
    }
    if db.life_receipt_newer(space, &r).await? {
        return Ok(Undo::Newer);
    }
    let detail: Value = serde_json::from_str(&r.detail).unwrap_or(Value::Null);
    match r.action.as_str() {
        "reminder.arm" => {
            db.life_reminders_drop(space, &r.id).await?;
        }
        "pocket.create" => {
            let Some(pocket) = detail.get("pocket_id").and_then(Value::as_str) else {
                return Ok(Undo::Failed(format!("{COULDNT} find the link to end.")));
            };
            match deps.pockets.guests_acted(space, pocket).await {
                Ok(0) => {}
                Ok(n) => {
                    db.life_receipt_mark(space, &r.id, "not_undoable").await?;
                    return Ok(Undo::NotUndoable(format!("{} already opened it.", plural(n, "friend"))));
                }
                Err(e) => return Ok(Undo::Failed(format!("{COULDNT} check the link: {}.", clip(&e, 160).trim_end_matches('.')))),
            }
            if let Err(e) = deps.pockets.end(space, pocket).await {
                return Ok(Undo::Failed(format!("{COULDNT} end the link: {}.", clip(&e, 160).trim_end_matches('.'))));
            }
        }
        // Lives only on the card
        "draft.text" => {}
        _ => return Ok(Undo::NotUndoable(NOT_UNDONE.to_string())),
    }
    if db.life_receipt_mark(space, &r.id, "undone").await? {
        db.life_step_undone(space, &r.moment_id, &r.step_key, now).await?;
        Ok(Undo::Undone)
    } else {
        Ok(Undo::AlreadyUndone)
    }
}

/// Undo all for a Moment: every undoable receipt, newest first. Returns each receipt's outcome.
pub async fn undo_all(db: &Database, deps: &Deps, space: &SpaceId, moment_id: &str, now: DateTime<Utc>) -> Result<Vec<(String, Undo)>, RunError> {
    let mut out = Vec::new();
    for r in db.life_receipts(space, moment_id).await? {
        if r.undo == "undoable" {
            let u = undo_receipt(db, deps, space, &r.id, now).await?;
            out.push((r.id, u));
        }
    }
    Ok(out)
}

/// The `.ics` for a Moment whose `calendar.add` ran after the yes; `None` before that, so the
/// file is never offered for something the person hasn't said yes to.
pub async fn event_ics(db: &Database, space: &SpaceId, id: &str, now: DateTime<Utc>) -> Result<Option<String>, RunError> {
    let Some(m) = db.life_moment(space, id).await? else { return Ok(None) };
    let offered = db.life_receipts(space, id).await?.iter().any(|r| r.action == "calendar.add");
    if !offered {
        return Ok(None);
    }
    let ctx = Ctx::of(&m, facts_of(db, space, &m).await?, now, Started::Background);
    let location = ["place.address", "hotel.address", "dest.city"].iter().find_map(|k| ctx.fact(k));
    let all_day = matches!(Kind::parse(&m.kind), Some(Kind::BirthdayMine | Kind::BirthdayTheirs)).then(|| ctx.local_date(m.starts_at));
    Ok(Some(event_ics::render(&IcsEvent {
        uid: format!("{}@kwant.si", m.id),
        title: m.title.clone(),
        starts_at: m.starts_at,
        ends_at: m.ends_at,
        all_day,
        location,
        stamp: now,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_working_days_skip_the_weekend() {
        // Wed Dec 23 2026 → Wed Dec 16
        let d = NaiveDate::from_ymd_opt(2026, 12, 23).unwrap();
        assert_eq!(working_days_before(d, 5), NaiveDate::from_ymd_opt(2026, 12, 16).unwrap());
        // Mon Dec 21 → Mon Dec 14
        let d = NaiveDate::from_ymd_opt(2026, 12, 21).unwrap();
        assert_eq!(working_days_before(d, 5), NaiveDate::from_ymd_opt(2026, 12, 14).unwrap());
    }

    #[test]
    fn a_list_item_with_an_invented_quote_is_dropped_and_ideas_stay() {
        let verb = Verb::GenList { template: "gift_ideas".into() };
        let item = |text: &str, quote: Option<&str>, idea: bool| GenItem { text: text.into(), quote: quote.map(Into::into), idea };
        let items = [
            item("Shoe size 42", Some("she wears 42"), false),
            item("Shoe size 44", Some("she wears size 44 now"), false),
            item("Lego Bonsai", None, true),
            item("Loves tea", None, false),
        ];
        let out = check_gen(shape_of(&verb), &items, "Anna said: she wears 42 and likes plants").unwrap();
        let kept = out["items"].as_array().unwrap();
        assert_eq!(kept.len(), 2, "{out}");
        assert_eq!(kept[0]["text"], "Shoe size 42");
        assert_eq!(kept[1]["idea"], true);
    }

    #[test]
    fn a_note_or_draft_is_exactly_one_idea_item() {
        let idea = |text: &str| GenItem { text: text.into(), quote: None, idea: true };
        let fact = GenItem { text: "Happy birthday".into(), quote: None, idea: false };
        let src = "Anna's birthday is Friday";
        let note = check_gen(GenShape::Note, &[idea("Bring cake")], src).unwrap();
        assert_eq!(note["type"], "note");
        let draft = check_gen(GenShape::Draft, &[idea("Happy birthday, Anna!")], src).unwrap();
        assert_eq!((draft["type"].as_str(), draft["sent"].as_bool()), (Some("draft"), Some(false)));
        assert!(check_gen(GenShape::Note, &[idea("a"), idea("b")], src).unwrap_err().contains("2 answers"));
        assert!(check_gen(GenShape::Draft, &[], src).is_err());
        assert!(check_gen(GenShape::Draft, &[fact], src).unwrap_err().contains("suggestion"));
        assert!(check_gen(GenShape::Note, &[idea("   ")], src).unwrap_err().contains("empty"));
    }

    #[test]
    fn an_empty_or_stale_answer_fails_the_data_check() {
        let now = Utc::now();
        let ask = DataAsk::Weather { place: "Lisbon".into(), at: now };
        let a = |value: Value, age: i64, ttl: i64| DataAnswer { value, fetched_at: now - Duration::seconds(age), ttl_secs: ttl, credit: None };
        assert!(check_data(&ask, &a(json!({"t": 18}), 10, 3600), now).is_ok());
        assert!(check_data(&ask, &a(json!({}), 10, 3600), now).is_err());
        assert!(check_data(&ask, &a(Value::Null, 10, 3600), now).is_err());
        assert!(check_data(&ask, &a(json!({"t": 18}), 7200, 3600), now).unwrap_err().contains("out of date"));
    }

    #[test]
    fn map_links_are_https_and_encode_the_place() {
        let v = maps_links("Rua Augusta 1, Lisboa & co", "walking");
        let g = v["google"].as_str().unwrap();
        assert!(g.starts_with("https://www.google.com/maps/dir/?api=1&destination=Rua+Augusta+1%2C+Lisboa+%26+co"), "{g}");
        assert!(g.ends_with("travelmode=walking"));
        assert!(v["apple"].as_str().unwrap().ends_with("dirflg=w"));
    }
}
