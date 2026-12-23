//! kwant Life's first read, "Here's what I found" (onboarding spec §6, slice G1h).
//!
//! `POST /api/life/onboarding/first-read` syncs every enabled source of the space now, in
//! parallel and bounded, and answers with what is already stored: the space's next Moments as
//! Today shows them, what the person told kwant about themselves, and their people.
//!
//! - **Bounded.** At most [`PARALLEL`] syncs at once, a per-source deadline and one overall
//!   deadline ([`Limits`]). A sync still running at its deadline keeps running detached (each
//!   signal commits on its own) and reports `timeout` with [`TIMEOUT_LINE`].
//! - **Model reads.** Started by the person ([`Started::Person`]), at most [`MODEL_READS_PER_RUN`]
//!   per run and while the space has fewer than [`FIRST_READ_PERSON_READS_PER_DAY`] person reads
//!   today; past either, a read returns [`ReadError::Deferred`] before anything is claimed or sent,
//!   and the background sync reads that item later.
//! - **Composio calls.** At most [`COMPOSIO_CALLS_PER_RUN`] per run ([`CallBudget`]).
//! - **One at a time** per space ([`crate::db::Database::life_first_read_begin`]), held until the
//!   last detached sync ends: a second call meanwhile is 409 `running`.
//! - **No sends.** It never runs a Moment's steps, so it makes no draft and sends nothing.

use crate::db::life::LifeMoment;
use crate::db::life_first_read::PersonBirthday;
use crate::db::life_sources::LifeSourceRow;
use crate::db::spaces::SpaceId;
use crate::db::DbError;
use crate::life::reader::{LifeReader, ReadError, ReadOutput, ReadRequest, Started};
use crate::life::sources::{CallBudget, SyncCtx, Synced};
use crate::life::today::PrepCard;
use crate::life::vcard::Bday;
use crate::server::AppState;
use chrono::{DateTime, Duration, NaiveDate, Utc};
use serde::Serialize;
use std::sync::atomic::{AtomicI64, AtomicU8, Ordering};
use std::sync::Arc;

/// Model reads one first read may make (§6).
pub const MODEL_READS_PER_RUN: u8 = 5;
/// Person reads a space may have made today before a first read stops reading (§6: "Look
/// again" pressed many times can't run up model reads).
pub const FIRST_READ_PERSON_READS_PER_DAY: i64 = 15;
/// Composio calls one first read may make (§5.8, §6).
pub const COMPOSIO_CALLS_PER_RUN: u32 = 50;
/// Syncs running at once.
pub const PARALLEL: usize = 4;
/// Cards shown.
pub const MAX_CARDS: usize = 3;
/// Cards start within this many days.
pub const CARD_DAYS: i64 = 60;
/// Nothing (no Moment, no birthday) within this many days is `empty`.
pub const EMPTY_DAYS: i64 = 120;
pub const TIMEOUT_LINE: &str = "Still reading; it'll show up in Today.";
pub const EMPTY_LINE: &str = "Nothing coming up yet; I'll keep watching.";
/// What a source the person told about themselves says it came from.
pub const ABOUT_SOURCE: &str = "you told me";

/// The deadlines: 20 s overall and 12 s per source; tests pass shorter ones.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub overall: std::time::Duration,
    pub per_source: std::time::Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { overall: std::time::Duration::from_secs(20), per_source: std::time::Duration::from_secs(12) }
    }
}

/// Syncs one source: [`Sources`] in the server, a stub in tests.
#[async_trait::async_trait]
pub trait Syncer: Send + Sync + 'static {
    async fn sync(&self, state: &AppState, row: &LifeSourceRow, ctx: &SyncCtx) -> Synced;
}

/// The server's syncer: [`crate::life::sources::sync`].
pub struct Sources;

#[async_trait::async_trait]
impl Syncer for Sources {
    async fn sync(&self, state: &AppState, row: &LifeSourceRow, ctx: &SyncCtx) -> Synced {
        crate::life::sources::sync(state, row, ctx).await
    }
}

/// Why a first read didn't run.
#[derive(Debug)]
pub enum Refused {
    /// One is already running for the space (409 `running`).
    Running,
    /// Life is off for the space (409 `life_off`): there is nothing to read into.
    LifeOff,
    Failed(DbError),
}

impl From<DbError> for Refused {
    fn from(e: DbError) -> Self {
        Refused::Failed(e)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SourceLine {
    pub id: String,
    pub kind: String,
    pub label: String,
    /// `ok`, `waiting`, `reconnect` (the person has to sign in to this app again), `error` or
    /// `timeout`.
    pub status: &'static str,
    pub signals: usize,
    pub line: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AboutItem {
    pub key: String,
    pub statement: String,
    pub source: &'static str,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct NextBirthday {
    pub name: String,
    /// `MM-DD`, never a year.
    pub date: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct People {
    pub count: i64,
    pub next_birthday: Option<NextBirthday>,
}

/// The answer.
#[derive(Debug, Clone, Serialize)]
pub struct Preview {
    /// `done`, `partial` or `empty`.
    pub state: &'static str,
    pub sources: Vec<SourceLine>,
    pub moments: Vec<PrepCard>,
    pub about: Vec<AboutItem>,
    pub people: People,
    pub line: Option<&'static str>,
}

/// How one source's sync ended, as the run saw it.
enum Outcome {
    Done(Synced),
    Timeout,
    /// The sync task panicked.
    Broke,
}

/// The run's reader: the person started it, at most [`MODEL_READS_PER_RUN`] reads, and only
/// while the space has fewer than [`FIRST_READ_PERSON_READS_PER_DAY`] person reads today.
struct CappedReader {
    state: AppState,
    inner: Arc<dyn LifeReader>,
    left: AtomicU8,
    /// Reads of this run past the daily check and not yet back: a read claims its `life_reads`
    /// row inside `inner`, so the check counts these too and parallel reads can't pass 15 together
    /// (a read may be counted twice for a moment, which only defers it).
    in_flight: AtomicI64,
}

/// Takes one from `left` while any is left.
fn take_one(left: &AtomicU8) -> bool {
    let mut n = left.load(Ordering::SeqCst);
    while n > 0 {
        match left.compare_exchange(n, n - 1, Ordering::SeqCst, Ordering::SeqCst) {
            Ok(_) => return true,
            Err(now) => n = now,
        }
    }
    false
}

struct InFlight<'a>(&'a AtomicI64);

impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

#[async_trait::async_trait]
impl LifeReader for CappedReader {
    async fn read(&self, req: &ReadRequest) -> Result<ReadOutput, ReadError> {
        let state = &self.state;
        // Forgotten (or switched off) mid-read: nothing is claimed for a space without Life
        let on = state.db.life_settings(&SpaceId::new(req.space_id.clone())).await.map(|s| s.on).unwrap_or(false);
        if !on {
            return Err(ReadError::Deferred);
        }
        if !take_one(&self.left) {
            return Err(ReadError::Deferred);
        }
        let ahead = self.in_flight.fetch_add(1, Ordering::SeqCst);
        let _in_flight = InFlight(&self.in_flight);
        let tz = state.db.get_setting(crate::server::bot_actions::TIMEZONE_SETTING).await.ok().flatten().unwrap_or_default();
        let (_, day, _) = crate::server::spend_stop::day_at(&tz, state.spend.now());
        let today = state.db.life_reads_on(&req.space_id, &day.to_string(), false).await.unwrap_or(i64::MAX);
        if today.saturating_add(ahead) >= FIRST_READ_PERSON_READS_PER_DAY {
            return Err(ReadError::Deferred);
        }
        let mut req = req.clone();
        req.started = Started::Person;
        self.inner.read(&req).await
    }
}

/// Runs the first read for `space`. `reader` is the server's (`server_reader`) or a test stub;
/// every model read goes through it with the run's caps around it.
pub async fn run(state: &AppState, space: &SpaceId, syncer: Arc<dyn Syncer>, reader: Arc<dyn LifeReader>, limits: Limits) -> Result<Preview, Refused> {
    let held = state.db.life_first_read_begin(space).ok_or(Refused::Running)?;
    if !state.db.life_settings(space).await?.on {
        return Err(Refused::LifeOff);
    }
    let started = crate::clock::now();
    state.db.life_first_read_ran(space, started).await?;
    let rows: Vec<LifeSourceRow> = state.db.life_sources(space.as_str()).await?.into_iter().filter(|r| r.enabled && r.kind != "chat").collect();

    let ctx = SyncCtx {
        started: Started::Person,
        reader: Some(Arc::new(CappedReader { state: state.clone(), inner: reader, left: AtomicU8::new(MODEL_READS_PER_RUN), in_flight: AtomicI64::new(0) })),
        calls: Some(Arc::new(CallBudget::new(COMPOSIO_CALLS_PER_RUN))),
    };
    let deadline = tokio::time::Instant::now() + limits.overall;
    let gate = Arc::new(tokio::sync::Semaphore::new(PARALLEL));
    let mut waits = Vec::with_capacity(rows.len());
    for row in &rows {
        let (tx, rx) = tokio::sync::oneshot::channel::<Outcome>();
        let (state, row, ctx, syncer, gate, held) = (state.clone(), row.clone(), ctx.clone(), syncer.clone(), gate.clone(), held.clone());
        tokio::spawn(async move {
            // Held until this sync ends, detached or not: "Look again" waits for it
            let Ok(permit) = gate.acquire_owned().await else { return };
            // Its own task, so a deadline never cancels it: what it read commits and Today shows it
            let mut job = tokio::spawn(async move { syncer.sync(&state, &row, &ctx).await });
            let outcome = match tokio::time::timeout(limits.per_source, &mut job).await {
                Ok(Ok(synced)) => Outcome::Done(synced),
                Ok(Err(_)) => Outcome::Broke,
                Err(_) => {
                    let _ = tx.send(Outcome::Timeout);
                    let _ = job.await;
                    drop((permit, held));
                    return;
                }
            };
            // Free before the answer, so the run that answers can be followed by the next one
            drop((permit, held));
            let _ = tx.send(outcome);
        });
        waits.push(rx);
    }
    let mut sources = Vec::with_capacity(rows.len());
    for (row, rx) in rows.iter().zip(waits) {
        let outcome = match tokio::time::timeout_at(deadline, rx).await {
            Ok(Ok(o)) => o,
            Ok(Err(_)) => Outcome::Broke,
            Err(_) => Outcome::Timeout,
        };
        if let Some(line) = source_line(row, outcome) {
            sources.push(line);
        }
    }

    let now = crate::clock::now();
    let tz = crate::life::sources::person_tz(state).await;
    let focus = state.db.life_first_read_focus(space).await;
    let moments = state.db.life_today_moments(space, now).await?;
    let soon = moments.iter().any(|m| m.starts_at <= now + Duration::days(EMPTY_DAYS));
    let picked = pick(&moments, focus.as_deref(), now);
    let mut rows_of = state.db.life_card_rows(space, picked.iter().map(|&i| moments[i].clone()).collect()).await?;
    rows_of.sort_by_key(|r| picked.iter().position(|&i| moments[i].id == r.moment.id).unwrap_or(usize::MAX));
    let cards: Vec<PrepCard> = rows_of.iter().map(|r| crate::life::today::card(r, &tz, false)).collect();

    let about = state.db.life_first_read_about(space).await.into_iter().map(|a| AboutItem { key: a.key, statement: a.statement, source: ABOUT_SOURCE }).collect();
    let (count, born) = state.db.life_first_read_people(space).await;
    let (_, today, _) = crate::server::spend_stop::day_at(&tz, now);
    let next = next_birthday(&born, today);
    let birthday_soon = next.as_ref().is_some_and(|(_, on)| *on <= today + Duration::days(EMPTY_DAYS));
    let people = People { count, next_birthday: next.map(|(b, _)| b) };

    let (state_word, line) = if !soon && !birthday_soon {
        ("empty", Some(EMPTY_LINE))
    } else if sources.iter().any(|s| s.status != "ok") {
        ("partial", None)
    } else {
        ("done", None)
    };
    Ok(Preview { state: state_word, sources, moments: cards, about, people, line })
}

/// The source's line, or `None` when it went away mid-read (deleted or forgotten).
fn source_line(row: &LifeSourceRow, outcome: Outcome) -> Option<SourceLine> {
    const COULD_NOT: &str = "kwant couldn't read this one yet.";
    let (status, signals, line) = match outcome {
        Outcome::Done(s) => match s.status {
            "gone" => return None,
            "ok" => ("ok", s.signals, found_line(&row.kind, s.signals, s.events)),
            "waiting" => ("waiting", s.signals, s.error.unwrap_or_else(|| COULD_NOT.into())),
            "reconnect" => ("reconnect", s.signals, s.error.unwrap_or_else(|| COULD_NOT.into())),
            _ => ("error", s.signals, s.error.unwrap_or_else(|| COULD_NOT.into())),
        },
        Outcome::Timeout => ("timeout", 0, TIMEOUT_LINE.to_string()),
        Outcome::Broke => ("error", 0, COULD_NOT.to_string()),
    };
    Some(SourceLine { id: row.id.clone(), kind: row.kind.clone(), label: row.label.clone(), status, signals, line })
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The line a source that read fine shows: counts only, never the source's text.
pub fn found_line(kind: &str, signals: usize, events: usize) -> String {
    let ready = plural(signals, "thing worth getting ready for", "things worth getting ready for");
    match kind {
        "ics" if events > 0 => format!("{}, {ready}", plural(events, "event", "events")),
        _ if signals > 0 => ready,
        _ => "Nothing new here yet.".to_string(),
    }
}

/// The Moment kinds a `focus` answer puts first (§2.1).
pub fn focus_kinds(focus: Option<&str>) -> &'static [&'static str] {
    match focus {
        Some("trips") => &["trip"],
        Some("birthdays") => &["birthday_mine", "birthday_theirs"],
        Some("appointments") => &["appointment"],
        Some("bills") => &["renewal", "return_by"],
        _ => &[],
    }
}

/// Which Moments the first read shows, as indexes into `moments`, in the order shown: at most
/// [`MAX_CARDS`] starting within [`CARD_DAYS`]; the `focus` kind first, then one of each other
/// kind, then the rest, each by start.
pub fn pick(moments: &[LifeMoment], focus: Option<&str>, now: DateTime<Utc>) -> Vec<usize> {
    let items: Vec<(&str, DateTime<Utc>, &str)> = moments.iter().map(|m| (m.kind.as_str(), m.starts_at, m.id.as_str())).collect();
    order(&items, focus, now)
}

/// [`pick`] on `(kind, starts_at, id)`.
pub fn order(items: &[(&str, DateTime<Utc>, &str)], focus: Option<&str>, now: DateTime<Utc>) -> Vec<usize> {
    let until = now + Duration::days(CARD_DAYS);
    let mut by_start: Vec<usize> = (0..items.len()).filter(|&i| items[i].1 <= until).collect();
    by_start.sort_by(|&a, &b| (items[a].1, items[a].2).cmp(&(items[b].1, items[b].2)));
    let first = focus_kinds(focus);
    let mut chosen: Vec<usize> = by_start.iter().copied().filter(|&i| first.contains(&items[i].0)).take(MAX_CARDS).collect();
    let mut rest = Vec::new();
    for &i in &by_start {
        if chosen.contains(&i) {
            continue;
        }
        let kind = items[i].0;
        if rest.iter().chain(&chosen).any(|&j: &usize| items[j].0 == kind) {
            continue;
        }
        rest.push(i);
    }
    for &i in &by_start {
        if !chosen.contains(&i) && !rest.contains(&i) {
            rest.push(i);
        }
    }
    let focused = chosen.len();
    chosen.extend(rest);
    chosen.truncate(MAX_CARDS);
    // Past the focus cards, show them by start
    let (_, tail) = chosen.split_at_mut(focused.min(MAX_CARDS));
    tail.sort_by(|&a, &b| (items[a].1, items[a].2).cmp(&(items[b].1, items[b].2)));
    chosen
}

/// The next birthday on or after `today`, with its date. A 29 February birthday falls on
/// 28 February in other years ([`Bday::next_on_or_after`]).
pub fn next_birthday(born: &[PersonBirthday], today: NaiveDate) -> Option<(NextBirthday, NaiveDate)> {
    born.iter()
        .filter_map(|p| {
            let (m, d) = p.birthday.split_once('-')?;
            let bday = Bday { year: None, month: m.parse().ok()?, day: d.parse().ok()? };
            let on = bday.next_on_or_after(today)?;
            Some((NextBirthday { name: p.name.clone(), date: p.birthday.clone() }, on))
        })
        .min_by(|a, b| (a.1, &a.0.name).cmp(&(b.1, &b.0.name)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(day: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2027, 1, day, 9, 0, 0).unwrap()
    }

    #[test]
    fn focus_kind_comes_first_then_distinct_kinds_by_start() {
        let now = at(1);
        let items = [("appointment", at(2), "a"), ("appointment", at(3), "b"), ("trip", at(20), "c"), ("renewal", at(10), "d")];
        // No focus: one of each kind first, by start
        assert_eq!(order(&items, None, now), vec![0, 3, 2]);
        // Trips first, then the others by start
        assert_eq!(order(&items, Some("trips"), now), vec![2, 0, 3]);
        // Bills: renewals and return-bys
        assert_eq!(order(&items, Some("bills"), now), vec![3, 0, 2]);
        // "everything" is no preference
        assert_eq!(order(&items, Some("everything"), now), order(&items, None, now));
    }

    #[test]
    fn only_moments_within_60_days_and_at_most_3() {
        let now = at(1);
        let late = now + Duration::days(CARD_DAYS + 1);
        let items = [("trip", late, "a"), ("trip", at(2), "b"), ("trip", at(3), "c"), ("trip", at(4), "d"), ("trip", at(5), "e")];
        assert_eq!(order(&items, Some("trips"), now), vec![1, 2, 3]);
        assert_eq!(order(&items[..1], None, now), Vec::<usize>::new());
    }

    #[test]
    fn lines_count_and_never_quote() {
        assert_eq!(found_line("ics", 2, 14), "14 events, 2 things worth getting ready for");
        assert_eq!(found_line("ics", 1, 1), "1 event, 1 thing worth getting ready for");
        assert_eq!(found_line("mailbox", 0, 0), "Nothing new here yet.");
        assert_eq!(found_line("vcard", 3, 0), "3 things worth getting ready for");
    }

    #[test]
    fn next_birthday_skips_past_and_bad_dates() {
        let today = NaiveDate::from_ymd_opt(2027, 3, 10).unwrap();
        let p = |n: &str, b: &str| PersonBirthday { name: n.into(), birthday: b.into() };
        let born = [p("Ana", "03-01"), p("Mom", "04-02"), p("Bad", "13-40"), p("Leap", "02-29")];
        let (next, on) = next_birthday(&born, today).unwrap();
        assert_eq!(next, NextBirthday { name: "Mom".into(), date: "04-02".into() });
        assert_eq!(on, NaiveDate::from_ymd_opt(2027, 4, 2).unwrap());
        assert_eq!(next_birthday(&[p("Bad", "xx")], today), None);
    }

    #[test]
    fn call_budget_stops_at_its_cap() {
        let b = CallBudget::new(COMPOSIO_CALLS_PER_RUN);
        let ok = (0..60).filter(|_| b.claim()).count();
        assert_eq!(ok, 50);
        assert_eq!(b.used(), 50);
    }
}
