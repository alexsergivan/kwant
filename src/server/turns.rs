//! Running and waiting agent turns: cancellation per job and the per-agent / server-wide caps.
//!
//! A *job* is one dispatch (a user message with its handoffs or discussion, a routine run, a
//! delegation). It has its own cancel token and the keys it answers to: its message id, the chat
//! (channel, kwant or thread id), its team, its delegation. Stop for a key cancels every job that
//! holds it, and a finished job removes only itself, so concurrent turns never clobber each other.
//!
//! Every turn takes a slot from the [`Limiter`]: at most `per_agent` turns per kwant and `global`
//! overall. A turn that doesn't fit waits in FIFO order; it is never turned away. A turn that
//! answers the person also holds its chat: a second message to the same bot in the same chat waits
//! until the first reply ends, so two turns never answer side by side (2026-11-09).

use crate::drivers::events::RuntimeEvent;
use serde::Serialize;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{broadcast, oneshot, watch};
use tokio_util::sync::CancellationToken;

pub const DEFAULT_PER_AGENT: usize = 3;
pub const DEFAULT_GLOBAL: usize = 6;
pub const MAX_PER_AGENT: usize = 16;
pub const MAX_GLOBAL: usize = 64;

/// Setting keys for the caps.
pub const PER_AGENT_SETTING: &str = "max_turns_per_agent";
pub const GLOBAL_SETTING: &str = "max_turns_global";

struct Job {
    keys: Vec<String>,
    token: CancellationToken,
    /// Fresh tokens (see [`crate::drivers::TurnUsage::fresh`]) its turns used so far.
    fresh_tokens: u64,
    /// A reply in it already went through the decide-first gate (see [`super::decide`]).
    decided: bool,
    /// Cancelled by anything but the silent-turn sweep: a person's Stop, or an archive for them. Not
    /// "the person pressed Stop": every way to cancel but [`TurnRegistry::cancel_lost`] sets it.
    by_choice: bool,
    /// Cancelled by the silent-turn sweep ([`super::lost_turns`]), not by a person's Stop: its
    /// turn leaves the sweep's `turn_lost` line and no "Stopped. You stopped this reply.".
    lost: bool,
    /// The person pressed Stop ([`TurnRegistry::stop`]). An archive, a move or the sweep cancels
    /// without this.
    stopped: bool,
    /// The bot that answers the person's message in this job (see [`TurnRegistry::note_pick`]).
    answering: Option<Answering>,
    /// The bots that go on with an answer to their question here (see [`TurnRegistry::goes_on`]). Not in
    /// `answering`: the message this job began with can be another person's.
    asked: Vec<Answering>,
    /// When it was registered.
    started: std::time::Instant,
}

/// The bot answering a person's message, or going on with their answer.
struct Answering {
    kwant_id: String,
    /// A turn of it in the job ended. It still answers while another one is listed.
    ended: bool,
}

/// How soon after the person's last message in a chat the next one still counts as sent with it.
/// Between Nov 9 and Dec 28 2026, 11 pairs came within a minute; the three that two bots took
/// apart were 6, 49 and 53 seconds apart, and each was about one thing.
pub const QUICK_FOLLOW_UP: Duration = Duration::from_secs(60);

/// Whose messages follow each other: the chat, the sender and where it was written ("telegram").
type Writer = (String, String, Option<String>);

/// Where a bot has what a person wrote or tapped.
#[derive(Clone)]
struct Pick {
    job_id: String,
    /// The bot whose question it answered, if it did; else the job's `answering` has the bot.
    asker: Option<String>,
}

/// The newest message of a [`Writer`]: when it came, and where it went once a bot is picked.
struct LastSent {
    at: std::time::Instant,
    picked: watch::Receiver<Option<Pick>>,
}

/// The newest answer of a [`Writer`] on a bot's question card, until they write again: when it came,
/// and where that bot goes on with it.
struct LastTap {
    at: std::time::Instant,
    pick: Pick,
}

/// A person's message on its way to a bot (see [`TurnRegistry::note_sent`]). Dropped without a
/// pick (a discussion, a card, an error), the next message is routed on its own.
pub struct Sent {
    picked: watch::Sender<Option<Pick>>,
    /// Their message just before this one, if it came within [`QUICK_FOLLOW_UP`].
    before: Option<watch::Receiver<Option<Pick>>>,
    /// The card they answered since then, if that was within [`QUICK_FOLLOW_UP`] too.
    tapped: Option<Pick>,
}

/// A turn the UI can show: running, or waiting for a slot.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ActiveTurn {
    pub turn_id: String,
    pub kwant_id: String,
    pub context_id: String,
    pub thread_id: Option<String>,
    /// "queued" or "running".
    pub state: String,
    pub since: chrono::DateTime<chrono::Utc>,
    /// "decide" for the hidden decide-first round's turns (see [`super::decide`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
    /// An audit turn's who and why, so the UI can say whose work is being double-checked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audit: Option<Box<AuditTurn>>,
}

/// What an audit turn is about (14a): the task, whose it is, who checks it and why. Ids and the
/// trigger only; the person-facing line is built by the app with the bots' names.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct AuditTurn {
    pub audit_id: String,
    pub task_id: String,
    pub task_title: String,
    /// The task's `source_kind`: `routine`, `delegation`, `person`, ...
    pub source_kind: String,
    /// `high_impact`, `low_confidence` or `manual`.
    pub trigger: String,
    /// `challenge` (the challenger checks) or `rebuttal` (the owner answers).
    pub stage: String,
    pub challenger_kwant_id: String,
    pub owner_kwant_id: String,
}

#[derive(Default)]
struct Inner {
    jobs: HashMap<String, Job>,
    /// What is being saved and has no job yet (see [`TurnRegistry::arriving`]).
    arriving: HashSet<String>,
    /// The Needs-you item a reply opened itself, by job and bot (see [`TurnRegistry::keep_ask`]).
    asks: HashMap<(String, String), String>,
    /// Whose busy browser step kwant follows up on, by job and bot (see [`TurnRegistry::mark_followed_up`]).
    followed_up: HashSet<(String, String)>,
    /// Those of `followed_up` the person was asked to check (see [`TurnRegistry::mark_asked_to_check`]).
    asked_to_check: HashSet<(String, String)>,
    turns: HashMap<String, ActiveTurn>,
    /// Usage the engine reported so far in a running turn, by turn id (see [`TurnRegistry::book_usage`]).
    meters: HashMap<String, Meter>,
    /// Lead turns that hold their hand-offs' reports, by turn id (see [`TurnRegistry::hold`]).
    holds: HashMap<String, Hold>,
    /// [`HOLD_LIMIT`] unless a test shortened it.
    hold_limit: Option<Duration>,
    /// [`REPLY_WAIT`] unless a test shortened it.
    reply_wait: Option<Duration>,
    /// The pictures of a running turn, by turn id (see [`TurnRegistry::note_screenshot`]).
    pictures: HashMap<String, TurnPictures>,
    /// Why each bot has its status, its held sends and recent client message ids (H4/H3).
    board: super::bot_status::Board,
    /// A running turn's status-bar numbers, by turn id (see [`TurnRegistry::live_usage`]).
    live: HashMap<String, LiveTurn>,
    /// Routine runs whose turn the person stopped, until the scheduler has recorded their end.
    stopped_runs: HashSet<String>,
    /// Each person's newest message in a chat, for [`QUICK_FOLLOW_UP`] (see [`TurnRegistry::note_sent`]).
    last_sent: HashMap<Writer, LastSent>,
    /// Each person's newest answer on a card since then (see [`TurnRegistry::note_tap`]).
    last_tap: HashMap<Writer, LastTap>,
}

impl Inner {
    /// `kwant_id` goes on with the person's answer to its question in the job that holds `key`: the newest
    /// one, as words that left a review's card open have a job with the card's id too.
    fn goes_on(&mut self, key: &str, kwant_id: &str) -> Option<Pick> {
        let (job_id, job) = self.jobs.iter_mut().filter(|(_, j)| j.keys.iter().any(|k| k == key)).max_by_key(|(_, j)| j.started)?;
        job.asked.retain(|b| b.kwant_id != kwant_id);
        job.asked.push(Answering { kwant_id: kwant_id.to_string(), ended: false });
        Some(Pick { job_id: job_id.clone(), asker: Some(kwant_id.to_string()) })
    }
}

/// What a running turn's `turn_usage` needs beyond its driver's numbers.
#[derive(Debug, Default)]
struct LiveTurn {
    /// The tool calls seen, by call id: an engine may announce one call twice.
    tool_ids: HashSet<String>,
    /// The newest `turn_usage` sent, for `GET /api/turns`.
    last: Option<crate::drivers::events::TurnLive>,
    /// run-cost-live: the limits read for this turn and when (see [`super::run_cost`]).
    limit_base: Option<(std::time::Instant, super::run_cost::Base)>,
}

/// A bot's last screenshot in a turn, as the browser returned it.
#[derive(Debug, Clone, PartialEq)]
pub struct Screenshot {
    /// The JPEG, base64.
    pub data: String,
    pub url: String,
    pub width: u32,
    pub height: u32,
}

/// What a turn did with pictures so far: its last screenshot, and whether it put an image into
/// the chat (see [`super::picture_claims`]).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TurnPictures {
    pub last_shot: Option<Screenshot>,
    pub shared_image: bool,
    /// The turn posted any file in its chat (an image too), so a reply with no words still
    /// gave the person something (#1807, see [`TurnRegistry::shared_a_file`]).
    pub shared_file: bool,
}

/// How long a lead's turn holds its hand-offs' reports at most (see [`TurnRegistry::hold`]):
/// past it they go to the lead anyway. kwnt sets no limit on a turn's length; one waiting on the
/// person's answer ends within 5 minutes.
pub const HOLD_LIMIT: Duration = Duration::from_secs(600);

/// How long the check of a task waits at most for the turn that handed it in to end: that turn's
/// reply is saved only then (see `missions::auditor::drive`).
pub const REPLY_WAIT: Duration = Duration::from_secs(120);

/// A lead's turn that started hand-offs with the `delegate` tool.
enum Hold {
    /// Running: the hand-offs that ended meanwhile wait for it, by delegation id.
    Open(Vec<String>),
    /// Past [`HOLD_LIMIT`]: what waited was reported, and the turn holds nothing more.
    Expired,
}

/// One turn's fresh tokens: reported by the engine so far, and already booked onto a task.
#[derive(Default, Clone, Copy)]
struct Meter {
    seen: u64,
    booked: u64,
}

/// Jobs, their cancel tokens and the turns they run.
#[derive(Clone)]
pub struct TurnRegistry {
    inner: Arc<Mutex<Inner>>,
    pub limiter: Limiter,
    /// keep-working-while-away P0: every job holds this computer awake (macOS) until it ends.
    /// The same holder as pocket apps' ([`Self::with_awake`]).
    pub awake: crate::pocket::tunnel::KeepAwake,
    /// When this kwant started: a message saved before it has no turn in here.
    pub started_at: chrono::DateTime<chrono::Utc>,
    /// Who works in a channel now, for whom and on what.
    pub at_work: super::at_work::AtWork,
}

impl Default for TurnRegistry {
    fn default() -> Self {
        Self::new(DEFAULT_PER_AGENT, DEFAULT_GLOBAL)
    }
}

/// Removes its job when dropped, however the job ends.
pub struct JobGuard {
    registry: TurnRegistry,
    pub id: String,
    pub token: CancellationToken,
    _awake: crate::pocket::tunnel::AwakeHold,
}

impl Drop for JobGuard {
    fn drop(&mut self) {
        self.registry.finish_job(&self.id);
    }
}

/// Ends its note when dropped (see [`TurnRegistry::arriving`]).
pub struct Arriving {
    inner: Arc<Mutex<Inner>>,
    key: String,
}

impl Drop for Arriving {
    fn drop(&mut self) {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).arriving.remove(&self.key);
    }
}

impl TurnRegistry {
    pub fn new(per_agent: usize, global: usize) -> Self {
        Self { inner: Default::default(), limiter: Limiter::new(per_agent, global), awake: Default::default(), started_at: chrono::Utc::now(), at_work: Default::default() }
    }

    /// The registry with `awake` as its keep-awake holder (pocket apps' own, so one caffeinate).
    pub fn with_awake(mut self, awake: crate::pocket::tunnel::KeepAwake) -> Self {
        self.awake = awake;
        self
    }

    /// Registers a job under `keys`; empty keys are skipped.
    pub fn start_job<I, S>(&self, keys: I) -> JobGuard
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let id = uuid::Uuid::new_v4().to_string();
        let token = CancellationToken::new();
        let mut keys: Vec<String> = keys.into_iter().map(Into::into).filter(|k: &String| !k.is_empty()).collect();
        keys.push(id.clone());
        self.lock().jobs.insert(
            id.clone(),
            Job {
                keys,
                token: token.clone(),
                fresh_tokens: 0,
                decided: false,
                by_choice: false,
                lost: false,
                stopped: false,
                answering: None,
                asked: Vec::new(),
                started: std::time::Instant::now(),
            },
        );
        JobGuard { registry: self.clone(), id, token, _awake: self.awake.hold() }
    }

    /// Notes a message the person just sent in `chat`, so their next one can follow it. Hold the
    /// result until the message has its bot ([`Self::note_pick`]) or its send returns.
    pub fn note_sent(&self, chat: &str, sender: &str, source: Option<&str>) -> Sent {
        self.note_sent_at(chat, sender, source, std::time::Instant::now())
    }

    fn note_sent_at(&self, chat: &str, sender: &str, source: Option<&str>, now: std::time::Instant) -> Sent {
        let (picked, rx) = watch::channel(None);
        let writer = (chat.to_string(), sender.to_string(), source.map(str::to_string));
        let mut inner = self.lock();
        // Old ones go here, so what a client sends as its sender can't pile up
        inner.last_sent.retain(|_, s| now.saturating_duration_since(s.at) <= QUICK_FOLLOW_UP);
        inner.last_tap.retain(|_, t| now.saturating_duration_since(t.at) <= QUICK_FOLLOW_UP);
        let tapped = inner.last_tap.remove(&writer).map(|t| t.pick);
        let before = inner.last_sent.insert(writer, LastSent { at: now, picked: rx }).map(|s| s.picked);
        Sent { picked, before, tapped }
    }

    /// The person answered `kwant_id`'s question card in `chat` at `at`, and that bot goes on with it in
    /// the job that holds `key`: their next message there can follow it like one they wrote. Call it
    /// before the bot can be done with the answer.
    pub fn note_tap(&self, chat: &str, sender: &str, source: Option<&str>, at: std::time::Instant, key: &str, kwant_id: &str) {
        let writer = (chat.to_string(), sender.to_string(), source.map(str::to_string));
        let mut inner = self.lock();
        // They wrote while the answer was still being taken: that message is their last word
        if inner.last_sent.get(&writer).is_some_and(|s| s.at > at) {
            return;
        }
        let Some(pick) = inner.goes_on(key, kwant_id) else { return };
        inner.last_tap.insert(writer, LastTap { at, pick });
    }

    /// `sent` answered `kwant_id`'s question, and that bot goes on with it in the job that holds `key`.
    /// Call it before the bot can be done with the answer.
    pub fn note_answer(&self, sent: &Sent, key: &str, kwant_id: &str) {
        let pick = self.lock().goes_on(key, kwant_id);
        if pick.is_some() {
            sent.picked.send_replace(pick);
        }
    }

    /// `kwant_id` answers the message `sent` in job `job_id`.
    pub fn note_pick(&self, sent: &Sent, job_id: &str, kwant_id: &str) {
        if let Some(job) = self.lock().jobs.get_mut(job_id) {
            job.answering = Some(Answering { kwant_id: kwant_id.to_string(), ended: false });
        }
        sent.picked.send_replace(Some(Pick { job_id: job_id.to_string(), asker: None }));
    }

    /// The job's bot has answered the person; what the job still does (hand-offs) isn't its answer.
    pub fn answered(&self, job_id: &str) {
        if let Some(job) = self.lock().jobs.get_mut(job_id) {
            job.answering = None;
            job.asked.clear();
        }
    }

    /// The bot still answering the person's message just before `sent`, waiting up to `wait` for
    /// that message to get its bot. `None` when there is none, it finished or was stopped.
    pub async fn still_answering(&self, sent: &mut Sent, wait: Duration) -> Option<String> {
        let before = sent.before.as_mut()?;
        let pick = tokio::time::timeout(wait, before.wait_for(Option::is_some)).await.ok()?.ok()?.clone()?;
        self.still_has(&pick)
    }

    /// The bot still going on with the card the person answered just before `sent`
    /// ([`Self::note_tap`]). `None` when there is none, it finished or was stopped.
    pub fn still_on_tap(&self, sent: &Sent) -> Option<String> {
        self.still_has(sent.tapped.as_ref()?)
    }

    /// The bot that has `pick`, while it answers it.
    fn still_has(&self, pick: &Pick) -> Option<String> {
        let inner = self.lock();
        let job = inner.jobs.get(&pick.job_id).filter(|j| !j.token.is_cancelled())?;
        let bot = match &pick.asker {
            Some(id) => job.asked.iter().find(|b| b.kwant_id == *id)?,
            None => job.answering.as_ref()?,
        };
        // Its answer may take a second turn (a link it still owes)
        let listed = || inner.turns.values().any(|t| t.kwant_id == bot.kwant_id && job.keys.contains(&t.turn_id));
        (!bot.ended || listed()).then(|| bot.kwant_id.clone())
    }

    /// Adds keys to a running job (e.g. a delegation id once it exists).
    pub fn add_keys(&self, job_id: &str, keys: &[String]) {
        if let Some(job) = self.lock().jobs.get_mut(job_id) {
            job.keys.extend(keys.iter().cloned());
        }
    }

    /// Adds a finished turn's fresh tokens to its job; returns the job's new total.
    pub fn add_job_tokens(&self, job_id: &str, fresh: u64) -> u64 {
        match self.lock().jobs.get_mut(job_id) {
            Some(job) => {
                job.fresh_tokens = job.fresh_tokens.saturating_add(fresh);
                job.fresh_tokens
            }
            None => 0,
        }
    }

    /// Whether a reply in the job already went through the decide-first gate.
    pub fn job_decided(&self, job_id: &str) -> bool {
        self.lock().jobs.get(job_id).is_some_and(|j| j.decided)
    }

    /// Marks the job as through the decide-first gate.
    pub fn mark_decided(&self, job_id: &str) {
        if let Some(job) = self.lock().jobs.get_mut(job_id) {
            job.decided = true;
        }
    }

    /// A turn of `kwant_id` in the job ended on a busy browser step, and kwant asked the person to
    /// check it or set a retry of it ([`super::busy_retry`]). That is its one follow-up: the reply
    /// isn't also continued at the model-call limit.
    pub fn mark_followed_up(&self, job_id: &str, kwant_id: &str) {
        let mut inner = self.lock();
        if inner.jobs.contains_key(job_id) {
            inner.followed_up.insert((job_id.to_string(), kwant_id.to_string()));
        }
    }

    /// Whether [`Self::mark_followed_up`] was called for `kwant_id` in the job.
    pub fn followed_up(&self, job_id: &str, kwant_id: &str) -> bool {
        self.lock().followed_up.contains(&(job_id.to_string(), kwant_id.to_string()))
    }

    /// The retry [`Self::mark_followed_up`] noted for `kwant_id` in the job was dropped, so the reply
    /// may be continued again. Not once kwant asked the person to check a step: that keeps holding.
    pub fn retry_dropped(&self, job_id: &str, kwant_id: &str) {
        let key = (job_id.to_string(), kwant_id.to_string());
        let mut inner = self.lock();
        if !inner.asked_to_check.contains(&key) {
            inner.followed_up.remove(&key);
        }
    }

    /// kwant asked the person to check the step a turn of `kwant_id` in the job ended on. The bot's
    /// next step waits for them, so kwant starts none by itself; a harmless step's retry isn't one.
    pub fn mark_asked_to_check(&self, job_id: &str, kwant_id: &str) {
        let mut inner = self.lock();
        if inner.jobs.contains_key(job_id) {
            let key = (job_id.to_string(), kwant_id.to_string());
            inner.followed_up.insert(key.clone());
            inner.asked_to_check.insert(key);
        }
    }

    /// Whether [`Self::mark_asked_to_check`] was called for `kwant_id` in the job.
    pub fn asked_to_check(&self, job_id: &str, kwant_id: &str) -> bool {
        self.lock().asked_to_check.contains(&(job_id.to_string(), kwant_id.to_string()))
    }

    /// Whether a turn of any bot in the job asked the person to check a step: a teammate a reply
    /// names answers in the same job.
    pub fn anyone_asked_to_check(&self, job_id: &str) -> bool {
        self.lock().asked_to_check.iter().any(|(job, _)| job == job_id)
    }

    /// `kwant_id`'s reply in the job asked the person to check a step it ended on (`waiting_id`).
    /// That reply finishing doesn't close it, also when it was held and is decided first.
    pub fn keep_ask(&self, job_id: &str, kwant_id: &str, waiting_id: &str) {
        let mut inner = self.lock();
        if inner.jobs.contains_key(job_id) {
            inner.asks.insert((job_id.to_string(), kwant_id.to_string()), waiting_id.to_string());
        }
    }

    /// The item [`Self::keep_ask`] noted, once: a later reply closes it like any other.
    pub fn take_ask(&self, job_id: &str, kwant_id: &str) -> Option<String> {
        self.lock().asks.remove(&(job_id.to_string(), kwant_id.to_string()))
    }

    /// Fresh tokens a job's turns used so far (0 for a finished job).
    pub fn job_tokens(&self, job_id: &str) -> u64 {
        self.lock().jobs.get(job_id).map_or(0, |j| j.fresh_tokens)
    }

    fn finish_job(&self, id: &str) {
        let mut inner = self.lock();
        inner.jobs.remove(id);
        inner.asks.retain(|(job, _), _| job != id);
        inner.followed_up.retain(|(job, _)| job != id);
        inner.asked_to_check.retain(|(job, _)| job != id);
    }

    /// Cancels every job holding `key` (or every job when `None`); returns how many.
    pub fn cancel(&self, key: Option<&str>) -> usize {
        let mut inner = self.lock();
        let mut n = 0;
        for job in inner.jobs.values_mut() {
            if key.is_none_or(|k| job.keys.iter().any(|j| j == k)) {
                job.by_choice = true;
                job.token.cancel();
                n += 1;
            }
        }
        n
    }

    /// [`Self::cancel`] for the silent-turn sweep: marks every job holding `key` as cancelled by
    /// the sweep before cancelling it, so its turn doesn't read the cancel as a person's Stop
    /// (stop-leaves-a-line after #1181). Returns how many.
    pub fn cancel_lost(&self, key: &str) -> usize {
        let mut inner = self.lock();
        let mut n = 0;
        for job in inner.jobs.values_mut() {
            if job.keys.iter().any(|j| j == key) {
                job.lost = true;
                job.token.cancel();
                n += 1;
            }
        }
        n
    }

    /// Whether the job was cancelled by the silent-turn sweep ([`Self::cancel_lost`]).
    pub fn cancelled_as_lost(&self, job_id: &str) -> bool {
        self.lock().jobs.get(job_id).is_some_and(|j| j.lost)
    }

    /// Whether only the silent-turn sweep stopped the job: its work failed, nobody chose to end it.
    /// A person's Stop wins, before or after the sweep's. `false` once the job is over.
    pub fn failed_as_lost(&self, job_id: &str) -> bool {
        self.lock().jobs.get(job_id).is_some_and(|j| j.lost && !j.by_choice)
    }

    /// The person's Stop: cancels as [`Self::cancel`] does and remembers that the person did it,
    /// so the work isn't started again by itself (stopped-task-stays-stopped), before or after the
    /// silent-turn sweep's cancel. [`Self::cancelled_as_lost`] keeps saying what the sweep did.
    pub fn stop(&self, key: &str) -> usize {
        let mut inner = self.lock();
        let mut n = 0;
        for job in inner.jobs.values_mut() {
            if job.keys.iter().any(|j| j == key) {
                // Theirs even when the sweep ended it first, or when they press it twice
                job.stopped = true;
                job.by_choice = true;
                job.token.cancel();
                n += 1;
            }
        }
        n
    }

    /// Whether the person stopped the job `job_id` ([`Self::stop`]) while it ran.
    pub fn stopped_by_person(&self, job_id: &str) -> bool {
        self.lock().jobs.get(job_id).is_some_and(|j| j.stopped)
    }

    /// Remembers that the person stopped the turn of routine run `run_id`.
    pub fn note_stopped_run(&self, run_id: &str) {
        self.lock().stopped_runs.insert(run_id.to_string());
    }

    /// Whether the person stopped the turn of routine run `run_id`.
    pub fn run_stopped(&self, run_id: &str) -> bool {
        self.lock().stopped_runs.contains(run_id)
    }

    /// Drops the note of [`Self::note_stopped_run`]: the run's end is recorded.
    pub fn forget_stopped_run(&self, run_id: &str) {
        self.lock().stopped_runs.remove(run_id);
    }

    pub fn has_job(&self, key: &str) -> bool {
        self.lock().jobs.values().any(|j| j.keys.iter().any(|k| k == key))
    }

    /// Whether one job holds both keys.
    pub fn has_job_with(&self, key: &str, other: &str) -> bool {
        self.lock().jobs.values().any(|j| [key, other].iter().all(|wanted| j.keys.iter().any(|k| k == wanted)))
    }

    /// Notes that the person's message (or answer) `key` is about to be saved. Hold it until the job
    /// of its turn has started: in between nothing else says that a turn is coming. Not a job, so
    /// Stop and everything that asks for a chat's jobs see what they saw before.
    pub fn arriving(&self, key: &str) -> Arriving {
        self.lock().arriving.insert(key.to_string());
        Arriving { inner: self.inner.clone(), key: key.to_string() }
    }

    /// Whether the turn of `key` is still to come or not over yet: [`Self::arriving`], or a job
    /// holds it. Read at once, so the step from the one to the other is never seen as neither.
    pub fn on_its_way(&self, key: &str) -> bool {
        let inner = self.lock();
        inner.arriving.contains(key) || inner.jobs.values().any(|j| j.keys.iter().any(|k| k == key))
    }

    /// Whether a turn runs in `chat` (a channel, thread or bot id) or waits for its slot there.
    pub fn runs_in(&self, chat: &str) -> bool {
        self.lock().turns.values().any(|t| t.context_id == chat)
    }

    /// Every key of the job holding `key`, its turns' ids among them; empty when no job holds it.
    pub fn job_keys_holding(&self, key: &str) -> Vec<String> {
        self.lock().jobs.values().find(|j| j.keys.iter().any(|k| k == key)).map(|j| j.keys.clone()).unwrap_or_default()
    }

    pub fn set_turn(&self, turn: ActiveTurn) {
        let mut inner = self.lock();
        if turn.state == "running" {
            // A new turn ends the bot's gave-up Stuck
            if let Some(m) = inner.board.marks.get_mut(&turn.kwant_id) {
                m.gave_up = None;
            }
        }
        inner.board.nudge(&turn.kwant_id);
        inner.turns.insert(turn.turn_id.clone(), turn);
    }

    /// A running audit turn's [`AuditTurn`], as the JSON its `turn_started` event carries.
    pub fn audit_of(&self, turn_id: &str) -> Option<serde_json::Value> {
        self.lock().turns.get(turn_id)?.audit.as_ref().and_then(|a| serde_json::to_value(a).ok())
    }

    /// Marks a known turn "queued" or "running" again (an isolated reply waiting for the VM), keeping
    /// when it started.
    pub fn set_turn_state(&self, turn_id: &str, state: &str) {
        if let Some(t) = self.lock().turns.get_mut(turn_id) {
            t.state = state.into();
        }
    }

    /// Whether `turn_id` is running or waiting for its slot.
    pub fn has_turn(&self, turn_id: &str) -> bool {
        self.lock().turns.contains_key(turn_id)
    }

    /// Unlists the turn without saying how it ended; see [`Self::end_turn_as`].
    pub fn end_turn(&self, turn_id: &str) {
        self.end_turn_with(turn_id, None);
    }

    /// Unlists the turn that ended with `outcome` ("completed", "failed" or "cancelled", as the
    /// `turn_ended` it sends). A turn that was running sets its bot's `last_finished_at` and
    /// `last_outcome`; one still queued sets neither.
    pub fn end_turn_as(&self, turn_id: &str, outcome: &'static str) {
        self.end_turn_with(turn_id, Some(outcome));
    }

    fn end_turn_with(&self, turn_id: &str, outcome: Option<&'static str>) {
        let mut inner = self.lock();
        let ended = inner.turns.remove(turn_id);
        inner.meters.remove(turn_id);
        inner.pictures.remove(turn_id);
        inner.board.signals.remove(turn_id);
        inner.live.remove(turn_id);
        if let Some(t) = ended {
            if t.state == "running" {
                let marks = inner.board.marks.entry(t.kwant_id.clone()).or_default();
                marks.last_finished_at = Some(chrono::Utc::now());
                marks.last_outcome = outcome;
            }
            inner.board.nudge(&t.kwant_id);
            for job in inner.jobs.values_mut().filter(|j| j.keys.contains(&t.turn_id)) {
                for bot in job.answering.iter_mut().chain(&mut job.asked).filter(|b| b.kwant_id == t.kwant_id) {
                    bot.ended = true;
                }
            }
        }
    }

    /// Reads or changes the status board (see [`super::bot_status`]).
    pub fn board<R>(&self, f: impl FnOnce(&mut super::bot_status::Board) -> R) -> R {
        f(&mut self.lock().board)
    }

    /// A streamed event of a running turn: its last step (and that its engine answered).
    pub fn saw_step(&self, turn_id: &str, e: &RuntimeEvent) {
        let mut inner = self.lock();
        if inner.turns.contains_key(turn_id) {
            inner.board.signals.entry(turn_id.to_string()).or_default().saw(e, chrono::Utc::now());
            if let RuntimeEvent::ToolCallPending { id, .. } = e {
                inner.live.entry(turn_id.to_string()).or_default().tool_ids.insert(id.clone());
            }
        }
    }

    /// A driver's usage after a model call: the turn's `turn_usage` event, with the tool calls
    /// seen so far and the time since the turn started. `None` when the turn isn't running (a
    /// late event after it ended).
    pub fn live_usage(
        &self,
        tag: &crate::drivers::events::TurnTag,
        detail: &crate::drivers::events::UsageDetail,
    ) -> Option<crate::drivers::events::TurnLive> {
        let mut inner = self.lock();
        let since = inner.turns.get(&tag.turn_id)?.since;
        let elapsed_ms = (chrono::Utc::now() - since).num_milliseconds().max(0) as u64;
        let entry = inner.live.entry(tag.turn_id.clone()).or_default();
        let tool_calls = u32::try_from(entry.tool_ids.len()).unwrap_or(u32::MAX);
        let live = crate::drivers::events::TurnLive::from_detail(tag, detail, tool_calls, elapsed_ms);
        entry.last = Some(live.clone());
        Some(live)
    }

    /// run-cost-live: the limits read for a running turn, and when they were read.
    pub fn limit_base(&self, turn_id: &str) -> Option<(std::time::Instant, super::run_cost::Base)> {
        self.lock().live.get(turn_id)?.limit_base.clone()
    }

    /// Keeps the limits read for a running turn (nothing once it ended).
    pub fn set_limit_base(&self, turn_id: &str, at: std::time::Instant, base: super::run_cost::Base) {
        if let Some(entry) = self.lock().live.get_mut(turn_id) {
            entry.limit_base = Some((at, base));
        }
    }

    /// Puts `limit` on the turn's newest `turn_usage`, so `GET /api/turns` carries it too.
    pub fn set_live_limit(&self, turn_id: &str, limit: Option<crate::drivers::events::TurnLimit>) {
        if let Some(last) = self.lock().live.get_mut(turn_id).and_then(|e| e.last.as_mut()) {
            last.limit = limit;
        }
    }

    /// The newest `turn_usage` of a running turn.
    pub fn live_of(&self, turn_id: &str) -> Option<crate::drivers::events::TurnLive> {
        self.lock().live.get(turn_id)?.last.clone()
    }

    /// The driver an attempt of the turn runs on: whether it streams steps, and its engine.
    pub fn note_driver(&self, turn_id: &str, live: bool, engine: Option<&'static str>) {
        let mut inner = self.lock();
        if inner.turns.contains_key(turn_id) {
            let s = inner.board.signals.entry(turn_id.to_string()).or_default();
            if s.live_steps != Some(true) {
                s.live_steps = Some(live);
            }
            s.engine = engine.or(s.engine);
        }
    }

    /// The stall watchdog fired and the turn retries now.
    pub fn note_stall(&self, turn_id: &str, kwant_id: &str, secs: u64) {
        let mut inner = self.lock();
        if inner.turns.contains_key(turn_id) {
            inner.board.signals.entry(turn_id.to_string()).or_default().stalled =
                Some(super::bot_status::Stall { at: chrono::Utc::now(), secs });
        }
        inner.board.nudge(kwant_id);
    }

    /// The turn stopped after the stall watchdog fired: its bot shows Stuck for a while.
    pub fn note_gave_up(&self, kwant_id: &str, g: super::bot_status::GaveUp) {
        let mut inner = self.lock();
        inner.board.marks.entry(kwant_id.to_string()).or_default().gave_up = Some(g);
        inner.board.nudge(kwant_id);
    }

    /// Why a queued turn waits ("agent_busy", "server_busy", "vm_busy").
    pub fn note_queue_reason(&self, turn_id: &str, reason: &str) {
        let mut inner = self.lock();
        if inner.turns.contains_key(turn_id) {
            inner.board.signals.entry(turn_id.to_string()).or_default().queue_reason = Some(reason.to_string());
        }
    }

    /// Notes who started a turn (H4 `turn.source`). Called before the turn takes its slot, so a
    /// queued turn has it too; [`TurnRegistry::end_turn`] clears it with the turn's other signals.
    pub fn note_source(&self, turn_id: &str, source: super::bot_status::TurnSource) {
        self.lock().board.signals.entry(turn_id.to_string()).or_default().source = Some(source);
    }

    /// Keeps the turn's newest screenshot (one per turn), for the reply guard.
    /// A turn that already ended keeps nothing.
    pub fn note_screenshot(&self, turn_id: &str, shot: Screenshot) {
        let mut inner = self.lock();
        if inner.turns.contains_key(turn_id) {
            inner.pictures.entry(turn_id.to_string()).or_default().last_shot = Some(shot);
        }
    }

    /// The turn put an image into its chat (shared it, or found it already there).
    pub fn note_image_shared(&self, turn_id: &str) {
        let mut inner = self.lock();
        if inner.turns.contains_key(turn_id) {
            inner.pictures.entry(turn_id.to_string()).or_default().shared_image = true;
        }
    }

    /// The turn posted a file in its chat (shared it, or found the same bytes already there).
    pub fn note_file_shared(&self, turn_id: &str) {
        let mut inner = self.lock();
        if inner.turns.contains_key(turn_id) {
            inner.pictures.entry(turn_id.to_string()).or_default().shared_file = true;
        }
    }

    /// Whether the running turn posted a file in its chat so far; read without forgetting it.
    pub fn shared_a_file(&self, turn_id: &str) -> bool {
        self.lock().pictures.get(turn_id).is_some_and(|p| p.shared_file)
    }

    /// The turn's pictures so far, now forgotten.
    pub fn take_pictures(&self, turn_id: &str) -> TurnPictures {
        self.lock().pictures.remove(turn_id).unwrap_or_default()
    }

    /// Holds the reports of the hand-offs that `turn_id`, a running lead turn, starts until it
    /// ends, so the lead hears them all in one turn: one that ended while the lead was still
    /// handing out the next resumed it on its own, and the next one resumed it again (10 runs in
    /// 10 with a 300 ms gap between two `delegate` calls, 2026-11-02). `Some(true)` when this
    /// opened the hold, `Some(false)` when it was open; `None` when the turn isn't running or
    /// is past [`HOLD_LIMIT`].
    pub fn hold(&self, turn_id: &str) -> Option<bool> {
        let mut inner = self.lock();
        if !inner.turns.contains_key(turn_id) {
            return None;
        }
        match inner.holds.get(turn_id) {
            Some(Hold::Open(_)) => Some(false),
            Some(Hold::Expired) => None,
            None => {
                inner.holds.insert(turn_id.to_string(), Hold::Open(Vec::new()));
                Some(true)
            }
        }
    }

    /// Keeps the report of `delegation_id`, which ended, until `turn_id` ends; `false` when that
    /// turn holds nothing.
    pub fn defer(&self, turn_id: &str, delegation_id: &str) -> bool {
        match self.lock().holds.get_mut(turn_id) {
            Some(Hold::Open(held)) => {
                held.push(delegation_id.to_string());
                true
            }
            _ => false,
        }
    }

    /// Whether `turn_id` holds its hand-offs' reports.
    pub fn holding(&self, turn_id: &str) -> bool {
        matches!(self.lock().holds.get(turn_id), Some(Hold::Open(_)))
    }

    /// Ends `turn_id`'s hold as the turn ends: the hand-offs whose reports waited for it.
    pub fn end_hold(&self, turn_id: &str) -> Vec<String> {
        match self.lock().holds.remove(turn_id) {
            Some(Hold::Open(held)) => held,
            _ => Vec::new(),
        }
    }

    /// Ends `turn_id`'s hold at its limit while the turn still runs: what waited goes to the
    /// lead now, and the hand-offs it starts from here on aren't held. `None` once the turn ended.
    pub fn expire_hold(&self, turn_id: &str) -> Option<Vec<String>> {
        let mut inner = self.lock();
        let hold = inner.holds.get_mut(turn_id)?;
        match std::mem::replace(hold, Hold::Expired) {
            Hold::Open(held) => Some(held),
            Hold::Expired => None,
        }
    }

    /// The hold limit (see [`HOLD_LIMIT`]).
    pub fn hold_limit(&self) -> Duration {
        self.lock().hold_limit.unwrap_or(HOLD_LIMIT)
    }

    /// Shortens the hold limit (tests).
    pub fn set_hold_limit(&self, limit: Duration) {
        self.lock().hold_limit = Some(limit);
    }

    /// How long a check waits for the owner's reply (see [`REPLY_WAIT`]).
    pub fn reply_wait(&self) -> Duration {
        self.lock().reply_wait.unwrap_or(REPLY_WAIT)
    }

    /// Shortens that wait (tests).
    pub fn set_reply_wait(&self, limit: Duration) {
        self.lock().reply_wait = Some(limit);
    }

    /// Notes the fresh tokens a running turn used so far, as its engine reports them.
    pub fn saw_usage(&self, turn_id: &str, fresh: u64) {
        let mut inner = self.lock();
        let m = inner.meters.entry(turn_id.to_string()).or_default();
        m.seen = m.seen.max(fresh);
    }

    /// Fresh tokens `kwant_id`'s running turns with `purpose` reported so far (a Skill Foundry
    /// replay's cap watches this mid-turn).
    pub fn usage_of(&self, kwant_id: &str, purpose: &str) -> u64 {
        let inner = self.lock();
        inner
            .turns
            .values()
            .filter(|t| t.kwant_id == kwant_id && t.purpose.as_deref() == Some(purpose))
            .filter_map(|t| inner.meters.get(&t.turn_id))
            .map(|m| m.seen)
            .sum()
    }

    /// Fresh tokens the engine reported so far in the turn (0 when it reported none).
    pub fn usage_seen(&self, turn_id: &str) -> u64 {
        self.lock().meters.get(turn_id).map_or(0, |m| m.seen)
    }

    /// Fresh tokens of the turn not booked yet, now marked booked: what a task the bot hands in
    /// mid-turn pays for at that moment.
    pub fn book_usage(&self, turn_id: &str) -> u64 {
        let mut inner = self.lock();
        let Some(m) = inner.meters.get_mut(turn_id) else { return 0 };
        let due = m.seen.saturating_sub(m.booked);
        m.booked = m.booked.max(m.seen);
        due
    }

    /// Fresh tokens of the turn already booked to a task mid-turn (see [`Self::book_usage`]).
    pub fn usage_booked(&self, turn_id: &str) -> u64 {
        self.lock().meters.get(turn_id).map_or(0, |m| m.booked)
    }

    /// Tokens of the turn already booked mid-turn; forgets the turn's meter. At turn end only
    /// `fresh − booked` is still due, so the turn is counted once.
    pub fn take_booked(&self, turn_id: &str) -> u64 {
        self.lock().meters.remove(turn_id).map_or(0, |m| m.booked)
    }

    /// Running and waiting turns, oldest first.
    pub fn active_turns(&self) -> Vec<ActiveTurn> {
        let mut out: Vec<ActiveTurn> = self.lock().turns.values().cloned().collect();
        out.sort_by(|a, b| a.since.cmp(&b.since).then_with(|| a.turn_id.cmp(&b.turn_id)));
        out
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Takes a slot for one turn of `kwant_id`, waiting in line if none is free. While it waits,
    /// `turn_queued` is sent once. `None` if `cancel` fired first. `one_per_chat`: the turn also
    /// holds its chat (`tag.context_id`) for this bot, so a second message there waits for it.
    pub async fn acquire(
        &self,
        tag: &crate::drivers::events::TurnTag,
        one_per_chat: bool,
        cancel: &CancellationToken,
        events: &broadcast::Sender<RuntimeEvent>,
    ) -> Option<Slot> {
        // Boxed: callers keep this inline in their turn's future (see `bot_status::HeldPlace`)
        Box::pin(self.acquire_then(tag, one_per_chat, cancel, events, || {})).await
    }

    /// [`Self::acquire`], calling `in_line` as soon as the turn has its place: its slot, or its
    /// place in the line (after `turn_queued` is sent). A released held message passes its
    /// [`super::bot_status::HeldPlace`] here, so the next one in its chat goes only then (27d).
    pub async fn acquire_then(
        &self,
        tag: &crate::drivers::events::TurnTag,
        one_per_chat: bool,
        cancel: &CancellationToken,
        events: &broadcast::Sender<RuntimeEvent>,
        in_line: impl FnOnce(),
    ) -> Option<Slot> {
        let chat = one_per_chat.then_some(tag.context_id.as_str());
        let rx = match self.limiter.try_acquire_in(&tag.kwant_id, chat) {
            Ok(slot) => {
                in_line();
                return Some(slot);
            }
            Err(wait) => wait,
        };
        self.set_turn(ActiveTurn {
            turn_id: tag.turn_id.clone(),
            kwant_id: tag.kwant_id.clone(),
            context_id: tag.context_id.clone(),
            thread_id: tag.thread_id.clone(),
            state: "queued".into(),
            since: chrono::Utc::now(),
            purpose: None,
            audit: None,
        });
        self.note_queue_reason(&tag.turn_id, rx.reason);
        let _ = events.send(RuntimeEvent::TurnQueued {
            turn_id: tag.turn_id.clone(),
            kwant_id: tag.kwant_id.clone(),
            context_id: Some(tag.context_id.clone()),
            thread_id: tag.thread_id.clone(),
            position: rx.position,
            reason: rx.reason.into(),
            slots: None,
        });
        in_line();
        tokio::select! {
            slot = rx.rx => slot.ok(),
            _ = cancel.cancelled() => None,
        }
    }
}

/// A turn's stall watchdog: silence for longer than the limit stops the turn, except while a
/// tool runs or while the turn waits for a spot in the VM ([`RuntimeEvent::WaitingForRoom`]),
/// which isn't the model's silence. Any event restarts the clock.
#[derive(Debug, Clone)]
pub struct StallClock {
    limit: Option<Duration>,
    last: tokio::time::Instant,
    tools: usize,
    waiting: bool,
}

impl StallClock {
    /// `limit` `None`: never stops the turn.
    pub fn new(limit: Option<Duration>, now: tokio::time::Instant) -> Self {
        Self { limit, last: now, tools: 0, waiting: false }
    }

    pub fn saw(&mut self, e: &RuntimeEvent, now: tokio::time::Instant) {
        self.last = now;
        match e {
            RuntimeEvent::ToolCallPending { .. } => self.tools += 1,
            RuntimeEvent::ToolCallCompleted { .. } => self.tools = self.tools.saturating_sub(1),
            RuntimeEvent::WaitingForRoom { .. } => self.waiting = true,
            RuntimeEvent::RoomTaken => self.waiting = false,
            _ => {}
        }
    }

    /// When the turn counts as stalled, if nothing else arrives; `None` while it can't stall.
    pub fn deadline(&self) -> Option<tokio::time::Instant> {
        self.limit.filter(|_| self.tools == 0 && !self.waiting).map(|d| self.last + d)
    }
}

/// What a turn does when its model goes silent past the stall limit (see [`StallClock`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StallStep {
    /// Start the same attempt again, with the same message and context.
    Retry,
    /// Stop the turn with the stall line.
    Stop,
}

/// A stalled turn is retried once, on its own: only a second stall stops it with the stall line.
/// `retried`: this attempt already is the retry. `acted`: the stalled attempt already ran a tool or
/// raised an approval card, so starting over could do that again; it stops as before.
pub fn after_stall(retried: bool, acted: bool) -> StallStep {
    if retried || acted {
        StallStep::Stop
    } else {
        StallStep::Retry
    }
}

/// The Details line of a turn that was started again after a stall.
pub fn stall_retry_note(secs: u64) -> String {
    format!("Retried after a stall: the model sent nothing for {secs} s, so the reply was started again.")
}

/// The line a stopped turn leaves in the chat.
pub fn stall_stop_line(kwant_name: &str, secs: u64, retried: bool) -> String {
    if retried {
        format!("⚠️ [{kwant_name}] The model sent nothing for {secs} s, twice (it was retried once), so this reply was stopped. Send your message again to retry.")
    } else {
        format!("⚠️ [{kwant_name}] The model sent nothing for {secs} s, so this reply was stopped. Send your message again to retry.")
    }
}

/// One turn's place: its share of the caps and, for a reply in a chat, that chat. Frees both on drop.
pub struct Slot {
    limiter: Limiter,
    kwant_id: String,
    /// The bot-and-chat key it holds, if any (see [`chat_key`]).
    chat: Option<String>,
    /// It counts toward the per-agent and server-wide caps. `false` between [`Self::free_share`]
    /// and [`Self::join`]: only the chat is held then.
    share: bool,
}

impl Slot {
    /// The slot also holds its bot's chat (a turn taken with `one_per_chat`).
    pub fn holds_chat(&self) -> bool {
        self.chat.is_some()
    }

    /// The slot counts toward the caps, so a turn can run on it.
    pub fn has_share(&self) -> bool {
        self.share
    }

    /// Gives back the share of the caps and keeps the chat, so another turn this one waits for can
    /// run even with both caps at 1. A slot without a chat is left as it is.
    pub fn free_share(&mut self) {
        if self.chat.is_some() && std::mem::take(&mut self.share) {
            self.limiter.release(&self.kwant_id, None, true);
        }
    }

    /// Takes over the share of `other`, a slot of the same bot without a chat, after
    /// [`Self::free_share`].
    pub fn join(&mut self, mut other: Slot) {
        if !self.share && other.kwant_id == self.kwant_id {
            self.share = std::mem::take(&mut other.share);
        }
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        // A joined slot has nothing left to free
        if self.share || self.chat.is_some() {
            self.limiter.release(&self.kwant_id, self.chat.as_deref(), self.share);
        }
    }
}

/// One bot in one chat: at most one turn holds it.
fn chat_key(kwant_id: &str, chat: &str) -> String {
    format!("{kwant_id}|{chat}")
}

/// Waiting for a slot.
pub struct Wait {
    rx: oneshot::Receiver<Slot>,
    pub position: usize,
    /// "agent_busy" or "server_busy".
    pub reason: &'static str,
}

struct Waiter {
    kwant_id: String,
    /// [`chat_key`] of the chat it will hold.
    chat: Option<String>,
    tx: oneshot::Sender<Slot>,
}

struct LimiterState {
    per_agent: usize,
    global: usize,
    running: HashMap<String, usize>,
    total: usize,
    waiting: VecDeque<Waiter>,
    /// [`chat_key`]s held by running turns.
    busy_chats: HashSet<String>,
}

impl LimiterState {
    fn fits(&self, kwant_id: &str, chat: Option<&str>) -> bool {
        self.total < self.global
            && self.running.get(kwant_id).copied().unwrap_or(0) < self.per_agent
            && chat.is_none_or(|c| !self.busy_chats.contains(c))
    }

    fn take(&mut self, kwant_id: &str, chat: Option<&str>) {
        self.total += 1;
        *self.running.entry(kwant_id.to_string()).or_default() += 1;
        if let Some(c) = chat {
            self.busy_chats.insert(c.to_string());
        }
    }

    fn put_back(&mut self, kwant_id: &str, chat: Option<&str>, share: bool) {
        if let Some(c) = chat {
            self.busy_chats.remove(c);
        }
        if !share {
            return;
        }
        self.total = self.total.saturating_sub(1);
        if let Some(n) = self.running.get_mut(kwant_id) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                self.running.remove(kwant_id);
            }
        }
    }
}

/// Per-agent and server-wide caps on running turns, with a FIFO line for the rest. A waiter
/// whose agent is at its cap doesn't hold up waiters for other agents.
#[derive(Clone)]
pub struct Limiter {
    state: Arc<Mutex<LimiterState>>,
}

impl Limiter {
    pub fn new(per_agent: usize, global: usize) -> Self {
        Self {
            state: Arc::new(Mutex::new(LimiterState {
                per_agent: per_agent.clamp(1, MAX_PER_AGENT),
                global: global.clamp(1, MAX_GLOBAL),
                running: HashMap::new(),
                total: 0,
                waiting: VecDeque::new(),
                busy_chats: HashSet::new(),
            })),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, LimiterState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// New caps; raising them starts waiting turns right away.
    pub fn set_limits(&self, per_agent: usize, global: usize) {
        let returned = {
            let mut s = self.lock();
            s.per_agent = per_agent.clamp(1, MAX_PER_AGENT);
            s.global = global.clamp(1, MAX_GLOBAL);
            self.dispatch(&mut s)
        };
        drop(returned);
    }

    pub fn limits(&self) -> (usize, usize) {
        let s = self.lock();
        (s.per_agent, s.global)
    }

    /// (running for this kwant, running overall, waiting overall)
    pub fn load(&self, kwant_id: &str) -> (usize, usize, usize) {
        let s = self.lock();
        (s.running.get(kwant_id).copied().unwrap_or(0), s.total, s.waiting.len())
    }

    /// A slot now, or a place in line. Nobody jumps the line for the same agent.
    pub fn try_acquire(&self, kwant_id: &str) -> Result<Slot, Wait> {
        self.try_acquire_in(kwant_id, None)
    }

    /// [`Self::try_acquire`] for a turn that also holds `chat` for this agent: while one turn of
    /// the agent runs in that chat, the next one there waits (in line, "agent_busy") even if the
    /// agent has room. Turns of the agent in other chats, and other agents, aren't held up.
    pub fn try_acquire_in(&self, kwant_id: &str, chat: Option<&str>) -> Result<Slot, Wait> {
        let chat = chat.map(|c| chat_key(kwant_id, c));
        let (tx, mut rx) = oneshot::channel();
        let (result, returned) = {
            let mut s = self.lock();
            let ahead_same = s.waiting.iter().any(|w| w.kwant_id == kwant_id && !w.tx.is_closed());
            let agent_full = s.running.get(kwant_id).copied().unwrap_or(0) >= s.per_agent;
            let chat_busy = chat.as_ref().is_some_and(|c| s.busy_chats.contains(c));
            // Into the line, then hand out what fits in line order: a waiter ahead for the same
            // agent goes first, one held only by its chat doesn't hold up this one
            s.waiting.push_back(Waiter { kwant_id: kwant_id.to_string(), chat, tx });
            let returned = self.dispatch(&mut s);
            let result = match rx.try_recv() {
                Ok(slot) => Ok(slot),
                Err(_) => {
                    let position = s.waiting.iter().filter(|w| !w.tx.is_closed()).count();
                    let reason = if agent_full || ahead_same || chat_busy { "agent_busy" } else { "server_busy" };
                    Err((position, reason))
                }
            };
            (result, returned)
        };
        drop(returned);
        result.map_err(|(position, reason)| Wait { rx, position, reason })
    }

    fn release(&self, kwant_id: &str, chat: Option<&str>, share: bool) {
        let returned = {
            let mut s = self.lock();
            s.put_back(kwant_id, chat, share);
            self.dispatch(&mut s)
        };
        // Slots a waiter gave up on are dropped here, outside the lock (their drop releases again)
        drop(returned);
    }

    /// Hands free slots to waiters in line order. Returns slots nobody took any more.
    fn dispatch(&self, s: &mut LimiterState) -> Vec<Slot> {
        let mut unclaimed = Vec::new();
        let mut i = 0;
        while i < s.waiting.len() && s.total < s.global {
            if s.waiting[i].tx.is_closed() {
                s.waiting.remove(i);
                continue;
            }
            let kwant_id = s.waiting[i].kwant_id.clone();
            if !s.fits(&kwant_id, s.waiting[i].chat.as_deref()) {
                i += 1;
                continue;
            }
            let Some(w) = s.waiting.remove(i) else { break };
            s.take(&kwant_id, w.chat.as_deref());
            if let Err(slot) = w.tx.send(Slot { limiter: self.clone(), kwant_id, chat: w.chat, share: true }) {
                unclaimed.push(slot);
            }
        }
        unclaimed
    }
}

#[cfg(test)]
mod tests {
    /// The bot the next message of `who` in `chat` follows, `secs` after `t0`.
    async fn next(reg: &super::TurnRegistry, chat: &str, who: &str, t0: std::time::Instant, secs: u64) -> Option<String> {
        let mut sent = reg.note_sent_at(chat, who, None, t0 + std::time::Duration::from_secs(secs));
        reg.still_answering(&mut sent, std::time::Duration::from_millis(50)).await
    }

    fn turn(id: &str, bot: &str) -> super::ActiveTurn {
        super::ActiveTurn {
            turn_id: id.into(),
            kwant_id: bot.into(),
            context_id: "chat".into(),
            thread_id: None,
            state: "running".into(),
            since: chrono::Utc::now(),
            purpose: None,
            audit: None,
        }
    }

    #[tokio::test]
    async fn a_quick_second_message_follows_the_first_ones_bot_for_a_minute() {
        let t0 = std::time::Instant::now();
        for (chat, who, secs, follows) in
            [("chat", "ann", 6, true), ("chat", "ann", 60, true), ("chat", "ann", 61, false), ("chat", "ben", 6, false), ("other", "ann", 6, false)]
        {
            let reg = super::TurnRegistry::default();
            let first = reg.note_sent_at("chat", "ann", None, t0);
            let job = reg.start_job(["chat"]);
            reg.note_pick(&first, &job.id, "music");
            drop(first);
            let got = next(&reg, chat, who, t0, secs).await;
            assert_eq!(got.as_deref(), follows.then_some("music"), "{who} in {chat} after {secs} s");
        }
    }

    #[tokio::test]
    async fn a_message_follows_only_while_the_bot_still_answers() {
        let t0 = std::time::Instant::now();
        let reg = super::TurnRegistry::default();
        let pick = |secs: u64| {
            let sent = reg.note_sent_at("chat", "ann", None, t0 + std::time::Duration::from_secs(secs));
            let job = reg.start_job(["chat"]);
            reg.note_pick(&sent, &job.id, "music");
            job
        };

        // Its turn ended; a second turn of the same answer counts again, a teammate's doesn't
        let job = pick(0);
        reg.add_keys(&job.id, &["t1".into(), "t2".into(), "t3".into()]);
        reg.set_turn(turn("t1", "music"));
        reg.end_turn("t1");
        reg.set_turn(turn("t2", "lead"));
        assert_eq!(next(&reg, "chat", "ann", t0, 1).await, None, "the bot finished");
        let job = pick(2);
        reg.add_keys(&job.id, &["t4".into(), "t5".into()]);
        reg.set_turn(turn("t4", "music"));
        reg.end_turn("t4");
        reg.set_turn(turn("t5", "music"));
        assert_eq!(next(&reg, "chat", "ann", t0, 3).await.as_deref(), Some("music"), "its answer goes on");

        // Answered (hand-offs may still run), stopped, or the job is over
        let job = pick(4);
        reg.answered(&job.id);
        assert_eq!(next(&reg, "chat", "ann", t0, 5).await, None, "answered");
        let job = pick(6);
        reg.stop(&job.id);
        assert_eq!(next(&reg, "chat", "ann", t0, 7).await, None, "stopped");
        drop(pick(8));
        assert_eq!(next(&reg, "chat", "ann", t0, 9).await, None, "over");
    }

    #[tokio::test]
    async fn a_second_message_waits_for_the_firsts_bot_but_not_for_long() {
        let reg = super::TurnRegistry::default();
        let wait = std::time::Duration::from_secs(20);
        // The first is still being routed
        let first = reg.note_sent("chat", "ann", None);
        let mut second = reg.note_sent("chat", "ann", None);
        let job = reg.start_job(["chat"]);
        let (got, ()) = tokio::join!(reg.still_answering(&mut second, wait), async {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            reg.note_pick(&first, &job.id, "music");
        });
        assert_eq!(got.as_deref(), Some("music"));
        // It never gets one (a card, a discussion): no wait
        let third = reg.note_sent("chat", "ann", None);
        let mut fourth = reg.note_sent("chat", "ann", None);
        drop(third);
        let asked = std::time::Instant::now();
        assert_eq!(reg.still_answering(&mut fourth, wait).await, None);
        assert!(asked.elapsed() < wait / 2);
        // Still being routed when the wait is over
        let mut fifth = reg.note_sent("chat", "ann", None);
        assert_eq!(reg.still_answering(&mut fifth, std::time::Duration::from_millis(20)).await, None);
    }

    /// `who` answers a card of `bot` in "chat", `secs` after `t0`; the bot goes on with it in the job.
    fn tap(reg: &super::TurnRegistry, who: &str, bot: &str, t0: std::time::Instant, secs: u64) -> super::JobGuard {
        let card = format!("card {secs} of {bot}");
        let job = reg.start_job(["chat", card.as_str()]);
        reg.note_tap("chat", who, None, t0 + std::time::Duration::from_secs(secs), &card, bot);
        job
    }

    /// [`next`], for the card the person answered before it.
    fn next_on_tap(reg: &super::TurnRegistry, chat: &str, who: &str, t0: std::time::Instant, secs: u64) -> Option<String> {
        reg.still_on_tap(&reg.note_sent_at(chat, who, None, t0 + std::time::Duration::from_secs(secs)))
    }

    #[test]
    fn a_message_right_after_a_tap_follows_the_bot_that_asked_for_a_minute() {
        let t0 = std::time::Instant::now();
        for (chat, who, secs, follows) in
            [("chat", "ann", 41, true), ("chat", "ann", 60, true), ("chat", "ann", 61, false), ("chat", "ben", 41, false), ("other", "ann", 41, false)]
        {
            let reg = super::TurnRegistry::default();
            let _job = tap(&reg, "ann", "builder", t0, 0);
            let got = next_on_tap(&reg, chat, who, t0, secs);
            assert_eq!(got.as_deref(), follows.then_some("builder"), "{who} in {chat} after {secs} s");
        }
        // Tapped in kwant, written on Telegram: as two messages sent that way, not one after the other
        let reg = super::TurnRegistry::default();
        let _job = tap(&reg, "ann", "builder", t0, 0);
        assert_eq!(reg.still_on_tap(&reg.note_sent_at("chat", "ann", Some("telegram"), t0)), None);
    }

    #[test]
    fn a_tap_counts_only_while_the_bot_goes_on_with_it() {
        let t0 = std::time::Instant::now();
        let reg = super::TurnRegistry::default();
        let job = tap(&reg, "ann", "builder", t0, 0);
        reg.add_keys(&job.id, &["t1".into()]);
        reg.set_turn(turn("t1", "builder"));
        reg.end_turn("t1");
        assert_eq!(next_on_tap(&reg, "chat", "ann", t0, 1), None, "the bot finished; its hand-offs may still run");
        let job = tap(&reg, "ann", "builder", t0, 2);
        reg.stop(&job.id);
        assert_eq!(next_on_tap(&reg, "chat", "ann", t0, 3), None, "stopped");
        drop(tap(&reg, "ann", "builder", t0, 4));
        assert_eq!(next_on_tap(&reg, "chat", "ann", t0, 5), None, "over");
        // Nothing goes on with the answer
        reg.note_tap("chat", "ann", None, t0 + std::time::Duration::from_secs(6), "no such job", "builder");
        assert_eq!(next_on_tap(&reg, "chat", "ann", t0, 7), None);
    }

    #[tokio::test]
    async fn the_newest_of_a_tap_and_a_message_counts() {
        let t0 = std::time::Instant::now();
        let reg = super::TurnRegistry::default();
        let first = reg.note_sent_at("chat", "ann", None, t0);
        let music = reg.start_job(["chat"]);
        reg.note_pick(&first, &music.id, "music");
        // A tap after the message, then one more tap: the last one
        let (_a, builder) = (tap(&reg, "ann", "painter", t0, 5), tap(&reg, "ann", "builder", t0, 10));
        assert_eq!(next_on_tap(&reg, "chat", "ann", t0, 20).as_deref(), Some("builder"));
        // That message is their last now: the tap counts once
        assert_eq!(next_on_tap(&reg, "chat", "ann", t0, 21), None);
        // One written while the answer was still being taken came after the tap
        let _c = tap(&reg, "ann", "builder", t0, 15);
        assert_eq!(next_on_tap(&reg, "chat", "ann", t0, 22), None);
        drop(builder);

        // The bot that asked is done: the message before the tap counts as it always did
        let second = reg.note_sent_at("chat", "ann", None, t0 + std::time::Duration::from_secs(30));
        reg.note_pick(&second, &music.id, "music");
        drop(tap(&reg, "ann", "builder", t0, 35));
        let mut sent = reg.note_sent_at("chat", "ann", None, t0 + std::time::Duration::from_secs(40));
        assert_eq!(reg.still_on_tap(&sent), None);
        let got = reg.still_answering(&mut sent, std::time::Duration::from_millis(50)).await;
        assert_eq!(got.as_deref(), Some("music"));
    }

    #[tokio::test]
    async fn a_message_right_after_a_typed_answer_follows_the_bot_that_asked_for_a_minute() {
        let t0 = std::time::Instant::now();
        for (who, secs, follows) in [("ann", 41, true), ("ann", 60, true), ("ann", 61, false), ("ben", 41, false)] {
            let reg = super::TurnRegistry::default();
            let job = reg.start_job(["chat", "t1"]);
            reg.set_turn(turn("t1", "builder"));
            let typed = reg.note_sent_at("chat", "ann", None, t0);
            reg.note_answer(&typed, "t1", "builder");
            drop(typed);
            assert_eq!(next(&reg, "chat", who, t0, secs).await.as_deref(), follows.then_some("builder"), "{who} after {secs} s");
            drop(job);
        }

        // Its run ended, was stopped, or was over before the answer came
        let reg = super::TurnRegistry::default();
        let job = reg.start_job(["chat", "t1", "t2"]);
        for (secs, id) in [(0, "t1"), (2, "t2")] {
            reg.set_turn(turn(id, "builder"));
            let typed = reg.note_sent_at("chat", "ann", None, t0 + std::time::Duration::from_secs(secs));
            reg.note_answer(&typed, id, "builder");
            if id == "t1" {
                reg.end_turn(id);
            } else {
                reg.stop(&job.id);
            }
            assert_eq!(next(&reg, "chat", "ann", t0, secs + 1).await, None, "{id}");
        }
        let typed = reg.note_sent_at("chat", "ann", None, t0 + std::time::Duration::from_secs(4));
        reg.note_answer(&typed, "no such job", "builder");
        drop(typed);
        assert_eq!(next(&reg, "chat", "ann", t0, 5).await, None);
    }

    /// A guest's message began the job in which a teammate's bot asked, and somebody else answered.
    #[tokio::test]
    async fn an_answer_doesnt_send_another_persons_next_message_to_the_bot_that_asked() {
        let t0 = std::time::Instant::now();
        let at = |secs| t0 + std::time::Duration::from_secs(secs);
        let reg = super::TurnRegistry::default();
        let first = reg.note_sent_at("chat", "guest", None, t0);
        let job = reg.start_job(["chat", "t1", "t2"]);
        reg.note_pick(&first, &job.id, "lead");
        reg.set_turn(turn("t1", "lead"));
        reg.end_turn("t1");
        reg.answered(&job.id);
        reg.set_turn(turn("t2", "builder"));
        reg.note_tap("chat", "ann", None, at(20), "t2", "builder");
        assert_eq!(next(&reg, "chat", "guest", t0, 40).await, None, "the lead is done with the guest's message");
        assert_eq!(next_on_tap(&reg, "chat", "ann", t0, 41).as_deref(), Some("builder"));
    }

    /// Words that left a review's card open run in a job with the card's id, and so does the tap after them.
    #[test]
    fn a_tap_follows_the_newest_job_with_the_card() {
        let t0 = std::time::Instant::now();
        // The jobs are in no order, so one try can find the right one by luck
        for _ in 0..50 {
            let reg = super::TurnRegistry::default();
            let words = reg.start_job(["chat", "card"]);
            let _tap = reg.start_job(["chat", "card"]);
            reg.note_tap("chat", "ann", None, t0, "card", "builder");
            drop(words);
            assert_eq!(next_on_tap(&reg, "chat", "ann", t0, 30).as_deref(), Some("builder"));
        }
    }

    #[test]
    fn old_messages_are_forgotten() {
        let reg = super::TurnRegistry::default();
        let t0 = std::time::Instant::now();
        for i in 0..50 {
            drop(reg.note_sent_at("chat", &format!("sender {i}"), None, t0));
        }
        drop(reg.note_sent_at("chat", "ann", None, t0 + super::QUICK_FOLLOW_UP * 2));
        assert_eq!(reg.lock().last_sent.len(), 1);
        let _job = tap(&reg, "cleo", "builder", t0, 0);
        assert_eq!(reg.lock().last_tap.len(), 1);
        drop(reg.note_sent_at("chat", "ben", None, t0 + super::QUICK_FOLLOW_UP * 4));
        assert!(reg.lock().last_tap.is_empty());
    }

    #[test]
    fn a_dropped_retry_frees_the_reply_unless_the_person_was_asked_to_check() {
        let reg = super::TurnRegistry::default();
        let job = reg.start_job(["chat"]);
        for bot in ["a", "b"] {
            reg.mark_followed_up(&job.id, bot);
        }
        reg.retry_dropped(&job.id, "a");
        assert!(!reg.followed_up(&job.id, "a") && reg.followed_up(&job.id, "b"), "only that bot's");
        reg.mark_asked_to_check(&job.id, "b");
        reg.retry_dropped(&job.id, "b");
        assert!(reg.followed_up(&job.id, "b") && reg.asked_to_check(&job.id, "b"));
    }

    /// Whoever was asked to check is followed up too, also when a retry is dropped at that moment.
    /// Two threads drop retries all the time: were the two marks set one after the other, a drop
    /// would land between them long before the rounds are over.
    #[test]
    fn a_retry_dropped_while_the_person_is_asked_to_check_frees_nothing() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let reg = super::TurnRegistry::default();
        let job = reg.start_job(["chat"]);
        let over = AtomicBool::new(false);
        let freed = std::thread::scope(|s| {
            for _ in 0..2 {
                s.spawn(|| {
                    while !over.load(Ordering::Relaxed) {
                        reg.retry_dropped(&job.id, "a");
                        std::thread::yield_now();
                    }
                });
            }
            let freed = (0..100_000).find(|_| {
                {
                    let mut inner = reg.lock();
                    inner.followed_up.clear();
                    inner.asked_to_check.clear();
                }
                reg.mark_asked_to_check(&job.id, "a");
                !reg.followed_up(&job.id, "a")
            });
            over.store(true, Ordering::Relaxed);
            freed
        });
        assert_eq!(freed, None, "asked to check, but free to go on, in this round");
        assert!(reg.asked_to_check(&job.id, "a"));
    }

    #[test]
    fn a_job_that_ended_gets_neither_mark() {
        let reg = super::TurnRegistry::default();
        let job = reg.start_job(["chat"]);
        let id = job.id.clone();
        reg.mark_asked_to_check(&id, "a");
        assert!(reg.followed_up(&id, "a") && reg.asked_to_check(&id, "a"));
        drop(job);
        assert!(!reg.followed_up(&id, "a") && !reg.asked_to_check(&id, "a"), "gone with the job");
        reg.mark_asked_to_check(&id, "a");
        assert!(!reg.followed_up(&id, "a") && !reg.asked_to_check(&id, "a"), "too late for a mark");
    }

    #[test]
    fn a_running_turn_counts_its_tool_calls_and_keeps_its_newest_usage() {
        use crate::drivers::events::{RuntimeEvent as E, TurnTag, UsageDetail};
        let reg = super::TurnRegistry::default();
        let tag = TurnTag { turn_id: "t".into(), kwant_id: "k".into(), context_id: "c".into(), thread_id: Some("th".into()) };
        let detail = UsageDetail { model_calls: 1, ..Default::default() };
        // Not running: nothing kept, nothing sent
        reg.saw_step("t", &E::ToolCallPending { id: "a".into(), name: "Bash".into(), args: serde_json::json!({}) });
        assert_eq!(reg.live_usage(&tag, &detail), None);
        reg.set_turn(super::ActiveTurn {
            turn_id: "t".into(),
            kwant_id: "k".into(),
            context_id: "c".into(),
            thread_id: Some("th".into()),
            state: "running".into(),
            since: chrono::Utc::now() - chrono::Duration::seconds(5),
            purpose: None,
            audit: None,
        });
        let call = |id: &str| E::ToolCallPending { id: id.into(), name: "Bash".into(), args: serde_json::json!({}) };
        reg.saw_step("t", &call("a"));
        reg.saw_step("t", &call("a"));
        reg.saw_step("t", &call("b"));
        reg.saw_step("t", &E::ToolCallCompleted { id: "a".into(), result: serde_json::json!({}) });
        let live = reg.live_usage(&tag, &detail).expect("a running turn");
        assert_eq!((live.tool_calls, live.model_calls), (2, 1), "one call announced twice counts once");
        assert!(live.elapsed_ms >= 5_000, "{}", live.elapsed_ms);
        assert_eq!((live.turn_id.as_str(), live.thread_id.as_deref()), ("t", Some("th")));
        assert_eq!(reg.live_of("t"), Some(live));
        reg.end_turn("t");
        assert_eq!(reg.live_of("t"), None, "gone with the turn");
        assert_eq!(reg.live_usage(&tag, &detail), None);
    }

    #[test]
    fn waiting_for_a_spot_in_the_vm_is_never_a_stall() {
        use crate::drivers::events::RuntimeEvent as E;
        let limit = std::time::Duration::from_secs(120);
        let t0 = tokio::time::Instant::now();
        let mut c = super::StallClock::new(Some(limit), t0);
        assert_eq!(c.deadline(), Some(t0 + limit));
        // Queued behind two other isolated replies: no deadline however long it waits
        c.saw(&E::WaitingForRoom { reason: "vm_busy".into(), position: 1, slots: 2 }, t0);
        assert_eq!(c.deadline(), None);
        // It gets its spot 10 minutes later: the clock starts from then, not from the queueing
        let t1 = t0 + std::time::Duration::from_secs(600);
        c.saw(&E::RoomTaken, t1);
        assert_eq!(c.deadline(), Some(t1 + limit));
        // A running tool still holds the clock, and the watchdog off stays off
        c.saw(&E::ToolCallPending { id: "t".into(), name: "Bash".into(), args: serde_json::json!({}) }, t1);
        assert_eq!(c.deadline(), None);
        c.saw(&E::ToolCallCompleted { id: "t".into(), result: serde_json::json!({}) }, t1);
        assert_eq!(c.deadline(), Some(t1 + limit));
        assert_eq!(super::StallClock::new(None, t0).deadline(), None);
    }

    #[test]
    fn a_turns_pictures_live_until_it_ends() {
        let reg = super::TurnRegistry::default();
        let shot = |url: &str| super::Screenshot { data: "AAAA".into(), url: url.into(), width: 390, height: 844 };
        // A turn that isn't running keeps nothing (a late call after the turn ended)
        reg.note_screenshot("t", shot("https://a.test/"));
        reg.note_image_shared("t");
        assert_eq!(reg.take_pictures("t"), super::TurnPictures::default());
        reg.set_turn(super::ActiveTurn {
            turn_id: "t".into(),
            kwant_id: "k".into(),
            context_id: "c".into(),
            thread_id: None,
            state: "running".into(),
            since: chrono::Utc::now(),
            purpose: None,
            audit: None,
        });
        reg.note_screenshot("t", shot("https://a.test/1"));
        reg.note_screenshot("t", shot("https://a.test/2"));
        let p = reg.take_pictures("t");
        assert_eq!(p.last_shot.map(|s| s.url).as_deref(), Some("https://a.test/2"), "the newest screenshot");
        assert!(!p.shared_image);
        assert_eq!(reg.take_pictures("t"), super::TurnPictures::default(), "taken once");
        reg.note_image_shared("t");
        reg.end_turn("t");
        reg.set_turn(super::ActiveTurn {
            turn_id: "t".into(),
            kwant_id: "k".into(),
            context_id: "c".into(),
            thread_id: None,
            state: "running".into(),
            since: chrono::Utc::now(),
            purpose: None,
            audit: None,
        });
        assert!(!reg.take_pictures("t").shared_image, "ending the turn forgot them");
    }

    /// #1807: a turn that posted a file gave the person something even with no words; a turn
    /// that isn't running records nothing, and reading it doesn't forget it.
    #[test]
    fn a_turn_remembers_it_shared_a_file_until_it_ends() {
        let reg = super::TurnRegistry::default();
        reg.note_file_shared("t");
        assert!(!reg.shared_a_file("t"), "not running: nothing kept");
        reg.set_turn(super::ActiveTurn {
            turn_id: "t".into(),
            kwant_id: "k".into(),
            context_id: "c".into(),
            thread_id: None,
            state: "running".into(),
            since: chrono::Utc::now(),
            purpose: None,
            audit: None,
        });
        assert!(!reg.shared_a_file("t"));
        reg.note_file_shared("t");
        assert!(reg.shared_a_file("t"));
        assert!(reg.shared_a_file("t"), "reading doesn't forget");
        assert!(!reg.take_pictures("t").shared_image, "a file isn't an image");
        assert!(!reg.shared_a_file("t"), "taken with the pictures");
    }

    #[test]
    fn usage_of_sums_a_bots_running_turns_with_a_purpose() {
        let reg = super::TurnRegistry::default();
        let turn = |id: &str, kwant: &str, purpose: Option<&str>| super::ActiveTurn {
            turn_id: id.into(),
            kwant_id: kwant.into(),
            context_id: "c".into(),
            thread_id: None,
            state: "running".into(),
            since: chrono::Utc::now(),
            purpose: purpose.map(String::from),
            audit: None,
        };
        reg.set_turn(turn("a", "k", Some("foundry")));
        reg.set_turn(turn("b", "k", None));
        reg.set_turn(turn("c", "other", Some("foundry")));
        for (id, n) in [("a", 70), ("b", 1000), ("c", 1000)] {
            reg.saw_usage(id, n);
        }
        assert_eq!(reg.usage_of("k", "foundry"), 70);
        reg.end_turn("a");
        assert_eq!(reg.usage_of("k", "foundry"), 0);
    }

    #[test]
    fn a_turns_source_lasts_from_queued_to_running_and_goes_with_the_turn() {
        use super::super::bot_status::TurnSource;
        let reg = TurnRegistry::default();
        let turn = |state: &str| ActiveTurn {
            turn_id: "t".into(),
            kwant_id: "k".into(),
            context_id: "c".into(),
            thread_id: None,
            state: state.into(),
            since: chrono::Utc::now(),
            purpose: None,
            audit: None,
        };
        reg.note_source("t", TurnSource::bot("Ada"));
        reg.set_turn(turn("queued"));
        reg.set_turn(turn("running"));
        let source = reg.board(|b| b.signals.get("t").and_then(|s| s.source.clone()));
        assert_eq!(source, Some(TurnSource::bot("Ada")));
        reg.end_turn("t");
        assert!(reg.board(|b| !b.signals.contains_key("t")));
    }

    #[test]
    fn the_last_outcome_is_the_newest_running_turns() {
        let reg = TurnRegistry::default();
        let turn = |id: &str, state: &str| ActiveTurn {
            turn_id: id.into(),
            kwant_id: "k".into(),
            context_id: "c".into(),
            thread_id: None,
            state: state.into(),
            since: chrono::Utc::now(),
            purpose: None,
            audit: None,
        };
        let marks = || reg.board(|b| b.marks.get("k").cloned().unwrap_or_default());
        let status = || {
            let input = super::super::bot_status::BotInput { kwant_id: "k".into(), turns: Vec::new(), questions: Vec::new(), marks: marks(), held: Vec::new(), limit_waits: Vec::new(), parked: None };
            super::super::bot_status::compute(&input, chrono::Utc::now())
        };
        // completed, then failed: failed
        reg.set_turn(turn("a", "running"));
        reg.end_turn_as("a", "completed");
        assert_eq!(marks().last_outcome, Some("completed"));
        let first = marks().last_finished_at;
        assert!(first.is_some());
        reg.set_turn(turn("b", "running"));
        reg.end_turn_as("b", "failed");
        assert_eq!(marks().last_outcome, Some("failed"));
        assert!(marks().last_finished_at >= first);
        let s = status();
        assert_eq!((s.last_outcome, s.last_finished_at), (Some("failed"), marks().last_finished_at));
        // failed, then completed: completed
        reg.set_turn(turn("c", "running"));
        reg.end_turn_as("c", "completed");
        assert_eq!(marks().last_outcome, Some("completed"));
        assert_eq!(status().last_outcome, Some("completed"));
        // a stopped turn says cancelled
        reg.set_turn(turn("d", "running"));
        reg.end_turn_as("d", "cancelled");
        assert_eq!(marks().last_outcome, Some("cancelled"));
        // a turn cancelled while still queued never finished: neither mark moves
        let before = marks();
        reg.set_turn(turn("e", "queued"));
        reg.end_turn_as("e", "failed");
        assert_eq!(marks(), before);
        // an end that doesn't say how leaves no stale outcome beside the new time
        reg.set_turn(turn("f", "running"));
        reg.end_turn("f");
        assert_eq!(marks().last_outcome, None);
        assert!(marks().last_finished_at >= before.last_finished_at);
    }

    #[test]
    fn usage_booked_mid_turn_is_counted_once() {
        let reg = TurnRegistry::default();
        assert_eq!(reg.book_usage("t"), 0, "nothing reported, nothing booked");
        reg.saw_usage("t", 100);
        reg.saw_usage("t", 80); // an older report never shrinks the count
        assert_eq!(reg.usage_seen("t"), 100);
        assert_eq!(reg.book_usage("t"), 100);
        assert_eq!(reg.book_usage("t"), 0, "booking twice books nothing new");
        reg.saw_usage("t", 150);
        assert_eq!(reg.book_usage("t"), 50, "a second hand-in pays only what came since");
        assert_eq!(reg.take_booked("t"), 150, "turn end subtracts what was booked");
        assert_eq!(reg.take_booked("t"), 0, "…and forgets the turn");
        reg.saw_usage("u", 10);
        reg.end_turn("u");
        assert_eq!(reg.book_usage("u"), 0, "an ended turn keeps no meter");
    }

    #[test]
    fn a_hold_keeps_what_ended_until_the_turn_ends_or_passes_its_limit() {
        let reg = TurnRegistry::default();
        assert_eq!(reg.hold("t"), None, "a turn that isn't running holds nothing");
        reg.set_turn(ActiveTurn {
            turn_id: "t".into(),
            kwant_id: "k".into(),
            context_id: "c".into(),
            thread_id: None,
            state: "running".into(),
            since: chrono::Utc::now(),
            purpose: None,
            audit: None,
        });
        assert!(!reg.defer("t", "d1"), "nothing waits before the turn's first hand-off");
        assert_eq!(reg.hold("t"), Some(true));
        assert_eq!(reg.hold("t"), Some(false), "opened once");
        assert!(reg.defer("t", "d1") && reg.holding("t"));
        assert_eq!(reg.end_hold("t"), ["d1"]);
        assert!(!reg.holding("t") && reg.end_hold("t").is_empty(), "reported once");
        // Past the limit: what waited goes out once, and nothing the turn starts after it waits
        assert_eq!(reg.hold("t"), Some(true));
        assert!(reg.defer("t", "d2"));
        assert_eq!(reg.expire_hold("t"), Some(vec!["d2".to_string()]));
        assert_eq!(reg.expire_hold("t"), None);
        assert_eq!(reg.hold("t"), None, "an expired hold doesn't open again");
        assert!(!reg.defer("t", "d3") && !reg.holding("t"));
        reg.end_turn("t");
        assert!(reg.end_hold("t").is_empty());
        assert_eq!(reg.hold("t"), None, "nor once the turn ended");
        assert_eq!(reg.expire_hold("t"), None, "a limit that fires after the turn ended finds nothing");
    }

    use super::*;

    #[test]
    fn every_job_keeps_the_computer_awake_until_it_ends() {
        let pocket_awake = crate::pocket::tunnel::KeepAwake::default();
        let reg = TurnRegistry::default().with_awake(pocket_awake.clone());
        assert!(!pocket_awake.wanted());
        let turn = reg.start_job(["chat"]);
        let hand_off = reg.clone().start_job(["delegation"]);
        assert!(pocket_awake.wanted(), "the registry and pocket apps share one holder");
        assert_eq!(reg.awake.work_holds(), 2);
        drop(turn);
        assert!(pocket_awake.wanted(), "the hand-off still works");
        drop(hand_off);
        assert!(!pocket_awake.wanted(), "let go once the last job ended");
    }

    #[test]
    fn two_keys_count_only_when_one_job_holds_both() {
        let r = TurnRegistry::default();
        let _message = r.start_job(["message", "thread"]);
        let _lead = r.start_job(["chat", "hand-off"]);
        assert!(!r.has_job_with("thread", "hand-off"), "two jobs, one each");
        let answer = r.start_job(["hand-off", "thread", "question"]);
        assert!(r.has_job_with("thread", "hand-off"));
        drop(answer);
        assert!(!r.has_job_with("thread", "hand-off"));
    }

    #[test]
    fn cancel_by_key_hits_every_job_with_it_and_only_those() {
        let r = TurnRegistry::default();
        let a = r.start_job(["chat-1", "kwant-a"]);
        let b = r.start_job(["chat-1"]);
        let c = r.start_job(["thread-9"]);
        assert_eq!(r.cancel(Some("chat-1")), 2);
        assert!(a.token.is_cancelled() && b.token.is_cancelled());
        assert!(!c.token.is_cancelled());
        drop(a);
        assert!(r.has_job("chat-1"), "b still runs");
        drop(b);
        assert!(!r.has_job("chat-1"));
        assert!(r.has_job("thread-9"));
    }

    /// kept-message-survives-a-check-in-between: a message is on its way from before it is saved until
    /// its job ends, with no gap when the job takes over, and it is no job before that.
    #[test]
    fn a_message_is_on_its_way_from_its_save_to_the_end_of_its_job() {
        let r = TurnRegistry::default();
        assert!(!r.on_its_way("m1"));
        let arriving = r.arriving("m1");
        assert!(r.on_its_way("m1") && !r.on_its_way("m2"));
        assert!(!r.has_job("m1"), "nothing for Stop to end yet");
        assert_eq!(r.stop("m1"), 0);
        let job = r.start_job(["m1", "chat"]);
        drop(arriving);
        assert!(r.on_its_way("m1"));
        drop(job);
        assert!(!r.on_its_way("m1"));
        // A send that ends without a turn leaves nothing behind
        drop(r.arriving("m1"));
        assert!(!r.on_its_way("m1"));
    }

    /// a-big-temp-folder-says-so: queued or running, until it ends; its thread's bot has a chat of its own.
    #[test]
    fn a_turn_runs_in_its_chat_until_it_ends() {
        let r = TurnRegistry::default();
        for state in ["queued", "running"] {
            r.set_turn(ActiveTurn {
                turn_id: "t".into(),
                kwant_id: "k".into(),
                context_id: "chat".into(),
                thread_id: Some("chat".into()),
                state: state.into(),
                since: chrono::Utc::now(),
                purpose: None,
                audit: None,
            });
            assert!(r.runs_in("chat") && !r.runs_in("k") && !r.runs_in("t"), "{state}");
        }
        r.end_turn("t");
        assert!(!r.runs_in("chat"));
    }

    /// stuck-work-says-check-first: the sweep's cancel is a failure, unless the person stopped it too.
    #[test]
    fn a_persons_stop_wins_over_the_sweeps_in_either_order() {
        let r = TurnRegistry::default();
        let silent = r.start_job(["t-silent"]);
        let stopped = r.start_job(["t-stopped"]);
        assert!(!r.failed_as_lost(&silent.id), "it still runs");
        r.cancel_lost("t-silent");
        assert!(r.failed_as_lost(&silent.id));
        r.cancel(Some("t-silent"));
        assert!(!r.failed_as_lost(&silent.id), "Stop after the sweep's");
        r.cancel(Some("t-stopped"));
        r.cancel_lost("t-stopped");
        assert!(!r.failed_as_lost(&stopped.id), "Stop before the sweep's");
        // The Stop button's own call, in both orders
        let silent = r.start_job(["t-silent-button"]);
        let stopped = r.start_job(["t-stopped-button"]);
        r.cancel_lost("t-silent-button");
        assert!(r.failed_as_lost(&silent.id));
        assert_eq!(r.stop("t-silent-button"), 1);
        assert!(!r.failed_as_lost(&silent.id), "the button after the sweep's");
        assert_eq!(r.stop("t-stopped-button"), 1);
        r.cancel_lost("t-stopped-button");
        assert!(!r.failed_as_lost(&stopped.id), "the button before the sweep's");
        assert_eq!(r.cancel(None), 4);
    }

    /// stop-leaves-a-line after #1181: the sweep's cancel is told apart from a person's Stop.
    #[test]
    fn only_the_sweeps_cancel_marks_a_job_as_lost() {
        let r = TurnRegistry::default();
        let silent = r.start_job(["chat-1", "t-silent"]);
        let stopped = r.start_job(["chat-2", "t-stopped"]);
        let other = r.start_job(["chat-3"]);
        assert_eq!(r.cancel_lost("t-silent"), 1);
        assert_eq!(r.cancel(Some("t-stopped")), 1);
        assert!(silent.token.is_cancelled() && stopped.token.is_cancelled());
        assert!(r.cancelled_as_lost(&silent.id), "the sweep's cancel");
        assert!(!r.cancelled_as_lost(&stopped.id), "a person's Stop is not the sweep's");
        assert!(!other.token.is_cancelled() && !r.cancelled_as_lost(&other.id));
        // Another cancel after the sweep's leaves it marked as the sweep's too
        assert_eq!(r.cancel(Some("t-silent")), 1);
        assert!(r.cancelled_as_lost(&silent.id));
        assert_eq!(r.cancel_lost("nobody"), 0);
        let id = silent.id.clone();
        drop(silent);
        assert!(!r.cancelled_as_lost(&id), "a finished job is nobody's");
    }

    /// stopped-task-stays-stopped: only the person's Stop counts as theirs.
    #[test]
    fn only_the_persons_stop_marks_a_job_as_stopped() {
        let r = TurnRegistry::default();
        let stopped = r.start_job(["chat-1", "t-stopped"]);
        let cancelled = r.start_job(["chat-2"]);
        let lost = r.start_job(["chat-3"]);
        let other = r.start_job(["chat-4"]);
        assert_eq!(r.stop("t-stopped"), 1);
        assert_eq!(r.cancel(Some("chat-2")), 1);
        assert_eq!(r.cancel_lost("chat-3"), 1);
        assert!(stopped.token.is_cancelled() && r.stopped_by_person(&stopped.id));
        assert!(!r.stopped_by_person(&cancelled.id), "an archive or a move");
        assert!(!r.stopped_by_person(&lost.id), "the sweep");
        assert!(!other.token.is_cancelled() && !r.stopped_by_person(&other.id));
        // Pressing Stop on a turn the sweep already ended makes it the person's; the sweep's line stays
        assert_eq!(r.stop("chat-3"), 1);
        assert!(r.stopped_by_person(&lost.id) && r.cancelled_as_lost(&lost.id));
        assert_eq!(r.stop("nobody"), 0);
    }

    /// quick-stop-after-the-silence-check: Stop, the sweep, then Stop again.
    #[test]
    fn a_second_stop_after_the_sweep_is_still_the_persons() {
        let r = TurnRegistry::default();
        let job = r.start_job(["chat-1"]);
        assert_eq!(r.stop("chat-1"), 1);
        assert_eq!(r.cancel_lost("chat-1"), 1);
        assert!(r.stopped_by_person(&job.id), "the sweep takes nothing back");
        assert_eq!(r.stop("chat-1"), 1);
        assert!(r.stopped_by_person(&job.id) && !r.failed_as_lost(&job.id));
    }

    /// A guard, green before the change too: an archive or a move isn't the person's Stop.
    #[test]
    fn a_cancel_after_the_sweep_is_not_the_persons_stop() {
        let r = TurnRegistry::default();
        let job = r.start_job(["chat-1"]);
        assert_eq!(r.cancel_lost("chat-1"), 1);
        assert_eq!(r.cancel(Some("chat-1")), 1);
        assert!(!r.stopped_by_person(&job.id) && r.cancelled_as_lost(&job.id));
    }

    #[test]
    fn a_stopped_runs_note_lasts_until_it_is_forgotten() {
        let r = TurnRegistry::default();
        assert!(!r.run_stopped("run-1"));
        r.note_stopped_run("run-1");
        assert!(r.run_stopped("run-1") && r.run_stopped("run-1"), "reading it keeps it");
        assert!(!r.run_stopped("run-2"));
        r.forget_stopped_run("run-1");
        assert!(!r.run_stopped("run-1"));
    }

    #[test]
    fn finished_job_does_not_remove_a_newer_job_for_the_same_chat() {
        let r = TurnRegistry::default();
        let first = r.start_job(["kwant-a"]);
        let second = r.start_job(["kwant-a"]);
        drop(first);
        assert_eq!(r.cancel(Some("kwant-a")), 1);
        assert!(second.token.is_cancelled());
    }

    #[tokio::test]
    async fn per_agent_cap_queues_and_releases_in_order() {
        let l = Limiter::new(2, 10);
        let s1 = l.try_acquire("a").ok().unwrap();
        let _s2 = l.try_acquire("a").ok().unwrap();
        let w3 = l.try_acquire("a").err().unwrap();
        assert_eq!(w3.reason, "agent_busy");
        let w4 = l.try_acquire("a").err().unwrap();
        // Another agent is not held up
        let _b = l.try_acquire("b").ok().unwrap();
        drop(s1);
        let s3 = w3.rx.await.unwrap();
        assert_eq!(l.load("a").0, 2);
        drop(s3);
        let _s4 = w4.rx.await.unwrap();
        assert_eq!(l.load("a"), (2, 3, 0));
    }

    #[tokio::test]
    async fn global_cap_and_abandoned_waiters() {
        let l = Limiter::new(3, 1);
        let s1 = l.try_acquire("a").ok().unwrap();
        let w = l.try_acquire("b").err().unwrap();
        assert_eq!(w.reason, "server_busy");
        let w2 = l.try_acquire("c").err().unwrap();
        drop(w); // gave up (cancelled)
        drop(s1);
        let _s = w2.rx.await.unwrap();
        assert_eq!(l.load("c"), (1, 1, 0));
    }

    #[tokio::test]
    async fn raising_limits_starts_waiters() {
        let l = Limiter::new(1, 6);
        let _s1 = l.try_acquire("a").ok().unwrap();
        let w = l.try_acquire("a").err().unwrap();
        l.set_limits(2, 6);
        let _s2 = w.rx.await.unwrap();
        assert_eq!(l.load("a").0, 2);
    }

    #[tokio::test]
    async fn one_turn_per_bot_per_chat() {
        let l = Limiter::new(3, 10);
        let first = l.try_acquire_in("frontend", Some("chat-1")).ok().unwrap();
        // The person's second message while the first reply runs: it waits, though the bot has room
        let second = l.try_acquire_in("frontend", Some("chat-1")).err().unwrap();
        assert_eq!(second.reason, "agent_busy");
        assert_eq!(second.position, 1);
        // The same bot in another chat, another bot in this chat, and an unchatted turn (a goal
        // check, a routine) all go ahead
        let _other_chat = l.try_acquire_in("frontend", Some("chat-2")).ok().unwrap();
        let _other_bot = l.try_acquire_in("growth", Some("chat-1")).ok().unwrap();
        let _background = l.try_acquire("frontend").ok().unwrap();
        assert_eq!(l.load("frontend"), (3, 4, 1));
        // A third message queues behind the second, in order
        let third = l.try_acquire_in("frontend", Some("chat-1")).err().unwrap();
        assert_eq!(third.position, 2);
        drop(first);
        let second = second.rx.await.unwrap();
        // Only one of them runs: the third still waits for the second
        assert_eq!(l.load("frontend"), (3, 4, 1));
        drop(second);
        let _third = third.rx.await.unwrap();
        assert_eq!(l.load("frontend"), (3, 4, 0));
    }

    #[tokio::test]
    async fn a_chat_waiter_does_not_hold_up_the_bot_elsewhere() {
        let l = Limiter::new(3, 10);
        let _first = l.try_acquire_in("a", Some("c1")).ok().unwrap();
        let _waiting = l.try_acquire_in("a", Some("c1")).err().unwrap();
        // Same bot, other chat: not stuck behind the one waiting for its chat
        assert!(l.try_acquire_in("a", Some("c2")).is_ok());
        // An abandoned waiter (its turn was stopped) frees the chat's line
        let l = Limiter::new(3, 10);
        let first = l.try_acquire_in("a", Some("c1")).ok().unwrap();
        let gave_up = l.try_acquire_in("a", Some("c1")).err().unwrap();
        let next = l.try_acquire_in("a", Some("c1")).err().unwrap();
        drop(gave_up);
        drop(first);
        let _next = next.rx.await.unwrap();
        assert_eq!(l.load("a"), (1, 1, 0));
    }

    /// second-go-keeps-the-chats-place: with both caps at 1, a turn that waits for another bot's
    /// turn gives back its share and keeps its chat; nobody else gets into the chat meanwhile.
    #[tokio::test]
    async fn a_freed_share_keeps_the_chat_and_joins_a_new_one() {
        let l = Limiter::new(1, 1);
        let mut held = l.try_acquire_in("a", Some("c1")).ok().unwrap();
        let mut second = l.try_acquire_in("a", Some("c1")).err().unwrap();
        assert!(l.try_acquire("b").is_err(), "no room while the share is held");
        held.free_share();
        assert!(held.holds_chat() && !held.has_share());
        assert_eq!(l.load("a").0, 0);
        assert!(second.rx.try_recv().is_err(), "the chat is still taken");

        // The other bot's turn runs on the freed share; then this one takes a share again
        let view = l.try_acquire("b").ok().unwrap();
        let share = l.try_acquire("a").err().unwrap();
        drop(view);
        held.join(share.rx.await.unwrap());
        assert!(held.holds_chat() && held.has_share());
        assert_eq!((l.load("a").0, l.load("a").1), (1, 1), "one share, not two");
        assert!(second.rx.try_recv().is_err(), "the chat is still taken");

        drop(held);
        let second = second.rx.await.unwrap();
        assert!(second.holds_chat() && second.has_share());
        assert_eq!(l.load("a"), (1, 1, 0));
        drop(second);
        assert_eq!(l.load("a"), (0, 0, 0));
    }

    /// ...and dropped while it holds only its chat, it frees that chat and no one's share.
    #[tokio::test]
    async fn a_slot_dropped_without_its_share_frees_only_the_chat() {
        let l = Limiter::new(2, 2);
        let mut held = l.try_acquire_in("a", Some("c1")).ok().unwrap();
        let _elsewhere = l.try_acquire_in("a", Some("c2")).ok().unwrap();
        held.free_share();
        held.free_share();
        assert_eq!((l.load("a").0, l.load("a").1), (1, 1), "freed once");
        let second = l.try_acquire_in("a", Some("c1")).err().unwrap();
        assert_eq!(second.reason, "agent_busy");
        drop(held);
        let _second = second.rx.await.unwrap();
        assert_eq!(l.load("a"), (2, 2, 0));

        // A slot without a chat keeps its share: nothing would be left of it
        let mut plain = Limiter::new(1, 1).try_acquire("a").ok().unwrap();
        plain.free_share();
        assert!(plain.has_share());
    }

    /// The bug from 2026-11-09: two messages to one bot in one chat while its first turn ran. The
    /// second now queues (visibly: `turn_queued`, "agent_busy") and starts when the first ends.
    #[tokio::test]
    async fn second_message_to_a_busy_bot_queues_visibly() {
        let reg = TurnRegistry::new(3, 6);
        let (tx, mut events) = broadcast::channel(16);
        let tag = |turn: &str| crate::drivers::events::TurnTag {
            turn_id: turn.into(),
            kwant_id: "frontend".into(),
            context_id: "chat-1".into(),
            thread_id: None,
        };
        let cancel = CancellationToken::new();
        let first = reg.acquire(&tag("t1"), true, &cancel, &tx).await.unwrap();
        let reg2 = std::sync::Arc::new(reg);
        let r = reg2.clone();
        let (tx2, cancel2) = (tx.clone(), cancel.clone());
        let second = tokio::spawn(async move { r.acquire(&tag("t2"), true, &cancel2, &tx2).await.map(|_| ()) });
        match events.recv().await.unwrap() {
            RuntimeEvent::TurnQueued { turn_id, reason, position, context_id, .. } => {
                assert_eq!((turn_id.as_str(), reason.as_str(), position), ("t2", "agent_busy", 1));
                assert_eq!(context_id.as_deref(), Some("chat-1"));
            }
            e => panic!("expected turn_queued, got {e:?}"),
        }
        assert!(reg2.active_turns().iter().any(|t| t.turn_id == "t2" && t.state == "queued"));
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(!second.is_finished(), "the second turn started while the first ran");
        drop(first);
        assert_eq!(tokio::time::timeout(Duration::from_secs(5), second).await.unwrap().unwrap(), Some(()));
        // Without one_per_chat (a discussion round, a check) the old behaviour stays: up to the cap
        let a = reg2.acquire(&tag("t3"), false, &cancel, &tx).await;
        let b = reg2.acquire(&tag("t4"), false, &cancel, &tx).await;
        assert!(a.is_some() && b.is_some());
    }

    /// P7 (2026-11-09): a stalled turn retries exactly once, and the stop line comes only after
    /// the second stall. Walks the attempts loop's decisions for one account.
    #[test]
    fn a_stall_retries_once_and_stops_only_after_a_second_stall() {
        let run = |stalls: usize| {
            let (mut retried, mut steps) = (false, Vec::new());
            for _ in 0..stalls {
                let step = after_stall(retried, false);
                steps.push(step);
                match step {
                    StallStep::Retry => retried = true,
                    StallStep::Stop => break,
                }
            }
            steps
        };
        // One stall: retried, no stop line
        assert_eq!(run(1), vec![StallStep::Retry]);
        // Two stalls: one retry, then the stop
        assert_eq!(run(2), vec![StallStep::Retry, StallStep::Stop]);
        // However many stalls follow, it retries exactly once
        assert_eq!(run(5), vec![StallStep::Retry, StallStep::Stop]);
        // A stall after a tool ran or a card was raised isn't started over (it could act twice)
        assert_eq!(after_stall(false, true), StallStep::Stop);
        assert!(stall_retry_note(120).starts_with("Retried after a stall"));
        assert!(stall_stop_line("Frontend", 120, true).contains("twice"));
        assert!(!stall_stop_line("Frontend", 120, false).contains("twice"));
    }
}
