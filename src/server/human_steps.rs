//! Steps only the person can do in the bot browser: sign in, solve a CAPTCHA, or something else.
//! An agent calls `request_human_step` (or kwnt raises one itself when a browser tool lands on a
//! CAPTCHA): the step is saved as a card in its chat, the UI gets `human_step_updated` +
//! `message_added` and a `human_step` notification, the browser is held for the person, and the
//! turn waits until they press Done or Decline (`POST /api/human-steps/:id/done|decline`). If
//! nobody answers in time the tool tells the agent to wrap up, and a later answer starts a new
//! turn in the same chat with the outcome. Stopping the turn cancels the step.
//!
//! A CAPTCHA step is also watched: the page is probed every couple of seconds, and once the check
//! is gone the step closes as `resolved_auto` and the bot carries on by itself. Nobody solving it
//! within `captcha_timeout_minutes` (default 10) closes it as `timed_out`, and the bot is told to
//! move on rather than wait.
//!
//! 22m: a file the person drops in the chat while a turn waits on its step closes the step as
//! `left_for_message` and returns that turn at once ([`wake_chat`]), so the message's own turn
//! (with the `[Attached files]` line) starts now instead of after the wait.
//!
//! signin-clears-siblings: every page of one bot browser shares one cookie jar (a job page is a
//! page in its team page's browser context, `sandbox::service`), so once the person signs in for
//! one step, every other open sign-in for the same site in that browser is done too. Done on a
//! sign-in step closes those as done with why (`closed_reason`, "You signed in for EpisodeLead"), and
//! each one's bot carries on like after its own Done ([`close_signed_in_siblings`]). At startup,
//! asks an older kwnt left open after such a Done close the same way, without a new turn
//! ([`heal_left_behind_sign_ins`]).
//!
//! signin-page-gone-closes-ask: the person may sign in in the browser panel and never press Done.
//! When the live view opens a page and when the person hands the browser back, each open browser
//! sign-in on that bot browser looks at its own page once (no polling): on the step's site and with
//! no password or code field left, the step closes as `resolved_auto` with why ("The sign-in page
//! is gone in Ben's browser"), its bot carries on, and its same-site siblings close as after a Done
//! ([`close_gone_sign_ins`]). A bot's own ask closes that way only once kwnt has seen the wall on
//! its page since it asked: an email-first sign-in shows no password field ([`may_close_when_gone`]).
//!
//! old-sign-in-ask-lets-go: the person may answer by typing in the chat and leave the card open, and
//! the bot's page then stayed held for days. When the bot that asked calls its browser again and
//! every step open on that page is a sign-in it asked for at least [`LET_GO_AFTER_MINUTES`] ago that
//! no turn waits on, with the person not on the page ([`may_let_go`]), those steps close as
//! `resolved_auto` with why and the call runs ([`make_way`]). No turn starts: the bot is already in
//! one, and its tool result says the ask was closed. Any other step still refuses the call, and the
//! refusal names it ([`held_text`]). So does any step when the call comes from a guarded turn
//! ([`SelfScope::guarded`]): an outside person's message, or kwnt working ahead while the person is
//! away, never closes a card that waits for them. A site that stays signed out gets a new card each time its bot
//! asks again, but the phone hears of it once in [`SIGN_IN_REASK_HOURS`] ([`HumanStepHub::ask_pushes`]).
//!
//! An open step also remembers the newest job it blocked ([`remember_blocked_job`]): a card asked for
//! job A may be answered days later, when the bot is stuck on job B. The turn its answer starts
//! carries on with B, not with what the card was opened for ([`resume`]).

use super::continuity::{notify, Notification, SelfScope};
use super::routes::{scope_for, truncate_chars, try_kwant_turn, AskedBy, TurnOpts, CONTINUE_PROMPT};
use super::AppState;
use crate::db::human_steps::{clean_request, BlockedJob, HumanStep, HumanStepError, HumanStepPlace, ToolsFix, HUMAN_STEP_STATUSES, LET_GO_ENDING};
use crate::db::models::{McpServer, MessageExtra, NewMessage};
use crate::drivers::events::RuntimeEvent;
use crate::sandbox::browser::{detect_bot_wall, BrowserController, CaptchaHit};
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::oneshot;

pub const TOOL: &str = "request_human_step";

/// What a waiting step is woken with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Outcome {
    Done,
    Declined,
    /// The CAPTCHA left the page (solved, or it passed by itself).
    ResolvedAuto,
    /// Nobody solved the CAPTCHA within the time limit.
    TimedOut,
    /// Not an answer: another turn of the bot in this chat already asked for the same sign-in and
    /// is waiting on it, so this turn steps aside. The step stays open.
    AlreadyAsked,
    /// 22m: the person sent a file in this chat while the turn waited. The step closes (not as
    /// done) and the turn ends so the message's own turn can read it.
    Message,
}

impl Outcome {
    fn status(self) -> &'static str {
        match self {
            Outcome::Done => "done",
            Outcome::Declined => "declined",
            Outcome::ResolvedAuto => "resolved_auto",
            Outcome::TimedOut => "timed_out",
            Outcome::AlreadyAsked => "open",
            Outcome::Message => "left_for_message",
        }
    }
}

pub const CAPTCHA_TIMEOUT_SETTING: &str = "captcha_timeout_minutes";
pub const DEFAULT_CAPTCHA_TIMEOUT_MINUTES: u64 = 10;
pub const MAX_CAPTCHA_TIMEOUT_MINUTES: u64 = 60;
/// Consecutive probes without the check before a step counts as solved: a page re-rendering
/// between two looks doesn't close it.
const GONE_AFTER_MISSES: u32 = 2;

/// A turn waiting on a step, and the bot and chat ([`chat_key`]) it waits in, so a message there
/// can find it ([`HumanStepHub::waiting_in`]). Kept only while the turn waits: every way a wait
/// ends takes it out, so nothing is left behind.
struct Waiter {
    tx: oneshot::Sender<Outcome>,
    chat: Option<(String, String)>,
}

/// The newest sign-in ask for one site on one browser page ([`HumanStepHub::ask_pushes`]).
struct LastAsk {
    step: String,
    /// When the person was last pushed about this site on this page: by this ask, or by an earlier
    /// one when this ask is `quiet`.
    pushed_at: DateTime<Utc>,
    /// kwnt closed it because its bot came back ([`make_way`]).
    let_go: bool,
    /// It showed its card without a push.
    quiet: bool,
}

/// The turns waiting on a human step, by step id. Empty (no cost) when unused.
pub struct HumanStepHub {
    waiters: Mutex<HashMap<String, Waiter>>,
    wait_ms: AtomicU64,
    /// Tests only: CAPTCHA time limit and probe interval in ms (0 = setting / default).
    captcha_timeout_ms: AtomicU64,
    probe_ms: AtomicU64,
    /// The turns running on each bot browser (by sandbox target), oldest first, so a CAPTCHA met
    /// through the shell browser API, which carries no turn of its own, is still asked of the
    /// person in the chat of the turn that met it. A team's browser is shared, so several bots'
    /// turns can run on one at once.
    turns: Mutex<HashMap<String, Vec<(u64, SelfScope)>>>,
    next_turn: AtomicU64,
    /// signin-page-gone-closes-ask: the open bot-requested sign-in steps whose page kwnt has seen
    /// show the sign-in wall on their site since they were asked ([`may_close_when_gone`]). Kept
    /// in memory only: after a restart such a step waits for its wall to be seen again.
    walls_seen: Mutex<HashSet<String>>,
    /// old-sign-in-ask-lets-go: the newest sign-in ask by browser page and site. Kept in memory
    /// only: a restart costs one extra push. Entries last pushed about [`SIGN_IN_REASK_HOURS`] ago
    /// go when the next ask is made.
    last_asks: Mutex<HashMap<(String, String), LastAsk>>,
}

impl Default for HumanStepHub {
    fn default() -> Self {
        Self {
            waiters: Mutex::default(),
            // Shorter than the CLIs' tool timeout (approval timeout + 30 s), so the tool answers first
            wait_ms: AtomicU64::new((crate::mcp::APPROVAL_TIMEOUT_SECS - 10) * 1000),
            captcha_timeout_ms: AtomicU64::new(0),
            probe_ms: AtomicU64::new(0),
            turns: Mutex::default(),
            next_turn: AtomicU64::new(1),
            walls_seen: Mutex::default(),
            last_asks: Mutex::default(),
        }
    }
}

impl HumanStepHub {
    /// How long a turn waits before it is told to wrap up (tests shorten it).
    pub fn set_wait(&self, wait: Duration) {
        self.wait_ms.store(wait.as_millis() as u64, Ordering::Relaxed);
    }

    fn wait(&self) -> Duration {
        Duration::from_millis(self.wait_ms.load(Ordering::Relaxed))
    }

    /// Tests: a short CAPTCHA time limit and probe interval instead of the setting and 2 s.
    pub fn set_captcha_timing(&self, timeout: Duration, probe: Duration) {
        self.captcha_timeout_ms.store(timeout.as_millis() as u64, Ordering::Relaxed);
        self.probe_ms.store(probe.as_millis() as u64, Ordering::Relaxed);
    }

    fn probe_interval(&self) -> Duration {
        match self.probe_ms.load(Ordering::Relaxed) {
            0 => Duration::from_secs(2),
            ms => Duration::from_millis(ms),
        }
    }

    /// A turn now waits on step `id`; `chat` is its bot and chat ([`chat_key`]), when it has one.
    fn register(&self, id: &str, chat: Option<(String, String)>) -> oneshot::Receiver<Outcome> {
        let (tx, rx) = oneshot::channel();
        self.waiters.lock().unwrap_or_else(|e| e.into_inner()).insert(id.to_string(), Waiter { tx, chat });
        rx
    }

    fn take(&self, id: &str) -> Option<oneshot::Sender<Outcome>> {
        self.waiters.lock().unwrap_or_else(|e| e.into_inner()).remove(id).map(|w| w.tx)
    }

    /// The steps a live turn of `kwant` waits on in `chat` ([`chat_key`]): never another bot's,
    /// nor this bot's in another chat.
    pub fn waiting_in(&self, kwant: &str, chat: &str) -> Vec<String> {
        let waiters = self.waiters.lock().unwrap_or_else(|e| e.into_inner());
        let mut ids: Vec<String> = waiters
            .iter()
            .filter(|(_, w)| !w.tx.is_closed() && w.chat.as_ref().is_some_and(|(k, c)| k == kwant && c == chat))
            .map(|(id, _)| id.clone())
            .collect();
        ids.sort();
        ids
    }

    /// Wakes the turn waiting on this step; `false` when no live turn waits.
    pub fn wake(&self, id: &str, outcome: Outcome) -> bool {
        self.take(id).is_some_and(|tx| tx.send(outcome).is_ok())
    }

    /// kwnt saw step `id`'s page show the sign-in wall on the step's site.
    pub fn saw_wall(&self, id: &str) {
        self.walls_seen.lock().unwrap_or_else(|e| e.into_inner()).insert(id.to_string());
    }

    /// Whether kwnt saw step `id`'s page show its sign-in wall since it was asked ([`Self::saw_wall`]).
    pub fn wall_seen(&self, id: &str) -> bool {
        self.walls_seen.lock().unwrap_or_else(|e| e.into_inner()).contains(id)
    }

    /// Step `id` closed: nothing to remember about its page any more.
    pub fn forget_wall(&self, id: &str) {
        self.walls_seen.lock().unwrap_or_else(|e| e.into_inner()).remove(id);
    }

    /// Records the new sign-in or code ask `step` for `site` on browser page `page`, and whether to
    /// push it to the person. Quiet only for a sign-in when the ask before it was let go
    /// ([`Self::let_go`]) and the last push about this site on this page is under
    /// [`SIGN_IN_REASK_HOURS`] old. The push's age counts, not the last ask's: asks half an hour
    /// apart would otherwise keep each other quiet for good.
    pub fn ask_pushes(&self, page: &str, site: &str, step: &HumanStep, now: DateTime<Utc>) -> bool {
        // a clock that was set back makes no push "recent"
        let recent = |a: &LastAsk| (0..SIGN_IN_REASK_HOURS * 3600).contains(&(now - a.pushed_at).num_seconds());
        let mut asks = self.last_asks.lock().unwrap_or_else(|e| e.into_inner());
        let key = (page.to_string(), site.to_string());
        let heard = asks.get(&key).filter(|a| step.kind == "sign_in" && a.let_go && recent(a)).map(|a| a.pushed_at);
        asks.retain(|_, a| recent(a));
        asks.insert(key, LastAsk { step: step.id.clone(), pushed_at: heard.unwrap_or(now), let_go: false, quiet: heard.is_some() });
        heard.is_none()
    }

    /// kwnt closed ask `id` because its bot came back to the browser.
    pub fn let_go(&self, id: &str) {
        for a in self.last_asks.lock().unwrap_or_else(|e| e.into_inner()).values_mut().filter(|a| a.step == id) {
            a.let_go = true;
        }
    }

    /// Whether ask `id` shows its card without a push ([`Self::ask_pushes`]). Telegram's own
    /// message about a new step follows it too.
    pub fn is_quiet(&self, id: &str) -> bool {
        self.last_asks.lock().unwrap_or_else(|e| e.into_inner()).values().any(|a| a.quiet && a.step == id)
    }

    /// Whether a live turn is waiting on this step.
    pub fn is_waiting(&self, id: &str) -> bool {
        self.waiters.lock().unwrap_or_else(|e| e.into_inner()).contains_key(id)
    }

    /// Records a turn now running on a bot browser until the guard drops (the turn ends). Other
    /// turns on the same browser stay recorded.
    pub fn track_turn(self: &Arc<Self>, target: &str, scope: SelfScope) -> TurnOnBrowser {
        let token = self.next_turn.fetch_add(1, Ordering::Relaxed);
        self.turns.lock().unwrap_or_else(|e| e.into_inner()).entry(target.to_string()).or_default().push((token, scope));
        TurnOnBrowser { hub: self.clone(), target: target.to_string(), token }
    }

    /// The newest live turn on this bot browser that can ask in a chat, if one runs. Only for a
    /// caller kwnt doesn't know: with two bots on a team browser it may be the other bot's.
    pub fn turn_on(&self, target: &str) -> Option<SelfScope> {
        self.newest_on(target, |_| true)
    }

    /// The live turn on this bot browser that the call came from. `by` (the bot that made it)
    /// picks that bot's newest turn there, and no other bot's; with its chat as well (the turn's
    /// thread, channel or DM, [`chat_key`]), only that bot's turn in that chat, so one bot running
    /// two threads on a team browser is asked in the thread that met the wall. Without `by`,
    /// [`Self::turn_on`]. A caller that matches no turn gets `None`: it is never asked elsewhere.
    pub fn turn_of(&self, target: &str, by: Option<Caller<'_>>) -> Option<SelfScope> {
        match by {
            Some(Caller { kwant, chat: Some(chat) }) => {
                self.newest_on(target, |s| s.kwant_id == kwant && chat_key(s).as_deref() == Some(chat))
            }
            Some(Caller { kwant, chat: None }) => self.newest_on(target, |s| s.kwant_id == kwant),
            None => self.turn_on(target),
        }
    }

    /// Whether `kwant` has a turn running in `chat` ([`chat_key`]) on the bot browser `target`:
    /// that job still uses its page, even between two browser calls.
    pub fn has_turn_in(&self, target: &str, kwant: &str, chat: &str) -> bool {
        self.newest_on(target, |s| s.kwant_id == kwant && chat_key(s).as_deref() == Some(chat)).is_some()
    }

    fn newest_on(&self, target: &str, pick: impl Fn(&SelfScope) -> bool) -> Option<SelfScope> {
        let turns = self.turns.lock().unwrap_or_else(|e| e.into_inner());
        turns.get(target)?.iter().rev().map(|(_, s)| s).find(|s| {
            pick(s) && s.origin.is_some() && !s.cancel.as_ref().is_some_and(|c| c.is_cancelled())
        }).cloned()
    }
}

/// Who made a call on a bot's own browser API (`/api/sandbox/:id/bot/:kwant_id[/chat/:chat]/...`):
/// the bot, and the chat its turn runs in when the address names one.
#[derive(Clone, Copy, Debug)]
pub struct Caller<'a> {
    pub kwant: &'a str,
    pub chat: Option<&'a str>,
}

/// The chat a turn runs in, as its browser address names it: its thread, else its channel, else
/// its DM (the bot it talks to). The same for every turn of one thread, so the address in the
/// bot's prompt never changes within a thread.
pub fn chat_key(scope: &SelfScope) -> Option<String> {
    let o = scope.origin.as_ref()?;
    o.thread_id.clone().or_else(|| o.channel_id.clone()).or_else(|| o.direct_kwant_id.clone())
}

/// Keeps a turn recorded on its bot browser while it runs ([`HumanStepHub::track_turn`]).
pub struct TurnOnBrowser {
    hub: Arc<HumanStepHub>,
    target: String,
    token: u64,
}

impl Drop for TurnOnBrowser {
    fn drop(&mut self) {
        let mut turns = self.hub.turns.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(on) = turns.get_mut(&self.target) {
            on.retain(|(t, _)| *t != self.token);
            if on.is_empty() {
                turns.remove(&self.target);
            }
        }
    }
}

/// Removes the waiter when the tool call ends any way (also when the CLI hangs up).
struct WaiterGuard<'a> {
    hub: &'a HumanStepHub,
    id: String,
}

impl Drop for WaiterGuard<'_> {
    fn drop(&mut self) {
        self.hub.take(&self.id);
    }
}

fn kind_label(kind: &str) -> &'static str {
    match kind {
        "sign_in" => "Sign in needed",
        "captcha" => "Human check needed",
        "two_factor" => "Sign-in code needed",
        _ => "Your help is needed",
    }
}

/// The card text's prefix: a tools step says what it is about (Mira's copy check D5)
fn card_label(s: &HumanStep) -> &'static str {
    if is_tools_step(s) {
        "Tools need a fix"
    } else {
        kind_label(&s.kind)
    }
}

fn card_meta(s: &HumanStep) -> Value {
    let mut meta = json!({
        "kind": "human_step",
        "human_step_id": s.id,
        "step_kind": s.kind,
        "reason": s.reason,
        "url": s.url,
        "sandbox_target": s.sandbox_target,
        // the page to show for this step (`?page=` on the live view)
        "page_key": s.page(),
        "source": s.source,
        "status": s.status,
        "target": s.target.as_deref().and_then(|t| serde_json::from_str::<Value>(t).ok()),
    });
    add_tools_fix(&mut meta, s);
    meta
}

/// sign-in-wall-uses-tools frontend contract: the "fix it in Tools" step says so, and which
/// server (`fix_in`, `tools_server`, `tools_server_id`), in its card meta and its Needs-you item.
/// Every other step leaves the three keys out.
pub fn add_tools_fix(json: &mut Value, s: &HumanStep) {
    if let (Some(fix_in), Some(obj)) = (&s.fix_in, json.as_object_mut()) {
        obj.insert("fix_in".into(), json!(fix_in));
        obj.insert("tools_server".into(), json!(s.tools_server));
        obj.insert("tools_server_id".into(), json!(s.tools_server_id));
    }
}

/// How long the person has to solve a CAPTCHA: `captcha_timeout_minutes` (1 to 60, default 10).
pub async fn captcha_timeout(state: &AppState) -> Duration {
    match state.human_steps.captcha_timeout_ms.load(Ordering::Relaxed) {
        0 => {}
        ms => return Duration::from_millis(ms),
    }
    let minutes = state.db.get_setting(CAPTCHA_TIMEOUT_SETTING).await.ok().flatten()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|m| (1..=MAX_CAPTCHA_TIMEOUT_MINUTES).contains(m))
        .unwrap_or(DEFAULT_CAPTCHA_TIMEOUT_MINUTES);
    Duration::from_secs(minutes * 60)
}

fn place_message(s: &HumanStep, role: &str, sender: &str, text: String) -> (NewMessage, MessageExtra) {
    (
        NewMessage {
            channel_id: s.channel_id.clone(),
            direct_kwant_id: s.direct_kwant_id.clone(),
            sender_role: role.into(),
            sender_id: sender.into(),
            text,
            reasoning_content: None,
            tool_calls: None,
            tokens_used: 0,
        },
        MessageExtra { thread_id: s.thread_id.clone(), meta: None },
    )
}

/// Sends `human_step_updated` and refreshes the step's card in the chat.
async fn changed(state: &AppState, s: &HumanStep) {
    if let Some(mid) = &s.message_id {
        let _ = state.db.set_message_meta(mid, &card_meta(s)).await;
    }
    let _ = state.event_sender.send(RuntimeEvent::HumanStepUpdated { step: serde_json::to_value(s).unwrap_or(Value::Null) });
}

/// Holds the browser page for the person, if it is running.
async fn hold_browser(state: &AppState, target: Option<&str>) {
    let Some(target) = target else { return };
    let ctrl = state.browser_controllers.lock().await.get(target).cloned();
    if let Some(ctrl) = ctrl {
        if !ctrl.hold_for_person().await {
            tracing::info!("human step: the browser is busy or already the person's; bot actions are refused until it closes");
        }
    }
}

/// Hands the browser page back once no step is open on it any more.
async fn release_browser(state: &AppState, target: Option<&str>) {
    let Some(target) = target else { return };
    if state.db.human_step_open_on(target).await.unwrap_or(false) {
        return;
    }
    let ctrl = state.browser_controllers.lock().await.get(target).cloned();
    if let Some(ctrl) = ctrl {
        // never hand the bot a page with the person's drag still held down
        ctrl.release_pointer().await;
        ctrl.release_person_hold();
        // a solved CAPTCHA usually sets a clearance cookie: keep it past a browser restart
        ctrl.persist_cookies().await;
    }
}

/// Hands back the browser pages of `steps`, which were open in a deleted bot's chats and are gone with
/// them (read before the delete, `Database::open_human_steps_in_chats_of`). Nobody can close them
/// any more, and bots that share the browser would be refused until kwant restarts.
pub async fn chats_deleted(state: &AppState, steps: Vec<HumanStep>) {
    for s in steps {
        drop(state.human_steps.take(&s.id));
        state.human_steps.forget_wall(&s.id);
        release_browser(state, s.page()).await;
    }
}

/// Closes an open step, hands the browser back and announces it; `None` if it wasn't open.
async fn close(state: &AppState, id: &str, status: &'static str) -> Option<HumanStep> {
    close_with(state, id, status, None).await
}

/// [`close`], keeping why kwnt closed it (`closed_reason`) when given.
async fn close_with(state: &AppState, id: &str, status: &'static str, reason: Option<&str>) -> Option<HumanStep> {
    if !state.db.close_human_step_with_reason(id, status, reason).await.ok()? {
        return None;
    }
    state.human_steps.forget_wall(id);
    let s = state.db.get_human_step(id).await.ok().flatten()?;
    release_browser(state, s.page()).await;
    if let Some(turn) = s.turn_id.as_deref().and_then(super::activity::TurnActivity::find) {
        // The wait stopped because a message came, not because the step was done
        let shown = match status {
            "cancelled" | "left_for_message" => "stopped",
            other => other,
        };
        turn.settle(&s.id, shown);
    }
    changed(state, &s).await;
    Some(s)
}

/// What waits for a step while it closes and its bot hears of it (see [`hold_answer`]).
struct Held<'a> {
    _thread: Option<super::questions::Answering<'a>>,
    in_chat: Option<super::delegation::HeldInChat>,
}

/// Holds step `s`'s thread as being answered, from before it closes until the turn with its outcome
/// has its own job (see [`super::questions::Answering`]). In between nothing else shows that its
/// hand-off goes on. The same for the hand-offs that wait for it in the chat they came from: hand them
/// to [`super::delegation::follow_in_chat`] once its bot has heard.
async fn hold_answer<'a>(state: &'a AppState, s: &HumanStep) -> Held<'a> {
    let _thread = s.thread_id.as_deref().map(|t| state.questions.hold_answer(t));
    let in_chat = match s.status.as_str() {
        "open" => super::delegation::hold_in_chat(state, &s.kwant_id, &s.context_id(), s.created_at).await,
        _ => None,
    };
    Held { _thread, in_chat }
}

/// Closes the steps bot `kwant_id` still has open in `thread_id`, with why, because its hand-off there
/// goes on or ends without them, so no card is left that would start the same work again. One that a
/// running turn waits on stays. Starts no turn.
pub(super) async fn close_left(state: &AppState, kwant_id: &str, thread_id: &str, why: &str) {
    for s in state.db.list_human_steps(Some("open"), Some(thread_id), None).await.unwrap_or_default() {
        if s.kwant_id != kwant_id || state.human_steps.is_waiting(&s.id) {
            continue;
        }
        if let Some(s) = close_with(state, &s.id, "cancelled", Some(why)).await {
            say_closed(state, &s, why, None).await;
            tracing::info!(human_step_id = %s.id, thread_id, why, "closed a step its hand-off doesn't need any more");
        }
    }
}

/// Whether a human step holds this browser page (a job's page, or the team page): bot actions
/// on it wait until it closes. Other pages of the team are not held.
pub async fn browser_is_held(state: &AppState, page: &str) -> bool {
    state.db.human_step_open_on(page).await.unwrap_or(false)
}

/// How old a sign-in ask is before the bot that asked may have its browser back without a Done.
pub const LET_GO_AFTER_MINUTES: i64 = 30;

/// Whether an open step gives way to a browser call by bot `by`: a sign-in (never a CAPTCHA, a code,
/// a tools step or anything else) that this bot asked for at least [`LET_GO_AFTER_MINUTES`] ago, that
/// no turn waits on (`waiting`), while the person isn't on its page (`person_there`).
pub fn may_let_go(s: &HumanStep, by: &str, waiting: bool, person_there: bool, now: DateTime<Utc>) -> bool {
    s.kind == "sign_in"
        && !is_tools_step(s)
        && s.kwant_id == by
        && !waiting
        && !person_there
        && now - s.created_at >= chrono::Duration::minutes(LET_GO_AFTER_MINUTES)
}

/// Bot `by` is about to use browser page `page`. `Ok(None)`: nothing holds it. `Ok(Some(note))`:
/// only old sign-in asks of its own did ([`may_let_go`]); they are closed, and `note` goes with the
/// call's result. `Err(text)`: a step still holds it, and the call is refused with `text`. All or
/// nothing: one step that stays keeps every step on the page open. A guarded turn
/// ([`SelfScope::guarded`]) closes none and is always refused. Starts and wakes no turn: `turn`,
/// the bot's turn that made the call, just goes on. Refused, its job is what the answer to the steps
/// carries on with ([`remember_blocked_job`]).
pub async fn make_way(state: &AppState, page: &str, by: &str, turn: Option<&SelfScope>) -> Result<Option<String>, String> {
    let open = state.db.open_human_steps_on(page).await.unwrap_or_default();
    if open.is_empty() {
        return Ok(None);
    }
    let ctrl = state.browser_controllers.lock().await.get(page).cloned();
    let person_there = ctrl.is_some_and(|c| c.watchers() > 0 || c.person_has_control());
    let now = Utc::now();
    let guarded = turn.is_some_and(|t| t.guarded);
    if guarded || !open.iter().all(|s| may_let_go(s, by, state.human_steps.is_waiting(&s.id), person_there, now)) {
        remember_blocked_job(state, turn, &open).await;
        return Err(held_text(&open, by, now));
    }
    let reason = let_go_reason(&bot_name(state, by).await);
    let mut closed = Vec::new();
    for s in &open {
        // `None`: the person answered it in the meantime, or another call of this bot closed it
        let Some(s) = close_with(state, &s.id, "resolved_auto", Some(&reason)).await else { continue };
        state.human_steps.let_go(&s.id);
        say_closed(state, &s, &reason, None).await;
        tracing::info!(human_step_id = %s.id, kwant_id = %by, page, "an old sign-in ask without a Done was closed: its bot uses the browser again");
        closed.push(s);
    }
    let left = state.db.open_human_steps_on(page).await.unwrap_or_default();
    if !left.is_empty() {
        remember_blocked_job(state, turn, &left).await;
        return Err(held_text(&left, by, now));
    }
    Ok((!closed.is_empty()).then(|| let_go_note(&closed, now)))
}

/// The most of a blocked job's request kept with a step, in bytes. The chat has all of it.
const MAX_BLOCKED_REQUEST: usize = 4000;

/// What stands before the request in the prompt of a turn that carries on with a blocked job
/// ([`with_blocked_job`]). The request is the last thing there, so [`request_in`] can take it out again.
const BLOCKED_JOB_MARK: &str = "\n\nThe job to carry on with, as it was asked:\n";

/// `steps` keep `turn` from its browser page: each one the same bot asked for in the same chat, in an
/// earlier turn, remembers this turn's job as the one its answer carries on with. The newest wins.
///
/// Never a guarded turn's ([`SelfScope::guarded`]): an outside person's message, or work kwnt started by
/// itself, asks about every call, and [`resume`] starts an ordinary turn that doesn't. And what kwnt
/// does ahead while the person is away is no job of theirs, so it never replaces the one they asked for.
async fn remember_blocked_job(state: &AppState, turn: Option<&SelfScope>, steps: &[HumanStep]) {
    let Some((turn, turn_id)) = turn.and_then(|t| Some((t, t.turn_id.as_deref()?))) else { return };
    let mine: Vec<&HumanStep> = steps.iter().filter(|s| blocks_job_of(s, turn)).collect();
    if mine.is_empty() {
        return;
    }
    let prompt = state.db.running_turn(turn_id).await.ok().flatten().and_then(|t| t.prompt);
    let job = BlockedJob { turn_id: turn_id.into(), request: prompt.as_deref().and_then(request_in) };
    for s in mine {
        if state.db.set_blocked_job(&s.id, &job).await.unwrap_or(false) {
            tracing::info!(human_step_id = %s.id, turn_id, "this step blocks a newer job: its answer carries on with that one");
        }
    }
}

/// Whether the answer to `s` may carry on with the job of `turn` ([`remember_blocked_job`]).
fn blocks_job_of(s: &HumanStep, turn: &SelfScope) -> bool {
    let chat = s.thread_id.as_ref().or(s.channel_id.as_ref()).or(s.direct_kwant_id.as_ref());
    !turn.guarded && s.kwant_id == turn.kwant_id && s.turn_id != turn.turn_id && !is_tools_step(s) && chat.is_some() && chat == chat_key(turn).as_ref()
}

/// What a turn with this prompt was asked. A turn that itself carries on with a blocked job has that
/// job's request; kwnt's "pick up where you left off" says nothing of the job, so `None`.
fn request_in(prompt: &str) -> Option<String> {
    let request = prompt.split_once(BLOCKED_JOB_MARK).map_or(prompt, |(_, r)| r).trim();
    if request.is_empty() || request == CONTINUE_PROMPT {
        return None;
    }
    let kept = truncate_chars(request, MAX_BLOCKED_REQUEST);
    Some(if kept.len() < request.len() { format!("{kept}…") } else { kept.to_string() })
}

/// `prompt`, the news of a step's answer, for a turn that carries on with `job` rather than with what
/// the step was asked for.
fn with_blocked_job(prompt: &str, job: &BlockedJob) -> String {
    let which = "Which task: this step was asked for in an older one, and it has blocked a newer job since. Carry on with the \
                 newer job. Read the chat first: if it is already done, say so instead of doing it again. Don't start the \
                 older task again; if it isn't done either, say so in one line.";
    match &job.request {
        Some(request) => format!("{prompt}\n\n{which}{BLOCKED_JOB_MARK}{request}"),
        None => format!("{prompt}\n\n{which} The newer job is the newest request in this chat."),
    }
}

/// The line an old sign-in ask closed by [`make_way`] carries on its card and in its chat. It ends
/// in [`LET_GO_ENDING`] whatever the bot's name, and doesn't start with the name: the card puts
/// "Closed:" before it and lowercases its first word.
pub fn let_go_reason(bot: &str) -> String {
    let bot: String = bot.chars().take(100).collect();
    format!("Nobody pressed Done on the sign-in, and {bot}{LET_GO_ENDING}")
}

/// What the bot is told with its call's result when [`make_way`] closed its old asks. The person may
/// have signed in and said so in the chat, so it says only that nobody pressed Done.
fn let_go_note(closed: &[HumanStep], now: DateTime<Utc>) -> String {
    let (asks, them) = if closed.len() == 1 { ("ask", "it") } else { ("asks", "them") };
    let which: Vec<String> = closed.iter().map(|s| format!("{}asked {}", on_site(s), asked_ago(s.created_at, now))).collect();
    format!(
        "Note from kwnt: nobody pressed Done on your earlier sign-in {asks} ({}), so kwnt closed {them} now that you use the browser again. \
         The sign-in may already be done: look at the page first, and ask again with {TOOL} only if it still asks you to sign in.",
        which.join("; "),
    )
}

/// What a bot (`by`) is told when its browser call is refused because `open` steps hold the page:
/// what each one is, its site and when it was asked, and what frees the browser. Never the full
/// address or the reason a bot wrote. Both ways a bot reaches the browser (its tools and its HTTP
/// address) say this.
pub fn held_text(open: &[HumanStep], by: &str, now: DateTime<Utc>) -> String {
    let steps: Vec<String> = open
        .iter()
        .map(|s| {
            let what = match s.kind.as_str() {
                "sign_in" => "a sign-in",
                "captcha" => "a human check",
                "two_factor" => "a sign-in code",
                _ => "a step only they can do",
            };
            format!("{what} {}asked {} ({})", on_site(s), asked_ago(s.created_at, now), s.created_at.format("%b %-d, %H:%M UTC"))
        })
        .collect();
    let waiting = if steps.is_empty() { String::new() } else { format!(": {}", steps.join("; ")) };
    let card = if steps.len() > 1 { "each card" } else { "that card" };
    // only the bot that asked is started again by the answer
    let next = if open.iter().any(|s| s.kwant_id == by) {
        "Stop browser actions and end your turn with a short note on what you're waiting for; you get a new turn when they answer."
    } else {
        "Stop browser actions and finish your turn without the browser."
    };
    format!("The browser is waiting on the person{waiting}. Done or Skip on {card} frees the browser. {next}")
}

/// `"for example.com, "`: the step's site as its host, or nothing when the step names no address.
fn on_site(s: &HumanStep) -> String {
    let host = s.url.as_deref().and_then(|u| url::Url::parse(u).ok()).and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_string()));
    host.map(|h| format!("for {h}, ")).unwrap_or_default()
}

/// How long ago, in words: "just now", "5 minutes ago", "1 hour ago", "3 days ago".
pub(super) fn asked_ago(at: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let minutes = (now - at).num_minutes();
    let (n, unit) = match minutes {
        ..=0 => return "just now".into(),
        1..=59 => (minutes, "minute"),
        60..=2879 => (minutes / 60, "hour"),
        _ => (minutes / 1440, "day"),
    };
    format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
}

// Agent tool

pub const DESCRIPTION: &str = "Ask the person to do one step in the bot browser that only they can do: sign in \
    (kind sign_in), solve a CAPTCHA or human check (kind captcha), enter a one-time code or approve a 2FA prompt \
    (kind two_factor), or something else that needs them (kind other). Never ask for passwords or codes in chat; use this instead. The browser is handed to \
    them and your turn waits (a few minutes at most) until they press Done or Skip; the tool returns which. \
    After Done, look at the page again before you continue.";

pub fn tools() -> Vec<Value> {
    vec![json!({
        "name": TOOL,
        "description": DESCRIPTION,
        "inputSchema": {
            "type": "object",
            "properties": {
                "reason": {"type": "string", "description": "What to do and why, in one sentence (max 300 characters)"},
                "kind": {"type": "string", "enum": ["sign_in", "captcha", "two_factor", "other"]},
                "url": {"type": "string", "description": "The page it happens on (optional)"},
            },
            "required": ["reason", "kind"],
        },
    })]
}

/// `request_human_step{reason, kind, url}` from the agent.
pub async fn tool_request(state: &AppState, scope: &SelfScope, args: &Value) -> (String, bool) {
    let (kind, reason, url) = match clean_request(
        args["kind"].as_str().unwrap_or(""),
        args["reason"].as_str().unwrap_or(""),
        args["url"].as_str(),
    ) {
        Ok(v) => v,
        Err(e) => return (e.to_string(), true),
    };
    match raise(state, scope, &kind, &reason, url.as_deref(), None, "bot").await {
        Ok(outcome) => (outcome_text(outcome, kind == "captcha"), false),
        Err(e) => (e, true),
    }
}

/// What the agent is told about the outcome.
fn outcome_text(outcome: Option<Outcome>, captcha: bool) -> String {
    match outcome {
        Some(Outcome::Done) => "The person says the step is done and handed the browser back. Look at the page \
            again (browser_page) before you continue."
            .into(),
        Some(Outcome::Declined) => "The person declined the step. Don't ask for it again in this turn unless the person \
            brings it up: carry on without it if you can, or end your turn and say plainly what is blocked."
            .into(),
        Some(Outcome::ResolvedAuto) if !captcha => "The sign-in page is gone from the browser (the person signed in), \
            and the browser is yours again. Look at the page again (browser_page) and continue. If it still asks you to \
            sign in, ask again."
            .into(),
        Some(Outcome::ResolvedAuto) => "The human check is gone from the page (solved or passed), and the browser is \
            yours again. Look at the page again (browser_page) and continue."
            .into(),
        Some(Outcome::TimedOut) => "The person didn't solve the CAPTCHA in time, so the step was closed. Don't wait for \
            it or ask again now: skip this site and use another source (an official API or a site you're signed in to), \
            or tell the person you'll try this site later."
            .into(),
        Some(Outcome::Message) => "The person sent a file in this chat while you were waiting, so the step was closed \
            (they didn't say it is done) and the browser is yours again. End this turn now, at most with one short line; \
            their message and its file come to you in your next turn."
            .into(),
        Some(Outcome::AlreadyAsked) => "You already asked the person for this sign-in in another turn in this chat, and \
            that turn is waiting for their answer, so no new card was made. Don't ask again: end your turn now, at most \
            with one line saying you're waiting for them to sign in. The other turn carries on once they answer."
            .into(),
        None if captcha => "The person hasn't solved the CAPTCHA yet. Don't ask again: end your turn now with a short \
            note on what you're waiting for. The step closes by itself once the check is gone or the time runs out, \
            and you'll get a new turn either way."
            .into(),
        None => "The person hasn't done the step yet. Don't ask again: end your turn now with a short note on what \
            you're waiting for. When they finish, you'll get a new turn."
            .into(),
    }
}

/// Opens a step for the turn (or finds the one it already has open), tells the person, holds
/// the browser and waits. `Ok(None)` when the wait ran out; `Err` with what to tell the agent.
pub async fn raise(
    state: &AppState,
    scope: &SelfScope,
    kind: &str,
    reason: &str,
    url: Option<&str>,
    target: Option<&CaptchaHit>,
    source: &str,
) -> Result<Option<Outcome>, String> {
    let page = super::browser_pages::scope_page(scope);
    raise_step(state, scope, page, kind, reason, url, target, source, true, None).await
}

/// [`raise`]; `wait: false` only asks (card, notification, held browser, CAPTCHA watcher) and
/// returns at once with `Ok(None)`: no turn waits, so the answer starts a new turn in the chat
/// ([`resume`]). For a CAPTCHA kwnt meets where nothing can wait on it (before the bot's turn
/// starts, or through the shell browser API).
#[allow(clippy::too_many_arguments)]
async fn raise_step(
    state: &AppState,
    scope: &SelfScope,
    page: Option<String>,
    kind: &str,
    reason: &str,
    url: Option<&str>,
    target: Option<&CaptchaHit>,
    source: &str,
    wait_for_it: bool,
    tools: Option<ToolsFix>,
) -> Result<Option<Outcome>, String> {
    let Some(origin) = &scope.origin else {
        return Err("You can only ask the person for a step from a chat.".into());
    };
    let cancel = match (&scope.cancel, wait_for_it) {
        (Some(c), _) => c.clone(),
        (None, false) => tokio_util::sync::CancellationToken::new(),
        (None, true) => return Err("You can only ask the person for a step from a chat.".into()),
    };
    let place = HumanStepPlace {
        kwant_id: scope.kwant_id.clone(),
        channel_id: origin.channel_id.clone(),
        direct_kwant_id: origin.direct_kwant_id.clone(),
        thread_id: origin.thread_id.clone(),
        turn_id: scope.turn_id.clone(),
        sandbox_target: scope.sandbox_target.clone(),
        // only a page of this turn's own bot browser
        page_key: page.filter(|p| scope.sandbox_target.as_deref() == Some(super::browser_pages::page_team(p))),
        tools,
    };
    // The browser is the person's before anyone can see the step: a bot action that lands between
    // the two would otherwise run on a page the person was just asked to use (and a test reading
    // the open step could find the browser not yet held, as CI did once on 3bfe50e)
    hold_browser(state, place.page_key.as_deref().or(place.sandbox_target.as_deref())).await;
    // Like ask_user, the step, its card and the waiter appear together
    let hub = &state.human_steps;
    // The bot and chat this turn waits in, so a file dropped there wakes it (22m)
    let waits_in = chat_key(scope).map(|c| (scope.kwant_id.clone(), c));
    let target_json = target.and_then(|t| serde_json::to_string(t).ok());
    let mut waiter = None;
    let created = state
        .db
        .create_human_step_with_card(&place, kind, reason, url, target_json.as_deref(), source, |s| {
            if wait_for_it {
                waiter = Some((s.id.clone(), hub.register(&s.id, waits_in.clone())));
            }
            let mut text = format!("{}: {}", card_label(s), s.reason);
            if let Some(u) = &s.url {
                text.push_str(&format!("\n{u}"));
            }
            text.push_str(if s.kind == "captcha" {
                "\n\nSolve it in the browser panel. The bot carries on by itself once the check is gone (or press Done)."
            } else if is_tools_step(s) {
                // its reason already says where to fix it and to press Done
                ""
            } else {
                "\n\nDo it in the browser panel, then press Done."
            });
            let (msg, extra) = place_message(s, "kwant", &scope.kwant_id, text);
            Some((msg, MessageExtra { meta: Some(card_meta(s)), ..extra }))
        })
        .await;
    let (step, is_new, card) = match created {
        Ok(v) => v,
        Err(e) => {
            if let Some((id, _)) = waiter {
                hub.take(&id);
            }
            // No step after all: hand the browser back unless another step still holds it
            release_browser(state, place.page_key.as_deref().or(place.sandbox_target.as_deref())).await;
            return Err(match e {
                HumanStepError::Db => "Could not save the step.".into(),
                e => e.to_string(),
            });
        }
    };
    if !is_new {
        remember_blocked_job(state, Some(scope), std::slice::from_ref(&step)).await;
    }
    // Another turn of this bot asked for the same sign-in and still waits on it: one card and one
    // waiter, and this turn steps aside instead of the person being asked twice
    if !is_new && step.turn_id != place.turn_id && hub.is_waiting(&step.id) {
        tracing::info!(human_step_id = %step.id, kwant_id = %scope.kwant_id, "sign-in already asked for in another turn");
        return Ok(Some(Outcome::AlreadyAsked));
    }
    if !wait_for_it && !is_new {
        // Already asked (the card is up): nothing new to show
        return Ok(None);
    }
    // The turn asked again for a step it already has open (or one no turn waits on any more):
    // wait on that one
    let rx = match waiter {
        Some((_, rx)) => Some(rx),
        None if wait_for_it => Some(hub.register(&step.id, waits_in)),
        None => None,
    };
    let _guard = rx.is_some().then(|| WaiterGuard { hub, id: step.id.clone() });
    let mut wait = hub.wait();
    let mut captcha_deadline = None;
    if step.kind == "captcha" {
        let limit = captcha_timeout(state).await;
        let deadline = step.created_at + chrono::Duration::from_std(limit).unwrap_or_default();
        captcha_deadline = Some(deadline);
        let left = (deadline - chrono::Utc::now()).to_std().unwrap_or_default();
        // A little past the limit, so the watcher's timed_out wakes the turn before the wait ends
        wait = wait.min(left + hub.probe_interval() * 2);
    }
    if is_new {
        // Again, in case another step in this browser closed (and handed it back) just before
        // this one was saved; a no-op when it is still held
        hold_browser(state, step.page()).await;
        if step.kind == "captcha" && step.sandbox_target.is_some() {
            // a CAPTCHA kwnt saw is on the page already; one the bot named must show up first
            spawn_watch_captcha(state.clone(), step.id.clone(), source == "auto");
        }
        if let Some(card) = card {
            if let Some(t) = &step.thread_id {
                let _ = state.db.touch_thread(t).await;
            }
            let _ = state.event_sender.send(RuntimeEvent::MessageAdded { message: serde_json::to_value(&card).unwrap_or(Value::Null) });
        }
        // Before anyone hears of the step: Telegram's message goes out on `changed`
        let push = pushes(state, &step).await;
        changed(state, &step).await;
        // A turn that doesn't wait on the step isn't shown as waiting
        if let Some(turn) = step.turn_id.as_deref().and_then(super::activity::TurnActivity::find).filter(|_| wait_for_it) {
            let title = format!("Waiting for you: {}", step.reason);
            turn.wait("human_step", &step.id, &title, Some(TOOL));
        }
        if push {
            notify(
                state,
                Notification {
                    kind: "human_step",
                    kwant_id: scope.kwant_id.clone(),
                    kwant_name: scope.kwant_name.clone(),
                    channel_id: origin.channel_id.clone(),
                    title: if is_tools_step(&step) {
                        format!("{} needs you in Tools", scope.kwant_name)
                    } else {
                        format!("{} needs you in the browser", scope.kwant_name)
                    },
                    body: if is_tools_step(&step) {
                        step.reason.clone()
                    } else {
                        format!("{}. Open the chat, do it in the browser panel, then press Done.", kind_label(&step.kind))
                    },
                    thread_id: step.thread_id.clone(),
                    card_id: None,
                },
            )
            .await;
        }
        tracing::info!(human_step_id = %step.id, kwant_id = %scope.kwant_id, source, wait_for_it, push, "agent asked the person for a browser step");
    }

    let Some(mut rx) = rx else { return Ok(None) };
    tokio::select! {
        r = &mut rx => Ok(r.ok()),
        _ = cancel.cancelled() => {
            close(state, &step.id, "cancelled").await;
            Err("The user stopped this turn. End it now.".into())
        }
        _ = tokio::time::sleep(wait) => {
            // A CAPTCHA past its time limit has timed out, whoever notices first: the watcher can
            // lag behind this wait on a busy machine, and the bot would be told to wait for a step
            // that is already over (as CI saw once on c185fc9)
            if captcha_deadline.is_some_and(|d| chrono::Utc::now() >= d) && close(state, &step.id, Outcome::TimedOut.status()).await.is_some() {
                hub.take(&step.id);
                tracing::info!(human_step_id = %step.id, "CAPTCHA step timed out at the end of the turn's wait");
                return Ok(Some(Outcome::TimedOut));
            }
            // Closed by someone else just now (the watcher, or the person): the answer is on its
            // way to this turn's waiter, which is still registered, so it reaches this turn
            // instead of starting a new one
            if state.db.get_human_step(&step.id).await.ok().flatten().is_some_and(|s| s.status != "open") {
                if let Ok(Ok(outcome)) = tokio::time::timeout(Duration::from_secs(5), &mut rx).await {
                    return Ok(Some(outcome));
                }
            }
            hub.take(&step.id);
            // An answer that arrived just as the wait ran out still counts
            if let Ok(outcome) = rx.try_recv() {
                return Ok(Some(outcome));
            }
            Ok(None)
        }
    }
}

/// Whether the person gets a push for the new step: always, except a sign-in
/// [`HumanStepHub::ask_pushes`] keeps quiet. Its site is the step's address, or the page's own when
/// the bot named none, compared like two sign-ins are ([`crate::db::human_steps::registrable_domain`]):
/// a bot may write the address another way each time.
async fn pushes(state: &AppState, step: &HumanStep) -> bool {
    if is_tools_step(step) || !matches!(step.kind.as_str(), "sign_in" | "two_factor") {
        return true;
    }
    let Some(page) = step.page() else { return true };
    let address = match &step.url {
        Some(u) => Some(u.clone()),
        None => {
            let ctrl = state.browser_controllers.lock().await.get(page).cloned();
            match ctrl {
                Some(c) => c.current_url.lock().await.clone(),
                None => None,
            }
        }
    };
    let Some(site) = address.as_deref().and_then(crate::db::human_steps::registrable_domain) else { return true };
    state.human_steps.ask_pushes(page, &site, step, Utc::now())
}

/// Raised by kwnt when a browser tool lands on a CAPTCHA: the turn waits for the person like
/// for `request_human_step`, then gets the page again. `None` when there's no chat to ask in.
pub async fn raise_for_bot_wall(state: &AppState, scope: &SelfScope, page: &Value) -> Option<String> {
    scope.origin.as_ref()?;
    scope.cancel.as_ref()?;
    let (reason, url, target) = wall_request(page);
    Some(match raise(state, scope, "captcha", &reason, url.as_deref(), target.as_ref(), "auto").await {
        Ok(outcome) => format!("A CAPTCHA blocked the page, so the person was asked to solve it. {}", outcome_text(outcome, true)),
        Err(e) => e,
    })
}

/// What the bot hears after kwnt asked the person for a CAPTCHA it can't wait on.
pub const ASKED_NOTE: &str = "A CAPTCHA / human check blocked the page, so kwnt showed the person a \"Human check needed\" card \
    and handed them the browser. Don't try to solve, bypass or click through it, don't use the browser until it is solved, and don't \
    switch to another site to get around it. End your turn now with one short line saying you're waiting for the person to solve \
    the check. You get a new turn when it is solved, or if nobody solves it in time.";

/// [`raise_for_bot_wall`] for a CAPTCHA no tool call can wait on: kwnt opened the page before
/// the bot's turn, or the bot met it through the shell browser API. The person gets the card and
/// the notification at once; the answer starts a new turn. `None` when there's no chat to ask in
/// (the note for the bot otherwise). `on`: the browser page that showed it, which the step holds.
pub async fn ask_for_bot_wall(state: &AppState, scope: &SelfScope, on: &str, page: &Value) -> Option<String> {
    scope.origin.as_ref()?;
    let (reason, url, target) = wall_request(page);
    match raise_step(state, scope, Some(on.to_string()), "captcha", &reason, url.as_deref(), target.as_ref(), "auto", false, None).await {
        Ok(Some(outcome)) => Some(format!("A CAPTCHA blocked the page, so the person was asked to solve it. {}", outcome_text(Some(outcome), true))),
        Ok(None) => Some(ASKED_NOTE.to_string()),
        Err(e) => {
            tracing::warn!(kwant_id = %scope.kwant_id, error = %e, "couldn't ask the person for a CAPTCHA");
            None
        }
    }
}

/// How long kwnt waits before asking again about a sign-in wall it already asked about on a page, and
/// before pushing again about a site whose last ask it let go ([`HumanStepHub::ask_pushes`]).
pub const SIGN_IN_REASK_HOURS: i64 = 12;

/// The step's line for a sign-in wall kwnt found: who needs what, where, and what happens next.
pub fn sign_in_reason(kwant_name: &str, kind: &str, host: &str) -> String {
    let reason = match kind {
        "two_factor" => format!("{kwant_name} needs you to enter the sign-in code for {host} in the browser panel, then it continues."),
        _ => format!("{kwant_name} needs you to sign in to {host} in the browser panel, then it continues."),
    };
    reason.chars().take(300).collect()
}

/// 0.9.5 (#9): a turn in a person's chat ended with its browser page on a sign-in form it didn't
/// get past, and it asked the person nothing. Instead of the bot's work stopping there quietly,
/// the person gets one sign-in step for that site on that page, whose Done starts the bot again.
/// Asked once per site and page every [`SIGN_IN_REASK_HOURS`] (whatever they answered). Returns
/// the step's reason when it asked.
pub async fn ask_for_sign_in_wall(state: &AppState, scope: &SelfScope, page: &str) -> Option<String> {
    scope.origin.as_ref()?;
    let turn_id = scope.turn_id.as_deref()?;
    if browser_is_held(state, page).await || state.db.turn_asked_human_step(turn_id).await.unwrap_or(true) {
        return None;
    }
    let ctrl = state.browser_controllers.lock().await.get(page).cloned()?;
    let kind = ctrl.probe_sign_in().await.ok().flatten()?;
    let _ = ctrl.sync_location().await;
    let raw = ctrl.current_url.lock().await.clone()?;
    let url = crate::db::human_steps::clean_url(&raw)?;
    let site = crate::db::human_steps::sign_in_site(&url)?;
    let host = url::Url::parse(&url).ok()?.host_str()?.trim_start_matches("www.").to_string();
    // sign-in-wall-uses-tools B: the bot has tools for this site (a `github` server for
    // github.com): no browser sign-in card. It's told to use them, or the person hears what is
    // wrong with them
    let covering = crate::mcp::covers::for_kwant(&state.db, &scope.kwant_id, &host).await;
    if !covering.is_empty() {
        return Box::pin(super::wall_tools::on_covered_wall(state, scope, &url, &site, &host, &covering)).await;
    }
    let since = chrono::Utc::now() - chrono::Duration::hours(SIGN_IN_REASK_HOURS);
    if state.db.sign_in_asked_since(page, &site, since).await.unwrap_or(true) {
        return None;
    }
    let reason = sign_in_reason(&scope.kwant_name, kind, &host);
    match raise_step(state, scope, Some(page.to_string()), kind, &reason, Some(&url), None, "auto", false, None).await {
        Ok(_) => {
            tracing::info!(kwant_id = %scope.kwant_id, page, kind, "a turn ended on a sign-in wall: asked the person");
            Some(reason)
        }
        Err(e) => {
            tracing::warn!(kwant_id = %scope.kwant_id, error = %e, "couldn't ask the person to sign in");
            None
        }
    }
}

/// sign-in-wall-uses-tools B: the step kwnt raises when a turn ended on the sign-in page of a site
/// the bot has tools for, but those tools are failing (kind `other`, source `auto`, `fix_in = "tools"`).
pub fn is_tools_step(s: &HumanStep) -> bool {
    s.fix_in.as_deref() == Some("tools")
}

/// B: asks the person to fix the bot's failing tools (`reason` says what and where). Not a
/// browser step: it holds no browser page, so the bot keeps its browser meanwhile; its Done
/// starts a new turn. Whether it asked.
pub(super) async fn ask_to_fix_tools(state: &AppState, scope: &SelfScope, reason: &str, url: &str, server: &McpServer) -> bool {
    let not_the_browser = SelfScope { sandbox_target: None, ..scope.clone() };
    let tools = ToolsFix { server_id: server.id.clone(), server: server.name.clone() };
    match raise_step(state, &not_the_browser, None, "other", reason, Some(url), None, "auto", false, Some(tools)).await {
        Ok(_) => {
            tracing::info!(kwant_id = %scope.kwant_id, "a turn ended on a sign-in wall its tools cover, but they fail: asked the person to fix them");
            true
        }
        Err(e) => {
            tracing::warn!(kwant_id = %scope.kwant_id, error = %e, "couldn't ask the person to fix the bot's tools");
            false
        }
    }
}

/// The step to ask for on a blocked page: reason, address and the widget's box.
fn wall_request(page: &Value) -> (String, Option<String>, Option<CaptchaHit>) {
    let target = CaptchaHit::parse(&page["captcha"]).and_then(CaptchaHit::on_screen);
    let url = page["url"].as_str().and_then(crate::db::human_steps::clean_url);
    let host = url.as_deref().and_then(|u| url::Url::parse(u).ok()).and_then(|u| u.host_str().map(str::to_string));
    let reason = match host {
        Some(h) => format!("{h} is showing a CAPTCHA / human check to the bot browser. Please solve it."),
        None => "The page is showing a CAPTCHA / human check to the bot browser. Please solve it.".into(),
    };
    (reason, url, target)
}

/// Whether the page still shows a human check: a CAPTCHA widget, or a bot-wall page (Cloudflare's
/// "just a moment", Google's "unusual traffic"). `None` when the page couldn't be read.
async fn wall_on_page(ctrl: &BrowserController) -> Option<(bool, Option<CaptchaHit>)> {
    if let Some(hit) = ctrl.probe_captcha().await.ok()? {
        return Some((true, Some(hit)));
    }
    let (url, title) = ctrl.sync_location().await?;
    let text = ctrl.extract_content().await.ok()?;
    Some((detect_bot_wall(&url, &title, &text).is_some(), None))
}

/// Watches an open CAPTCHA step until it closes: keeps its box current, closes it as
/// `resolved_auto` once the check is gone, or as `timed_out` at the time limit, and tells the bot.
/// Spawns [`watch_captcha`] from a plain fn, so `raise_step`'s future type doesn't depend on the
/// watcher's (watcher → resume → a new turn → raise_step would be a type cycle).
fn spawn_watch_captcha(state: AppState, id: String, seen: bool) {
    tokio::spawn(watch_captcha(state, id, seen));
}

async fn watch_captcha(state: AppState, id: String, mut seen: bool) {
    let limit = captcha_timeout(&state).await;
    let started = tokio::time::Instant::now();
    let interval = state.human_steps.probe_interval();
    let mut misses = 0u32;
    loop {
        tokio::time::sleep(interval.min(limit.saturating_sub(started.elapsed()))).await;
        let Ok(Some(step)) = state.db.get_human_step(&id).await else { return };
        if step.status != "open" {
            return;
        }
        if started.elapsed() >= limit {
            settle(&state, &id, Outcome::TimedOut).await;
            return;
        }
        let Some(target) = step.page() else { return };
        let ctrl = state.browser_controllers.lock().await.get(target).cloned();
        let Some(ctrl) = ctrl else { continue };
        match wall_on_page(&ctrl).await {
            // unreadable (mid-navigation, say): unknown, never "gone"
            None => {}
            Some((true, hit)) => {
                seen = true;
                misses = 0;
                if let Some(target_json) = hit.and_then(CaptchaHit::on_screen).and_then(|h| serde_json::to_string(&h).ok()) {
                    if state.db.set_human_step_target(&id, &target_json).await.unwrap_or(false) {
                        if let Ok(Some(s)) = state.db.get_human_step(&id).await {
                            changed(&state, &s).await;
                        }
                    }
                }
            }
            Some((false, _)) if seen => {
                misses += 1;
                if misses >= GONE_AFTER_MISSES {
                    settle(&state, &id, Outcome::ResolvedAuto).await;
                    return;
                }
            }
            Some((false, _)) => {}
        }
    }
}

/// Closes a CAPTCHA step kwnt decided on (gone or timed out) and tells the bot: the waiting turn
/// at once, or a new turn in the chat if it already ended.
async fn settle(state: &AppState, id: &str, outcome: Outcome) {
    let Ok(Some(open)) = state.db.get_human_step(id).await else { return };
    let mut held = hold_answer(state, &open).await;
    let Some(s) = close(state, id, outcome.status()).await else { return };
    tracing::info!(human_step_id = %s.id, status = %s.status, "CAPTCHA step closed by kwnt");
    if !state.human_steps.wake(&s.id, outcome) {
        resume(state, &s, outcome).await;
    }
    super::delegation::follow_in_chat(state, held.in_chat.take(), &s.id, s.turn_id.as_deref());
}

// Routes

#[derive(Deserialize)]
pub struct ListQuery {
    pub status: Option<String>,
    pub context_id: Option<String>,
}

fn error(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(json!({ "error": message.into() }))).into_response()
}

/// `GET /api/human-steps?status=&context_id=&space=`: the space's steps, newest first.
pub async fn list(
    State(state): State<AppState>,
    super::spaces::Scope(space): super::spaces::Scope,
    Query(q): Query<ListQuery>,
) -> Response {
    let status = q.status.filter(|s| !s.is_empty());
    if let Some(s) = &status {
        if !HUMAN_STEP_STATUSES.contains(&s.as_str()) {
            return error(StatusCode::BAD_REQUEST, "unknown status");
        }
    }
    let context = q.context_id.as_deref().filter(|c| !c.is_empty());
    match state.db.list_human_steps(status.as_deref(), context, Some(&space)).await {
        Ok(list) => Json(list).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

async fn load(state: &AppState, id: &str) -> Result<HumanStep, StatusCode> {
    match state.db.get_human_step(id).await {
        Ok(Some(s)) => Ok(s),
        Ok(None) => Err(StatusCode::NOT_FOUND),
        Err(_) => Err(StatusCode::INTERNAL_SERVER_ERROR),
    }
}

pub async fn get(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    match load(&state, &id).await {
        Ok(s) => Json(json!({"step": s, "waiting": state.human_steps.is_waiting(&s.id)})).into_response(),
        Err(r) => r.into_response(),
    }
}

/// `POST /api/human-steps/:id/done`: the person did the step.
pub async fn done(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    finish(&state, &id, Outcome::Done).await
}

/// `POST /api/human-steps/:id/decline`: the person won't do it.
pub async fn decline(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    finish(&state, &id, Outcome::Declined).await
}

/// Closes the step, hands the browser back and tells the turn: the waiting turn at once, or a
/// new turn in the same chat if it already ended.
async fn finish(state: &AppState, id: &str, outcome: Outcome) -> Response {
    let s = match load(state, id).await {
        Ok(s) => s,
        Err(r) => return r.into_response(),
    };
    if s.status != "open" {
        return error(StatusCode::CONFLICT, format!("the step is already {}", s.status));
    }
    let mut held = hold_answer(state, &s).await;
    let Some(s) = close(state, id, outcome.status()).await else {
        return error(StatusCode::CONFLICT, "the step was just closed");
    };
    let text = match outcome {
        Outcome::Declined => "Declined",
        _ => "Done",
    };
    let (msg, extra) = place_message(&s, "user", "user", text.into());
    let meta = json!({"kind": "human_step_reply", "human_step_id": s.id, "status": s.status});
    if let Ok(saved) = state.db.insert_message_with(&msg, &MessageExtra { meta: Some(meta), ..extra }).await {
        if let Some(t) = &s.thread_id {
            let _ = state.db.touch_thread(t).await;
        }
        let _ = state.event_sender.send(RuntimeEvent::MessageAdded { message: serde_json::to_value(&saved).unwrap_or(Value::Null) });
    }
    let live = state.human_steps.wake(&s.id, outcome);
    if !live {
        resume(state, &s, outcome).await;
    }
    super::delegation::follow_in_chat(state, held.in_chat.take(), &s.id, s.turn_id.as_deref());
    drop(held);
    let siblings = match outcome {
        Outcome::Done => close_signed_in_siblings(state, &s).await,
        _ => Vec::new(),
    };
    Json(json!({"step": s, "resumed": if live { "turn" } else { "new_turn" }, "closed_siblings": siblings})).into_response()
}

/// The one line a sign-in step closed for another step's sign-in carries: who it was signed in
/// for. The time is the step's `closed_at`, which the app shows in the person's own time zone.
pub fn signed_in_reason(for_bot: &str) -> String {
    format!("You signed in for {for_bot}").chars().take(crate::db::human_steps::MAX_REASON_CHARS).collect()
}

/// Whether `other` asks for the same sign-in as `done`: both browser sign-in steps (never a
/// CAPTCHA, a code, an `other` or a tools step), in the same bot browser (one cookie jar), on the
/// same site ([`crate::db::human_steps::registrable_domain`]). A step without a URL is never one.
pub fn same_browser_sign_in(done: &HumanStep, other: &HumanStep) -> bool {
    use crate::db::human_steps::registrable_domain;
    let browser_sign_in = |s: &HumanStep| s.kind == "sign_in" && !is_tools_step(s) && s.sandbox_target.is_some();
    if done.id == other.id || !browser_sign_in(done) || !browser_sign_in(other) || done.sandbox_target != other.sandbox_target {
        return false;
    }
    match (done.url.as_deref().and_then(registrable_domain), other.url.as_deref().and_then(registrable_domain)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// signin-clears-siblings 1: the person pressed Done on sign-in step `done`. Every other open
/// sign-in for the same site in the same bot browser ([`same_browser_sign_in`]) closes as done
/// with why, and its bot carries on: the turn waiting on it wakes, or a new turn starts in its
/// chat. Returns the ids it closed.
pub async fn close_signed_in_siblings(state: &AppState, done: &HumanStep) -> Vec<String> {
    let Some(target) = done.sandbox_target.as_deref() else { return Vec::new() };
    if done.kind != "sign_in" || is_tools_step(done) {
        return Vec::new();
    }
    let open = state.db.open_browser_sign_ins(Some(target)).await.unwrap_or_default();
    let siblings: Vec<HumanStep> = open.into_iter().filter(|o| same_browser_sign_in(done, o)).collect();
    if siblings.is_empty() {
        return Vec::new();
    }
    let reason = signed_in_reason(&bot_name(state, &done.kwant_id).await);
    let mut closed = Vec::new();
    for sib in siblings {
        if close_sibling(state, &sib.id, done, &reason, true).await {
            tracing::info!(human_step_id = %sib.id, by = %done.id, sandbox_target = %target, "a sign-in for the same site in the same browser was done: closed this one too");
            closed.push(sib.id);
        }
    }
    closed
}

async fn bot_name(state: &AppState, kwant_id: &str) -> String {
    state.db.get_kwant(kwant_id).await.ok().flatten().map(|k| k.name).unwrap_or_else(|| "another bot".into())
}

/// Closes sibling `id` as done because of `by`, says why in its chat (a `human_step_reply` with
/// `closed_reason`, so it reads like the person's Done and is never passed on as a request), and
/// tells its bot when `carry_on`: the waiting turn, or a new one. `false` when it wasn't open.
async fn close_sibling(state: &AppState, id: &str, by: &HumanStep, reason: &str, carry_on: bool) -> bool {
    let Ok(Some(open)) = state.db.get_human_step(id).await else { return false };
    let mut held = hold_answer(state, &open).await;
    let Some(s) = close_with(state, id, Outcome::Done.status(), Some(reason)).await else { return false };
    say_closed(state, &s, reason, Some(by)).await;
    if carry_on {
        if !state.human_steps.wake(&s.id, Outcome::Done) {
            resume(state, &s, Outcome::Done).await;
        }
        super::delegation::follow_in_chat(state, held.in_chat.take(), &s.id, s.turn_id.as_deref());
    }
    true
}

/// kwnt's line in step `s`'s chat for a step it closed for the person: a `system` message from
/// `kwnt` whose text is `reason`, with meta `kind: human_step_reply` and `closed_reason`, so it
/// reads like the person's own Done and is never passed on as a request. `by`: the step whose
/// sign-in closed it, when it was closed for another step.
async fn say_closed(state: &AppState, s: &HumanStep, reason: &str, by: Option<&HumanStep>) {
    let (msg, extra) = place_message(s, "system", "kwnt", reason.to_string());
    let mut meta = json!({
        "kind": "human_step_reply",
        "human_step_id": s.id,
        "status": s.status,
        "closed_reason": reason,
        "closed_at": s.closed_at,
    });
    if let (Some(by), Some(obj)) = (by, meta.as_object_mut()) {
        obj.insert("closed_by_step".into(), json!(by.id));
        obj.insert("closed_by_kwant".into(), json!(by.kwant_id));
    }
    if let Ok(saved) = state.db.insert_message_with(&msg, &MessageExtra { meta: Some(meta), ..extra }).await {
        if let Some(t) = &s.thread_id {
            let _ = state.db.touch_thread(t).await;
        }
        let _ = state.event_sender.send(RuntimeEvent::MessageAdded { message: serde_json::to_value(&saved).unwrap_or(Value::Null) });
    }
}

/// The line a sign-in step kwnt closed because its page shows no sign-in any more carries
/// ([`close_gone_sign_ins`]): whose browser. The time is the step's `closed_at`.
pub fn page_gone_reason(bot: &str) -> String {
    format!("The sign-in page is gone in {bot}'s browser").chars().take(crate::db::human_steps::MAX_REASON_CHARS).collect()
}

/// Whether a page at `page_url` showing sign-in wall `wall` ([`BrowserController::probe_sign_in`])
/// is past the sign-in asked for at `step_url`: it is on the step's site
/// ([`crate::db::human_steps::registrable_domain`]) and shows neither a password nor a code field.
/// Another site (an identity provider's page, a blank or error page) is never past it.
pub fn past_sign_in(step_url: &str, page_url: &str, wall: Option<&str>) -> bool {
    wall.is_none() && same_site(step_url, page_url)
}

/// Whether two addresses are on one site ([`crate::db::human_steps::registrable_domain`]).
fn same_site(a: &str, b: &str) -> bool {
    use crate::db::human_steps::registrable_domain;
    matches!((registrable_domain(a), registrable_domain(b)), (Some(a), Some(b)) if a == b)
}

/// Whether kwnt may close a sign-in step from `source` because its page is past the sign-in
/// ([`close_gone_sign_ins`]). kwnt's own asks (`auto`) were raised on a page that showed the wall.
/// A bot's ask (`bot`) may name a page with no password field at all (an email-first or
/// "Continue with Google" sign-in reads as no wall), so it closes only once kwnt has seen the wall
/// on its page since it was asked (`wall_seen`); until then the person's Done closes it.
pub fn may_close_when_gone(source: &str, wall_seen: bool) -> bool {
    source == "auto" || wall_seen
}

/// How long apart the two looks at a page are: a page between two documents shows no form for a
/// moment, and must not count as signed in.
const SIGN_IN_LOOK_GAP: Duration = Duration::from_millis(500);

/// One look at a page for [`past_sign_in`]: its address and the wall it shows. `None` when it
/// couldn't be read or hasn't finished loading: unknown, never "gone".
async fn sign_in_look(ctrl: &BrowserController) -> Option<(String, Option<&'static str>)> {
    if !ctrl.has_loaded().await {
        return None;
    }
    let wall = ctrl.probe_sign_in().await.ok()?;
    let (url, _) = ctrl.sync_location().await?;
    Some((url, wall))
}

/// What two looks at a sign-in step's page make of it.
#[derive(Debug, PartialEq)]
enum SignInPage {
    /// On the step's site with no sign-in wall, on both looks.
    Gone,
    /// It shows the sign-in wall on the step's site.
    Wall,
    /// Unread, still loading, or on another site: says nothing.
    Unknown,
}

/// Looks at the page twice, [`SIGN_IN_LOOK_GAP`] apart, against the sign-in at `step_url`.
async fn sign_in_page(ctrl: &BrowserController, step_url: &str) -> SignInPage {
    for look in 0..2 {
        if look > 0 {
            tokio::time::sleep(SIGN_IN_LOOK_GAP).await;
        }
        match sign_in_look(ctrl).await {
            Some((url, wall)) if past_sign_in(step_url, &url, wall) => {}
            Some((url, Some(_))) if same_site(step_url, &url) => return SignInPage::Wall,
            _ => return SignInPage::Unknown,
        }
    }
    SignInPage::Gone
}

/// signin-page-gone-closes-ask: the live view opened page `shown`, or the person handed it back.
/// Each open browser sign-in on that bot browser looks at its own page: once the page is on the
/// step's site and shows no sign-in wall ([`sign_in_page`]), the step closes as
/// `resolved_auto` with why ([`page_gone_reason`]) and a line in its chat, its bot carries on (the
/// waiting turn, or a new turn), and its same-site siblings close as after a Done
/// ([`close_signed_in_siblings`]). A page that can't be read, still shows the wall or is on
/// another site leaves the step open; a wall on its site is remembered for a bot's own ask, which
/// closes only after one was seen ([`may_close_when_gone`]). Captcha, code, `other` and tools steps are never looked at.
/// Returns the ids it closed.
pub async fn close_gone_sign_ins(state: &AppState, shown: &str) -> Vec<String> {
    let target = super::browser_pages::page_team(shown);
    let open = state.db.open_browser_sign_ins(Some(target)).await.unwrap_or_default();
    let mut closed: Vec<String> = Vec::new();
    for step in open {
        if closed.contains(&step.id) {
            continue;
        }
        let (Some(page), Some(url)) = (step.page(), step.url.as_deref()) else { continue };
        let ctrl = state.browser_controllers.lock().await.get(page).cloned();
        let Some(ctrl) = ctrl else { continue };
        match sign_in_page(&ctrl, url).await {
            SignInPage::Gone => {}
            SignInPage::Wall => {
                state.human_steps.saw_wall(&step.id);
                continue;
            }
            SignInPage::Unknown => continue,
        }
        if !may_close_when_gone(&step.source, state.human_steps.wall_seen(&step.id)) {
            tracing::debug!(human_step_id = %step.id, "no sign-in wall on the bot's ask's page, but none was seen there since it asked: left open");
            continue;
        }
        let reason = page_gone_reason(&bot_name(state, &step.kwant_id).await);
        let mut held = hold_answer(state, &step).await;
        let Some(s) = close_with(state, &step.id, Outcome::ResolvedAuto.status(), Some(&reason)).await else { continue };
        tracing::info!(human_step_id = %s.id, sandbox_target = %target, "the sign-in page is gone from the step's page: closed it");
        say_closed(state, &s, &reason, None).await;
        if !state.human_steps.wake(&s.id, Outcome::ResolvedAuto) {
            resume(state, &s, Outcome::ResolvedAuto).await;
        }
        super::delegation::follow_in_chat(state, held.in_chat.take(), &s.id, s.turn_id.as_deref());
        drop(held);
        closed.push(s.id.clone());
        closed.extend(close_signed_in_siblings(state, &s).await);
    }
    closed
}

/// [`close_gone_sign_ins`] off the caller's path: the live view doesn't wait on the looks. A plain
/// fn, so the stream's future never contains a turn's (see [`spawn_turn`]).
pub fn spawn_close_gone_sign_ins(state: AppState, shown: String) {
    tokio::spawn(async move {
        close_gone_sign_ins(&state, &shown).await;
    });
}

/// signin-clears-siblings 3: once at startup, before any turn. An open sign-in step whose site
/// the person signed in to later in the same bot browser (another step's Done, answered after this
/// one was asked) was left behind by a kwnt before this rule: it closes as done with why. No turn
/// starts for it: its ask is old, and its bot carrying on now (publishing, say) would surprise the
/// person; the chat says it closed, and the person can tell the bot to carry on. A Done answered
/// before the step was asked doesn't count (the bot met the wall again after it). Returns how
/// many closed.
pub async fn heal_left_behind_sign_ins(state: &AppState) -> usize {
    let mut healed = 0;
    let mut done_on: HashMap<String, Vec<HumanStep>> = HashMap::new();
    for open in state.db.open_browser_sign_ins(None).await.unwrap_or_default() {
        let Some(target) = open.sandbox_target.clone() else { continue };
        if !done_on.contains_key(&target) {
            let done = state.db.done_browser_sign_ins(&target).await.unwrap_or_default();
            done_on.insert(target.clone(), done);
        }
        let by = done_on[&target]
            .iter()
            .find(|d| d.closed_at.is_some_and(|at| at > open.created_at) && same_browser_sign_in(d, &open))
            .cloned();
        let Some(by) = by else { continue };
        let reason = signed_in_reason(&bot_name(state, &by.kwant_id).await);
        if close_sibling(state, &open.id, &by, &reason, false).await {
            healed += 1;
            tracing::info!(human_step_id = %open.id, by = %by.id, sandbox_target = %target, "startup: closed a sign-in step left open after the same sign-in was done in its browser");
        }
    }
    healed
}

/// A late answer: a new turn in the step's chat, queued like any other turn. In an ended
/// delegation's thread the specialist's new result also goes back to the lead, as for a late
/// answer to a question ([`super::delegation::resume_after_answer`]). The turn carries on with the
/// newest job the step blocked, when there is one ([`remember_blocked_job`]).
async fn resume(state: &AppState, s: &HumanStep, outcome: Outcome) {
    let Ok(Some(kwant)) = state.db.get_kwant(&s.kwant_id).await else {
        return;
    };
    let delegation = match &s.thread_id {
        Some(t) => state.db.delegation_for_thread(t).await.ok().flatten(),
        None => None,
    };
    let prompt = match outcome {
        Outcome::Done if is_tools_step(s) => format!(
            "[The person fixed your tools in Tools]\nStep: {}\n\nCarry on with the task using those tools rather than the \
             browser. If they still can't connect, tell the person plainly what the error says.",
            s.reason
        ),
        Outcome::Done => match &s.closed_reason {
            // signin-clears-siblings: closed for another step's sign-in to the same site
            Some(why) => format!(
                "[The person signed in to this site in your browser for another step, so the sign-in you asked for earlier is done]\n\
                 Step: {}\nWhy: {why}\n\nLook at the browser page again and continue the task. If it still asks you to sign in, ask again.",
                s.reason
            ),
            None => format!(
                "[The person did the browser step you asked for earlier]\nStep: {}\n\nLook at the browser page again and continue the task.",
                s.reason
            ),
        },
        // Skip on a tools step (#1262 F5): kwnt raised it, and it isn't a browser step
        Outcome::Declined if is_tools_step(s) => format!(
            "[The person skipped fixing your {} tools]\nStep: {}\n\nDon't ask them to fix those tools again unless they bring it up. \
             Carry on without them if you can, or tell the person plainly what you can't do without them.",
            s.tools_server.as_deref().unwrap_or("MCP"),
            s.reason
        ),
        Outcome::Declined => format!(
            "[The person declined the browser step you asked for earlier]\nStep: {}\n\nDon't ask for it again unless the person brings it up. Carry on without it if you can, or say plainly what is blocked.",
            s.reason
        ),
        // signin-page-gone-closes-ask: the sign-in's page shows no sign-in any more
        Outcome::ResolvedAuto if s.kind != "captcha" => format!(
            "[The sign-in page is gone from your browser, so the sign-in you asked for earlier looks done]\n\
             Step: {}\nWhy: {}\n\nLook at the browser page again and continue the task. If it still asks you to sign in, ask again.",
            s.reason,
            s.closed_reason.as_deref().unwrap_or("The sign-in page is gone")
        ),
        Outcome::ResolvedAuto => format!(
            "[The human check in the browser is gone, so the browser is yours again]\nStep: {}\n\nLook at the browser page again and continue the task.",
            s.reason
        ),
        Outcome::TimedOut => format!(
            "[Nobody solved the CAPTCHA in time, so the step was closed]\nStep: {}\n\nDon't wait for it or ask again now. Skip this site and \
             continue with another source (an official API or a site you're signed in to), or tell the person you'll try this site later.",
            s.reason
        ),
        // Not an answer: nothing to tell a new turn. A message's own turn reads the message.
        Outcome::AlreadyAsked | Outcome::Message => return,
    };
    // The person's own Done or Skip, not a step that closed by itself
    let persons = matches!(outcome, Outcome::Done | Outcome::Declined);
    let blocked = state.db.blocked_job(&s.id).await.ok().flatten();
    let prompt = match &blocked {
        Some(job) => with_blocked_job(&prompt, job),
        None => prompt,
    };
    // Two steps can have blocked the same job (two addresses of one site, both closed by one Done):
    // it is started once
    let once = blocked.map(|job| format!("blocked-job:{}", job.turn_id)).unwrap_or_default();
    if state.turns.has_job(&once) {
        return;
    }
    // It carries on with the work the step stopped; a Skip or a step nobody did is no go-ahead
    let asked_by = matches!(outcome, Outcome::Done | Outcome::ResolvedAuto).then(|| {
        // The step kwant raises for a turn that ended on a sign-in page comes after that turn's reply
        let after_its_reply = s.source == "auto" && s.kind != "captcha";
        AskedBy::new(s.message_id.as_deref(), s.turn_id.is_some() && !after_its_reply)
    });
    // The specialist of an ended delegation asked for the step: its new result goes back to the
    // lead (a late Done in the thread used to end there, so the task just stalled for the person)
    if let Some(d) = delegation.clone().filter(|d| d.specialist_kwant_id == s.kwant_id) {
        if super::delegation::resume_after_answer(state, d, &s.id, None, prompt.clone(), asked_by.clone()).await {
            return;
        }
    }
    let depth = delegation.map(|d| d.depth).unwrap_or(0);
    let job = state.turns.start_job([s.context_id(), s.id.clone(), once]);
    let Ok(scope) = scope_for(state, &kwant, s.channel_id.clone(), s.thread_id.clone(), &job, depth).await else {
        return;
    };
    spawn_turn(scope, kwant, prompt, job, s.turn_id.clone(), persons, asked_by);
}

/// Starts a new turn of `kwant` in the background, holding `job` until it ends: Done on a step
/// ([`resume`]) and a covered sign-in wall's follow-up ([`super::wall_tools::on_covered_wall`])
/// both start theirs here. Not `async` on purpose: the wall's follow-up is started from inside a
/// turn (`try_kwant_turn` → `ask_for_sign_in_wall` → `on_covered_wall`), and spawning a turn in
/// the body of an async fn on that path asks rustc to prove the turn's own future `Send` while
/// it is still working that future out, which it can't (round 4, #1262). A plain fn's body isn't
/// part of any future, so the cycle never forms.
///
/// handoff-after-signin: like any reply in a chat, the new turn's @mentions hand work on (a lead's
/// "@PublishPrep, please upload Episode 9 now" after a sign-in's Done used to end there, because
/// this turn never reached [`super::routes::run_handoffs`]). A delegation thread's turn doesn't:
/// threads are one bot's own conversation. A late Done in an ended delegation's thread never gets
/// here: [`resume`] hands it to [`super::delegation::resume_after_answer`], which posts the new
/// result to the lead.
///
/// `asked_in` is the turn this one goes on from: in a customer's or a guest's thread it has that
/// turn's options, and its reply goes to them ([`super::outsider_turns::Follow`]). `persons`: it
/// carries the person's own answer (see [`TurnOpts::persons_answer`]). `asked_by`: the step it goes
/// on from, for [`TurnOpts::asked_by`].
pub(super) fn spawn_turn(
    scope: super::routes::TurnScope,
    kwant: crate::db::models::Kwant,
    prompt: String,
    job: super::turns::JobGuard,
    asked_in: Option<String>,
    persons: bool,
    asked_by: Option<Box<AskedBy>>,
) {
    tokio::spawn(async move {
        let _job = job;
        let follow = super::outsider_turns::follow_up_of(&scope.state, scope.thread_id.as_deref(), asked_in.as_deref()).await;
        let mut opts = TurnOpts::default();
        follow.apply(&mut opts);
        opts.persons_answer = persons && follow.is_own();
        opts.asked_by = asked_by.filter(|_| follow.is_own());
        let prompt = follow.prompt(&scope.state, &kwant, prompt).await;
        let result = try_kwant_turn(&scope, &kwant, prompt, opts).await;
        if scope.thread_id.is_some() {
            return follow.deliver(&scope.state, &kwant, result).await;
        }
        let Ok(reply) = result else {
            return;
        };
        let msgs = scope.state.db.list_messages(&scope.context_id(&kwant), 100).await.unwrap_or_default();
        let asked = asked_besides_steps(&msgs).unwrap_or_else(|| nothing_else_asked(&kwant.name));
        super::routes::run_handoffs_boxed(&scope, std::slice::from_ref(&kwant.id), &[(kwant.clone(), reply)], &asked).await;
        super::asks::consolidate(&scope).await;
    });
}

/// Whether `m` is the person's Done or Decline on a step card (`human_step_reply`), not something
/// they asked.
fn is_step_reply(m: &crate::db::models::Message) -> bool {
    m.meta
        .as_deref()
        .and_then(|meta| serde_json::from_str::<Value>(meta).ok())
        .is_some_and(|meta| meta["kind"] == "human_step_reply")
}

/// What a hand-off from a resumed turn passes on as the request (20b): what was asked in the chat,
/// never the card's own "Done", which would become the teammate's task ("The user asked in the
/// team channel: Done") and its title, so the teammate wouldn't know what was asked. `None` when
/// nothing else was asked there.
pub(super) fn asked_besides_steps(msgs: &[crate::db::models::Message]) -> Option<String> {
    let asked: Vec<crate::db::models::Message> = msgs.iter().filter(|m| !is_step_reply(m)).cloned().collect();
    super::delegation::asked_text(&asked)
}

/// What a hand-off from a resumed turn passes on as the request when nothing but step replies was
/// said in its chat (human-step-no-ask-no-prompt-leak): a plain, true line. Never the turn's own
/// prompt, whose "[Nobody solved the CAPTCHA in time, so the step was closed]" stage direction
/// became the teammate's task title and body.
fn nothing_else_asked(name: &str) -> String {
    format!("{name} carried on after a step it needed the person for\nNothing else was asked in this chat besides that step.")
}

/// 22m: the person sent a file to `kwant` in `chat` ([`chat_key`]) while a turn of that bot waits
/// there on a browser step. Each such step closes as `left_for_message` (the browser goes back to
/// the bot) and its turn returns at once, so the message's own turn, queued or held behind it,
/// starts now instead of after the wait. A step no turn waits on any more stays open: its Done
/// still starts a new turn. Returns how many waiting turns were woken.
pub async fn wake_chat(state: &AppState, kwant: &str, chat: &str) -> usize {
    let mut woke = 0;
    for id in state.human_steps.waiting_in(kwant, chat) {
        // Closed first: a Done or Decline racing this gets 409, never a second answer
        let Some(s) = close(state, &id, Outcome::Message.status()).await else { continue };
        if state.human_steps.wake(&s.id, Outcome::Message) {
            woke += 1;
            tracing::info!(human_step_id = %s.id, kwant_id = %kwant, "a file in the chat woke the turn waiting on its browser step");
        } else {
            // Its wait ended just now; the message starts its own turn anyway
            tracing::info!(human_step_id = %s.id, kwant_id = %kwant, "a file in the chat closed a browser step nobody waited on any more");
        }
    }
    woke
}

/// sign-in-wall-uses-tools D: the person typed a message to `kwant` in `chat`. The sign-in steps
/// kwnt raised there by itself (a sign-in, a sign-in code, or the tools step of a covered sign-in
/// wall) that no turn waits on close as `left_for_message`: the message is their answer, and the
/// "needs you" strip clears. A step a turn still waits on stays open (H3: typed text doesn't take
/// the browser back mid sign-in), and so does any step the bot asked for itself. Returns how many
/// closed.
pub async fn close_unwaited_auto_steps(state: &AppState, kwant: &str, chat: &str) -> usize {
    let mut closed = 0;
    for s in state.db.open_auto_sign_in_steps(kwant, chat).await.unwrap_or_default() {
        if state.human_steps.is_waiting(&s.id) {
            continue;
        }
        if close(state, &s.id, Outcome::Message.status()).await.is_some() {
            closed += 1;
            tracing::info!(human_step_id = %s.id, kwant_id = %kwant, "the person wrote in the chat: closed a sign-in step kwnt raised that nobody waited on");
        }
    }
    closed
}

/// After a turn was stopped: its open steps are cancelled and the browser handed back.
pub async fn cancel_for_turn(state: &AppState, turn_id: &str) {
    for s in state.db.open_human_steps_for_turn(turn_id).await.unwrap_or_default() {
        drop(state.human_steps.take(&s.id));
        close(state, &s.id, "cancelled").await;
    }
}

/// A channel was archived: its open steps are cancelled, as after a Stop.
pub async fn cancel_in_channel(state: &AppState, channel_id: &str) {
    for s in state.db.list_human_steps(Some("open"), Some(channel_id), None).await.unwrap_or_default() {
        drop(state.human_steps.take(&s.id));
        close(state, &s.id, "cancelled").await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sign_in_wall_asks_for_one_specific_thing() {
        assert_eq!(sign_in_reason("Ben", "sign_in", "tiktok.com"), "Ben needs you to sign in to tiktok.com in the browser panel, then it continues.");
        assert_eq!(
            sign_in_reason("Ben", "two_factor", "github.com"),
            "Ben needs you to enter the sign-in code for github.com in the browser panel, then it continues."
        );
        assert!(sign_in_reason(&"B".repeat(400), "sign_in", "x.com").chars().count() <= 300);
    }

    fn msg(role: &str, text: &str, meta: Option<&str>) -> crate::db::models::Message {
        crate::db::models::Message {
            id: uuid::Uuid::new_v4().to_string(),
            channel_id: Some("team".into()),
            direct_kwant_id: None,
            sender_role: role.into(),
            sender_id: role.into(),
            text: text.into(),
            reasoning_content: None,
            tool_calls: None,
            tokens_used: 0,
            created_at: None,
            thread_id: None,
            meta: meta.map(String::from),
            results: None,
            reply_to_message_id: None,
            reaction: None,
            reply_to: None,
        }
    }

    #[test]
    fn a_hand_off_after_a_step_passes_on_what_was_asked_not_the_done() {
        let done = r#"{"kind":"human_step_reply","human_step_id":"s1","status":"done"}"#;
        let msgs = vec![
            msg("user", "Publish episode 9 tonight", None),
            msg("kwant", "Please sign in to RSS.com", None),
            msg("user", "Done", Some(done)),
        ];
        assert_eq!(asked_besides_steps(&msgs).as_deref(), Some("Publish episode 9 tonight"));
        // A bare Done isn't a greeting, so it wouldn't stop the hand-off: it would be its task
        assert!(!super::super::routes::only_greets("Done"));
        assert_eq!(asked_besides_steps(&msgs[1..]), None);
    }

    #[tokio::test]
    async fn the_hub_wakes_the_waiting_turn_once() {
        let hub = HumanStepHub::default();
        let rx = hub.register("s1", None);
        assert!(hub.is_waiting("s1"));
        assert!(hub.wake("s1", Outcome::Declined));
        assert_eq!(rx.await.unwrap(), Outcome::Declined);
        assert!(!hub.is_waiting("s1"));
        assert!(!hub.wake("s1", Outcome::Done), "nobody waits any more: a new turn starts instead");
        let rx = hub.register("s2", None);
        drop(rx);
        assert!(!hub.wake("s2", Outcome::Done), "the tool call already ended");
    }

    /// 22m: a message finds only the steps its own bot waits on in its own chat; a wait that ended
    /// (Done, Decline, timeout, the tool call hanging up) leaves nothing behind.
    #[tokio::test]
    async fn a_chat_finds_only_its_own_bots_waiting_steps() {
        let hub = HumanStepHub::default();
        let at = |k: &str, c: &str| Some((k.to_string(), c.to_string()));
        let rx_a = hub.register("a-dm", at("ann", "ann"));
        let _rx_t = hub.register("a-thread", at("ann", "thread-1"));
        let _rx_b = hub.register("b-dm", at("bob", "bob"));
        let _rx_none = hub.register("no-chat", None);
        assert_eq!(hub.waiting_in("ann", "ann"), vec!["a-dm".to_string()]);
        assert_eq!(hub.waiting_in("ann", "thread-1"), vec!["a-thread".to_string()], "the thread, never the DM");
        assert!(hub.waiting_in("ann", "bob").is_empty(), "another bot's chat");
        assert!(hub.waiting_in("bob", "ann").is_empty(), "another bot in this chat");
        assert!(hub.waiting_in("ann", "thread-2").is_empty(), "another thread of the same bot");

        assert!(hub.wake("a-dm", Outcome::Message));
        assert_eq!(rx_a.await.unwrap(), Outcome::Message);
        assert!(hub.waiting_in("ann", "ann").is_empty(), "woken once: gone");
        drop(hub.take("a-thread"));
        assert!(hub.waiting_in("ann", "thread-1").is_empty(), "a wait that ended leaves no entry");
        drop(_rx_b);
        assert!(hub.waiting_in("bob", "bob").is_empty(), "a tool call that hung up wakes nothing");
        assert_eq!(hub.waiters.lock().unwrap().len(), 2, "a hung-up waiter stays until its guard takes it, but never matches");
    }

    fn turn(kwant: &str) -> SelfScope {
        SelfScope {
            kwant_id: kwant.into(),
            kwant_name: kwant.into(),
            origin: Some(Default::default()),
            cancel: None,
            turn_id: Some(format!("turn-{kwant}")),
            workspace: None,
            sandbox_target: Some("team".into()),
            repeats: Default::default(),
            folder_tools: Default::default(),
            guide_screen: None,
            guarded: false,
        }
    }

    /// Two bots on one team browser: the bot that made the call gets its own turn, never the
    /// other bot's; only an unknown caller falls back to the newest turn, and each turn ending
    /// leaves the other recorded.
    #[test]
    fn a_shared_browser_knows_each_bots_turn() {
        let hub = Arc::new(HumanStepHub::default());
        let older = hub.track_turn("team", turn("ann"));
        let newer = hub.track_turn("team", turn("bob"));
        let of = |by: Option<&str>| hub.turn_of("team", by.map(|kwant| Caller { kwant, chat: None })).map(|s| s.kwant_id);
        assert_eq!(of(Some("ann")).as_deref(), Some("ann"));
        assert_eq!(of(Some("bob")).as_deref(), Some("bob"));
        assert_eq!(of(None).as_deref(), Some("bob"), "an unknown caller: the newest turn");
        assert_eq!(of(Some("cy")), None, "a bot with no turn here is never asked in another bot's chat");
        drop(newer);
        assert_eq!(of(None).as_deref(), Some("ann"));
        assert_eq!(of(Some("bob")), None);
        let cancelled = tokio_util::sync::CancellationToken::new();
        let stopped = hub.track_turn("team", SelfScope { cancel: Some(cancelled.clone()), ..turn("ann") });
        cancelled.cancel();
        assert_eq!(hub.turn_of("team", Some(Caller { kwant: "ann", chat: None })).and_then(|s| s.cancel), None, "a stopped turn asks nobody; the live one does");
        drop((older, stopped));
        assert!(hub.turn_on("team").is_none());
        assert!(hub.turns.lock().unwrap().is_empty());
    }

    fn turn_in(kwant: &str, thread: &str) -> SelfScope {
        let mut t = turn(kwant);
        t.origin = Some(super::super::continuity::TurnOrigin { thread_id: Some(thread.into()), ..Default::default() });
        t.turn_id = Some(format!("turn-{kwant}-{thread}"));
        t
    }

    /// One bot running two threads on one team browser: an address naming the thread gets that
    /// thread's turn, even while the other thread's turn is newer; a thread with no turn there is
    /// asked nowhere; the bot-only address (an old prompt) keeps the bot's newest turn.
    #[test]
    fn a_shared_browser_knows_each_threads_turn() {
        let hub = Arc::new(HumanStepHub::default());
        let a = hub.track_turn("team", turn_in("ann", "thread-a"));
        let _b = hub.track_turn("team", turn_in("ann", "thread-b"));
        let _other = hub.track_turn("team", turn_in("bob", "thread-c"));
        let of = |kwant: &str, chat: Option<&str>| hub.turn_of("team", Some(Caller { kwant, chat })).and_then(|s| s.turn_id);
        assert_eq!(of("ann", Some("thread-a")).as_deref(), Some("turn-ann-thread-a"), "the thread that called, not the newer one");
        assert_eq!(of("ann", Some("thread-b")).as_deref(), Some("turn-ann-thread-b"));
        assert_eq!(of("ann", None).as_deref(), Some("turn-ann-thread-b"), "no chat in the address: the bot's newest turn");
        assert_eq!(of("ann", Some("thread-c")), None, "another bot's thread is never this bot's");
        assert_eq!(of("ann", Some("thread-x")), None, "a thread with no turn here asks nobody");
        drop(a);
        assert_eq!(of("ann", Some("thread-a")), None, "thread A's turn ended: nobody, never thread B");
        assert_eq!(chat_key(&turn("ann")), None, "no thread, channel or DM: no chat to name");
        let dm = SelfScope { origin: Some(super::super::continuity::TurnOrigin { direct_kwant_id: Some("ann".into()), ..Default::default() }), ..turn("ann") };
        assert_eq!(chat_key(&dm).as_deref(), Some("ann"));
    }

    /// A job (bot and chat) with a turn running keeps its page; the turn ending frees it.
    #[test]
    fn a_job_with_a_live_turn_is_known_until_the_turn_ends() {
        let hub = Arc::new(HumanStepHub::default());
        let a = hub.track_turn("team", turn_in("ann", "thread-a"));
        assert!(hub.has_turn_in("team", "ann", "thread-a"));
        assert!(!hub.has_turn_in("team", "ann", "thread-b"), "another chat of the same bot");
        assert!(!hub.has_turn_in("team", "bob", "thread-a"), "another bot");
        assert!(!hub.has_turn_in("other-team", "ann", "thread-a"), "another team's browser");
        drop(a);
        assert!(!hub.has_turn_in("team", "ann", "thread-a"));
        let stopped = tokio_util::sync::CancellationToken::new();
        stopped.cancel();
        let _s = hub.track_turn("team", SelfScope { cancel: Some(stopped), ..turn_in("ann", "thread-a") });
        assert!(!hub.has_turn_in("team", "ann", "thread-a"), "a stopped turn uses no page");
    }

    fn step(id: &str, kind: &str, target: Option<&str>, url: Option<&str>) -> HumanStep {
        HumanStep {
            id: id.into(),
            kwant_id: "k".into(),
            channel_id: None,
            direct_kwant_id: Some("k".into()),
            thread_id: None,
            turn_id: None,
            kind: kind.into(),
            reason: "Sign in".into(),
            url: url.map(String::from),
            sandbox_target: target.map(String::from),
            target: None,
            source: "bot".into(),
            status: "open".into(),
            message_id: None,
            created_at: chrono::Utc::now(),
            closed_at: None,
            page_key: None,
            fix_in: None,
            tools_server: None,
            tools_server_id: None,
            closed_reason: None,
        }
    }

    /// old-sign-in-ask-lets-go: every part of the rule, one at a time.
    #[test]
    fn only_an_old_sign_in_of_the_same_bot_nobody_is_busy_with_is_let_go() {
        let now = Utc::now();
        let aged = |kind: &str, minutes: i64| HumanStep { created_at: now - chrono::Duration::minutes(minutes), ..step("a", kind, Some("team"), None) };
        let old = aged("sign_in", LET_GO_AFTER_MINUTES);
        assert!(may_let_go(&old, "k", false, false, now));
        assert!(!may_let_go(&aged("sign_in", LET_GO_AFTER_MINUTES - 1), "k", false, false, now), "too recent");
        assert!(!may_let_go(&aged("sign_in", -60), "k", false, false, now), "a clock that was set back");
        assert!(!may_let_go(&old, "k", true, false, now), "a turn waits on it");
        assert!(!may_let_go(&old, "k", false, true, now), "the person is on the page");
        assert!(!may_let_go(&old, "someone-else", false, false, now), "another bot's ask");
        assert!(!may_let_go(&HumanStep { fix_in: Some("tools".into()), ..old.clone() }, "k", false, false, now), "a tools step");
        for kind in ["captcha", "two_factor", "other"] {
            assert!(!may_let_go(&aged(kind, 5000), "k", false, false, now), "{kind}");
        }
    }

    #[test]
    fn a_refusal_names_each_step_its_site_and_when_and_nothing_else() {
        let now = "2026-03-04T12:00:00Z".parse::<DateTime<Utc>>().unwrap();
        let at = |kind: &str, url: Option<&str>, minutes: i64| HumanStep { created_at: now - chrono::Duration::minutes(minutes), ..step("a", kind, Some("team"), url) };
        let sign_in = at("sign_in", Some("https://www.example.com/quiet/login"), 3 * 1440);
        assert_eq!(
            held_text(std::slice::from_ref(&sign_in), "k", now),
            "The browser is waiting on the person: a sign-in for example.com, asked 3 days ago (Mar 1, 12:00 UTC). \
             Done or Skip on that card frees the browser. Stop browser actions and end your turn with a short note on what you're waiting for; \
             you get a new turn when they answer."
        );
        assert_eq!(
            held_text(&[sign_in, at("other", None, 5)], "someone-else", now),
            "The browser is waiting on the person: a sign-in for example.com, asked 3 days ago (Mar 1, 12:00 UTC); \
             a step only they can do asked 5 minutes ago (Mar 4, 11:55 UTC). \
             Done or Skip on each card frees the browser. Stop browser actions and finish your turn without the browser."
        );
    }

    #[test]
    fn how_long_ago_reads_in_whole_units() {
        let now = Utc::now();
        for (minutes, want) in [
            (-5, "just now"), (0, "just now"), (1, "1 minute ago"), (59, "59 minutes ago"), (60, "1 hour ago"),
            (119, "1 hour ago"), (2879, "47 hours ago"), (2880, "2 days ago"), (4321, "3 days ago"),
        ] {
            assert_eq!(asked_ago(now - chrono::Duration::minutes(minutes), now), want, "{minutes}");
        }
    }

    #[test]
    fn the_note_says_nobody_pressed_done_and_sends_the_bot_to_look_first() {
        let now = Utc::now();
        let at = |url: Option<&str>, minutes: i64| HumanStep { created_at: now - chrono::Duration::minutes(minutes), ..step("a", "sign_in", Some("team"), url) };
        let first = at(Some("https://www.example.com/quiet/login"), 3 * 1440);
        assert_eq!(
            let_go_note(std::slice::from_ref(&first), now),
            "Note from kwnt: nobody pressed Done on your earlier sign-in ask (for example.com, asked 3 days ago), so kwnt closed it now that \
             you use the browser again. The sign-in may already be done: look at the page first, and ask again with request_human_step only if \
             it still asks you to sign in."
        );
        let two = let_go_note(&[first, at(None, 45)], now);
        assert!(two.contains("sign-in asks (for example.com, asked 3 days ago; asked 45 minutes ago), so kwnt closed them now"), "{two}");
    }

    /// Whose job a step's answer may carry on with, one part at a time.
    #[test]
    fn a_step_remembers_only_a_newer_job_of_its_own_bot_in_its_own_chat() {
        let s = HumanStep { turn_id: Some("older".into()), ..step("a", "sign_in", Some("team"), None) };
        let dm = || SelfScope { origin: Some(super::super::continuity::TurnOrigin { direct_kwant_id: Some("k".into()), ..Default::default() }), ..turn("k") };
        assert!(blocks_job_of(&s, &dm()));
        assert!(!blocks_job_of(&s, &SelfScope { guarded: true, ..dm() }), "a turn that asks about every call");
        assert!(!blocks_job_of(&s, &SelfScope { kwant_id: "someone-else".into(), ..dm() }), "another bot");
        assert!(!blocks_job_of(&s, &SelfScope { turn_id: Some("older".into()), ..dm() }), "the turn that asked");
        assert!(!blocks_job_of(&s, &turn_in("k", "thread")), "another chat of the bot");
        assert!(!blocks_job_of(&s, &turn("k")), "a turn with no chat");
        assert!(!blocks_job_of(&HumanStep { fix_in: Some("tools".into()), ..s.clone() }, &dm()), "a tools step holds no page");
        assert!(blocks_job_of(&HumanStep { thread_id: Some("thread".into()), ..s }, &turn_in("k", "thread")));
    }

    /// A job blocked again while kwnt carries on with it keeps its own words, not kwnt's around them.
    #[test]
    fn a_blocked_job_keeps_the_words_it_was_asked_in() {
        let job = |request: Option<&str>| BlockedJob { turn_id: "t".into(), request: request.map(String::from) };
        let news = "[The person did the browser step you asked for earlier]\nStep: Sign in";
        let prompt = with_blocked_job(news, &job(Some("publish part two\n\nwith the new cover")));
        assert!(prompt.starts_with(news) && prompt.ends_with("as it was asked:\npublish part two\n\nwith the new cover"), "{prompt}");
        assert_eq!(request_in(&prompt).as_deref(), Some("publish part two\n\nwith the new cover"));
        assert_eq!(request_in(" publish part two ").as_deref(), Some("publish part two"));
        assert_eq!(request_in(CONTINUE_PROMPT), None);
        assert_eq!(request_in("  "), None);
        assert!(with_blocked_job(news, &job(None)).ends_with("The newer job is the newest request in this chat."));
        let long = request_in(&"é".repeat(MAX_BLOCKED_REQUEST)).unwrap();
        assert!(long.ends_with("é…") && long.len() <= MAX_BLOCKED_REQUEST + '…'.len_utf8());
    }

    /// A bot back every half hour on a site that stays signed out: one push in 12 hours, and it
    /// isn't quiet for good.
    #[test]
    fn asks_let_go_one_after_another_push_once_in_12_hours() {
        let hub = HumanStepHub::default();
        let start = Utc::now();
        let mut pushed = Vec::new();
        for n in 0..=50 {
            let ask = step(&format!("s{n}"), "sign_in", Some("team"), None);
            let push = hub.ask_pushes("team", "example.com", &ask, start + chrono::Duration::minutes(30 * n));
            assert_eq!(hub.is_quiet(&ask.id), !push, "ask {n}");
            if push {
                pushed.push(n / 2);
            }
            hub.let_go(&ask.id);
        }
        assert_eq!(pushed, [0, 12, 24], "hours");
        assert_eq!(hub.last_asks.lock().unwrap().len(), 1);
    }

    /// Quiet only right after an ask that was let go, for the same site on the same page.
    #[test]
    fn only_a_sign_in_after_one_that_was_let_go_is_quiet() {
        let hub = HumanStepHub::default();
        let start = Utc::now();
        let ask = |id: &str, kind: &str, page: &str, site: &str, minutes: i64| {
            hub.ask_pushes(page, site, &step(id, kind, Some(page), None), start + chrono::Duration::minutes(minutes))
        };
        assert!(ask("a", "sign_in", "team", "example.com", 0));
        assert!(ask("b", "sign_in", "team", "example.com", 40), "the one before ended some other way (Done, Decline)");
        hub.let_go("a");
        assert!(ask("c", "sign_in", "team", "example.com", 80), "only the newest ask counts");
        hub.let_go("c");
        assert!(ask("d", "sign_in", "team", "example.org", 90), "another site");
        assert!(ask("e", "sign_in", "team#bot#chat", "example.com", 90), "another page");
        assert!(!ask("f", "sign_in", "team", "example.com", 120));
        assert!(hub.is_quiet("f") && !hub.is_quiet("e"));
        assert!(ask("g", "sign_in", "team", "example.com", 160), "f was answered: pushed again");
        hub.let_go("g");
        assert!(ask("h", "two_factor", "team", "example.com", 200), "a code always pushes");
        assert!(ask("i", "sign_in", "team", "example.com", 240), "and a sign-in after a code does");
        hub.let_go("i");
        assert!(ask("j", "sign_in", "team", "example.com", -600), "a clock that was set back");
    }

    /// `sign_in_asked_since` finds let-go asks by this ending.
    #[test]
    fn a_let_go_reason_keeps_its_ending_and_fits_whatever_the_name() {
        for name in ["Ben".to_string(), "é".repeat(400)] {
            let reason = let_go_reason(&name);
            assert!(reason.ends_with(LET_GO_ENDING), "{reason}");
            assert!(reason.chars().count() <= crate::db::human_steps::MAX_REASON_CHARS);
        }
    }

    /// signin-clears-siblings: only a browser sign-in for the same site in the same bot browser.
    #[test]
    fn a_sibling_sign_in_is_the_same_site_in_the_same_browser() {
        let rss = Some("https://rss.com/login");
        let done = step("d", "sign_in", Some("team"), Some("https://dashboard.rss.com/auth/sign-in/"));
        assert!(same_browser_sign_in(&done, &step("a", "sign_in", Some("team"), rss)));
        assert!(!same_browser_sign_in(&done, &done), "never itself");
        assert!(!same_browser_sign_in(&done, &step("b", "sign_in", Some("other-team"), rss)), "another browser");
        assert!(!same_browser_sign_in(&done, &step("c", "sign_in", None, rss)), "no browser");
        assert!(!same_browser_sign_in(&done, &step("e", "sign_in", Some("team"), Some("https://podbean.com/login"))), "another site");
        assert!(!same_browser_sign_in(&done, &step("f", "sign_in", Some("team"), None)), "no url");
        for kind in ["captcha", "two_factor", "other"] {
            assert!(!same_browser_sign_in(&done, &step("g", kind, Some("team"), rss)), "{kind}");
            assert!(!same_browser_sign_in(&step("h", kind, Some("team"), rss), &step("a", "sign_in", Some("team"), rss)), "Done on a {kind}");
        }
        let tools = HumanStep { fix_in: Some("tools".into()), ..step("i", "sign_in", Some("team"), rss) };
        assert!(!same_browser_sign_in(&done, &tools), "a tools step");
        assert_eq!(signed_in_reason("EpisodeLead"), "You signed in for EpisodeLead");
    }

    /// signin-page-gone-closes-ask: a page is past the sign-in only on the step's own site and with
    /// no password or code field left. Another site (Google's sign-in, say), a blank or error page,
    /// or the form still there never close the step.
    #[test]
    fn a_page_is_past_the_sign_in_only_on_its_site_with_no_wall() {
        let step = "https://rss.com/login";
        assert!(past_sign_in(step, "https://dashboard.rss.com/podcasts", None), "the site's own dashboard");
        assert!(past_sign_in(step, "https://rss.com/", None));
        assert!(!past_sign_in(step, "https://rss.com/login", Some("sign_in")), "the form is still there");
        assert!(!past_sign_in(step, "https://rss.com/verify", Some("two_factor")), "a code is still asked");
        assert!(!past_sign_in(step, "https://accounts.google.com/signin", None), "another site");
        assert!(!past_sign_in(step, "about:blank", None), "a blank page");
        assert!(!past_sign_in(step, "chrome-error://chromewebdata/", None), "an error page");
        assert!(!past_sign_in("not a url", "https://rss.com/", None));
        assert_eq!(page_gone_reason("Ben"), "The sign-in page is gone in Ben's browser");
        assert_eq!(page_gone_reason(&"x".repeat(400)).chars().count(), crate::db::human_steps::MAX_REASON_CHARS);
    }

    #[test]
    fn a_bots_own_ask_closes_by_itself_only_once_its_wall_was_seen() {
        assert!(may_close_when_gone("auto", false), "kwnt asked on a page that showed the wall");
        assert!(!may_close_when_gone("bot", false), "an email-first page has no password field: not signed in yet");
        assert!(may_close_when_gone("bot", true), "the wall was seen on its page, and is gone now");
        let hub = HumanStepHub::default();
        assert!(!hub.wall_seen("s1"));
        hub.saw_wall("s1");
        assert!(hub.wall_seen("s1") && !hub.wall_seen("s2"), "per step");
        hub.forget_wall("s1");
        assert!(!hub.wall_seen("s1"), "a closed step is forgotten");
    }

    #[test]
    fn a_sign_in_that_closed_by_itself_tells_the_bot_to_look_again() {
        let signed_in = outcome_text(Some(Outcome::ResolvedAuto), false);
        assert!(signed_in.contains("sign-in page is gone") && signed_in.contains("Look at the page again"), "{signed_in}");
        assert!(signed_in.contains("If it still asks you to sign in, ask again"), "{signed_in}");
        assert!(!signed_in.contains("human check"), "{signed_in}");
        assert!(outcome_text(Some(Outcome::ResolvedAuto), true).contains("human check"), "a CAPTCHA keeps its words");
    }

    #[test]
    fn the_agent_hears_each_outcome_plainly() {
        assert!(outcome_text(Some(Outcome::Done), false).contains("Look at the page"));
        let declined = outcome_text(Some(Outcome::Declined), false);
        assert!(declined.contains("declined") && declined.contains("Don't ask for it again in this turn unless the person brings it up"));
        let asked = outcome_text(Some(Outcome::AlreadyAsked), false);
        assert!(asked.contains("already asked") && asked.contains("Don't ask again") && asked.contains("end your turn"));
        assert_eq!(Outcome::AlreadyAsked.status(), "open", "the step stays open for the turn that waits on it");
        assert!(outcome_text(None, false).contains("end your turn"));
        assert!(outcome_text(Some(Outcome::ResolvedAuto), true).contains("continue"));
        let timed_out = outcome_text(Some(Outcome::TimedOut), true);
        assert!(timed_out.contains("skip this site") && timed_out.contains("another source"));
        assert!(outcome_text(None, true).contains("closes by itself"));
        assert_eq!(Outcome::ResolvedAuto.status(), "resolved_auto");
        assert_eq!(Outcome::TimedOut.status(), "timed_out");
        let message = outcome_text(Some(Outcome::Message), false);
        assert!(message.contains("sent a file") && message.contains("End this turn now") && message.contains("next turn"), "{message}");
        assert!(!message.contains("is done and"), "never says the step is done");
        assert_eq!(Outcome::Message.status(), "left_for_message");
    }

    /// The buttons `text` tells someone to press: the capitalised words after "press" or "after", as in
    /// "press Done or Skip" and "After Done, look".
    fn buttons_named(text: &str) -> Vec<&str> {
        let words: Vec<&str> = text.split_whitespace().collect();
        let name = |i: usize| words.get(i).map(|w| w.trim_matches(|c: char| !c.is_alphanumeric())).filter(|w| w.starts_with(char::is_uppercase));
        let mut named = Vec::new();
        for i in 0..words.len() {
            if ["press", "after"].contains(&words[i].to_lowercase().as_str()) {
                if let Some(first) = name(i + 1) {
                    named.push(first);
                    named.extend(name(i + 3).filter(|_| words[i + 2] == "or"));
                }
            }
        }
        named.sort_unstable();
        named.dedup();
        named
    }

    /// What the person and the bot read about a browser step names only the buttons its card has.
    #[test]
    fn step_texts_name_only_the_cards_buttons() {
        use crate::server::{connection_suggest::ComposioReady, continuity::browser_sign_in_rule, routes::HELD_FOR_PERSON};
        let card = include_str!("../../frontend/src/components/HumanStepCard.tsx");
        let labels = include_str!("../../frontend/src/humanSteps.ts");
        // Every kind's own label for the first button starts with Done ("Done, I'm signed in")
        let done: Vec<&str> = labels.split("done: '").skip(1).filter_map(|l| l.split([',', '\'']).next()).collect();
        assert!(done.len() >= 5 && done.iter().all(|d| *d == "Done"), "{done:?}");
        assert!(card.contains("{text.done}") && card.contains(": 'Skip'}"), "the card's buttons changed: change these texts too");
        let rules = [ComposioReady::Ready, ComposioReady::Off].map(browser_sign_in_rule);
        for text in [HELD_FOR_PERSON, DESCRIPTION, &rules[0], &rules[1]] {
            assert_eq!(buttons_named(text), ["Done", "Skip"], "{text}");
        }
        // The refusal to clear a step from Needs you names what the card does, not its buttons
        let refused = crate::server::waiting::refused_text("use_step_decline");
        assert_eq!(refused, "Do or skip the browser step instead, so the bot knows.");
    }
}
