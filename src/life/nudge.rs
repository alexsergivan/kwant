//! kwant Life nudges (spec autonomy/kwant-life/spec.md §5.4, §6, §11 row S10): the life loop's
//! 60-second tick. It first removes old map and weather answers, whose keys hold addresses, also
//! after Life was turned off; then it returns while no space has Life on.
//!
//! Per space with Life on, it
//! - looks leave-by up again at T−1d, T−90 min and T−(lead+15 min); a move of 5 minutes or more
//!   moves the nudge and writes one "Done quietly" line (§6.3);
//! - sends nudges: a Moment that became ready (`life_ready`), a reminder the person's yes armed,
//!   and the three critical reasons below (`life_now`).
//!
//! The quiet budget (§6.1): at most `life_spaces.quiet_max` non-critical pushes per local day,
//! taken in one statement ([`Database::life_nudge_take`]). Quiet hours (22:00–07:00 by default)
//! hold them until morning, and they count on the day they go out. Only [`Critical`] skips the
//! budget and quiet hours, with its own cap of [`CRITICAL_MAX`] a day; nothing a playbook says
//! can make a nudge critical (its checker refuses the flag, and this file never reads one). The
//! day and the hours are the person's (`TIMEZONE_SETTING`), never the server's.
//!
//! Every push goes through `continuity::notify_in`, so the person's notify kinds, push and
//! Telegram apply. A push holds a short title and line, no source quote, secrets masked.

use crate::db::life::{LifeFact, LifeMoment};
use crate::db::life_nudge::{ready_reason, DueReminder};
use crate::db::spaces::SpaceId;
use crate::db::{Database, DbError};
use crate::life::deps::{DataAsk, Deps};
use crate::life::fact_names::facts_of;
use crate::life::playbook::{Kind, Verb};
use crate::life::runner::{known_fact, playbook_for, route_start, ARRIVE_BUFFER_MIN};
use crate::life::today;
use async_trait::async_trait;
use chrono::{DateTime, Duration, NaiveTime, Utc};
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

pub const TICK: std::time::Duration = std::time::Duration::from_secs(60);
/// Critical nudges a day, whatever the budget says (§6.2).
pub const CRITICAL_MAX: i64 = 6;
/// The leave-by nudge goes out this long before the leave time.
pub const LEAVE_LEAD_MIN: i64 = 10;
/// A leave time that moved by this much moves the nudge (§6.3).
pub const MOVE_MIN: i64 = 5;
/// Critical means acting is needed within this long.
const CRITICAL_WITHIN_MIN: i64 = 120;
/// A ready Moment is worth a push for this long after it became ready.
const READY_FOR_HOURS: i64 = 24;
/// A reminder this late is marked done without a push.
const REMINDER_LATE_HOURS: i64 = 12;
/// Map lookups per space per tick.
const LOOKUPS_PER_TICK: usize = 3;
/// The budget's range (§6.1).
const QUIET_MAX_RANGE: (i64, i64) = (0, 10);
const TITLE_MAX: usize = 60;

pub const KIND_READY: &str = "life_ready";
pub const KIND_NOW: &str = "life_now";

/// The only reasons a nudge is critical (§6.2). There is no other way in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Critical {
    /// Time to leave for an appointment or a flight.
    LeaveBy,
    /// The time or gate of something today changed at the source.
    ChangedToday,
    /// A check-in window closes within 2 hours.
    CheckinClosing,
}

impl Critical {
    pub const ALL: [Critical; 3] = [Critical::LeaveBy, Critical::ChangedToday, Critical::CheckinClosing];

    pub fn code(self) -> &'static str {
        match self {
            Critical::LeaveBy => "leave_by",
            Critical::ChangedToday => "changed_today",
            Critical::CheckinClosing => "checkin_closing",
        }
    }
}

/// One push, as it goes out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sent {
    pub kind: &'static str,
    pub moment_id: String,
    pub title: String,
    pub body: String,
    pub critical: Option<Critical>,
}

/// Where a nudge goes. Production: [`Notify`] (`continuity::notify_in`); tests: a fake phone.
#[async_trait]
pub trait Push: Send + Sync {
    async fn push(&self, space: &SpaceId, sent: &Sent);
}

/// What one tick did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct TickReport {
    pub sent: usize,
    /// Due but held: quiet hours, the budget, or the critical cap.
    pub held: usize,
    pub looked_up: usize,
    pub moved: usize,
}

struct Candidate {
    moment_id: String,
    reason: String,
    critical: Option<Critical>,
    kind: &'static str,
    title: String,
    body: String,
    due: DateTime<Utc>,
    reminder: Option<String>,
    /// "Changed today": what the loop saw, noted only once the nudge has gone out, so a held
    /// change is offered again on the next tick.
    watch: Option<String>,
}

/// One tick over every space with Life on. `now` is the (moved, in tests) clock.
pub async fn tick(db: &Database, deps: &Deps, out: &dyn Push, now: DateTime<Utc>) -> Result<TickReport, DbError> {
    let mut report = TickReport::default();
    if let Err(e) = db.life_geo_cache_prune(now).await {
        tracing::warn!(error = %e, "kwant Life: old map answers could not be removed");
    }
    if !db.any_life_on() {
        return Ok(report);
    }
    let tz = person_tz(db).await;
    for space in db.life_spaces_on().await? {
        tick_space(db, deps, out, &space, &tz, now, &mut report).await?;
    }
    Ok(report)
}

/// The person's zone (Settings), or UTC. Never the server's.
async fn person_tz(db: &Database) -> String {
    let saved = db.get_setting(crate::server::bot_actions::TIMEZONE_SETTING).await.ok().flatten();
    saved.map(|z| z.trim().to_string()).filter(|z| !z.is_empty()).unwrap_or_else(|| "UTC".into())
}

async fn tick_space(db: &Database, deps: &Deps, out: &dyn Push, space: &SpaceId, tz: &str, now: DateTime<Utc>, report: &mut TickReport) -> Result<(), DbError> {
    let s = db.life_settings(space).await?;
    if !s.on {
        return Ok(());
    }
    let mut moments = db.life_live_moments(space, now - Duration::days(1)).await?;

    if s.geo_on {
        let mut left = LOOKUPS_PER_TICK;
        for m in &moments {
            if left == 0 {
                break;
            }
            if recheck_leave(db, deps, space, m, tz, now, report).await? {
                left -= 1;
            }
        }
        // A lookup can take a while, and a source or the person may have changed a Moment meanwhile
        if left < LOOKUPS_PER_TICK {
            moments = db.life_live_moments(space, now - Duration::days(1)).await?;
        }
    }

    let mut cands = Vec::new();
    reminders(db, space, &moments, tz, now, &mut cands).await?;
    for m in &moments {
        let facts = db.life_facts(space, &m.id).await?;
        // Facts from a newer version than `m` would be noted as seen under the old one, and that
        // change never announced: the next tick reads both again
        if !db.life_moment(space, &m.id).await?.is_some_and(|x| x.version == m.version && x.state == m.state) {
            continue;
        }
        // One push per change: "Changed today" already says to look at the card again
        if !changed_today(db, space, m, &facts, tz, now, &mut cands).await? {
            ready(db, space, m, now, &mut cands).await?;
        }
        checkin_closing(m, &facts, tz, now, &mut cands);
    }

    // Critical first, then the rest, each oldest first
    cands.sort_by_key(|c| (c.critical.is_none(), c.due));
    let day = today::day(tz, now);
    let quiet = in_quiet_hours(tz, now, &s.quiet_from, &s.quiet_to);
    let quiet_max = s.quiet_max.clamp(QUIET_MAX_RANGE.0, QUIET_MAX_RANGE.1);
    for c in cands {
        let critical = c.critical.is_some();
        if !critical && quiet {
            report.held += 1;
            continue;
        }
        let cap = if critical { CRITICAL_MAX } else { quiet_max };
        if db.life_nudge_take(space, &c.moment_id, &c.reason, critical, day, cap, now).await? {
            let sent = Sent { kind: c.kind, moment_id: c.moment_id.clone(), title: c.title, body: c.body, critical: c.critical };
            out.push(space, &sent).await;
            report.sent += 1;
        } else if !db.life_nudge_sent(space, &c.moment_id, &c.reason).await? {
            report.held += 1;
            continue;
        }
        // Sent now or by an earlier (or racing) tick: the reminder is done, the change announced
        if let Some(id) = &c.reminder {
            db.life_reminder_fired(space, id, now).await?;
        }
        if let Some(seen) = &c.watch {
            db.life_watch_put(space, &c.moment_id, seen, now).await?;
        }
    }
    Ok(())
}

/// Text for a push: one line, secrets masked, clipped.
fn line(text: &str, max: usize) -> String {
    today::one_line(&crate::mail::safety::mask_secrets(text), max)
}

fn title_of(m: &LifeMoment) -> String {
    line(&m.title, TITLE_MAX)
}

fn instant(v: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(v.trim()).ok().map(|d| d.with_timezone(&Utc))
}

fn fact<'a>(facts: &'a [LifeFact], key: &str) -> Option<&'a str> {
    facts.iter().find(|f| f.key == key).map(|f| f.value.as_str())
}

/// Leave-by is for appointments and flights only, and only from their own `data.route` step.
fn route_step(m: &LifeMoment) -> Option<(&'static str, &'static str, i64)> {
    if !matches!(Kind::parse(&m.kind), Some(Kind::Appointment | Kind::Trip)) {
        return None;
    }
    playbook_for(m)?.steps.iter().find_map(|s| match &s.verb {
        Verb::DataRoute { to, arrive_before_min } => {
            Some((s.key.as_str(), to.as_str(), i64::from(arrive_before_min.unwrap_or(ARRIVE_BUFFER_MIN))))
        }
        _ => None,
    })
}

fn in_quiet_hours(tz: &str, now: DateTime<Utc>, from: &str, to: &str) -> bool {
    let hhmm = |s: &str, d: u32| NaiveTime::parse_from_str(s.trim(), "%H:%M").unwrap_or_else(|_| NaiveTime::from_hms_opt(d, 0, 0).unwrap_or_default());
    let (from, to) = (hhmm(from, 22), hhmm(to, 7));
    let t = crate::routines::local_datetime(tz, now).ok().flatten().unwrap_or_else(|| now.naive_utc()).time();
    match from.cmp(&to) {
        std::cmp::Ordering::Equal => false,
        std::cmp::Ordering::Less => from <= t && t < to,
        std::cmp::Ordering::Greater => t >= from || t < to,
    }
}

// ---------------------------------------------------------------- leave-by (§6.3)

/// Whether a leave time was worked out for the start the Moment has now. After a source change
/// the step still holds the time for the old start, and that one must never be pushed.
fn same_start(arrive_by: DateTime<Utc>, before_min: i64, start: DateTime<Utc>) -> bool {
    (arrive_by + Duration::minutes(before_min) - start).num_seconds().abs() < 60
}

/// Looks the drive up again when a checkpoint is due. True when it asked the map.
async fn recheck_leave(db: &Database, deps: &Deps, space: &SpaceId, m: &LifeMoment, tz: &str, now: DateTime<Utc>, report: &mut TickReport) -> Result<bool, DbError> {
    let Some((key, to, before)) = route_step(m) else { return Ok(false) };
    let Some(row) = db.life_steps(space, &m.id).await?.into_iter().find(|s| s.step_key == key && s.state == "ready") else { return Ok(false) };
    let Some(old) = row.result else { return Ok(false) };
    let Ok(mut r) = serde_json::from_str::<Value>(&old) else { return Ok(false) };
    let read = |k: &str| r.get(k).and_then(Value::as_str).and_then(instant);
    let (Some(arrive_by), Some(leave_at)) = (read("arrive_by"), read("leave_at")) else { return Ok(false) };
    let start = arrive_by + Duration::minutes(before);
    let nudge_at = leave_at - Duration::minutes(LEAVE_LEAD_MIN);
    if now >= nudge_at {
        return Ok(false);
    }
    // After the yes ran, the drive matters only while a leave reminder still waits (not undone)
    if m.state == "done" && !db.life_reminders(space, &m.id).await?.iter().any(|x| x.at_key == key && x.fired_at.is_none()) {
        return Ok(false);
    }
    let mut checked: Vec<String> = r.get("rechecked").and_then(Value::as_array).map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default();
    let points_for = |nudge_at: DateTime<Utc>| [("d1", start - Duration::days(1)), ("m90", start - Duration::minutes(90)), ("pre", nudge_at - Duration::minutes(15))];
    // The runner's own lookup counts for every checkpoint it came after (until the first recheck,
    // which keeps its own list)
    let first = if checked.is_empty() { read("fetched_at").filter(|f| *f <= now) } else { None };
    if !points_for(nudge_at).iter().any(|(k, t)| now >= *t && !checked.iter().any(|c| c == k) && first.is_none_or(|f| f < *t)) {
        return Ok(false);
    }
    let facts = facts_of(db, space, m).await?;
    if !same_start(arrive_by, before, route_start(m, &facts, to)) {
        return Ok(false);
    }
    let Some(place) = known_fact(&facts, to) else { return Ok(false) };
    let ask = DataAsk::Route { to: place.to_string(), arrive_by, travel: "driving".into() };
    let answer = deps.data.fetch(space, &ask).await;
    report.looked_up += 1;
    let mut moved = None;
    if let Ok(a) = &answer {
        let minutes = a.value.get("minutes").and_then(Value::as_f64).filter(|n| n.is_finite() && *n >= 0.0 && *n <= 24.0 * 60.0);
        if let Some(min) = minutes {
            let new_leave = arrive_by - Duration::minutes(min.ceil() as i64);
            if (new_leave - leave_at).num_minutes().abs() >= MOVE_MIN {
                r["value"] = a.value.clone();
                r["fetched_at"] = json!(a.fetched_at);
                r["leave_at"] = json!(new_leave);
                moved = Some((new_leave, format!("Leave time moved to {} (was {})", today::hm(tz, new_leave), today::hm(tz, leave_at))));
            }
        }
    }
    // This lookup uses up every checkpoint already passed (at the new leave time, when it moved),
    // even when it failed: the old time stays
    let nudge_at = moved.as_ref().map_or(nudge_at, |(t, _)| *t - Duration::minutes(LEAVE_LEAD_MIN));
    for (k, t) in points_for(nudge_at) {
        if now >= t && !checked.iter().any(|c| c == k) {
            checked.push(k.to_string());
        }
    }
    r["rechecked"] = json!(checked);
    let written = db.life_leave_recheck(space, &m.id, key, &old, &r.to_string(), moved.as_ref().map(|(t, s)| (*t, s.as_str())), now).await?;
    if written && moved.is_some() {
        report.moved += 1;
    }
    Ok(true)
}

// ---------------------------------------------------------------- what to send

/// Whether the person's current yes armed this reminder. The yes normally ends as `done` right
/// after it ran (`runner::after_yes`), long before the reminder is due. A source change clears
/// the yes and takes the Moment back to ready (§1.3); the reminders that yes armed go with it.
fn armed_by_current_yes(m: &LifeMoment, r: &DueReminder) -> bool {
    matches!(m.state.as_str(), "accepted" | "doing" | "done") && m.accepted_at.is_some_and(|yes| r.created_at >= yes)
}

/// Reminders the person's yes armed. One armed at a Moment's own leave step is leave-by
/// (critical) for appointments and flights; every other one is an ordinary nudge.
async fn reminders(db: &Database, space: &SpaceId, moments: &[LifeMoment], tz: &str, now: DateTime<Utc>, cands: &mut Vec<Candidate>) -> Result<(), DbError> {
    for r in db.life_reminders_due(space, now + Duration::minutes(LEAVE_LEAD_MIN)).await? {
        // Its Moment is gone, closed without a yes or long over, or the yes that armed it no longer stands:
        // nothing to send, ever
        let Some(m) = moments.iter().find(|m| m.id == r.moment_id).filter(|m| armed_by_current_yes(m, &r)) else {
            db.life_reminder_fired(space, &r.id, now).await?;
            continue;
        };
        if let Some((key, to, before)) = route_step(m).filter(|(key, _, _)| *key == r.at_key) {
            let start = route_start(m, &facts_of(db, space, m).await?, to);
            let step = db.life_steps(space, &m.id).await?.into_iter().find(|s| s.step_key == key).and_then(|s| s.result);
            let arrive_by = step.and_then(|r| serde_json::from_str::<Value>(&r).ok()).and_then(|r| r.get("arrive_by").and_then(Value::as_str).and_then(instant));
            if arrive_by.is_some_and(|a| same_start(a, before, start)) {
                leave_by(db, space, m, &r, start, tz, now, cands).await?;
            } else {
                // Worked out for another start: a wrong "leave by" is worse than none
                db.life_reminder_fired(space, &r.id, now).await?;
            }
            continue;
        }
        if now < r.fire_at {
            continue;
        }
        if now > r.fire_at + Duration::hours(REMINDER_LATE_HOURS) {
            db.life_reminder_fired(space, &r.id, now).await?;
            continue;
        }
        let body = match r.at_key.as_str() {
            "checkin_opens" => "Check-in is open".to_string(),
            _ => "A reminder you set in Today".to_string(),
        };
        cands.push(Candidate {
            moment_id: m.id.clone(),
            reason: format!("rem:{}", r.id),
            critical: None,
            kind: KIND_NOW,
            title: title_of(m),
            body,
            due: r.fire_at,
            reminder: Some(r.id.clone()),
            watch: None,
        });
    }
    Ok(())
}

/// Leave-by goes out 10 minutes before the leave time. A recheck can move the leave time into
/// the past (the drive got much longer): then it says "leave now", until `start` (the flight, or
/// the appointment).
#[allow(clippy::too_many_arguments)]
async fn leave_by(db: &Database, space: &SpaceId, m: &LifeMoment, r: &DueReminder, start: DateTime<Utc>, tz: &str, now: DateTime<Utc>, cands: &mut Vec<Candidate>) -> Result<(), DbError> {
    let send_at = r.fire_at - Duration::minutes(LEAVE_LEAD_MIN);
    if now < send_at {
        return Ok(());
    }
    if now >= start {
        // It has started: too late to be useful
        db.life_reminder_fired(space, &r.id, now).await?;
        return Ok(());
    }
    let when = if now >= r.fire_at { "leave now".to_string() } else { format!("leave by {}", today::hm(tz, r.fire_at)) };
    cands.push(Candidate {
        moment_id: m.id.clone(),
        reason: format!("leave:{}", r.id),
        critical: Some(Critical::LeaveBy),
        kind: KIND_NOW,
        title: "Time to leave".into(),
        body: format!("{} {} · {when}", title_of(m), today::hm(tz, start)),
        due: send_at,
        reminder: Some(r.id.clone()),
        watch: None,
    });
    Ok(())
}

async fn ready(db: &Database, space: &SpaceId, m: &LifeMoment, now: DateTime<Utc>, cands: &mut Vec<Candidate>) -> Result<(), DbError> {
    if m.state != "ready" || m.state_at < now - Duration::hours(READY_FOR_HOURS) || today::over(m, now) {
        return Ok(());
    }
    if db.life_push_off(space, &m.kind).await? {
        return Ok(());
    }
    cands.push(Candidate {
        moment_id: m.id.clone(),
        reason: ready_reason(m.version),
        critical: None,
        kind: KIND_READY,
        title: title_of(m),
        body: "Ready in Today".into(),
        due: m.state_at,
        reminder: None,
        watch: None,
    });
    Ok(())
}

/// The facts that say when and where to be: a source can change these on the day.
fn is_when_fact(key: &str) -> bool {
    let last = key.rsplit('.').next().unwrap_or(key);
    matches!(last, "departure" | "gate" | "time" | "start" | "starts_at")
}

/// What the loop compares between ticks: the start, and the source's time and gate facts
/// (facts the person typed themselves are left out: they know).
fn when_seen(m: &LifeMoment, facts: &[LifeFact]) -> String {
    let mut parts = vec![format!("starts={}", m.starts_at.to_rfc3339())];
    let mut keyed: Vec<_> = facts.iter().filter(|f| !f.confirmed && is_when_fact(&f.key)).map(|f| format!("{}={}", f.key, f.value)).collect();
    keyed.sort();
    parts.extend(keyed);
    parts.join("\n")
}

/// One change that matters today.
struct Change {
    /// When it matters: the new time, or the old one when the new time is on another day.
    due: DateTime<Utc>,
    /// The new time, as the push says it.
    text: String,
    gate: String,
}

/// The change to announce: of the lines `seen` has and `before` didn't, the one that matters
/// first today. Each takes the time and gate of its own leg, so a trip's return flight never
/// speaks for today's outbound one. A line that only went away is a detail the person settled
/// themselves (`when_seen` leaves those out), not a change at the source.
fn change_today(m: &LifeMoment, facts: &[LifeFact], before: &str, seen: &str, tz: &str, now: DateTime<Utc>) -> Option<Change> {
    let today = today::day(tz, now);
    let ahead_today = |t: &DateTime<Utc>| *t > now && today::day(tz, *t) == today;
    let start = m.starts_at.to_rfc3339();
    let changes = seen.lines().filter(|l| !before.lines().any(|b| b == *l)).filter_map(|l| {
        let (key, value) = l.split_once('=')?;
        let leg = key.rsplit_once('.').map(|(leg, _)| leg);
        let of_leg = |what: &str| leg.and_then(|leg| fact(facts, &format!("{leg}.{what}")));
        let new = [Some(value), of_leg("departure")].into_iter().flatten().find(|v| instant(v).is_some()).unwrap_or(&start);
        let at = instant(new)?;
        let old = before.lines().filter_map(|b| b.split_once('=')).find(|(k, _)| *k == key).and_then(|(_, v)| instant(v));
        let due = [Some(at), old].into_iter().flatten().find(ahead_today)?;
        // As the card says it, on the clock of the place it names; the day only when it isn't today
        let text = today::show_value(new, tz);
        let text = match text.rsplit_once(", ") {
            Some((_, clock)) if today::day(tz, at) == today => clock.to_string(),
            _ => text,
        };
        let gate = of_leg("gate").map(|g| format!(" · gate {}", line(g, 12))).unwrap_or_default();
        Some((leg.is_none(), Change { due, text, gate }))
    });
    // A leg's own line before the Moment's start, which moves with it
    changes.min_by_key(|(whole, c)| (c.due, *whole)).map(|(_, c)| c)
}

/// A Moment's time or gate changed at the source, for later today. Critical only when acting is
/// needed within 2 hours (§6.2); a change further ahead is an ordinary nudge under the budget
/// and quiet hours. What the loop saw is noted once the nudge goes out (`Candidate::watch`), so a
/// held change is offered again, and turns critical once it is 2 hours away. True when this
/// version's change is announced here, now or before (so it isn't announced as ready too).
async fn changed_today(db: &Database, space: &SpaceId, m: &LifeMoment, facts: &[LifeFact], tz: &str, now: DateTime<Utc>, cands: &mut Vec<Candidate>) -> Result<bool, DbError> {
    // Only what the person has been shown (a source change takes an accepted Moment back to ready)
    if !matches!(m.state.as_str(), "ready" | "accepted" | "doing" | "done") {
        return Ok(false);
    }
    let reason = format!("changed:v{}", m.version);
    let seen = when_seen(m, facts);
    let Some(before) = db.life_watch_seen(space, &m.id).await? else {
        // The first look only notes what it saw
        db.life_watch_put(space, &m.id, &seen, now).await?;
        return Ok(false);
    };
    if before == seen {
        return Ok(m.changed && db.life_nudge_sent(space, &m.id, &reason).await?);
    }
    // Their yes to this version covered it, they settled the detail themselves, or it isn't about
    // later today: only note it
    let Some(change) = change_today(m, facts, &before, &seen, tz, now).filter(|_| m.state != "done") else {
        db.life_watch_put(space, &m.id, &seen, now).await?;
        return Ok(false);
    };
    let critical = (change.due - now <= Duration::minutes(CRITICAL_WITHIN_MIN)).then_some(Critical::ChangedToday);
    cands.push(Candidate {
        moment_id: m.id.clone(),
        reason,
        critical,
        kind: KIND_NOW,
        title: "Changed today".into(),
        body: format!("{} · now {}{}", title_of(m), change.text, change.gate),
        due: now,
        reminder: None,
        watch: Some(seen),
    });
    Ok(true)
}

fn checkin_closing(m: &LifeMoment, facts: &[LifeFact], tz: &str, now: DateTime<Utc>, cands: &mut Vec<Candidate>) {
    let Some(closes) = fact(facts, "flight.out.checkin_closes").or_else(|| fact(facts, "checkin_closes")).and_then(instant) else { return };
    if closes <= now || closes > now + Duration::minutes(CRITICAL_WITHIN_MIN) {
        return;
    }
    cands.push(Candidate {
        moment_id: m.id.clone(),
        reason: format!("checkin:{}", closes.timestamp()),
        critical: Some(Critical::CheckinClosing),
        kind: KIND_NOW,
        title: "Check-in closes soon".into(),
        body: format!("{} · check-in closes at {}", title_of(m), today::hm(tz, closes)),
        due: closes - Duration::minutes(CRITICAL_WITHIN_MIN),
        reminder: None,
        watch: None,
    });
}

// ---------------------------------------------------------------- production wiring

/// Sends through `continuity::notify_in`: the person's notify kinds, push and Telegram apply.
pub struct Notify(pub crate::server::AppState);

#[async_trait]
impl Push for Notify {
    async fn push(&self, space: &SpaceId, sent: &Sent) {
        let n = crate::server::continuity::Notification { kind: sent.kind, title: sent.title.clone(), body: sent.body.clone(), ..Default::default() };
        crate::server::continuity::notify_in(&self.0, n, Some(space)).await;
    }
}

/// The life loop: one tick a minute until shutdown.
pub fn spawn(state: crate::server::AppState, shutdown: CancellationToken) {
    tokio::spawn(async move {
        let deps = crate::server::life_runner_routes::deps(&state);
        let out = Notify(state.clone());
        loop {
            tokio::select! {
                _ = shutdown.cancelled() => return,
                _ = tokio::time::sleep(TICK) => {}
            }
            if let Err(e) = tick(&state.db, &deps, &out, crate::clock::now()).await {
                tracing::warn!(error = %e, "kwant Life: the nudge tick could not run");
            }
        }
    });
}
