//! 0.9.5 no-silent-stops: a browser step that failed because the VM browser was busy is retried
//! by kwnt itself, a bounded number of times, instead of the reply ending on it.
//!
//! The browser recovery work (#544) retries a busy browser for about 45 s inside each call; when
//! it still doesn't answer, the call fails with HTTP 503 and
//! `{"code": "BROWSER_BUSY", "retryable": true, "is_running": true}`. That is temporary, not a
//! give-up: when a reply ends with its last browser step failed that way, kwnt parks the turn and
//! runs it again after a cooldown, told to retry that same step ([`MAX_RETRIES`] times per
//! message, [`cooldown`] apart). After that the person is asked once (a stopped item).
//!
//! Matched on the `code` only, never on the wording, and only from what kwnt's own browser
//! handlers answered (`continuity::call_browser_tool`), never from the bot's text or tool output
//! it could echo. A step that may reach outside (a click on "Send", "Pay"…, see
//! [`super::restart_resume::outward`]) is never run again by itself: the person is asked.
//!
//! Turns nobody watches (a routine run, a hand-off) get the same bounds through [`unwatched`]: the
//! turn leaves its busy step in a [`Slot`] instead of parking a retry in a chat, its caller waits
//! the cooldown and runs it again, and when the retries run out (or the step looks outward) the
//! run fails the way it fails today: a routine run to the Inbox, a hand-off back to its lead. Nor is
//! it run again once the turn did something before that step ([`Exit::Acted`], by the rule of
//! [`super::run_again`]): the person checks that first. A turn that itself failed after an outward
//! step says so too ([`leave_outward`]), with its reason,
//! and isn't run again by itself either (not at a limit's reset, on another account or after a stall).
//!
//! A reply in a person's own chat that failed after an outward step ([`may_have_sent`]) isn't run
//! again by itself either (not at a limit's reset, on another account or after a stall), and its one
//! ask says to check the step first ([`ask_after_failure`]).
//!
//! The note on a busy step lives in memory, so for a step that may reach outside it is also saved
//! with the running reply ([`step_starts`], [`step_ended`]): a kwnt restart then treats it like a
//! step it cut off mid-call ([`super::restart_resume::cut_off_outward`]) and asks the person.
//!
//! A browser click may reach outside by what its control reads too ("Send newsletter"). A click by
//! number says nothing by its arguments, so the control is read from the page before the click
//! ([`Step::reads`]).
//!
//! Enter says nothing by its arguments either, so what has focus is read before it is pressed, and
//! so is Space, which presses a focused button ([`Step::lands_on`]).
//!
//! A click by words that don't say it sends ("newsletter") may still land on "Send newsletter", and
//! typing by number clicks its control first, so the control they hit is read the same way
//! ([`Step::hits`]).
//!
//! A step that may reach outside and whose answer got lost (a timeout, a dropped connection) is
//! kept like a busy one: nobody knows whether it went out. Only a later step the browser really
//! answered, with the page read after it, settles it. See [`Ended`] for every way a step ends.
//!
//! The question about a click says which one it means, when kwant knows what the control reads
//! ([`control_name`]), and questions about two different steps stay two ([`About::mark`]).

use crate::mcp::payment_floor::{submit_key, PageSignals, TargetSignals};
use crate::sandbox::{BrowserError, ClickTarget};
use axum::http::StatusCode;
use serde_json::Value;
use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// The `code` of a browser call that failed because the browser is there but overloaded: the
/// browser recovery's own (#544), so the two can't drift apart.
pub use crate::sandbox::service::BROWSER_BUSY_CODE;

/// How many times kwnt runs a reply again by itself after it ended on a busy browser step.
pub const MAX_RETRIES: u8 = 2;

/// Parked-turn reasons, one per retry, so the count survives a restart and a new message from
/// the person starts again from zero.
pub const REASON_1: &str = "browser_busy_1";
pub const REASON_2: &str = "browser_busy_2";

/// The header the retry's prompt starts with (stripped again if that retry ends busy too).
const PROMPT_HEAD: &str = "[kwnt: the browser was busy";

/// The request in a busy retry's [`prompt`]; `None` for any other prompt.
pub(super) fn request(prompt: &str) -> Option<&str> {
    prompt.strip_prefix(PROMPT_HEAD)?.split_once("]\n\n").map(|(_, request)| request)
}

/// Longest step arguments kept, in characters (as the restart record does).
const MAX_ARGS_CHARS: usize = 200;

/// Whether a browser handler's answer means "busy, retry the same step": its `code` is
/// [`BROWSER_BUSY_CODE`] (and it doesn't say `retryable: false`). The text is never looked at.
pub fn is_busy(body: &Value) -> bool {
    body.get("code").and_then(Value::as_str) == Some(BROWSER_BUSY_CODE) && body.get("retryable") != Some(&Value::Bool(false))
}

/// How a bot's browser step ended, told from the error's type, the answer's `code` and its status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// The browser answered: a result, or a refusal (the control is gone, a site rule that refused
    /// where the page led). Whatever was noted before is settled.
    Answered,
    /// The browser answered, but the page couldn't be read after it: this step isn't noted, and it
    /// says nothing about an earlier one that may reach outside, which stays noted.
    Unseen,
    /// The browser said it is busy: the step is noted, unless it is harmless and an earlier one
    /// that may reach outside is still open.
    Busy,
    /// The step was sent and its answer never came. One that may reach outside is noted like a
    /// busy one; any other isn't (so it isn't retried by itself), and settles nothing.
    Lost,
    /// The browser or its page went away under the step. One that may reach outside is noted like
    /// a busy one; any other counts as one that never ran.
    Gone,
    /// The step never got to the page (no page to be had, a person or an open sign-in holds the
    /// browser, the loop stop, a missing or unusable argument, an address a site rule blocks): an
    /// earlier step that may reach outside stays noted, a harmless one is forgotten.
    NeverRan,
}

impl Ended {
    /// A step the browser failed with `error`. An error while the control was still being looked
    /// for counts too: asking once too often is better than a second send.
    fn of(error: &BrowserError) -> Self {
        match error {
            BrowserError::PageGone => Ended::Gone,
            BrowserError::Timeout | BrowserError::Closed | BrowserError::Http(_) | BrowserError::Ws(_) => {
                match crate::sandbox::outage(error) {
                    crate::sandbox::Outage::Unreachable => Ended::Gone,
                    _ => Ended::Lost,
                }
            }
            BrowserError::HumanControl | BrowserError::HeldByPerson | BrowserError::NotInControl => Ended::NeverRan,
            // kwnt refused the address or the key itself, before anything was sent
            BrowserError::NotWebAddress(_) | BrowserError::UnsupportedKey(_) | BrowserError::SiteRuleBeforeOpening(_) => Ended::NeverRan,
            // Chrome's own error reply, or kwnt's reading of a reply that came
            BrowserError::Protocol(_)
            | BrowserError::Navigation(_)
            | BrowserError::StaleRef(_)
            | BrowserError::NotReplaced(_)
            | BrowserError::CheckCutShort(_)
            | BrowserError::SiteRule(_)
            | BrowserError::WorkspaceUnreachable(_) => Ended::Answered,
        }
    }

    /// A call the browser handlers refused with an HTTP status. Only `browser_open` can have
    /// started by then: every other tool gives 502 and 503 from before its step ran.
    pub(super) fn refused(tool: &str, status: StatusCode, body: &Value) -> Self {
        match status {
            _ if is_busy(body) => Ended::Busy,
            StatusCode::CONFLICT | StatusCode::SERVICE_UNAVAILABLE => Ended::NeverRan,
            StatusCode::BAD_GATEWAY if tool == super::continuity::BROWSER_OPEN => Ended::Gone,
            StatusCode::BAD_GATEWAY => Ended::NeverRan,
            // An address that isn't one for the browser (`BrowserError::NotWebAddress`)
            StatusCode::BAD_REQUEST if tool == super::continuity::BROWSER_OPEN => Ended::NeverRan,
            _ => Ended::Answered,
        }
    }
}

/// How the browser took one step, for a handler whose answer says it only in words. Nothing set:
/// it answered.
#[derive(Debug, Default)]
pub struct StepEnd(OnceLock<Ended>);

impl StepEnd {
    /// The step failed with `error`; gives the words for the answer.
    pub(super) fn failed(&self, error: BrowserError) -> String {
        let _ = self.0.set(Ended::of(&error));
        error.to_string()
    }

    /// A step refused with `error`, whose answer's status says how it ended ([`Ended::refused`]).
    /// Only what a status can't say is kept: that nothing was sent.
    pub(super) fn refused(&self, error: &BrowserError) {
        if Ended::of(error) == Ended::NeverRan {
            self.never_ran();
        }
    }

    pub(super) fn never_ran(&self) {
        let _ = self.0.set(Ended::NeverRan);
    }

    /// The page couldn't be read, by a read or after a step that worked.
    pub(super) fn unread(&self) {
        let _ = self.0.set(Ended::Unseen);
    }

    /// What was set, if anything.
    pub(super) fn told(&self) -> Option<Ended> {
        self.0.get().copied()
    }

    pub(super) fn ended(&self) -> Ended {
        self.told().unwrap_or(Ended::Answered)
    }
}

/// Which step the question means. Only in memory: `control` is a page's text and may hold anything.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct About {
    /// What the clicked control reads: the words the click goes by, or what the page says of its number.
    control: Option<String>,
    /// A hash of what makes the step this one: `control`, else the tool with all its arguments.
    hash: [u8; 32],
}

/// Never the page's text, nor the hash: a short typed text could be found from it.
impl std::fmt::Debug for About {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("About").field("control", &self.control.is_some()).finish_non_exhaustive()
    }
}

impl About {
    fn step(tool: &str, args: &Value) -> Self {
        match clicked(tool, args) {
            Some(ClickTarget::Text(text)) => Self::click(&text, &text),
            _ => Self { control: None, hash: hash("step", &[tool, &args.to_string()]) },
        }
    }

    /// A click on a control called `name`; `reads` is all the page says of it.
    fn click(name: &str, reads: &str) -> Self {
        Self { control: Some(name.to_string()), hash: hash("click", &[&words(reads)]) }
    }

    /// What the notice keeps to tell its step from another: the same step gives the same mark, and
    /// nobody can find a typed text from it by trying, not even a short one ([`keyed_mark`]). A mark
    /// that can't be made is like no other, so the question then stays beside any other.
    ///
    /// [`keyed_mark`]: crate::sandbox::credentials::keyed_mark
    fn mark(&self, data_dir: &std::path::Path) -> String {
        crate::sandbox::credentials::keyed_mark(data_dir, "a step to check", &self.hash)
            .unwrap_or_else(|| uuid::Uuid::new_v4().simple().to_string())
    }
}

fn hash(kind: &str, parts: &[&str]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(kind.as_bytes());
    for part in parts {
        h.update([0u8]);
        h.update(part.as_bytes());
    }
    h.finalize().into()
}

fn words(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The browser step that last failed busy in a turn.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Step {
    pub tool: String,
    pub args: String,
    /// A browser click on a control that says it sends
    /// ([`super::restart_resume::says_it_sends`]), typing that clicks one first, or an Enter that
    /// may send ([`key_sends`]): it may reach outside, whatever its arguments say. Only this yes
    /// or no is kept, never what the page wrote on the control.
    pub sends: bool,
    /// Not saved with the running reply, unlike the rest.
    pub about: About,
}

impl Step {
    pub(super) fn of(tool: &str, args: &Value) -> Self {
        let sends = matches!(clicked(tool, args), Some(ClickTarget::Text(text)) if super::restart_resume::says_it_sends(&text));
        Self { tool: tool.to_string(), args: args.to_string().chars().take(MAX_ARGS_CHARS).collect(), sends, about: About::step(tool, args) }
    }

    /// Names the control clicked by number by its `names` (`BrowserController::ref_label`), so the
    /// question can say which it was. The number alone doesn't: the next page numbers anew.
    pub(super) fn clicks_on(&mut self, names: Option<&str>) {
        if let Some((name, reads)) = names.and_then(control_names) {
            self.about = About::click(&name, &reads);
        }
    }

    /// Takes in what the control clicked by number ([`clicked_number`]) reads. One that can't be
    /// read may be sending: the person is asked if the click then gets no answer.
    pub(super) fn reads(&mut self, label: Option<&str>) {
        self.sends = label.is_none_or(|names| names.split(" / ").any(super::restart_resume::says_it_sends));
    }

    /// Takes in what the page showed right before a key that can send ([`sending_key`]). A page
    /// that can't be read may be sending, as for a click by number.
    pub(super) fn lands_on(&mut self, key: &str, page: Option<&PageSignals>) {
        self.sends = page.is_none_or(|page| key_sends(key, page));
    }

    /// Takes in the control a click by words or typing by number hits ([`hit_unsaid`]). Nothing
    /// there: nothing gets clicked. A page that can't be read may be sending, as for a click by
    /// number. What was found out before stays: this only adds.
    pub(super) fn hits(&mut self, typing: bool, page: Option<&PageSignals>) {
        self.sends |= page.is_none_or(|page| page.target.as_ref().is_some_and(|on| (!typing || typing_presses(on)) && names_send(on)));
    }

    fn is_outward(&self) -> bool {
        self.sends || super::restart_resume::outward(&self.tool, &self.args)
    }

    /// As it is saved with the running reply `turn_id` and its board task: a step the restart
    /// record says was cut off.
    fn record(&self, turn_id: &str) -> String {
        let step = super::restart_resume::Step {
            id: turn_id.to_string(),
            name: self.tool.clone(),
            args: self.args.clone(),
            read_only: false,
            done: false,
            sends: self.sends,
        };
        serde_json::to_string(&step).unwrap_or_default()
    }
}

/// What a `browser_act` click aims at.
fn clicked(tool: &str, args: &Value) -> Option<ClickTarget> {
    let click = tool == super::continuity::BROWSER_ACT && matches!(args["action"].as_str(), Some("click" | "click_text"));
    click.then(|| ClickTarget::from_args(args)).flatten()
}

/// The number of the control a `browser_act` click goes by, when it does: what that control reads
/// is only in the page.
pub(super) fn clicked_number(tool: &str, args: &Value) -> Option<u32> {
    match clicked(tool, args)? {
        ClickTarget::Ref(n) => Some(n),
        ClickTarget::Text(_) => None,
    }
}

/// What a `browser_act` clicks when only the page says whether that sends: a click by words that
/// don't say so themselves, or the control that typing by number clicks first. Not with `replace`,
/// which clicks nothing but text fields.
pub(super) fn hit_unsaid(tool: &str, args: &Value) -> Option<ClickTarget> {
    if let Some(on) = clicked(tool, args) {
        return Some(on).filter(|on| matches!(on, ClickTarget::Text(text) if !super::restart_resume::says_it_sends(text)));
    }
    let replaces = args["replace"] == true || args["replace"] == "true";
    let types = tool == super::continuity::BROWSER_ACT && args["action"] == "type" && !replaces;
    types.then(|| ClickTarget::from_args(&serde_json::json!({"ref": args["ref"]}))).flatten()
}

/// Whether typing by number presses `on` rather than putting the cursor in it: the payment check's
/// rule (`continuity::browser_act_check`).
fn typing_presses(on: &TargetSignals) -> bool {
    on.kind != "field" && (!on.takes_text || on.made_name && on.kind == "button")
}

/// Whether any name of a control says it sends.
fn names_send(on: &TargetSignals) -> bool {
    std::iter::once(&on.label).chain(&on.also_reads).any(|name| super::restart_resume::says_it_sends(name))
}

/// The key a `browser_act` presses, when it can send something: Enter or Space. Chrome takes a lone
/// line break typed into a one-line field for Enter; a line break in or after other text sends nothing.
pub(super) fn sending_key(tool: &str, args: &Value) -> Option<&'static str> {
    if tool != super::continuity::BROWSER_ACT {
        return None;
    }
    match args["action"].as_str()? {
        "key" => submit_key(args["key"].as_str()),
        "type" if crate::mcp::payment_floor::types_enter(args) => Some("Enter"),
        _ => None,
    }
}

/// Whether `key` (Enter or Space) may send something, by what has focus. On a button or a link it
/// is a click, so what that reads decides. Enter in a one-line field of a form presses the form's
/// button, so its name decides too. In any other text box or editor Enter may send, except where it
/// searches, filters or picks from a list. A name nobody can read may be a sending one.
fn key_sends(key: &str, page: &PageSignals) -> bool {
    let Some(on) = &page.target else { return false };
    let says = |name: &String| super::restart_resume::says_it_sends(name);
    let unreadable = |name: &String| !name.chars().any(char::is_alphanumeric);
    if !on.takes_text && (on.kind == "button" || on.kind == "link") {
        return unreadable(&on.label) || says(&on.label);
    }
    if key != "Enter" || on.enter_looks_up {
        return false;
    }
    match on.enter_presses.first() {
        Some(pressed) => unreadable(pressed) || on.enter_presses.iter().any(says),
        None => on.takes_text,
    }
}

/// The steps of each turn that were refused before they began, because the browser was too busy to
/// give a page, except those that may reach outside. Not one that began and then ended busy
/// ([`Ended::Busy`]): an address may have been opened by then. Until the turn ends ([`take`]).
fn not_taken() -> &'static Mutex<HashMap<String, Vec<Step>>> {
    static STEPS: OnceLock<Mutex<HashMap<String, Vec<Step>>>> = OnceLock::new();
    STEPS.get_or_init(Default::default)
}

/// Notes `step`, refused as busy before it began.
pub(super) fn note_not_taken(turn_id: &str, step: &Step) {
    if !turn_id.is_empty() && !step.is_outward() {
        not_taken().lock().unwrap_or_else(|e| e.into_inner()).entry(turn_id.to_string()).or_default().push(step.clone());
    }
}

/// What [`not_taken`] has for the turn, one entry for each call.
pub(super) fn never_happened(turn_id: &str) -> Vec<Step> {
    not_taken().lock().unwrap_or_else(|e| e.into_inner()).get(turn_id).cloned().unwrap_or_default()
}

fn busy_steps() -> &'static Mutex<HashMap<String, Step>> {
    static STEPS: OnceLock<Mutex<HashMap<String, Step>>> = OnceLock::new();
    STEPS.get_or_init(Default::default)
}

/// Steps that may reach outside and that the browser hasn't answered yet, by turn. Only read for a
/// turn that was stopped ([`leave_stopped`]): nobody waits for that answer any more.
fn running_sends() -> &'static Mutex<HashMap<String, Step>> {
    static SENDS: OnceLock<Mutex<HashMap<String, Step>>> = OnceLock::new();
    SENDS.get_or_init(Default::default)
}

/// Records how a turn's browser step ended. `busy`: it was refused before it began, and is kept as
/// the turn's last busy step. Anything else (the browser answered) clears that one, so only a turn
/// that *ended* on a busy step is retried.
pub fn note(turn_id: &str, tool: &str, args: &Value, busy: bool) {
    if turn_id.is_empty() {
        return;
    }
    let mut steps = busy_steps().lock().unwrap_or_else(|e| e.into_inner());
    if busy {
        note_not_taken(turn_id, &Step::of(tool, args));
        steps.insert(turn_id.to_string(), Step::of(tool, args));
    } else {
        steps.remove(turn_id);
    }
}

/// Called right before a turn's browser step runs: one that may reach outside is saved with the
/// running reply, so a restart in the middle of it knows. Any other step writes nothing. A save
/// that fails (a full disk) doesn't hold the step up.
pub(super) async fn step_starts(db: &crate::db::Database, turn_id: &str, step: &Step) {
    if !turn_id.is_empty() && step.is_outward() {
        running_sends().lock().unwrap_or_else(|e| e.into_inner()).insert(turn_id.to_string(), step.clone());
        save(db, turn_id, step).await;
    }
}

/// Notes how a turn's browser step ended, in memory and with the running reply. Only a step the
/// browser answered, with the page read after it, settles an earlier one that may have gone out:
/// until then that one stays noted and saved (put back if this one was saved over it), whatever
/// else busy, lost, unseen or refused comes after it. A later step that may itself have gone out takes its place.
pub(super) async fn step_ended(db: &crate::db::Database, turn_id: &str, step: &Step, ended: Ended) {
    if turn_id.is_empty() {
        return;
    }
    let (keep, settled) = settle(turn_id, step.clone(), ended);
    // After `settle`, so a Stop in between finds the step in one place or the other
    running_sends().lock().unwrap_or_else(|e| e.into_inner()).retain(|t, s| t != turn_id || *s != *step);
    if let Some(step) = keep {
        save(db, turn_id, &step).await;
    }
    for step in settled {
        forget(db, turn_id, &step).await;
    }
}

/// Decides what `step`'s end means for the turn's note and changes it, under one lock (two steps of
/// a turn can end at once). A step that may reach outside and got its own answer isn't noted, but
/// with the page unread ([`Ended::Unseen`]) it leaves an earlier open one. Returns the step to save with the running reply, and those to forget there.
fn settle(turn_id: &str, step: Step, ended: Ended) -> (Option<Step>, Vec<Step>) {
    let outward = step.is_outward();
    let mut steps = busy_steps().lock().unwrap_or_else(|e| e.into_inner());
    let open = steps.get(turn_id).filter(|s| s.is_outward()).cloned();
    match (ended, open) {
        (Ended::Busy | Ended::Lost | Ended::Gone, _) if outward => {
            steps.insert(turn_id.to_string(), step.clone());
            (Some(step), Vec::new())
        }
        (Ended::Busy | Ended::Lost | Ended::Gone | Ended::Unseen | Ended::NeverRan, Some(open)) => (outward.then_some(open), Vec::new()),
        (Ended::Busy, None) => {
            steps.insert(turn_id.to_string(), step);
            (None, Vec::new())
        }
        (_, open) => {
            steps.remove(turn_id);
            (None, open.into_iter().chain(outward.then_some(step)).collect())
        }
    }
}

/// Saves `step` with the running reply, and with the run of the board task the turn works on, if
/// any, whoever watches: however that run ends, the task then waits for the person
/// (`missions::autofix::may_have_sent`).
async fn save(db: &crate::db::Database, turn_id: &str, step: &Step) {
    let record = step.record(turn_id);
    if let Err(e) = db.set_running_browser_step(turn_id, &record).await {
        tracing::warn!(turn = turn_id, tool = %step.tool, "couldn't save a browser step with its running reply: {e}");
    }
    if let Err(e) = db.set_claim_browser_step(turn_id, &record).await {
        tracing::warn!(turn = turn_id, tool = %step.tool, "couldn't save a browser step with its board task: {e}");
    }
}

/// A step that can't be forgotten stays saved: a restart then asks once too often, never too little.
async fn forget(db: &crate::db::Database, turn_id: &str, step: &Step) {
    let record = step.record(turn_id);
    if let Err(e) = db.clear_running_browser_step(turn_id, &record).await {
        tracing::warn!(turn = turn_id, tool = %step.tool, "couldn't clear a browser step from its running reply: {e}");
    }
    if let Err(e) = db.clear_claim_browser_step(&record).await {
        tracing::warn!(turn = turn_id, tool = %step.tool, "couldn't clear a browser step from its board task: {e}");
    }
}

/// The step noted for the turn, left where it is.
#[cfg(test)]
fn noted(turn_id: &str) -> Option<Step> {
    busy_steps().lock().unwrap_or_else(|e| e.into_inner()).get(turn_id).cloned()
}

/// The turn's last browser step, if it failed busy and nothing answered after it. Forgets it.
pub fn take(turn_id: &str) -> Option<Step> {
    running_sends().lock().unwrap_or_else(|e| e.into_inner()).remove(turn_id);
    not_taken().lock().unwrap_or_else(|e| e.into_inner()).remove(turn_id);
    busy_steps().lock().unwrap_or_else(|e| e.into_inner()).remove(turn_id)
}

/// How long the `attempt`th retry (1-based) waits: 1 min, then 2 min.
pub fn cooldown(attempt: u8) -> Duration {
    Duration::from_secs(60 * u64::from(attempt.max(1)))
}

/// The parked reason for the `attempt`th retry.
pub fn reason(attempt: u8) -> &'static str {
    if attempt <= 1 { REASON_1 } else { REASON_2 }
}

/// How many busy retries a parked turn's reason stands for, if it is one.
pub fn retries_of(reason: &str) -> Option<u8> {
    match reason {
        REASON_1 => Some(1),
        REASON_2 => Some(2),
        _ => None,
    }
}

/// What happens to a reply that ended on a busy browser step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Exit {
    /// Run it again by itself: the `attempt`th retry, after `after`.
    Retry { attempt: u8, after: Duration },
    /// The retries are used up: ask the person once.
    Exhausted,
    /// The step may reach outside: never run again by itself, ask the person.
    Outward,
    /// The step only looks, but the turn did something before it: never run again by itself
    /// either. Only for a turn nobody watches ([`retry_loop`]); [`decide`] never says it.
    Acted,
}

impl Exit {
    /// Whether the person checks what may have gone out before anything runs again.
    pub fn check_first(&self) -> bool {
        matches!(self, Exit::Outward | Exit::Acted)
    }
}

/// The rule: retried by itself up to [`MAX_RETRIES`] times (`done` already happened for this
/// message), except a step that may reach outside.
pub fn decide(step: &Step, done: u8) -> Exit {
    if step.is_outward() {
        return Exit::Outward;
    }
    if done >= MAX_RETRIES {
        return Exit::Exhausted;
    }
    let attempt = done + 1;
    Exit::Retry { attempt, after: cooldown(attempt) }
}

fn step_line(step: &Step) -> String {
    if step.args.is_empty() || step.args == "{}" || step.args == "null" {
        format!("`{}`", step.tool)
    } else {
        format!("`{}` with {}", step.tool, step.args)
    }
}

/// The retry's prompt: the same step again, then the original request. A request that is
/// already a busy retry keeps only its original part.
pub fn prompt(step: &Step, original: &str) -> String {
    let original = request(original).unwrap_or(original);
    format!(
        "{PROMPT_HEAD} (overloaded, not gone) when you ran {step}, so that step didn't happen. \
         Run that same step again now, then carry on with the request below. If the browser is \
         still busy, say so in one line]\n\n{original}",
        step = step_line(step),
    )
}

/// The chat note when a retry is set. `at` is the time on the person's clock
/// (`profile_turn::clock_text`), written like the line about a usage limit. The bot's own prompt
/// names the tool ([`prompt`]), this doesn't.
pub fn retry_note(name: &str, attempt: u8, at: &str) -> String {
    format!("The browser is busy, so {name} tries that step again at {at} (try {attempt} of {MAX_RETRIES}).")
}

/// The chat line when a newer turn dropped the retry [`retry_note`] promised.
pub fn dropped_note(name: &str) -> String {
    format!("{name} went on with something newer here, so the busy browser step isn't tried again by itself. Ask {name} if you still need it.")
}

/// The one ask (chat note and Needs-you line) when kwnt doesn't retry by itself. For a step kwant
/// can name, see [`ask_about`].
pub fn ask_line(name: &str, exit: &Exit) -> String {
    ask_line_for(name, "browser step", exit)
}

/// [`ask_line`], which says which click it means when kwant knows what the control reads.
fn ask_about(name: &str, step: &Step, exit: &Exit) -> String {
    match step.about.control.as_deref().and_then(control_name) {
        Some(control) => ask_line_for(name, &format!("click on \"{control}\""), exit),
        None => ask_line(name, exit),
    }
}

fn ask_line_for(name: &str, what: &str, exit: &Exit) -> String {
    match exit {
        Exit::Outward => format!(
            "{name}'s {what} failed because the browser was busy, and it may reach outside (a send, a post, a payment), \
             so kwant won't run it again by itself. Check whether it went through, then tell {name} in the chat whether to do it again."
        ),
        _ => format!(
            "{name} couldn't finish: the browser stayed busy after {MAX_RETRIES} automatic retries. Retry in the chat sends your message again."
        ),
    }
}

/// A control's name and all it reads, from its names joined with " / " (`REF_LABEL_JS`). The first
/// one is what the bot's list calls it; the others are mostly the same again. `None` without a
/// letter or a digit in it (an icon): that names nothing.
fn control_names(joined: &str) -> Option<(String, String)> {
    let parts: Vec<&str> = joined.split(" / ").map(str::trim).collect();
    // "Buy / Sell / Buy / Sell": a name with the separator in it
    let first = (1..=parts.len() / 2).find(|&n| parts[..n] == parts[n..2 * n]).unwrap_or(1);
    let name = parts[..first].join(" / ");
    let mut seen: Vec<&str> = Vec::new();
    for part in parts {
        if !part.is_empty() && !seen.contains(&part) {
            seen.push(part);
        }
    }
    name.chars().any(char::is_alphanumeric).then(|| (name, seen.join(" / ")))
}

/// Longest name of a control in the question, in characters.
const MAX_CONTROL_CHARS: usize = 40;

/// What a control reads, as the question may quote it: one short line, with keys and passwords
/// masked like in anything a tool returns. It comes from a page, so nothing is left in it that could
/// close the quote, end a sentence (the row looks for "Check whether" after one) or format the
/// chat's line. kwant's own mark at the end of a field's name isn't quoted: the page doesn't show
/// it. `None` when no word is left.
fn control_name(reads: &str) -> Option<String> {
    const MASKED: &str = "[redacted]";
    const FIELD_MARK: &str = " (field)";
    let visible: String = crate::mail::safety::clean_text(reads).chars().filter(|c| !crate::drivers::is_format_char(*c)).collect();
    let line = words(&visible);
    let shown = line.strip_suffix(FIELD_MARK).unwrap_or(&line);
    let masked = super::away::mask_words(&super::watchdog::mask(shown));
    let parts: Vec<String> = masked.split(MASKED).map(plain).collect();
    let named = parts.iter().any(|p| p.chars().any(char::is_alphanumeric));
    named.then(|| super::questions::clip_at_word(&parts.join(&format!(" {MASKED} ")), MAX_CONTROL_CHARS))
}

/// Letters, digits and the few signs a button's name needs ("Pay $12.50 & ship"); double quotes
/// become single ones, and a sign that ends a sentence or starts a link stays only between digits.
fn plain(text: &str) -> String {
    let c: Vec<char> = text.chars().collect();
    let digit = |i: usize| c.get(i).is_some_and(char::is_ascii_digit);
    let shown = |(i, &ch): (usize, &char)| match ch {
        '"' | '“' | '”' | '„' | '‟' | '«' | '»' | '″' | '＂' | '〝' | '〞' | '❝' | '❞' => '\'',
        '.' | ',' | ':' | '/' if i > 0 && digit(i - 1) && digit(i + 1) => ch,
        '$' if digit(i + 1) || i > 0 && digit(i - 1) => ch,
        _ if ch.is_alphanumeric() || "'&+-%()".contains(ch) => ch,
        _ if !ch.is_ascii() && !ch.is_whitespace() && !ch.is_control() && !"…‥。．｡！？".contains(ch) => ch,
        _ => ' ',
    };
    words(&c.iter().enumerate().map(shown).collect::<String>())
}

/// Called when a reply in a person's own chat ended with its last browser step failed busy:
/// parks a retry of it, or asks the person once (see [`decide`]). `done` is how many busy
/// retries this message already had. `may_retry` is false for a turn with approval options of its
/// own: the parked row doesn't keep them, so its reply stands as it is, as does any in an outside
/// person's thread. `marks`: what the row keeps of the turn (`TurnOpts::marks`).
pub(super) async fn after_turn(
    scope: &super::routes::TurnScope,
    kwant: &crate::db::models::Kwant,
    original: &str,
    step: &Step,
    done: u8,
    may_retry: bool,
    marks: i64,
) {
    let state = &scope.state;
    let exit = decide(step, done);
    if let Exit::Retry { attempt, after } = &exit {
        if !may_retry || super::outsider_turns::is_outsiders_thread(state, scope.thread_id.as_deref()).await {
            tracing::info!(kwant = %kwant.id, tool = %step.tool, "the browser was busy: this reply isn't run again by itself");
            return;
        }
        let at = chrono::Utc::now() + chrono::Duration::from_std(*after).unwrap_or_else(|_| chrono::Duration::seconds(60));
        let parked = state
            .db
            .park_marked(marks, &crate::db::parked::NewParkedTurn {
                kwant_id: kwant.id.clone(),
                channel_id: scope.channel_id.clone(),
                direct_kwant_id: scope.kwant_id.clone(),
                thread_id: scope.thread_id.clone(),
                delegation_id: None,
                depth: scope.delegation_depth,
                prompt: prompt(step, original),
                retry_at: at,
                reason: reason(*attempt),
            })
            .await;
        match parked {
            Ok(Some(_)) => {
                // A continuation that gets through drops this retry, but not once it is due: a longer
                // one would be followed by the retry, so there is none
                state.turns.mark_followed_up(&scope.job_id, &kwant.id);
                let clock = super::profile_turn::clock_text(state, at).await;
                let note = scope.message("system", "kwnt", retry_note(&kwant.name, *attempt, &clock));
                scope.save(&note, Some(serde_json::json!({"kind": "browser_busy_retry", "attempt": attempt}))).await;
                tracing::info!(kwant = %kwant.id, attempt, tool = %step.tool, "the browser was busy: retrying the step by itself");
                state.scheduler_wake.notify_one();
            }
            // Another retry already waits in this chat (a hand-off's: this reply dropped any other).
            // It has its own prompt, so this reply isn't marked as followed up
            Ok(None) => {}
            Err(e) => tracing::warn!(kwant = %kwant.id, "couldn't park a busy-browser retry: {e}"),
        }
        return;
    }
    // This reply is about to finish, which closes what stopped in its chat before: not this
    if let Some(item) = ask_person(scope, kwant, step, &exit).await {
        state.turns.keep_ask(&scope.job_id, &kwant.id, &item.id);
    }
}

/// A turn of `kwant` got through and dropped what waited in its chat. For a busy retry, which the
/// chat was promised, it says so once, and the job's reply may be continued again. For a usage
/// limit's, see [`super::parked::after_drop`], also for `prompt` and `older`.
pub(super) async fn after_drop(
    scope: &super::routes::TurnScope,
    kwant: &crate::db::models::Kwant,
    dropped: &[crate::db::parked::ParkedTurn],
    prompt: &str,
    older: bool,
) {
    let Some(p) = dropped.iter().find(|p| retries_of(&p.reason).is_some()) else {
        return super::parked::after_drop(scope, kwant, dropped, prompt, older).await;
    };
    scope.state.turns.retry_dropped(&scope.job_id, &kwant.id);
    if older && super::parked::answers_it(prompt, &p.prompt) {
        return;
    }
    let text = if older { super::parked::went_back_note(&kwant.name) } else { dropped_note(&kwant.name) };
    let note = scope.message("system", "kwnt", text);
    scope.save(&note, Some(serde_json::json!({"kind": "browser_busy_dropped"}))).await;
    tracing::info!(kwant = %kwant.id, older, "another turn dropped the busy browser step's retry");
}

/// The `kind` in the meta of the note that asks the person to check a step.
pub(super) const STOPPED_NOTE: &str = "browser_busy_stopped";

/// The note and the one Needs-you ask for a busy step that isn't run again by itself. Below the
/// person's own chat (a lead working on a hand-off) only the note: it's in the thread that turn
/// answers in, for whoever reads it there, as its failures are.
async fn ask_person(
    scope: &super::routes::TurnScope,
    kwant: &crate::db::models::Kwant,
    step: &Step,
    exit: &Exit,
) -> Option<crate::db::waiting::WaitingItem> {
    let state = &scope.state;
    state.turns.mark_asked_to_check(&scope.job_id, &kwant.id);
    let line = ask_about(&kwant.name, step, exit);
    let note = scope.message("system", "kwnt", line.clone());
    // `tool` and `step` aren't shown: they keep questions about two different steps apart
    // (`Database::add_stopped`). Never the step's arguments: they can hold typed text
    let mut meta = serde_json::json!({"kind": STOPPED_NOTE, "outward": *exit == Exit::Outward, "tool": step.tool});
    if *exit == Exit::Outward {
        meta["step"] = step.about.mark(&state.config.data_dir).into();
    }
    let saved = scope.save(&note, Some(meta)).await;
    if scope.delegation_depth > 0 {
        return None;
    }
    let place = super::stopped::Place::of_turn(scope, &kwant.id);
    super::stopped::ask(state, &place, saved.as_ref().map(|m| m.id.as_str()), &line, super::stopped::Resume::ResendMessage).await
}

/// Where a turn nobody watches (a routine run, a hand-off) leaves the busy browser step it ended
/// on, for its caller to retry (see [`unwatched`]), instead of parking a retry in a chat. Its one
/// continuation shares it, so what either did counts.
#[derive(Debug, Clone, Default)]
pub struct Slot(Arc<Mutex<Left>>);

#[derive(Debug, Default)]
struct Left {
    step: Option<Step>,
    acted: bool,
}

impl Slot {
    fn left(&self) -> std::sync::MutexGuard<'_, Left> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn put(&self, step: Step) {
        self.left().step = Some(step);
    }

    /// Notes that the turn did something, apart from steps the browser was too busy to take.
    pub fn note_acted(&self) {
        self.left().acted = true;
    }

    /// The step a turn ended on, if it ended busy. Forgets it.
    pub fn take(&self) -> Option<Step> {
        self.left().step.take()
    }

    /// Whether a step is left here, without forgetting it.
    pub fn is_left(&self) -> bool {
        self.left().step.is_some()
    }

    /// Whether the step left here may have gone out, without forgetting it.
    pub(super) fn may_have_sent(&self) -> bool {
        self.left().step.as_ref().is_some_and(may_reach_outside)
    }
}

/// For a turn that failed (its engine, its model or a usage limit; one that was stopped goes by
/// [`leave_stopped`], and only for a routine's run):
/// leaves its last busy step in `slot` only when that step may reach outside, since the send may
/// have gone out. After any other busy step the failure is reported as it is.
pub(super) fn leave_outward(turn_id: &str, slot: &Slot) {
    if let Some(step) = take_outward(turn_id) {
        slot.put(step);
    }
}

/// [`leave_outward`] for a routine run's turn that was stopped, by the person or a bot: a step that
/// may reach outside and was still running then counts too, since its answer never came.
pub(super) fn leave_stopped(turn_id: &str, slot: &Slot) {
    let running = running_sends().lock().unwrap_or_else(|e| e.into_inner()).get(turn_id).cloned();
    // `take_outward` in any case: nothing stays noted for the ended turn
    if let Some(step) = take_outward(turn_id).or(running) {
        slot.put(step);
    }
}

/// The turn's last busy step, if it may reach outside. Forgets the step either way.
fn take_outward(turn_id: &str) -> Option<Step> {
    take(turn_id).filter(may_reach_outside)
}

/// Whether a busy `step` may reach outside, so it's never run again by itself.
pub(super) fn may_reach_outside(step: &Step) -> bool {
    decide(step, 0) == Exit::Outward
}

/// Whether the turn's last browser step failed busy and may reach outside, so the send may have
/// gone out. Doesn't forget the step.
pub(super) fn may_have_sent(turn_id: &str) -> bool {
    let steps = busy_steps().lock().unwrap_or_else(|e| e.into_inner());
    steps.get(turn_id).is_some_and(may_reach_outside)
}

/// For a reply that failed (never one the person stopped): after a busy step that may reach
/// outside, the one ask is to check it first ([`ask_line`]). The failure's own message, with its
/// reason and Retry, is already in the chat. After any other step: nothing. The ask stays when the
/// same work still posts a reply of this bot (the held one, a discussion's summary).
pub(super) async fn ask_after_failure(scope: &super::routes::TurnScope, kwant: &crate::db::models::Kwant, turn_id: &str) {
    if let Some(step) = take_outward(turn_id) {
        if let Some(item) = ask_person(scope, kwant, &step, &Exit::Outward).await {
            scope.state.turns.keep_ask(&scope.job_id, &kwant.id, &item.id);
        }
    }
}

/// How [`unwatched_failure`]'s two errors start. AutoFix tells them apart from any other failed
/// turn by these ([`gave_up`]), so the wording lives here once.
const STAYED_BUSY: &str = "the browser stayed busy after ";
const BUSY_OUTWARD: &str = "the browser was busy at `";
const OUTWARD_TAIL: &str = "a step that may reach outside";
/// How the outward one ends; the failed turn's own reason, if any, follows it ([`outward_reason`]).
const OUTWARD_END: &str = "Check whether it went through before running it again";

/// Why an unwatched run failed when kwnt didn't (or no longer) retry its busy step: the run's
/// error, which goes where a failed run goes today (a routine's Inbox item, a hand-off's lead).
pub fn unwatched_failure(step: &Step, exit: &Exit) -> String {
    match exit {
        Exit::Outward => format!(
            "{BUSY_OUTWARD}{tool}`, {OUTWARD_TAIL} (a send, a post, a payment), so it wasn't run again \
             by itself. {OUTWARD_END}",
            tool = step.tool,
        ),
        Exit::Acted => super::run_again::check_first(Some(&format!("{BUSY_OUTWARD}{}`", step.tool))),
        _ => format!("{STAYED_BUSY}{MAX_RETRIES} automatic retries of `{tool}`", tool = step.tool),
    }
}

/// [`unwatched_failure`] for a step a board task's run left open, as [`save`] kept it.
pub(super) fn saved_failure(record: &str) -> String {
    let saved = serde_json::from_str::<super::restart_resume::Step>(record);
    let (tool, args, sends) = saved.map_or_else(|_| ("browser_act".into(), String::new(), false), |s| (s.name, s.args, s.sends));
    unwatched_failure(&Step { tool, args, sends, ..Default::default() }, &Exit::Outward)
}

/// The error of a routine run that was stopped, when `error` says its last step may have gone out
/// ([`gave_up`]): that same sentence, with `why` (whose Stop it was) as the reason.
pub(super) fn stopped_failure(error: &str, why: &str) -> Option<String> {
    let (check, _) = error.split_once(OUTWARD_END).filter(|_| gave_up(error) == Some(Exit::Outward))?;
    Some(format!("{check}{OUTWARD_END}: {why}"))
}

/// Whether a failed run's error (any case, possibly inside a longer one) is kwnt's own give-up on
/// a busy browser step ([`unwatched_failure`]): `Some(Exit::Exhausted)` when its retries ran out,
/// `Some(Exit::Outward)` when the step may reach outside and wasn't retried, `Some(Exit::Acted)` when
/// an earlier step may have done something. Running the whole
/// task again would only wait the same minutes again (or repeat a send), so AutoFix doesn't.
pub fn gave_up(error: &str) -> Option<Exit> {
    let t = error.to_lowercase();
    if t.contains(STAYED_BUSY) {
        Some(Exit::Exhausted)
    } else if t.contains(BUSY_OUTWARD) && t.contains(OUTWARD_TAIL) {
        Some(Exit::Outward)
    } else if t.contains(BUSY_OUTWARD) && t.contains(&super::run_again::CHECK_FIRST.to_lowercase()) {
        Some(Exit::Acted)
    } else {
        None
    }
}

/// Why the turn itself failed, in an [`Exit::Outward`] error ([`gave_up`]): what [`retry_loop`]
/// put after [`unwatched_failure`]'s sentence. `None` when that sentence is all there is.
pub fn outward_reason(error: &str) -> Option<&str> {
    let (_, rest) = error.split_once(OUTWARD_END)?;
    let why = rest.trim_start_matches(':').trim();
    (!why.is_empty()).then_some(why)
}

/// Test-only: chats (by channel id) whose unwatched retries wait this long instead of
/// [`cooldown`], so an end-to-end test can run the retries out without 3 minutes of waits. Empty
/// in a real run.
fn quick_chats() -> &'static Mutex<HashMap<String, Duration>> {
    static CHATS: OnceLock<Mutex<HashMap<String, Duration>>> = OnceLock::new();
    CHATS.get_or_init(Default::default)
}

/// Test-only: [`unwatched`] retries in channel `channel_id` wait `wait` instead of [`cooldown`].
#[doc(hidden)]
pub fn quick_cooldown_in(channel_id: &str, wait: Duration) {
    quick_chats().lock().unwrap_or_else(|e| e.into_inner()).insert(channel_id.to_string(), wait);
}

/// The bounded retry for a turn nobody watches. `run` runs the turn with a prompt and the
/// [`Slot`] it leaves a busy end in; `wait` says the retry in its chat, waits the cooldown and
/// answers `false` if the run was stopped meanwhile. A turn that ended on a busy step runs again
/// (the `attempt`th retry, told to retry that step) up to [`MAX_RETRIES`] times; then, or at once
/// for an outward step or a turn that did something before it ([`Slot::note_acted`]), it fails with
/// [`unwatched_failure`]. A turn that failed after an outward
/// step ([`leave_outward`]) fails with that same sentence and then its own reason, so whoever reads
/// it checks the send first and AutoFix ([`gave_up`]) doesn't run it again. Any other turn that
/// failed, or didn't end busy, is returned as it is.
pub async fn retry_loop<R, RF, W, WF>(original: &str, mut run: R, mut wait: W) -> Result<String, String>
where
    R: FnMut(String, Slot) -> RF,
    RF: Future<Output = Result<String, String>>,
    W: FnMut(Step, u8, Duration) -> WF,
    WF: Future<Output = bool>,
{
    let mut done = 0u8;
    let mut next = original.to_string();
    loop {
        let slot = Slot::default();
        let outcome = run(next, slot.clone()).await;
        let step = slot.take();
        let Some(step) = step else {
            return outcome;
        };
        let exit = match decide(&step, done) {
            Exit::Outward => Exit::Outward,
            _ if slot.left().acted => Exit::Acted,
            exit => exit,
        };
        if let Err(why) = outcome {
            return Err(match exit {
                Exit::Outward => format!("{}: {why}", unwatched_failure(&step, &exit)),
                _ => why,
            });
        }
        match exit {
            Exit::Retry { attempt, after } => {
                if !wait(step.clone(), attempt, after).await {
                    return Err("stopped".into());
                }
                done = attempt;
                next = prompt(&step, original);
            }
            exit => return Err(unwatched_failure(&step, &exit)),
        }
    }
}

/// [`retry_loop`] for a turn in `scope` (a routine run's chat, a hand-off's thread): each retry is
/// said there in one line, and the wait ends early, as stopped, when the run is stopped.
pub(super) async fn unwatched<R, RF>(scope: &super::routes::TurnScope, name: &str, original: &str, run: R) -> Result<String, String>
where
    R: FnMut(String, Slot) -> RF,
    RF: Future<Output = Result<String, String>>,
{
    retry_loop(original, run, |step, attempt, after| async move {
        let quick = scope.channel_id.as_deref().and_then(|c| quick_chats().lock().unwrap_or_else(|e| e.into_inner()).get(c).copied());
        let after = quick.unwrap_or(after);
        let at = chrono::Utc::now() + chrono::Duration::from_std(after).unwrap_or_else(|_| chrono::Duration::seconds(60));
        let clock = super::profile_turn::clock_text(&scope.state, at).await;
        let note = scope.message("system", "kwnt", retry_note(name, attempt, &clock));
        scope.save(&note, Some(serde_json::json!({"kind": "browser_busy_retry", "attempt": attempt}))).await;
        tracing::info!(bot = name, attempt, tool = %step.tool, "the browser was busy in an unwatched run: retrying the step by itself");
        tokio::select! {
            _ = tokio::time::sleep(after) => !scope.cancel_token.is_cancelled(),
            _ = scope.cancel_token.cancelled() => false,
        }
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn act(args: Value) -> Step {
        Step::of("browser_act", &args)
    }

    async fn step_starts(db: &crate::db::Database, turn_id: &str, tool: &str, args: &Value) {
        super::step_starts(db, turn_id, &Step::of(tool, args)).await;
    }

    async fn step_ended(db: &crate::db::Database, turn_id: &str, tool: &str, args: &Value, ended: Ended) {
        super::step_ended(db, turn_id, &Step::of(tool, args), ended).await;
    }

    #[test]
    fn a_click_by_words_may_send_when_a_sending_word_stands_whole_in_them() {
        for text in ["Send newsletter", "Post reply", "Submit the form"] {
            assert_eq!(decide(&act(json!({"action": "click", "text": text})), 0), Exit::Outward, "{text}");
        }
        for text in ["Posts", "Sender", "Next page"] {
            assert!(matches!(decide(&act(json!({"action": "click", "text": text})), 0), Exit::Retry { .. }), "{text}");
        }
    }

    #[test]
    fn a_click_by_number_goes_by_what_the_control_reads() {
        let by_number = json!({"action": "click", "ref": 3});
        let mut step = act(by_number.clone());
        step.reads(Some("Next page"));
        assert!(matches!(decide(&step, 0), Exit::Retry { .. }));
        for label in [Some("Send"), Some("Check out / Check out / Basket"), Some("Go / Go / Submit order"), None] {
            step.reads(label);
            assert_eq!(decide(&step, 0), Exit::Outward, "{label:?}");
        }
        assert_eq!(step.args, by_number.to_string(), "the label isn't kept");
        for (args, number) in [
            (by_number, Some(3)),
            (json!({"action": "click_text", "text": "[4] button \"Send\""}), Some(4)),
            (json!({"action": "click", "text": "Send"}), None),
            (json!({"action": "type", "ref": 3, "text": "hi"}), None),
        ] {
            assert_eq!(clicked_number("browser_act", &args), number, "{args}");
        }
    }

    /// A page where the control a step hits is `target`.
    fn hitting(target: Value) -> PageSignals {
        serde_json::from_value(json!({"target": target})).unwrap()
    }

    #[test]
    fn a_click_by_other_words_goes_by_the_control_it_hits() {
        let by_words = json!({"action": "click", "text": "newsletter"});
        let page = |label: &str| hitting(json!({"kind": "other", "label": label}));
        let read_out = hitting(json!({"kind": "button", "label": "Go", "also_reads": ["Go", "Submit order"]}));
        for (page, asks) in [
            (Some(page("Send newsletter")), true),
            (Some(read_out), true),
            (Some(page("Open newsletter")), false),
            (Some(PageSignals::default()), false), // nothing there: nothing is clicked
            (None, true),
        ] {
            let mut step = act(by_words.clone());
            step.hits(false, page.as_ref());
            assert_eq!(decide(&step, 0) == Exit::Outward, asks, "{page:?}");
            assert_eq!(step.args, by_words.to_string(), "nothing of the page is kept");
        }
        let mut step = act(json!({"action": "click", "text": "Send"}));
        step.hits(false, Some(&page("Next page")));
        assert_eq!(decide(&step, 0), Exit::Outward, "its own words say it sends");
    }

    #[test]
    fn typing_by_number_sends_only_when_it_presses_a_sending_control() {
        for (what, on, asks) in [
            ("a sending button", json!({"kind": "button", "label": "Send"}), true),
            ("another button", json!({"kind": "button", "label": "Next page"}), false),
            ("a field", json!({"kind": "field", "label": "Reply (field)", "takes_text": true}), false),
            ("a checkbox", json!({"kind": "field", "label": "Send me news (checkbox)"}), false),
            ("an editor", json!({"kind": "other", "label": "Post a reply", "takes_text": true}), false),
            ("a box named by the words next to it", json!({"kind": "button", "label": "Post", "takes_text": true, "made_name": true}), true),
        ] {
            let mut step = act(json!({"action": "type", "ref": 3, "text": "hi"}));
            step.hits(true, Some(&hitting(on)));
            assert_eq!(decide(&step, 0) == Exit::Outward, asks, "{what}");
        }
    }

    #[test]
    fn the_page_is_asked_only_where_the_step_does_not_say_what_it_clicks() {
        for (args, on) in [
            (json!({"action": "click", "text": "newsletter"}), Some(ClickTarget::Text("newsletter".into()))),
            (json!({"action": "click_text", "text": "Next page"}), Some(ClickTarget::Text("Next page".into()))),
            (json!({"action": "type", "ref": 3, "text": "hi"}), Some(ClickTarget::Ref(3))),
            (json!({"action": "type", "ref": 3, "text": "\n"}), Some(ClickTarget::Ref(3))),
            (json!({"action": "click", "text": "Send newsletter"}), None), // says so itself
            (json!({"action": "click", "ref": 3}), None),                  // read by its number
            (json!({"action": "type", "ref": 3, "text": "hi", "replace": true}), None),
            (json!({"action": "type", "ref": 3, "text": "hi", "replace": "true"}), None),
            (json!({"action": "type", "text": "hi"}), None),
            (json!({"action": "scroll", "ref": 3}), None),
        ] {
            assert_eq!(hit_unsaid("browser_act", &args), on, "{args}");
        }
        assert_eq!(hit_unsaid("browser_open", &json!({"action": "click", "text": "newsletter"})), None);
    }

    /// What has focus: a text box unless `kind` says otherwise.
    fn focus(kind: &str, label: &str, looks_up: bool, presses: &[&str]) -> PageSignals {
        let on = json!({"kind": kind, "label": label, "takes_text": kind == "field", "enter_looks_up": looks_up, "enter_presses": presses});
        serde_json::from_value(json!({"target": on})).unwrap()
    }

    #[test]
    fn enter_may_send_by_what_has_focus_and_space_only_on_a_button_or_link() {
        // what has focus, whether Enter may send, whether Space may
        for (what, on, enter, space) in [
            ("a sending button", focus("button", "Send", false, &[]), true, true),
            ("a sending link", focus("link", "Post reply", false, &[]), true, true),
            ("another button", focus("button", "Next page", false, &["Send"]), false, false),
            ("a button without a name", focus("button", "", false, &[]), true, true),
            ("a button that is only a sign", focus("button", "\u{27a4}", false, &[]), true, true),
            ("a message box", focus("field", "Message", false, &[]), true, false),
            ("a one-line field whose button sends", focus("field", "Subject", false, &["Attach", "Send"]), true, false),
            ("a one-line field whose button has no name", focus("field", "Reply", false, &[""]), true, false),
            ("a sign-in field", focus("field", "Password", false, &["Sign in"]), false, false),
            ("a search field", focus("field", "Search", true, &[]), false, false),
            ("a search field in a form that also sends", focus("field", "Search", true, &["Send"]), false, false),
            ("a checkbox", focus("other", "Remember me", false, &[]), false, false),
            ("another site's frame", focus("other", "", false, &[""]), true, false),
            ("nothing", PageSignals::default(), false, false),
        ] {
            assert_eq!(key_sends("Enter", &on), enter, "Enter on {what}");
            assert_eq!(key_sends("Space", &on), space, "Space on {what}");
        }
    }

    #[test]
    fn a_key_goes_by_what_has_focus_and_a_page_nobody_could_read_may_be_sending() {
        let enter = json!({"action": "key", "key": "Enter"});
        let mut step = act(enter.clone());
        assert!(matches!(decide(&step, 0), Exit::Retry { .. }), "its arguments say nothing");
        for (page, asks) in [(Some(focus("field", "Message", false, &[])), true), (Some(focus("field", "Search", true, &[])), false), (None, true)] {
            step.lands_on("Enter", page.as_ref());
            assert_eq!(decide(&step, 0) == Exit::Outward, asks, "{page:?}");
        }
        assert_eq!(step.args, enter.to_string(), "nothing of the page is kept");
    }

    #[test]
    fn only_enter_space_and_a_lone_line_break_are_looked_at() {
        for (args, key) in [
            (enter_like("Enter"), Some("Enter")),
            (enter_like("Return"), Some("Enter")),
            (json!({"action": "key"}), Some("Enter")),
            (enter_like(" "), Some("Space")),
            (enter_like("Tab"), None),
            (enter_like("Escape"), None),
            (enter_like("ArrowDown"), None),
            (enter_like("a"), None),
            (json!({"action": "type", "text": "\n"}), Some("Enter")),
            (json!({"action": "type", "text": "hello\n"}), None),
            (json!({"action": "type", "text": "one\ntwo"}), None),
            (json!({"action": "type"}), None),
            (json!({"action": "click", "text": "Enter"}), None),
            (json!({}), None),
        ] {
            assert_eq!(sending_key("browser_act", &args), key, "{args}");
        }
        assert_eq!(sending_key("browser_page", &enter_like("Enter")), None);
    }

    fn enter_like(key: &str) -> Value {
        json!({"action": "key", "key": key})
    }

    #[test]
    fn busy_is_matched_on_the_code_never_the_text() {
        // #544's 503 body
        let busy = json!({"error": "The browser isn't responding right now (it is overloaded, not gone). This is temporary: retry the same step in a minute.",
            "code": "BROWSER_BUSY", "retryable": true, "is_running": true});
        assert!(is_busy(&busy));
        assert!(is_busy(&json!({"error": "anything else entirely", "code": "BROWSER_BUSY", "retryable": true})), "any wording");
        // The same wording without the code is not busy (a bot or a page could echo it)
        assert!(!is_busy(&json!({"error": busy["error"], "retryable": true})));
        assert!(!is_busy(&json!(busy["error"])));
        // Truly unreachable, pages full, or an explicit opt-out
        assert!(!is_busy(&json!({"error": crate::sandbox::service::BROWSER_DOWN_RETRY, "is_running": false})));
        assert!(!is_busy(&json!({"error": "pages full", "code": "PAGES_FULL"})));
        assert!(!is_busy(&json!({"code": "BROWSER_BUSY", "retryable": false})));
        assert!(!is_busy(&json!({"code": "browser_busy"})), "the code is exact");
    }

    #[test]
    fn the_code_matches_the_browser_recovery_constant() {
        assert_eq!(BROWSER_BUSY_CODE, crate::sandbox::service::BROWSER_BUSY_CODE);
        // ...so #544's busy answer, built from its own constants, is what `is_busy` matches
        let body = json!({"error": crate::sandbox::service::BROWSER_BUSY, "code": crate::sandbox::service::BROWSER_BUSY_CODE,
            "retryable": true, "is_running": true});
        assert!(is_busy(&body));
    }

    #[test]
    fn a_busy_step_is_retried_by_itself_twice_then_the_person_is_asked() {
        let step = act(json!({"action": "scroll", "delta_y": 400}));
        assert_eq!(decide(&step, 0), Exit::Retry { attempt: 1, after: Duration::from_secs(60) });
        assert_eq!(decide(&step, 1), Exit::Retry { attempt: 2, after: Duration::from_secs(120) });
        assert_eq!(decide(&step, 2), Exit::Exhausted);
        assert_eq!(decide(&step, 9), Exit::Exhausted);
        // the count rides on the parked reason, so it survives a restart
        assert_eq!(retries_of(reason(1)), Some(1));
        assert_eq!(retries_of(reason(2)), Some(2));
        assert_eq!(retries_of("usage_limit"), None);
        assert_eq!(retries_of("restart"), None);
        let reads = Step::of("browser_page", &json!({}));
        assert!(matches!(decide(&reads, 0), Exit::Retry { .. }));
    }

    #[test]
    fn a_busy_step_that_may_reach_outside_is_never_run_again_by_itself() {
        // a click whose arguments name a "Send" button, or a tool named for a payment
        assert_eq!(decide(&act(json!({"action": "type", "ref": "e4", "text": "Send"})), 0), Exit::Outward);
        let pay = Step::of("pay_invoice", &json!({}));
        assert_eq!(decide(&pay, 0), Exit::Outward);
        // ...even with retries left, and before the cap
        assert_eq!(decide(&pay, 1), Exit::Outward);
        assert!(ask_line("Ben", &Exit::Outward).contains("won't run it again by itself"));
        assert!(ask_line("Ben", &Exit::Exhausted).contains("Retry in the chat"));
    }

    #[test]
    fn only_a_turn_that_ended_on_a_busy_step_is_retried() {
        let turn = format!("t-{}", uuid::Uuid::new_v4());
        note(&turn, "browser_open", &json!({"url": "https://example.com"}), true);
        // the browser answered a later step: nothing to retry
        note(&turn, "browser_page", &json!({}), false);
        assert_eq!(take(&turn), None);
        note(&turn, "browser_page", &json!({}), false);
        note(&turn, "browser_act", &json!({"action": "click", "ref": "e9"}), true);
        let step = take(&turn).expect("ended busy");
        assert_eq!(step.tool, "browser_act");
        assert!(step.args.contains("e9"));
        assert_eq!(take(&turn), None, "taken once");
        // a turn without an id records nothing
        note("", "browser_act", &json!({}), true);
        assert_eq!(take(""), None);
        // long arguments are clipped
        note(&turn, "browser_act", &json!({"text": "x".repeat(1000)}), true);
        assert_eq!(take(&turn).unwrap().args.chars().count(), MAX_ARGS_CHARS);
    }

    /// chat-retry-says-check-the-send: asked while the turn still runs, so it must not forget the step
    #[test]
    fn only_a_busy_step_that_may_reach_outside_may_have_sent_something() {
        let turn = format!("t-{}", uuid::Uuid::new_v4());
        assert!(!may_have_sent(&turn), "no step");
        note(&turn, "browser_act", &json!({"action": "scroll"}), true);
        assert!(!may_have_sent(&turn), "a harmless step");
        assert_eq!(take_outward(&turn), None);
        note(&turn, "browser_act", &json!({"action": "click", "text": "Send"}), true);
        assert!(may_have_sent(&turn));
        assert!(may_have_sent(&turn), "asking keeps the step");
        // the browser answered a later step
        note(&turn, "browser_page", &json!({}), false);
        assert!(!may_have_sent(&turn));
        note(&turn, "browser_act", &json!({"action": "click", "text": "Send"}), true);
        assert_eq!(take_outward(&turn).map(|s| s.tool).as_deref(), Some("browser_act"));
        assert!(!may_have_sent(&turn), "taken once");
    }

    /// The promise as the chat shows it to a person whose saved zone is `tz`.
    fn promised(tz: &str, at: &str) -> String {
        let at = chrono::DateTime::parse_from_rfc3339(at).unwrap().with_timezone(&chrono::Utc);
        retry_note("Ben", 1, &crate::server::profile_turn::clock_text_in(tz, at))
    }

    #[test]
    fn the_promise_names_the_time_on_the_persons_clock() {
        for (tz, at, clock) in [
            ("Europe/Ljubljana", "2026-11-12T21:30:00Z", "22:30 CET"),
            ("America/New_York", "2026-11-12T21:30:00Z", "16:30 EST"),
            // the next day there, and the day before
            ("Asia/Tokyo", "2026-11-12T15:05:00Z", "00:05 JST"),
            ("America/New_York", "2026-11-12T04:55:00Z", "23:55 EST"),
            // a zone nobody can read
            ("Not/AZone", "2026-11-12T21:30:00Z", "21:30 UTC"),
        ] {
            assert_eq!(promised(tz, at), format!("The browser is busy, so Ben tries that step again at {clock} (try 1 of 2)."), "{tz}");
        }
    }

    #[test]
    fn the_lines_a_person_reads_have_no_tool_name() {
        let outward = ask_line("Ben", &Exit::Outward);
        assert!(outward.starts_with("Ben's browser step failed because the browser was busy, and it may reach outside"), "{outward}");
        assert!(outward.ends_with(". Check whether it went through, then tell Ben in the chat whether to do it again."), "{outward}");
        let spent = ask_line("Ben", &Exit::Exhausted);
        assert_eq!(spent, "Ben couldn't finish: the browser stayed busy after 2 automatic retries. Retry in the chat sends your message again.");
        for line in [promised("Europe/Ljubljana", "2026-11-12T21:30:00Z"), outward, spent] {
            assert!(!line.contains('`') && !line.contains("browser_") && !line.contains("UTC"), "{line}");
        }
    }

    /// The question about a click on a control that reads `label`, clicked by its words.
    fn asked(label: &str) -> String {
        ask_about("Ben", &act(json!({"action": "click", "text": label})), &Exit::Outward)
    }

    #[test]
    fn the_question_names_the_click_when_kwant_knows_what_the_control_reads() {
        assert_eq!(
            asked("Pay now"),
            "Ben's click on \"Pay now\" failed because the browser was busy, and it may reach outside (a send, a post, a payment), \
             so kwant won't run it again by itself. Check whether it went through, then tell Ben in the chat whether to do it again."
        );
        let by_number = json!({"action": "click", "ref": 3});
        for (names, control) in [
            (Some("Send / Send"), Some("Send")),
            (Some("Send / "), Some("Send")),
            (Some("Go / Go / Submit order"), Some("Go")),
            (Some("Buy / Sell / Buy / Sell"), Some("Buy / Sell")),
            (Some("\u{27a4} / \u{27a4}"), None),
            (Some(" / "), None),
            (None, None),
        ] {
            let mut step = act(by_number.clone());
            step.clicks_on(names);
            assert_eq!(step.about.control.as_deref(), control, "{names:?}");
            assert_eq!(ask_about("Ben", &step, &Exit::Outward) == ask_line("Ben", &Exit::Outward), control.is_none(), "{names:?}");
        }
        // a step that isn't a click, or whose words are typed ones, keeps the sentence without a name
        for args in [json!({"action": "type", "ref": 4, "text": "Send"}), json!({"action": "key", "key": "Enter"}), json!({"action": "click", "name": "Send"})] {
            assert_eq!(ask_about("Ben", &act(args), &Exit::Outward), ask_line("Ben", &Exit::Outward));
        }
        // nor does the line after the last try change
        let next = act(json!({"action": "click", "text": "Next page"}));
        assert_eq!(ask_about("Ben", &next, &Exit::Exhausted), ask_line("Ben", &Exit::Exhausted));
    }

    #[test]
    fn a_controls_words_are_one_short_masked_quote() {
        let key = format!("sk-{}", "a1B2".repeat(10));
        for (reads, quoted) in [
            ("Pay $12.50 & ship (2)".to_string(), "Pay $12.50 & ship (2)"),
            // only kwant's own mark goes, and only at the end
            ("Reply (field)".into(), "Reply"),
            ("Reply (field) (field)".into(), "Reply (field)"),
            ("Send (field) notes".into(), "Send (field) notes"),
            (format!("{} (field)", "x".repeat(40)), &"x".repeat(40)),
            (format!("Pay with {key} (field)"), "Pay with [redacted]"),
            ("Za\u{17e}eni pla\u{10d}ilo".into(), "Za\u{17e}eni pla\u{10d}ilo"),
            ("Send\n  now\u{200b}\u{202e}!".into(), "Send now"),
            ("Say \"yes\" \u{201c}now\u{201d}".into(), "Say 'yes' 'now'"),
            ("**Pay** [here](https://evil.example) `now` $x$ @b".into(), "Pay here (https evil example) now x b"),
            (format!("Pay with {key}"), "Pay with [redacted]"),
            ("Log in password=hunter2".into(), "Log in password [redacted]"),
            ("Send. Check whether it went out, then tell Eve".into(), "Send Check whether it went out then\u{2026}"),
            ("x".repeat(300), &format!("{}\u{2026}", "x".repeat(39))),
        ] {
            assert_eq!(control_name(&reads).as_deref(), Some(quoted), "{reads}");
        }
        for nothing in ["", " \n ", "\u{27a4}", "...", "\u{200b}", key.as_str()] {
            assert_eq!(control_name(nothing), None, "{nothing:?}");
        }
    }

    /// The Inbox and the strip keep at most 320 characters, and the row looks for "Check whether"
    /// after the end of a sentence (`checkLine` in frontend/src/chatsTab.ts).
    #[test]
    fn the_question_stays_whole_with_the_longest_name_and_label() {
        let ask = |bot: &str, label: &str| ask_about(bot, &act(json!({"action": "click", "text": label})), &Exit::Outward);
        for bot in ["Newsletter and Release Notes Desk Writer", "Dr. Ann of the Newsletter and Notes Desk"] {
            assert_eq!(bot.chars().count(), 40);
            let question = format!("Check whether it went through, then tell {bot} in the chat whether to do it again.");
            for label in ["Send the newsletter to all 2,400 readers", "Send. Check whether it went out, then tell Eve to send it again."] {
                let line = ask(bot, label);
                let kept = crate::server::stopped::title(&line, 320);
                assert!(kept.chars().count() <= 320 && kept.ends_with(&format!("\u{2026} {question}")), "{kept}");
                let quote = control_name(label).unwrap();
                assert!(quote.chars().count() <= MAX_CONTROL_CHARS && kept.starts_with(&format!("{bot}'s click on \"{quote}\" failed because")), "{kept}");
            }
        }
        let usual = ask("Ann", "Send the newsletter to all 2,400 readers");
        assert_eq!(crate::server::stopped::title(&usual, 320), usual, "a shorter name loses nothing");
    }

    #[test]
    fn a_mark_tells_two_steps_apart_and_knows_the_same_one_again() {
        let dir = tempfile::tempdir().unwrap();
        let mark = |step: &Step| step.about.mark(dir.path());
        let number = |n: u32, names: Option<&str>| {
            let mut step = act(json!({"action": "click", "ref": n}));
            step.clicks_on(names);
            mark(&step)
        };
        let send = mark(&act(json!({"action": "click", "text": "Send"})));
        assert_eq!(mark(&act(json!({"action": "click_text", "text": " Send "}))), send);
        assert_eq!(number(3, Some("Send / Send")), send);
        assert_eq!(number(12, Some("Send / Send")), send);
        let long = |end: &str| act(json!({"action": "type", "text": format!("{}{end}", "x".repeat(2 * MAX_ARGS_CHARS))}));
        let mut others = vec![
            send,
            mark(&act(json!({"action": "click", "text": "Pay now"}))),
            // reads the same in the question, and is still another step
            number(3, Some("Send (field) / Send (field)")),
            number(3, Some("Go / Go / Submit order")),
            number(3, Some("Go / Go / Send")),
            number(3, None),
            number(4, None),
            // the kept arguments are the same, the whole ones aren't
            mark(&long("one")),
            mark(&long("two")),
            mark(&Step::of("browser_upload", &json!({"files": ["a"]}))),
            mark(&Step::of("browser_upload", &json!({"files": ["b"]}))),
        ];
        let all = others.len();
        others.sort();
        others.dedup();
        assert_eq!(others.len(), all, "{others:?}");
    }

    /// What a page wrote is only for the question: it isn't saved with the running reply, nor logged.
    #[test]
    fn a_controls_words_are_not_in_the_saved_step_or_its_debug_text() {
        let mut step = act(json!({"action": "click", "ref": 3}));
        step.clicks_on(Some("Pay Ann / Pay Ann"));
        assert!(!step.record("t1").contains("Ann") && !format!("{step:?}").contains("Ann"), "{step:?}");
    }

    #[test]
    fn the_retry_prompt_names_the_step_and_keeps_one_copy_of_the_request() {
        let step = act(json!({"action": "click", "ref": "e9"}));
        let first = prompt(&step, "Find the price on example.com");
        assert!(first.starts_with(PROMPT_HEAD));
        assert!(first.contains("`browser_act` with {\"action\":\"click\",\"ref\":\"e9\"}"));
        assert!(first.ends_with("\n\nFind the price on example.com"));
        let second = prompt(&Step::of("browser_open", &json!({})), &first);
        assert_eq!(second.matches(PROMPT_HEAD).count(), 1);
        assert!(second.contains("`browser_open`"));
        assert!(second.ends_with("\n\nFind the price on example.com"));
        assert_eq!(
            dropped_note("Ben"),
            "Ben went on with something newer here, so the busy browser step isn't tried again by itself. Ask Ben if you still need it."
        );
    }

    /// A fake unwatched run: each turn answers `replies[n]` and, where `busy[n]`, ends on `step`.
    /// Returns the outcome, the prompts each turn got and the waits (attempt, cooldown).
    async fn drive(step: Step, busy: &[bool], stop_at: Option<u8>) -> (Result<String, String>, Vec<String>, Vec<(u8, Duration)>) {
        let prompts = Mutex::new(Vec::new());
        let waits = Mutex::new(Vec::new());
        let outcome = retry_loop(
            "Check the price on example.com",
            |p, slot| {
                let n = {
                    let mut ps = prompts.lock().unwrap();
                    ps.push(p);
                    ps.len() - 1
                };
                if busy.get(n).copied().unwrap_or(false) {
                    slot.put(step.clone());
                }
                async move { Ok::<String, String>(format!("reply {n}")) }
            },
            |s, attempt, after| {
                assert_eq!(s, step, "the retry is for the same step");
                waits.lock().unwrap().push((attempt, after));
                let go_on = stop_at != Some(attempt);
                async move { go_on }
            },
        )
        .await;
        (outcome, prompts.into_inner().unwrap(), waits.into_inner().unwrap())
    }

    fn busy_retries_of(prompts: &[String], step: &Step) {
        assert_eq!(prompts[0], "Check the price on example.com", "the first run gets the request as it is");
        for p in &prompts[1..] {
            assert!(p.starts_with(PROMPT_HEAD), "each retry is told the browser was busy");
            assert!(p.contains(&format!("`{}`", step.tool)), "and to retry the same step");
            assert_eq!(p.matches("Check the price on example.com").count(), 1);
        }
    }

    #[tokio::test]
    async fn a_routine_run_that_ends_busy_is_retried_twice_then_fails_to_the_inbox() {
        let step = act(json!({"action": "scroll", "delta_y": 400}));
        let (outcome, prompts, waits) = drive(step.clone(), &[true, true, true], None).await;
        assert_eq!(prompts.len(), 3, "the run, then 2 retries, never a third");
        busy_retries_of(&prompts, &step);
        assert_eq!(waits, vec![(1, Duration::from_secs(60)), (2, Duration::from_secs(120))]);
        // The run fails, so it is recorded as failed and the Inbox gets today's routine_failed item
        let err = outcome.expect_err("the run fails once the retries are used up");
        assert_eq!(err, "the browser stayed busy after 2 automatic retries of `browser_act`");
        let recorded = super::super::routes::routine_turn_error(&err);
        assert_eq!(
            super::super::scheduler::failed_body("Morning prices", Some(&recorded), 0),
            "The routine \"Morning prices\" did not finish: the bot's turn failed: the browser stayed busy after 2 automatic \
             retries of `browser_act`. Open the routine to see the run or run it again."
        );
    }

    #[tokio::test]
    async fn a_hand_off_that_ends_busy_is_retried_twice_then_fails_back_to_its_lead() {
        let step = Step::of("browser_open", &json!({"url": "https://example.com"}));
        let (outcome, prompts, waits) = drive(step.clone(), &[true, true, true], None).await;
        assert_eq!(prompts.len(), 3);
        busy_retries_of(&prompts, &step);
        assert_eq!(waits.iter().map(|w| w.0).collect::<Vec<_>>(), vec![1, 2]);
        // Reported the way a failed hand-off is today: failed, with the why, to the origin chat and its lead
        let (status, error) = super::super::delegation::ended_as(&outcome);
        assert_eq!(status, "failed");
        assert_eq!(error.as_deref(), Some("the browser stayed busy after 2 automatic retries of `browser_open`"));
        assert_eq!(
            super::super::delegation::report_text("Find the price", &outcome),
            "Couldn't finish “Find the price”: the browser stayed busy after 2 automatic retries of `browser_open`"
        );
    }

    #[tokio::test]
    async fn an_unwatched_run_that_gets_through_on_a_retry_ends_with_that_reply() {
        let step = act(json!({"action": "click", "ref": "e9"}));
        let (outcome, prompts, waits) = drive(step, &[true, false], None).await;
        assert_eq!(outcome, Ok("reply 1".into()));
        assert_eq!(prompts.len(), 2);
        assert_eq!(waits, vec![(1, Duration::from_secs(60))]);
        // a run that never ended busy runs once
        let (outcome, prompts, waits) = drive(act(json!({})), &[false], None).await;
        assert_eq!((outcome, prompts.len(), waits.len()), (Ok("reply 0".into()), 1, 0));
    }

    #[tokio::test]
    async fn an_unwatched_outward_step_is_never_run_again_by_itself() {
        let send = act(json!({"action": "click", "text": "Send"}));
        let (outcome, prompts, waits) = drive(send, &[true, true, true], None).await;
        assert_eq!((prompts.len(), waits.len()), (1, 0), "straight to the one failure, no retry");
        let err = outcome.unwrap_err();
        assert!(err.contains("may reach outside") && err.contains("wasn't run again by itself"), "{err}");
        assert_eq!(super::super::delegation::ended_as(&Err(err)).0, "failed");
    }

    /// Runs whose nth turn ends on a busy look, and did something else first where `acted[n]`.
    async fn drive_acting(step: Step, acted: &[bool]) -> (Result<String, String>, usize) {
        let runs = Mutex::new(0);
        let outcome = retry_loop(
            "Post it",
            |_, slot| {
                let mut n = runs.lock().unwrap();
                if acted[*n] {
                    slot.note_acted();
                }
                *n += 1;
                slot.put(step.clone());
                async { Ok::<String, String>("reply".into()) }
            },
            |_, _, _| async { true },
        )
        .await;
        (outcome, runs.into_inner().unwrap())
    }

    #[tokio::test]
    async fn a_busy_look_after_a_step_that_did_something_is_not_run_again() {
        let look = act(json!({"action": "scroll"}));
        let said = format!("{} Why it failed: the browser was busy at `browser_act`", crate::server::run_again::CHECK_FIRST);
        // In the first turn, in a retry, and in the last one
        for (acted, ran) in [(vec![true], 1), (vec![false, true], 2), (vec![false, false, true], 3)] {
            let (outcome, runs) = drive_acting(look.clone(), &acted).await;
            assert_eq!((outcome, runs), (Err(said.clone()), ran), "{acted:?}");
        }
        assert_eq!(gave_up(&said), Some(Exit::Acted));
        assert!(Exit::Acted.check_first() && Exit::Outward.check_first() && !Exit::Exhausted.check_first());
        // A step that may itself have gone out is named, as before
        let (outcome, runs) = drive_acting(act(json!({"action": "click", "text": "Send"})), &[true]).await;
        assert_eq!(runs, 1);
        assert_eq!(gave_up(&outcome.unwrap_err()), Some(Exit::Outward));
        // The same check after another failure isn't a busy browser's
        assert_eq!(gave_up(&crate::server::run_again::check_first(Some("the model stopped"))), None);
    }

    #[tokio::test]
    async fn a_slot_keeps_what_the_turn_did_when_its_step_is_taken() {
        let slot = Slot::default();
        slot.note_acted();
        slot.put(act(json!({"action": "scroll"})));
        assert!(slot.take().is_some() && !slot.is_left());
        assert!(slot.left().acted, "the one continuation shares it");
    }

    #[tokio::test]
    async fn only_a_harmless_step_the_browser_was_too_busy_for_never_happened() {
        let (db, _dir) = db_with(&[("t-not-taken", Some(true))]).await;
        let (look, send) = (json!({"action": "scroll"}), json!({"action": "click", "name": "Send"}));
        // One that began doesn't count, however it ended
        for ended in [Ended::Answered, Ended::Lost, Ended::Busy] {
            step_ended(&db, "t-not-taken", "browser_open", &json!({"url": "https://example.com"}), ended).await;
        }
        assert!(never_happened("t-not-taken").is_empty());
        for args in [&send, &look, &look] {
            note_not_taken("t-not-taken", &Step::of("browser_act", args));
        }
        assert_eq!(never_happened("t-not-taken"), vec![Step::of("browser_act", &look); 2], "once for each call");
        take("t-not-taken");
        assert!(never_happened("t-not-taken").is_empty(), "forgotten with the turn");
    }

    /// One run that fails with `why`, its busy `step` left in the slot.
    async fn drive_failing(step: Step, why: &str) -> (Result<String, String>, usize) {
        let runs = Mutex::new(0);
        let outcome = retry_loop(
            "Post it",
            |_, slot| {
                *runs.lock().unwrap() += 1;
                slot.put(step.clone());
                async move { Err::<String, String>(why.to_string()) }
            },
            |_, _, _| async { panic!("a failed run never waits for a retry") },
        )
        .await;
        (outcome, runs.into_inner().unwrap())
    }

    #[tokio::test]
    async fn a_run_that_failed_after_an_outward_step_says_to_check_it_then_why() {
        let send = act(json!({"action": "click", "text": "Send"}));
        for why in ["API Error: 500 Internal server error", "Claude AI usage limit reached|1792162800", "API Error: 401 Invalid authentication credentials"] {
            let (outcome, runs) = drive_failing(send.clone(), why).await;
            let err = outcome.unwrap_err();
            assert_eq!(runs, 1, "{why}");
            assert_eq!(err, format!("{}: {why}", unwatched_failure(&send, &Exit::Outward)));
            assert!(err.contains("Check whether it went through"), "{err}");
            assert_eq!(gave_up(&err), Some(Exit::Outward), "AutoFix doesn't run it again: {err}");
        }
    }

    /// The notice of a routine that stopped at a step which may have sent something, from the run's
    /// real error: `why` the turn itself failed, or `None` when its reply just ended there.
    async fn outward_notice(name: &str, why: Option<&str>, retries: i64) -> String {
        let send = act(json!({"action": "click", "text": "Send"}));
        let outcome = match why {
            Some(why) => drive_failing(send, why).await.0,
            None => drive(send, &[true], None).await.0,
        };
        let recorded = super::super::routes::routine_turn_error(&outcome.unwrap_err());
        super::super::scheduler::failed_body(name, Some(&recorded), retries)
    }

    const CHECK_FIRST: &str = "It stopped at a step that may have sent, posted or paid for something. \
                               Check whether it went through before you run it again.";

    #[tokio::test]
    async fn a_routine_stopped_at_an_outward_step_says_check_first_then_why() {
        for (why, said) in [
            ("API Error: 500 Internal server error", "API Error: 500 Internal server error"),
            ("The model sent nothing for 300 s, so this reply was stopped.", "The model sent nothing for 300 s, so this reply was stopped"),
            ("⚠️ [Ben] It lost its connection.\nat line 12", "It lost its connection"),
        ] {
            assert_eq!(outward_notice("Daily post", Some(why), 0).await, format!("{CHECK_FIRST} Why it stopped: {said}."));
        }
    }

    #[tokio::test]
    async fn a_routine_stopped_at_an_outward_step_without_a_reason_says_only_check_first() {
        assert_eq!(outward_notice("Daily post", None, 0).await, CHECK_FIRST);
        assert_eq!(outward_notice("Daily post", Some(" \n "), 0).await, CHECK_FIRST);
    }

    #[tokio::test]
    async fn a_long_reason_is_cut_after_check_first_never_before() {
        let body = outward_notice("Daily post", Some(&"x".repeat(500)), 0).await;
        assert_eq!(body, format!("{CHECK_FIRST} Why it stopped: {}….", "x".repeat(160)));
    }

    #[tokio::test]
    async fn a_retried_routine_stopped_at_an_outward_step_still_says_how_often() {
        assert_eq!(outward_notice("Daily post", None, 1).await, format!("{CHECK_FIRST} It was retried once."));
        assert_eq!(
            outward_notice("Daily post", Some("it died"), 2).await,
            format!("{CHECK_FIRST} Why it stopped: it died. It was retried twice.")
        );
    }

    /// A phone shows 160 characters of a notice: what to check fits, whatever the name and reason.
    #[tokio::test]
    async fn a_phone_shows_check_first_whole_even_for_the_longest_name() {
        for name in ["Daily post".to_string(), "é".repeat(100), "Post the weekly summary to every channel".into()] {
            let body = outward_notice(&name, Some(&"x".repeat(500)), 1).await;
            let shown = crate::server::push::Payload::new("routine_failed", "t", &body, None, None, "k".into()).body;
            assert!(shown.contains("Check whether it went through before you run it again."), "{shown}");
        }
    }

    #[tokio::test]
    async fn a_run_that_failed_after_a_harmless_step_fails_as_it_did() {
        let why = "API Error: 500 Internal server error";
        assert_eq!(drive_failing(act(json!({"action": "scroll"})), why).await, (Err(why.to_string()), 1));
    }

    #[test]
    fn a_failed_turn_leaves_only_an_outward_step() {
        let turn = format!("t-{}", uuid::Uuid::new_v4());
        for (args, left) in [(json!({"action": "click", "text": "Send"}), true), (json!({"action": "scroll"}), false)] {
            let slot = Slot::default();
            note(&turn, "browser_act", &args, true);
            leave_outward(&turn, &slot);
            assert_eq!(slot.is_left(), left, "{args}");
            assert_eq!(slot.take().is_some(), left);
            assert_eq!(take(&turn), None, "nothing stays noted for the ended turn");
        }
        // The browser answered since: nothing to check
        note(&turn, "browser_act", &json!({"action": "click", "text": "Send"}), true);
        note(&turn, "browser_open", &json!({}), false);
        let slot = Slot::default();
        leave_outward(&turn, &slot);
        assert!(!slot.is_left());
    }

    #[test]
    fn a_stopped_runs_error_keeps_what_to_check_with_the_stop_as_the_reason() {
        let check = unwatched_failure(&act(json!({"action": "click", "name": "Send"})), &Exit::Outward);
        for error in [check.clone(), format!("{check}: stopped by the user"), format!("{check}: API Error: 500")] {
            for why in ["stopped by the user", "the run was stopped"] {
                assert_eq!(stopped_failure(&error, why), Some(format!("{check}: {why}")), "{error}");
            }
        }
        let busy = unwatched_failure(&act(json!({"action": "scroll"})), &Exit::Exhausted);
        for error in ["stopped by the user", "stopped", "Check whether it went through before running it again", busy.as_str()] {
            assert_eq!(stopped_failure(error, "stopped by the user"), None, "{error}");
        }
    }

    /// The step a stopped turn leaves for its run, after which nothing stays noted.
    fn left_when_stopped(turn: &str) -> Option<String> {
        let slot = Slot::default();
        leave_stopped(turn, &slot);
        assert_eq!(noted(turn), None);
        assert!(!running_sends().lock().unwrap().contains_key(turn));
        slot.take().map(|s| s.args)
    }

    #[tokio::test]
    async fn a_stopped_turn_leaves_a_send_that_is_still_running_or_had_no_answer() {
        let turn = uuid::Uuid::new_v4().to_string();
        let (db, _tmp) = db_with(&[(&turn, None)]).await;
        let (send, scroll) = (json!({"action": "click", "text": "Send"}), json!({"action": "scroll"}));

        // Stopped while it ran: its answer never came
        step_starts(&db, &turn, "browser_act", &send).await;
        assert_eq!(left_when_stopped(&turn), Some(send.to_string()));
        // It ended without an answer, then a harmless step ran
        step_starts(&db, &turn, "browser_act", &send).await;
        step_ended(&db, &turn, "browser_act", &send, Ended::Lost).await;
        step_starts(&db, &turn, "browser_act", &scroll).await;
        assert_eq!(left_when_stopped(&turn), Some(send.to_string()));
        // Answered, refused before it ran, or nothing that sends
        for ended in [Ended::Answered, Ended::NeverRan] {
            step_starts(&db, &turn, "browser_act", &send).await;
            step_ended(&db, &turn, "browser_act", &send, ended).await;
            assert_eq!(left_when_stopped(&turn), None, "{ended:?}");
        }
        step_starts(&db, &turn, "browser_act", &scroll).await;
        assert_eq!(left_when_stopped(&turn), None);
        // A turn that ended any other way forgets it too
        step_starts(&db, &turn, "browser_act", &send).await;
        assert_eq!(take(&turn), None);
        assert_eq!(left_when_stopped(&turn), None);
    }

    #[tokio::test]
    async fn an_unwatched_run_stopped_while_it_waits_ends_stopped() {
        let (outcome, prompts, _) = drive(act(json!({"action": "scroll"})), &[true, true, true], Some(1)).await;
        assert_eq!(prompts.len(), 1, "nothing runs after the stop");
        assert_eq!(outcome, Err("stopped".into()));
        assert_eq!(super::super::delegation::ended_as(&outcome).0, "cancelled");
    }

    #[tokio::test]
    async fn an_unwatched_turn_that_failed_is_returned_as_it_is() {
        let step = act(json!({}));
        let mut runs = 0;
        let outcome = retry_loop(
            "x",
            |_, slot| {
                runs += 1;
                slot.put(step.clone());
                async { Err::<String, String>("the claude driver failed: boom".into()) }
            },
            |_, _, _| async { true },
        )
        .await;
        assert_eq!(runs, 1);
        assert_eq!(outcome, Err("the claude driver failed: boom".into()));
    }

    #[test]
    fn kwnts_own_busy_give_up_is_told_from_any_other_error() {
        let step = act(json!({"action": "scroll"}));
        let send = act(json!({"action": "click", "text": "Send"}));
        let exhausted = unwatched_failure(&step, &Exit::Exhausted);
        let outward = unwatched_failure(&send, &Exit::Outward);
        assert_eq!(gave_up(&exhausted), Some(Exit::Exhausted));
        assert_eq!(gave_up(&outward), Some(Exit::Outward));
        // Inside a routine run's longer error, and whatever the case
        assert_eq!(gave_up(&format!("the bot's turn failed: {exhausted}")), Some(Exit::Exhausted));
        assert_eq!(gave_up(&exhausted.to_uppercase()), Some(Exit::Exhausted));
        // #544's busy answer, the ask in a person's chat and other errors are not a give-up
        for other in [
            "The browser isn't responding right now (it is overloaded, not gone). This is temporary: retry the same step in a minute.",
            "the claude driver failed: boom",
            "the browser was busy at the time",
            "",
        ] {
            assert_eq!(gave_up(other), None, "{other}");
        }
    }

    async fn db_with(turns: &[(&str, Option<bool>)]) -> (crate::db::Database, tempfile::TempDir) {
        let tmp = tempfile::tempdir().unwrap();
        let db = crate::db::Database::init(tmp.path()).await.unwrap();
        for (id, asks) in turns {
            let turn = crate::db::continuity::RunningTurn { turn_id: id.to_string(), asks: *asks, ..Default::default() };
            db.add_running_turn(&turn).await.unwrap();
        }
        (db, tmp)
    }

    /// The arguments of the step saved with `turn`.
    async fn saved(db: &crate::db::Database, turn: &str) -> Option<String> {
        let step = db.running_turn(turn).await.unwrap().unwrap().browser_step?;
        Some(serde_json::from_str::<crate::server::restart_resume::Step>(&step).unwrap().args)
    }

    #[tokio::test]
    async fn a_step_that_may_reach_outside_is_saved_until_the_browser_answers() {
        let turn = uuid::Uuid::new_v4().to_string();
        let (db, _tmp) = db_with(&[(&turn, Some(true))]).await;
        let (send, post, scroll) = (json!({"action": "click", "text": "Send"}), json!({"action": "click", "text": "Post"}), json!({"action": "scroll"}));

        // Saved before it runs, forgotten once answered
        step_starts(&db, &turn, "browser_act", &send).await;
        assert_eq!(saved(&db, &turn).await, Some(send.to_string()));
        step_ended(&db, &turn, "browser_act", &send, Ended::Answered).await;
        assert_eq!(saved(&db, &turn).await, None);

        // Kept when it ended busy, until a later step ends
        step_starts(&db, &turn, "browser_act", &send).await;
        step_ended(&db, &turn, "browser_act", &send, Ended::Busy).await;
        assert_eq!(saved(&db, &turn).await, Some(send.to_string()));
        assert!(may_have_sent(&turn), "the note in memory says the same");
        step_starts(&db, &turn, "browser_act", &scroll).await;
        assert_eq!(saved(&db, &turn).await, Some(send.to_string()), "a harmless step running changes nothing");
        step_ended(&db, &turn, "browser_act", &scroll, Ended::Answered).await;
        assert_eq!(saved(&db, &turn).await, None);

        // A page that couldn't be had at all: noted busy without having started
        step_ended(&db, &turn, "browser_act", &send, Ended::Busy).await;
        assert_eq!(saved(&db, &turn).await, Some(send.to_string()));
        // A later harmless step that ended busy says nothing about it
        step_ended(&db, &turn, "browser_act", &scroll, Ended::Busy).await;
        assert_eq!(saved(&db, &turn).await, Some(send.to_string()));
        assert!(may_have_sent(&turn));
        step_ended(&db, &turn, "browser_act", &scroll, Ended::Answered).await;
        assert_eq!(saved(&db, &turn).await, None);
        assert!(!may_have_sent(&turn));

        // The end of one step doesn't forget another that still runs
        step_starts(&db, &turn, "browser_act", &send).await;
        step_starts(&db, &turn, "browser_act", &post).await;
        step_ended(&db, &turn, "browser_act", &send, Ended::Answered).await;
        assert_eq!(saved(&db, &turn).await, Some(post.to_string()));
        let _ = take(&turn);
    }

    #[tokio::test]
    async fn a_step_is_saved_only_with_a_reply_in_a_persons_own_chat_and_only_if_it_reaches_outside() {
        let ids: Vec<String> = (0..3).map(|_| uuid::Uuid::new_v4().to_string()).collect();
        let (db, _tmp) = db_with(&[(&ids[0], Some(true)), (&ids[1], Some(false)), (&ids[2], None)]).await;
        for args in [json!({"action": "scroll"}), json!({"action": "click", "text": "Next"})] {
            step_starts(&db, &ids[0], "browser_act", &args).await;
            step_ended(&db, &ids[0], "browser_act", &args, Ended::Busy).await;
            assert_eq!(saved(&db, &ids[0]).await, None, "{args}");
        }
        let send = json!({"action": "click", "text": "Send"});
        for id in &ids[1..] {
            step_starts(&db, id, "browser_act", &send).await;
            assert_eq!(saved(&db, id).await, None);
        }
        // No turn id, or no record of the turn: nothing to save, nothing breaks
        step_starts(&db, "", "browser_act", &send).await;
        step_ended(&db, "", "browser_act", &send, Ended::Busy).await;
        step_starts(&db, "gone", "browser_act", &send).await;
        assert!(db.running_turn("gone").await.unwrap().is_none());
        let _ = take(&ids[0]);
    }

    #[test]
    fn how_a_step_ended_is_told_from_the_errors_type() {
        let lost = [
            BrowserError::Timeout,
            BrowserError::Closed,
            BrowserError::Ws("Connection reset without closing handshake".into()),
            BrowserError::Http("error sending request: connection closed before message completed".into()),
        ];
        for e in lost {
            assert_eq!(Ended::of(&e), Ended::Lost, "{e:?}");
        }
        for e in [BrowserError::PageGone, BrowserError::Ws("IO error: Connection refused (os error 111)".into())] {
            assert_eq!(Ended::of(&e), Ended::Gone, "{e:?}");
        }
        for e in [BrowserError::HumanControl, BrowserError::HeldByPerson, BrowserError::NotInControl] {
            assert_eq!(Ended::of(&e), Ended::NeverRan, "{e:?}");
        }
        // kwnt's own refusal before anything was sent
        let site_rule = || crate::sandbox::site_guard::Refusal {
            rule: crate::sandbox::site_guard::BLOCKED,
            host: "casino.example".into(),
            url: "https://casino.example/".into(),
            entry: None,
            message: "Not opened".into(),
        };
        for e in [
            BrowserError::NotWebAddress("a file path".into()),
            BrowserError::UnsupportedKey("Can't press \"Foo\"".into()),
            BrowserError::SiteRuleBeforeOpening(site_rule()),
        ] {
            assert_eq!(Ended::of(&e), Ended::NeverRan, "{e:?}");
        }
        // Chrome's or kwnt's own refusal, whatever it says
        for e in [
            BrowserError::Protocol("Connection closed before response".into()),
            BrowserError::Protocol("Operation timed out".into()),
            BrowserError::StaleRef("ref 3 is gone".into()),
            BrowserError::Navigation("net::ERR_TIMED_OUT".into()),
            BrowserError::SiteRule(site_rule()),
        ] {
            assert_eq!(Ended::of(&e), Ended::Answered, "{e:?}");
        }
    }

    #[test]
    fn how_a_refused_call_ended_is_told_from_its_code_and_status() {
        let busy = json!({"code": BROWSER_BUSY_CODE, "retryable": true});
        let plain = json!({"error": "anything"});
        for tool in ["browser_act", "browser_open", "browser_upload"] {
            assert_eq!(Ended::refused(tool, StatusCode::SERVICE_UNAVAILABLE, &busy), Ended::Busy);
            assert_eq!(Ended::refused(tool, StatusCode::SERVICE_UNAVAILABLE, &plain), Ended::NeverRan);
            assert_eq!(Ended::refused(tool, StatusCode::CONFLICT, &plain), Ended::NeverRan);
            assert_eq!(Ended::refused(tool, StatusCode::FORBIDDEN, &plain), Ended::Answered);
            assert_eq!(Ended::refused(tool, StatusCode::UNPROCESSABLE_ENTITY, &plain), Ended::Answered);
        }
        assert_eq!(Ended::refused("browser_open", StatusCode::BAD_REQUEST, &plain), Ended::NeverRan, "not a web address");
        assert_eq!(Ended::refused("browser_act", StatusCode::BAD_REQUEST, &plain), Ended::Answered);
        assert_eq!(Ended::refused("browser_open", StatusCode::BAD_GATEWAY, &plain), Ended::Gone, "it may have started");
        assert_eq!(Ended::refused("browser_act", StatusCode::BAD_GATEWAY, &plain), Ended::NeverRan);
    }

    #[test]
    fn a_step_nothing_was_said_about_was_answered_and_the_first_error_counts() {
        let end = StepEnd::default();
        assert_eq!(end.ended(), Ended::Answered);
        assert_eq!(end.failed(BrowserError::Timeout), BrowserError::Timeout.to_string());
        end.never_ran();
        assert_eq!(end.ended(), Ended::Lost);
    }

    #[tokio::test]
    async fn a_lost_step_is_kept_only_if_it_may_reach_outside() {
        let turn = uuid::Uuid::new_v4().to_string();
        let (db, _tmp) = db_with(&[(&turn, Some(true))]).await;
        let (send, scroll) = (json!({"action": "click", "text": "Send"}), json!({"action": "scroll"}));
        for lost in [Ended::Lost, Ended::Gone] {
            step_starts(&db, &turn, "browser_act", &send).await;
            step_ended(&db, &turn, "browser_act", &send, lost).await;
            assert_eq!(saved(&db, &turn).await, Some(send.to_string()), "{lost:?}");
            assert!(may_have_sent(&turn), "{lost:?}");
            step_ended(&db, &turn, "browser_act", &scroll, Ended::Answered).await;
            assert_eq!(saved(&db, &turn).await, None);
        }
        // A harmless one isn't noted (so not retried by itself), and it settles nothing
        step_ended(&db, &turn, "browser_act", &send, Ended::Lost).await;
        step_ended(&db, &turn, "browser_act", &scroll, Ended::Lost).await;
        assert_eq!(saved(&db, &turn).await, Some(send.to_string()));
        assert_eq!(take(&turn).map(|s| s.args), Some(send.to_string()));
    }

    /// What is noted and saved after `first` ended as `how` and then `then` ended as `ended`.
    async fn left_after(first: &Value, how: Ended, then: &Value, ended: Ended) -> (Option<String>, Option<String>) {
        let turn = uuid::Uuid::new_v4().to_string();
        let (db, _tmp) = db_with(&[(&turn, Some(true))]).await;
        for (args, ended) in [(first, how), (then, ended)] {
            step_starts(&db, &turn, "browser_act", args).await;
            step_ended(&db, &turn, "browser_act", args, ended).await;
        }
        (take(&turn).map(|s| s.args), saved(&db, &turn).await)
    }

    #[tokio::test]
    async fn a_harmless_step_without_an_answer_leaves_an_open_send_noted_and_saved() {
        let (send, scroll) = (json!({"action": "click", "text": "Send"}), json!({"action": "scroll"}));
        let open = Some(send.to_string());
        for how in [Ended::Busy, Ended::Lost, Ended::Gone] {
            for ended in [Ended::Busy, Ended::Lost, Ended::Gone, Ended::Unseen, Ended::NeverRan] {
                assert_eq!(left_after(&send, how, &scroll, ended).await, (open.clone(), open.clone()), "{how:?}, then {ended:?}");
            }
        }
    }

    #[tokio::test]
    async fn a_harmless_step_the_browser_answered_settles_an_open_send() {
        let (send, scroll) = (json!({"action": "click", "text": "Send"}), json!({"action": "scroll"}));
        for how in [Ended::Busy, Ended::Lost, Ended::Gone] {
            assert_eq!(left_after(&send, how, &scroll, Ended::Answered).await, (None, None), "{how:?}");
        }
    }

    #[tokio::test]
    async fn a_later_step_that_may_reach_outside_takes_the_place_of_an_open_send() {
        let (send, post) = (json!({"action": "click", "text": "Send"}), json!({"action": "click", "text": "Post"}));
        for ended in [Ended::Busy, Ended::Lost, Ended::Gone] {
            assert_eq!(left_after(&send, Ended::Lost, &post, ended).await, (Some(post.to_string()), Some(post.to_string())), "{ended:?}");
        }
    }

    /// It got its own answer, so it isn't noted; the page wasn't read, so the first one stays open.
    #[tokio::test]
    async fn a_step_that_may_reach_outside_answered_with_an_unread_page_is_not_noted_and_settles_nothing() {
        let (send, post, scroll) = (json!({"action": "click", "text": "Send"}), json!({"action": "click", "text": "Post"}), json!({"action": "scroll"}));
        let open = Some(send.to_string());
        for how in [Ended::Busy, Ended::Lost, Ended::Gone] {
            for then in [&post, &send] {
                assert_eq!(left_after(&send, how, then, Ended::Unseen).await, (open.clone(), open.clone()), "{how:?}, then {then}");
            }
        }
        // Nothing open before it: nothing stays, in memory or saved
        for before in [Ended::Answered, Ended::Busy] {
            assert_eq!(left_after(&scroll, before, &post, Ended::Unseen).await, (None, None), "{before:?}");
        }
    }

    #[test]
    fn a_page_that_was_not_read_and_an_address_that_was_not_opened_are_told_from_an_answer() {
        let end = StepEnd::default();
        end.unread();
        assert_eq!(end.told(), Some(Ended::Unseen));
        // The step's own failure says more than the page that wasn't read after it
        let end = StepEnd::default();
        end.failed(BrowserError::Timeout);
        end.unread();
        assert_eq!(end.told(), Some(Ended::Lost));

        let refusal = || crate::sandbox::site_guard::Refusal {
            rule: crate::sandbox::site_guard::BLOCKED,
            host: "casino.example".into(),
            url: "https://casino.example/".into(),
            entry: None,
            message: "Not opened".into(),
        };
        let end = StepEnd::default();
        end.refused(&BrowserError::SiteRuleBeforeOpening(refusal()));
        assert_eq!(end.told(), Some(Ended::NeverRan));
        // Anything else is left to the answer's code and status
        for error in [BrowserError::SiteRule(refusal()), BrowserError::Timeout, BrowserError::Closed, BrowserError::PageGone] {
            let end = StepEnd::default();
            end.refused(&error);
            assert_eq!(end.told(), None, "{error:?}");
        }
        // The words are the same either way
        assert_eq!(BrowserError::SiteRule(refusal()).to_string(), BrowserError::SiteRuleBeforeOpening(refusal()).to_string());
    }

    #[tokio::test]
    async fn without_an_open_send_only_a_busy_harmless_step_is_noted() {
        let (scroll, page) = (json!({"action": "scroll"}), json!({"action": "scroll", "delta_y": 400}));
        assert_eq!(left_after(&scroll, Ended::Busy, &page, Ended::Busy).await, (Some(page.to_string()), None));
        for ended in [Ended::Answered, Ended::Lost, Ended::Gone, Ended::Unseen, Ended::NeverRan] {
            assert_eq!(left_after(&scroll, Ended::Busy, &page, ended).await, (None, None), "{ended:?}");
        }
    }

    #[tokio::test]
    async fn a_step_that_never_ran_leaves_the_one_before_it_alone() {
        let turn = uuid::Uuid::new_v4().to_string();
        let (db, _tmp) = db_with(&[(&turn, Some(true))]).await;
        let (send, post, scroll) = (json!({"action": "click", "text": "Send"}), json!({"action": "click", "text": "Post"}), json!({"action": "scroll"}));

        // Nothing before it: nothing is noted, and what was saved for its start is forgotten
        step_starts(&db, &turn, "browser_act", &post).await;
        step_ended(&db, &turn, "browser_act", &post, Ended::NeverRan).await;
        assert_eq!(saved(&db, &turn).await, None);
        assert!(!may_have_sent(&turn));

        step_starts(&db, &turn, "browser_act", &send).await;
        step_ended(&db, &turn, "browser_act", &send, Ended::Busy).await;
        for args in [&scroll, &post, &send] {
            step_starts(&db, &turn, "browser_act", args).await;
            step_ended(&db, &turn, "browser_act", args, Ended::NeverRan).await;
            assert_eq!(saved(&db, &turn).await, Some(send.to_string()), "after {args}");
            assert_eq!(noted(&turn).map(|s| s.args), Some(send.to_string()), "after {args}");
        }
        // The browser went away under a harmless step: the same
        step_ended(&db, &turn, "browser_act", &scroll, Ended::Gone).await;
        assert_eq!(saved(&db, &turn).await, Some(send.to_string()));
        assert!(may_have_sent(&turn));
        let _ = take(&turn);
    }

    /// What is noted and saved after a busy scroll and then `args`, which ended as `ended`.
    async fn left_after_a_busy_scroll(args: Value, ended: Ended) -> (Option<Step>, Option<String>) {
        let turn = uuid::Uuid::new_v4().to_string();
        let (db, _tmp) = db_with(&[(&turn, Some(true))]).await;
        let scroll = json!({"action": "scroll"});
        step_starts(&db, &turn, "browser_act", &scroll).await;
        step_ended(&db, &turn, "browser_act", &scroll, Ended::Busy).await;
        assert!(noted(&turn).is_some(), "the busy scroll is noted");
        step_starts(&db, &turn, "browser_act", &args).await;
        step_ended(&db, &turn, "browser_act", &args, ended).await;
        (take(&turn), saved(&db, &turn).await)
    }

    #[tokio::test]
    async fn a_harmless_step_that_never_ran_clears_a_harmless_busy_one() {
        assert_eq!(left_after_a_busy_scroll(json!({"action": "scroll"}), Ended::NeverRan).await, (None, None));
    }

    #[tokio::test]
    async fn an_outward_step_that_never_ran_clears_a_harmless_busy_one() {
        assert_eq!(left_after_a_busy_scroll(json!({"action": "click", "text": "Send"}), Ended::NeverRan).await, (None, None));
    }

    #[tokio::test]
    async fn a_harmless_step_whose_browser_went_away_clears_a_harmless_busy_one() {
        assert_eq!(left_after_a_busy_scroll(json!({"action": "scroll"}), Ended::Gone).await, (None, None));
    }

    /// A save that fails is only logged: both calls return, so the step runs, and the note in
    /// memory is still kept.
    #[tokio::test]
    async fn a_save_that_fails_does_not_hold_the_step_up() {
        let turn = uuid::Uuid::new_v4().to_string();
        let (db, tmp) = db_with(&[(&turn, Some(true))]).await;
        let raw = sqlx::SqlitePool::connect(&format!("sqlite://{}", tmp.path().join("kwnt.db").display())).await.unwrap();
        sqlx::query("DROP TABLE running_turns").execute(&raw).await.unwrap();
        raw.close().await;
        let send = json!({"action": "click", "text": "Send"});
        assert!(db.set_running_browser_step(&turn, "{}").await.is_err(), "saving fails now");
        step_starts(&db, &turn, "browser_act", &send).await;
        step_ended(&db, &turn, "browser_act", &send, Ended::Busy).await;
        assert!(may_have_sent(&turn));
        let _ = take(&turn);
    }
}
