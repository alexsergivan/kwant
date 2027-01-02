//! df3a, the stage engine: a coding team's request walks its Framework's steps.
//!
//! - **A change** ([`crate::db::framework_changes`]) starts when the person's message in a coding
//!   team's chat asks for a change (a fix, an addition) and no change of that chat is open. It
//!   keeps the team's Framework and stop choice as they were then. A later message in the same chat
//!   is part of the open change (a follow-up, a go-ahead, an answer).
//! - **The step's text** reaches the bot doing the current step: [`before_turn`] gives its turn a
//!   "[Framework step]" block (see [`super::frameworks::stage_block`]) after the skills block, so
//!   the skills limits are untouched. The hat is the role's label only.
//! - **A step is done** when its file exists on the change's branch (a step with an artifact),
//!   when a bot other than the lead that wears the *next* step starts work on it through the usual
//!   hand-off (a step with none), or when its bot's reply ends with `Done:`. The last step asks for
//!   proof (test output, a screenshot or a file) and [`proof`] reads it.
//! - **Steps stay in order** (fw-steps-stay-in-order, #1780/#1781/#1783). A turn or a hand-off never
//!   skips a step: "skipped" only comes from the change ending ([`end`]) or from a path that leaves a
//!   step out. A hand-off to a bot whose first step is further on is refused with the step that comes
//!   first ([`hold_handoff`]); a turn of such a bot moves nothing. Before the build, the lead's `Done:`
//!   on a step it stood in for finishes that step instead of ending the change ([`after_turn`]).
//! - **The person's gates (df3b).** A step whose gate is "person" stops for the person's approval
//!   when the change's own `stop_mode` (taken at its start, never the team's current one) says so:
//!   `every` at each such step, `before_build` once, at the last one before the build ([`stops_after`]),
//!   `never` not at all. Instead of moving past it the step becomes "waiting" with a Needs-you card
//!   ([`ask_gate`]); a hand-off to a bot of a later step is refused while it waits ([`hold_handoff`]),
//!   and the person answers on the card or with `POST …/gate` ([`gate`]).
//! - A step without its file or proof when the chain ends is "waiting" too, which only shows.
//! - **Two paths (df6c).** A Framework with `tracks.fewer` (BMad Method) runs a change on "all"
//!   or "fewer" steps. The person's message that starts the change picks it (`steps_path` on
//!   `POST /api/chat/send`, kept on the message as `meta.steps_path`, [`start_path`]). Without a
//!   pick the lead picks: the change starts on "all", the lead's block asks for a `Path: All steps`
//!   or `Path: Fewer steps` line ([`path_note`]), and the lead's first reply settles it, while no
//!   step has moved yet ([`lead_pick`]). After that the path never changes. A one-path Framework
//!   always runs "all".
//! - **Can't run it.** A Framework this build doesn't have, or one that isn't available, runs kwant
//!   default for that change, with a one-line reason on the change.
//! - **Pack rules stay.** The Coding pack's "Never without you" lines are in every step's prompt:
//!   the team's pinned instructions carry them, and a step block adds any line they lack.
//!
//! - **The next step starts by itself (#1784).** A step that ends (its bot's `Done:`, its file, or
//!   the person's approval) makes the next one "now"; once the chain in the person's chat is over,
//!   [`start_next`] gives that step its first turn: its own bot when the bot that ended the chain
//!   wears it, else the lead, which hands it on. Never while a card waits, a hand-off of the chat
//!   is still open, a question waits, or after the person wrote, pressed Stop or stopped a hand-off.
//!
//! - **It runs itself (framework-runs-itself).** A step's `Done:` counts on its own line near the
//!   top of the reply too ([`step_done_line`]). In `never` a step's block says to decide and move on
//!   instead of asking for a yes ([`never_block`]), and a yes on the bot's own card finishes the
//!   step. An untouched change is replaced after [`UNTOUCHED_STALE_MINUTES`]. When a step is "now"
//!   and nothing runs for [`IDLE_MINUTES`], the watchdog ([`drive`]) gives its bot a turn, at most
//!   [`MAX_NUDGES`] times, then marks the change Stuck; a failed turn gets one quick retry, and one its
//!   model declined gets no other turn: the change is Stuck at once ([`step_declined`]). A review
//!   with critical or important findings sends the Build back, up to [`MAX_REVIEW_ROUNDS`] rounds.
//!
//! `GET /api/teams/:id/changes` ([`list`]) lists a team's changes for the person;
//! `POST /api/teams/:id/changes/:change_id/gate` ([`gate`]) approves a waiting step or asks for changes.

use super::review_counts::{counted_findings, may_be_critical, Found};
use super::routes::TurnScope;
use super::AppState;
use crate::db::framework_changes::{Change, Gate, NewChange, StepState, PATH_BY_LEAD, PATH_BY_LEAD_PICKED, PATH_BY_PERSON};
use crate::db::models::{Kwant, Message, Team};
use crate::db::questions::{QuestionPlace, QuestionReason, MAX_ANSWER_CHARS};
use crate::db::waiting::NewWaitingItem;
use crate::teams::methods::{self, Hat, Method, Stage, DEFAULT_ID};
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path as FsPath, PathBuf};
use std::sync::OnceLock;

/// Said to a bot's turn token on the list (the auth layer refuses it first, in the same words).
pub const LIST_REFUSAL: &str = "only the person reads a team's changes";
/// An open change nobody moved for this long is ended when the person asks for something new.
pub const STALE_HOURS: i64 = 24;
/// dismissed-check-after-a-day: a person who deals with a finished step's browser check this many
/// days after the step still gets the next one; clearing out older items wakes no old work.
const CHECK_DAYS: i64 = 7;
/// framework-runs-itself: an open change whose first step never moved is ended this much sooner
/// when the person asks for something new (song-studio's "merge everything to main" kept one
/// open for a day and swallowed every request after it).
pub const UNTOUCHED_STALE_MINUTES: i64 = 60;
/// The watchdog: a step that is "now" with nothing running for this long gets a turn.
pub const IDLE_MINUTES: i64 = 10;
/// A step whose last turn failed gets its one retry this soon.
pub const RETRY_MINUTES: i64 = 1;
/// Turns the watchdog gives one step at most; then the change shows Stuck.
pub const MAX_NUDGES: u32 = 3;
/// Review rounds that send the Build back at most; then the review waits for the person.
pub const MAX_REVIEW_ROUNDS: u32 = 3;
/// Characters of a review's findings the Build's next round gets.
const FINDINGS_CHARS: usize = 1500;
/// The watchdog's turn says this (with the step and the change's title).
pub const CARRY_ON: &str = "Carry on with the";
/// It adds this when the person was asked to check a browser step since the step became "now".
const EARLIER_STEP: &str = "An earlier browser step of this work may already have gone through";
/// A lead's `Done:` with these words ends a change whose steps the request doesn't need.
pub const NO_STEPS_LEFT: &str = "no steps left";
/// The watchdog runs at most this often (seconds).
const DRIVE_EVERY: i64 = 60;
/// Open changes the watchdog reads at most per run.
const DRIVE_LIMIT: i64 = 200;
/// Hand-offs followed back to the team chat at most (a hand-off's own hand-off, …).
const MAX_HOPS: usize = 6;
/// Characters of the person's message a change's title keeps.
const TITLE_CHARS: usize = 80;
/// Changes the list returns at most.
const LIST_LIMIT: i64 = 50;
/// The template a team made from the Coding pack records.
const CODING_TEMPLATE: &str = "coding";
/// Said to a bot's turn token on the gate (the auth layer refuses it first).
pub const GATE_REFUSAL: &str = "only the person approves a step";
/// The gate card's two choices; an answer other than these is a note asking for changes.
pub const APPROVE: &str = "Approve";
pub const ASK_CHANGES: &str = "Ask for changes";
/// The card's two choices when a review used up its rounds and still found things; an answer that
/// doesn't clearly pick the second sends the Build back.
pub const FIX_IT: &str = "Fix it";
pub const LEAVE_OPEN: &str = "Don’t fix it";
/// Characters of a note asking for changes kept at most.
pub const NOTE_CHARS: usize = 2000;
/// Characters of the change's title the card's line keeps (design.md §4).
const CARD_TITLE_CHARS: usize = 40;
/// The meta key of a gate card's chat message.
pub const GATE_KEY: &str = "stage_gate";

/// One change's read-modify-write at a time: a lead's turn and its hand-offs can end together.
static LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
/// Words in the turn kwnt starts for the next step ([`start_next`]), so it reads as kwnt's.
pub const NEXT_STEP: &str = "step is next";
/// That turn's line in the chat.
const NEXT_LABEL: &str = "Starting the next step";
/// The meta key on that turn's reply: `{change_id, step_id}`.
pub const NEXT_KEY: &str = "next_step";

/// What [`start_next`] knows of an open change, by change id. In memory only: after a restart a
/// moved step waits for the person's next message, as before #1784.
#[derive(Debug, Default)]
struct Starts {
    /// The step a finished one moved to, and since when, until its first turn starts.
    moved: Option<(String, chrono::DateTime<chrono::Utc>)>,
    /// Steps whose bot already got the step's block: a turn started them.
    started: BTreeSet<String>,
    /// Turns kwnt started for this change; at most one per step.
    auto: usize,
    /// The step the lead's turn from [`start_next`] is handing on, while that turn runs: the lead
    /// wearing a later step doesn't skip it ([`before_turn`]).
    handing: Option<String>,
    /// The moved step that waits for the person to check an earlier browser step ([`next_turn`]),
    /// until a turn starts it. Their answer there isn't a talk the watchdog keeps out of.
    checking: Option<String>,
    /// When the person last let the change go on without writing in its chat ([`went_on`]): a Stop
    /// from before that is over ([`stop_holds`]).
    went_on: Option<chrono::DateTime<chrono::Utc>>,
}

static STARTS: std::sync::Mutex<BTreeMap<String, Starts>> = std::sync::Mutex::new(BTreeMap::new());

fn with_starts<R>(change_id: &str, f: impl FnOnce(&mut Starts) -> R) -> R {
    let mut all = STARTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    f(all.entry(change_id.to_string()).or_default())
}

/// Whether `bot`'s turn is the lead's [`start_next`] turn handing step `step_id` on.
fn hands_on(c: &Change, bot: &str, step_id: &str) -> bool {
    bot == c.lead_bot_id && with_starts(&c.change_id, |s| s.handing.as_deref() == Some(step_id))
}

/// That turn is over.
fn handed_on(change_id: &str) {
    if let Some(s) = STARTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get_mut(change_id) {
        s.handing = None;
    }
}

fn forget_starts(change_id: &str) {
    STARTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(change_id);
}

/// The person let the work in chat `context_id` go on with a button that writes nothing there: Retry
/// or a late Allow on an approval card.
pub(super) async fn went_on(state: &AppState, context_id: &str) {
    if let Ok(Some(c)) = state.db.open_framework_change(context_id).await {
        with_starts(&c.change_id, |s| s.went_on = Some(chrono::Utc::now()));
    }
}

/// Whether the person pressed Stop on a reply in the chat of `c` and hasn't written there, or let it
/// go on ([`went_on`]), since. A turn that an archive, a move, a bot or the silent-turn sweep ended
/// is no such Stop: its line doesn't say it was the person's.
fn stop_holds(c: &Change, msgs: &[Message]) -> bool {
    let went_on = with_starts(&c.change_id, |s| s.went_on);
    msgs.iter()
        .rev()
        .take_while(|m| !super::routes::is_persons(m))
        .filter(|m| super::routes::persons_stop(m))
        .any(|m| went_on.is_none_or(|w| m.created_at.is_none_or(|t| t > w)))
}

/// The step `c` is on: the one that's now, else the one waiting on its card.
fn current_step(c: &Change) -> Option<String> {
    c.now_index().or_else(|| pending(c)).map(|i| c.steps[i].id.clone())
}

/// A step of `c` ended and the next one is now (`since`: when the turn that ended it began):
/// it waits for its first turn, unless a turn already started it, a card waits or `c` ended.
fn note_move(c: &Change, since: chrono::DateTime<chrono::Utc>) {
    if c.closed_at.is_some() || c.finished() || pending(c).is_some() {
        return;
    }
    let Some(now) = c.now_index() else {
        return;
    };
    let id = c.steps[now].id.clone();
    with_starts(&c.change_id, |s| {
        if !s.started.contains(&id) {
            s.moved = Some((id, since));
        }
    });
}

/// Step `step_id` of change `change_id` got its block: a turn started it.
fn mark_started(change_id: &str, step_id: &str) {
    with_starts(change_id, |s| {
        s.started.insert(step_id.to_string());
        if s.moved.as_ref().is_some_and(|(m, _)| m == step_id) {
            s.moved = None;
        }
        if s.checking.as_deref() == Some(step_id) {
            s.checking = None;
        }
    });
}

// ── The Coding pack's rules ─────────────────────────────────────────────────────────────────

/// The Coding pack's "Never without you" lines, as the pack writes them ("- Never merge, …").
pub fn pack_rules() -> &'static [String] {
    static RULES: OnceLock<Vec<String>> = OnceLock::new();
    RULES.get_or_init(|| {
        let Some(coding) = crate::teams::templates::get(CODING_TEMPLATE) else {
            return Vec::new();
        };
        let Some((_, after)) = coding.instructions.split_once("Never without you") else {
            return Vec::new();
        };
        after.lines().map(str::trim).take_while(|l| l.is_empty() || l.starts_with("- ")).filter(|l| !l.is_empty()).map(str::to_string).collect()
    })
}

/// The pack's rules `instructions` (a team's pinned text) doesn't carry word for word.
fn missing_rules(instructions: Option<&str>) -> Vec<&'static str> {
    let have = instructions.unwrap_or("");
    pack_rules().iter().filter(|r| !have.contains(r.as_str())).map(String::as_str).collect()
}

// ── Merging the person has always allowed (steps-honour-always-merge) ──────────────────────

/// The Coding pack's merge rule and kwant default's build step's last line (the pack's rule is
/// this with "- " before it).
pub const NEVER_MERGE: &str = "Never merge, push to the main branch, force-push, delete branches or tag a release. You merge.";
/// What [`NEVER_MERGE`] says when the person has always allowed merging: a merge is how the change
/// lands, so only merging and pushing to the main branch go; the rest stays theirs.
pub const MERGE_OK: &str = "Never force-push, delete branches or tag a release. The person has said to merge without asking: \
    once the pull request's checks pass, merge it yourself and say so.";
/// Superpowers' Finish step 5 (packs/methods/superpowers/stages/finish.md).
pub const FINISH_NEVER_MERGE: &str =
    "5. Never merge, push to the main branch, force-push or delete the branch. The person decides how it's integrated: wait for them.";
/// What Finish step 5 says when the person has always allowed merging.
pub const FINISH_MERGE_OK: &str = "5. The person has said to merge without asking: once the full test suite passes and the pull \
    request's checks are green (or the repo has no CI), squash-merge it yourself and say so. Never force-push or delete the branch.";
/// The Coding pack's never-merge line in its bots' own instructions, as packs/coding/pack.json
/// writes it: TechLead's, Frontend's and Backend's, QA's.
const OWN_NEVER_MERGE: [&str; 3] = [
    "Never merge, push to the main branch, force-push, delete branches or tag a release. The person merges.",
    "Never merge, push to the main branch or force-push. The person merges.",
    "Never merge, approve on the person's behalf, or push to the main branch.",
];

/// What the instructions a bot reads say about merging ([`merge_rule`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MergeRule {
    /// Nothing.
    Silent,
    /// Only the Coding pack's ready-made never-merge line, in the place named here: the person's
    /// later "Always allow" on merging is the newer word.
    ReadyMade(&'static str),
    /// A rule the person wrote, or a ready-made line they changed or added to. It wins over
    /// "Always allow": the bot is told nothing about merging.
    Theirs,
}

/// Whether `line` is about merging: it has a word with "merg" in it ("merge", "Mergen", "unmerged",
/// "automerge"; not "emergency", "emerging" or "submerged"), or it names "Always allow", as a line
/// under a ready-made one does ("This holds even with Always allow."). A word too many only leaves
/// a pull request open.
fn about_merging(line: &str) -> bool {
    let low = line.to_lowercase();
    let merging = |w: &str| w.contains("merg") && !w.starts_with("emerg") && !w.starts_with("submerg");
    low.split(|c: char| !c.is_alphanumeric()).any(merging) || low.contains("always allow")
}

/// Reads the pinned instructions of a team and of the channel the work was asked for in, and a
/// bot's own ([`own_words`]), line by line. Ready-made is the whole line exactly as the pack writes
/// it; in the team's text also as teams made before 0.9.40 have it ("The person merges."), with or
/// without its "- ". No channel comes with one, so every line about merging there is the person's.
/// When in doubt it is the person's: then the pull request stays open.
fn merge_rule(team: Option<&str>, channel: Option<&str>, own: &str) -> MergeRule {
    let team_ready = |l: &str| {
        let l = l.trim();
        let l = l.strip_prefix("- ").unwrap_or(l);
        l == NEVER_MERGE || l == OWN_NEVER_MERGE[0]
    };
    let own_ready = |l: &str| OWN_NEVER_MERGE.contains(&l.trim());
    if channel.is_some_and(|c| c.lines().any(about_merging)) {
        return MergeRule::Theirs;
    }
    let team = team.unwrap_or("");
    if team.lines().any(|l| about_merging(l) && !team_ready(l)) || own.lines().any(|l| about_merging(l) && !own_ready(l)) {
        return MergeRule::Theirs;
    }
    match (team.lines().any(team_ready), own.lines().any(own_ready)) {
        (true, true) => MergeRule::ReadyMade("the team's and your own instructions"),
        (true, false) => MergeRule::ReadyMade("the team's instructions"),
        (false, true) => MergeRule::ReadyMade("your own instructions"),
        (false, false) => MergeRule::Silent,
    }
}

/// What the person wrote for `kwant` itself: its instructions and its personality.
fn own_words(kwant: &Kwant) -> String {
    format!("{}\n{}", kwant.persona_prompt, kwant.soul)
}

/// Said with the grant's words wherever they are said, for a rule [`merge_rule`] can't see (one in
/// another language, or "leave my pull requests open").
pub const OTHER_MERGE_RULE_WINS: &str = "If your own, the team's or the channel's instructions have any other rule about merging, \
    or about leaving pull requests open, in any language, that rule wins: follow it.";

/// Added when the instructions in `place` carry the pack's merge rule ([`MergeRule::ReadyMade`]) and
/// the person has since always allowed merging: the step goes by the newer word.
fn merge_ok_over(place: &str) -> String {
    format!(
        "The person has since said to merge without asking: on this change, merge the pull request yourself once its checks pass, \
         whatever the ready-made \"Never merge\" line in {place} says. Force-pushing, deleting branches and tagging a release still \
         need them."
    )
}

/// `text` with its never-merge lines saying to merge, for a bot the person always allowed to.
fn merge_swapped(text: &str) -> String {
    text.replace(FINISH_NEVER_MERGE, FINISH_MERGE_OK).replace(NEVER_MERGE, MERGE_OK)
}

/// Whether the person has always allowed `bot` to merge to the main branch: a bot-wide "Always
/// allow" on a merge's floor card (`prod_floor`, `<space>:push_main`, in the bot's or the team's
/// space) or the same grant pressed team-wide for a team the bot is in.
pub async fn merge_ok(state: &AppState, bot: &str, spaces: &[&str]) -> bool {
    let kind = crate::mcp::risk_key::PROD_FLOOR;
    let values: Vec<String> = spaces.iter().filter(|s| !s.is_empty()).map(|s| format!("{s}:push_main")).collect();
    let bot_wide = state.db.list_bot_wide_allowed(bot).await.unwrap_or_default();
    if bot_wide.iter().any(|g| g.kind == kind && values.contains(&g.value)) {
        return true;
    }
    for v in &values {
        if state.db.team_wide_allows(bot, kind, v).await.unwrap_or(false) {
            return true;
        }
    }
    false
}

// ── …and in every other turn (always-merge-in-every-turn) ──────────────────────────────────

/// An ordinary turn's block when the person has always allowed merging. It grants nothing: the
/// floor check still decides every merge. Without it the grant only spoke in a step's block, so a
/// bot asked for a fix in plain words opened its pull request and stopped.
pub const MERGE_ANY_TURN: &str = "[Merging]\nThe person has said to merge without asking. When you open a pull request for work \
    they asked for, merge it yourself once its checks pass (or the repo has no CI), and say so. If the checks can't finish in this \
    turn, say that it isn't merged and why. Leave it open if they asked to review it first. Never force-push, delete branches or \
    tag a release.";
/// Added when the instructions in `place` carry the pack's merge rule, as [`merge_ok_over`] is for a
/// step.
fn merge_any_turn_over(place: &str) -> String {
    format!("This holds whatever the ready-made \"Never merge\" line in {place} says.")
}

/// Who an ordinary turn works for, as far as its options say ([`merge_block`]).
pub(super) enum Starter {
    /// The person's message or one of their routines.
    Person,
    /// A teammate's hand-off, by its id: whoever wrote in the chat it came from.
    HandOff(String),
    /// The turn doesn't say (an @mention in a chat, a lead hearing its results, a retry): whoever
    /// wrote last in its chat.
    Chat,
}

/// The "[Merging]" block of an ordinary turn, or nothing. The caller has checked that the turn has
/// tools, no step text and no plan lock, and works in a git repository. Nothing without the grant,
/// with a merge rule of the person's own in the team's, the channel's or the bot's instructions,
/// while a Framework change is open in the chat (its steps say when to merge), or when someone other
/// than the person is behind the turn.
pub(super) async fn merge_block(scope: &TurnScope, kwant: &Kwant, starter: Starter) -> String {
    let state = &scope.state;
    let team = match &scope.team_keys {
        // A failed read says nothing: the team's text may have a rule of the person's
        Some((id, _)) => match state.db.get_team(id).await {
            Ok(t) => t,
            Err(_) => return String::new(),
        },
        None => None,
    };
    let team_space = team.as_ref().map_or("", |t| t.space_id.as_str());
    if !merge_ok(state, &kwant.id, &[kwant.space_id.as_str(), team_space]).await {
        return String::new();
    }
    let hand_off = match &starter {
        Starter::HandOff(id) => Some(id.as_str()),
        Starter::Person | Starter::Chat => None,
    };
    let Some((chat, before)) = root_chat(state, scope.context_id(kwant), hand_off).await else {
        return String::new();
    };
    // The channel the work was asked for in, for a hand-off too; another chat has no instructions.
    // A failed read says nothing, as for the team
    let Ok(channel) = state.db.channel_instructions(&chat).await else {
        return String::new();
    };
    let team_text = team.as_ref().and_then(|t| t.instructions.as_deref());
    let over = match merge_rule(team_text, channel.as_deref(), &own_words(kwant)) {
        MergeRule::Theirs => return String::new(),
        MergeRule::ReadyMade(place) => format!(" {}", merge_any_turn_over(place)),
        MergeRule::Silent => String::new(),
    };
    // A failed read counts as an open change: say nothing rather than speak over its steps
    let Ok(open) = state.db.open_framework_change(&chat).await else {
        return String::new();
    };
    if open.is_some_and(|c| pending(&c).is_some() || !replaceable(&c, chrono::Utc::now())) {
        return String::new();
    }
    if !matches!(starter, Starter::Person) && !persons_chat(state, &chat, before).await {
        return String::new();
    }
    format!("\n\n{MERGE_ANY_TURN}{over} {OTHER_MERGE_RULE_WINS}")
}

/// The chat the work in `chat` was asked for in: up through the hand-offs, starting with
/// `hand_off` when the turn works on one. With it, when the first of them was made. `None` when it
/// can't be read or the hand-offs go too deep.
async fn root_chat(state: &AppState, mut chat: String, hand_off: Option<&str>) -> Option<(String, Option<chrono::DateTime<chrono::Utc>>)> {
    let mut before = None;
    if let Some(id) = hand_off {
        let d = state.db.get_delegation(id).await.ok().flatten()?;
        chat = d.origin_context()?.to_string();
        before = Some(d.created_at);
    }
    for _ in 0..MAX_HOPS {
        let Some(d) = state.db.delegation_for_thread(&chat).await.ok()? else {
            return Some((chat, before));
        };
        chat = d.origin_context()?.to_string();
        before = Some(d.created_at);
    }
    None
}

/// How many of a chat's newest messages [`persons_chat`] reads.
const ASKER_MESSAGES: i64 = 100;

/// Whether the person (or their routine) wrote last in `chat`, up to `before`, and no customer,
/// guest or connected agent writes there: with one in the chat, who asked for the work isn't
/// certain.
async fn persons_chat(state: &AppState, chat: &str, before: Option<chrono::DateTime<chrono::Utc>>) -> bool {
    let messages = state.db.list_messages(chat, ASKER_MESSAGES).await.unwrap_or_default();
    if messages.iter().any(crate::drivers::from_outsider) {
        return false;
    }
    let in_time = |m: &&Message| before.is_none_or(|b| m.created_at.is_none_or(|at| at <= b));
    messages.iter().rev().filter(in_time).find(|m| m.sender_role == "user").is_some_and(crate::drivers::from_person)
}

/// kwant default's plan step 5 ends with this approval line (packs/methods/kwant/stages/plan.md).
pub const WAIT_FOR_OK: &str = "For anything bigger, wait for the person's OK.";
/// What a step prompt says instead when the change doesn't stop after this step (`never`, or not
/// the `before_build` stop): no stop the person didn't choose.
pub const HAND_ON: &str = "For anything bigger, post the plan, then hand each step on.";
/// What a stop step's prompt says instead (df3b): the person approves before the next step starts.
pub const GATE_LINE: &str = "When it's ready, post it and end your reply with `Done:`. The person approves it on a card \
    before the next step starts, so don't hand the next step on yet.";

/// Whether a team's requests walk Framework steps: a team made from the Coding pack, a team whose
/// pinned instructions carry the pack's rules (one discovered from a repo), or a team the person
/// set to a Framework other than kwant default. Any other team (inbox, sales, …) is untouched:
/// kwant default's plan steps would be news there.
pub fn takes_part(framework_id: &str, template_id: Option<&str>, instructions: Option<&str>) -> bool {
    framework_id != DEFAULT_ID || template_id == Some(CODING_TEMPLATE) || (!pack_rules().is_empty() && missing_rules(instructions).is_empty())
}

/// The Framework a change runs: the team's, or kwant default with the reason when this build
/// doesn't have it or it isn't available.
pub fn resolve(framework_id: &str) -> (&'static Method, Option<String>) {
    let kwant = || methods::get(DEFAULT_ID).expect("kwant default is built in");
    match methods::get(framework_id) {
        Some(m) if m.available && !m.stages.is_empty() => (m, None),
        Some(m) => (kwant(), Some(format!("{} isn't available yet, so this change runs kwant default.", m.name))),
        None => (kwant(), Some(format!("There's no Framework called {framework_id:?} in this build, so this change runs kwant default."))),
    }
}

fn stage<'a>(method: &'a Method, step_id: &str) -> Option<&'a Stage> {
    method.stages.iter().find(|s| s.id == step_id)
}

/// The step ids of `method`'s `path`: `tracks.fewer` for "fewer" when the Framework has it, else `tracks.all`.
fn track<'a>(method: &'a Method, path: &str) -> &'a [String] {
    match (&method.tracks.fewer, path) {
        (Some(fewer), "fewer") if !fewer.is_empty() => fewer,
        _ => &method.tracks.all,
    }
}

/// The steps a change on `path` walks, the first one "now".
fn first_steps(method: &Method, path: &str) -> Vec<StepState> {
    track(method, path)
        .iter()
        .enumerate()
        .filter_map(|(i, id)| {
            let s = stage(method, id)?;
            Some(StepState { id: s.id.clone(), status: if i == 0 { "now" } else { "upcoming" }.into(), file_path: s.artifact_path.clone(), since: None })
        })
        .collect()
}

// ── Two paths (df6c) ────────────────────────────────────────────────────────────────────────

/// The person's message's `meta` key that carries their path pick (`steps_path` on the send).
pub const STEPS_PATH_KEY: &str = "steps_path";

/// A `steps_path` the person sent: "all" or "fewer"; anything else (or nothing) is no pick.
pub fn steps_path(sent: Option<&str>) -> Option<&'static str> {
    match sent.map(str::trim) {
        Some("all") => Some("all"),
        Some("fewer") => Some("fewer"),
        _ => None,
    }
}

/// The path pick a person's message carries ([`STEPS_PATH_KEY`] in its `meta`).
fn picked_path(msg: &Message) -> Option<&'static str> {
    let meta: serde_json::Value = msg.meta.as_deref().and_then(|m| serde_json::from_str(m).ok())?;
    steps_path(meta.get(STEPS_PATH_KEY)?.as_str())
}

/// The path a new change of `method` starts on, and who set it, for the person's `picked` path: a
/// one-path Framework always runs "all"; a two-path one runs the person's pick, or "all" until the
/// lead picks ([`PATH_BY_LEAD`]).
pub fn start_path(method: &Method, picked: Option<&str>) -> (&'static str, &'static str) {
    if method.tracks.fewer.as_ref().is_none_or(Vec::is_empty) {
        return ("all", PATH_BY_PERSON);
    }
    match steps_path(picked) {
        Some(p) => (p, PATH_BY_PERSON),
        None => ("all", PATH_BY_LEAD),
    }
}

/// The step labels of `method`'s `path`, joined: "Story plan, Build, Code review".
fn track_labels(method: &Method, path: &str) -> String {
    track(method, path).iter().map(|id| stage(method, id).map_or(id.as_str(), |s| s.label.as_str())).collect::<Vec<_>>().join(", ")
}

/// What the lead's block says while the lead picks the path (df6c). `None` for a one-path Framework.
pub fn path_note(method: &Method) -> Option<String> {
    method.tracks.fewer.as_ref().filter(|f| !f.is_empty())?;
    Some(format!(
        "Pick the path by the size of the change and say it in your plan on its own line: `Path: All steps` ({}) or \
         `Path: Fewer steps` ({}, for small fixes). Say it in this reply, before you hand any step on: once a step \
         has moved, the path stays as it is.",
        track_labels(method, "all"),
        track_labels(method, "fewer")
    ))
}

/// The path a reply's own `Path:` line names: "fewer" for `Path: Fewer steps`, "all" for
/// `Path: All steps` (markdown decoration and case aside); the first such line counts.
pub fn path_line(reply: &str) -> Option<&'static str> {
    const DECO: [char; 7] = ['*', '_', '-', '>', '`', '#', ' '];
    reply.lines().find_map(|line| {
        let bare = line.trim().trim_start_matches(DECO);
        let rest = bare.get(..5).filter(|h| h.eq_ignore_ascii_case("path:")).map(|_| &bare[5..])?;
        let what = rest.trim_matches(DECO).trim().to_lowercase();
        if what.starts_with("fewer") {
            Some("fewer")
        } else if what.starts_with("all") {
            Some("all")
        } else {
            None
        }
    })
}

/// framework-runs-itself: the `Done:` that finishes a step: a line of its own among the reply's
/// first three lines with words, or its last line, markdown decoration and case aside. Song-studio's
/// Brainstorm reply had `Done: docs/…-design.md approved` as its second line and a thousand
/// characters after it, and [`super::keep_going::done_line`] (last line only) missed it.
/// Only the stage engine reads it this way; every other `Done:` reader keeps the last line.
pub fn step_done_line(reply: &str) -> Option<String> {
    if let Some(d) = super::keep_going::done_line(reply) {
        return Some(d);
    }
    const DECO: [char; 7] = ['*', '_', '-', '>', '`', '#', ' '];
    reply.lines().map(str::trim).filter(|l| !l.trim_matches(DECO).is_empty()).take(3).find_map(|line| {
        let bare = line.trim_start_matches(DECO);
        let rest = bare.get(..5).filter(|h| h.eq_ignore_ascii_case("done:")).map(|_| &bare[5..])?;
        let what = rest.trim().trim_matches(['*', '_', '`', ' ']).trim();
        (!what.is_empty()).then(|| what.to_string())
    })
}

/// What a step block says in `never` instead of waiting for the person's yes.
pub const NEVER_LINE: &str = "This change runs without stopping for the person: its stop choice is \"never\". Where this step says \
    to ask the person to approve, review or say yes and to wait for it, don't: decide it yourself, say in your reply what you \
    decided, post it and end your reply with `Done:` and what you made. Ask the person only for something that can't be \
    undone or that the never-without-the-person rules keep for them.";

/// The approval waits a step's text asks for, and what `never` says instead.
const NEVER_SWAPS: [(&str, &str); 10] = [
    // Superpowers' Brainstorm and Plan (the specific ones first: they end in the general one)
    ("and ask the person to approve it. Until they say yes", "and that you settled it yourself. Until they say yes"),
    ("and ask the person to review it. Until they say yes", "and that you settled it yourself. Until they say yes"),
    ("Until they say yes, end with that question and no Done line.", "Don't wait for a yes: end with your `Done:` line."),
    (" once they have.", "."),
    ("Ask the person to approve the design and wait for their yes.", "Settle the design yourself; don't ask the person to approve it."),
    ("Ask the person to review the plan and wait for their yes before anything is built.", "Settle the plan yourself; don't ask the person to review it first."),
    ("Their yes sets `status: final`.", "Set `status: final` yourself once it is ready."),
    ("Then wait for the person's yes.", "Then go on."),
    // BMad's Stories
    (
        "Show the person the split and the order, with your reasons. Their yes approves the breakdown; starting the build is a separate yes.",
        "Post the split and the order, with your reasons, and settle the breakdown yourself.",
    ),
    // Spec Kit's Implement, on open checklist items
    (
        "If any item is open, stop and ask the person whether to build anyway; wait for their yes.",
        "If any item is open, decide yourself whether to build anyway and say why.",
    ),
];

/// framework-runs-itself: a step's block for a change whose stop choice is `never`: the step's
/// "wait for their yes" lines say to decide and move on, and [`NEVER_LINE`] says so for any the
/// swaps miss. The pack's never-without-the-person rules stay as they are.
pub fn never_block(block: &str) -> String {
    if block.is_empty() {
        return String::new();
    }
    let mut out = block.to_string();
    for (from, to) in NEVER_SWAPS {
        out = out.replace(from, to);
    }
    format!("{out}\n\n{NEVER_LINE}")
}

/// Whether no step of `c` has moved yet: the first is "now", the rest "upcoming", none waits.
fn untouched(c: &Change) -> bool {
    c.gate.is_none() && c.steps.iter().enumerate().all(|(i, s)| s.status == if i == 0 { "now" } else { "upcoming" })
}

/// Whether `bot_id`'s turn moves `c` on to the next step it wears. Never the lead's: it takes every
/// message of the person, so its turn isn't starting a later step (df6c: on fewer steps a lead that
/// wears only Code review would else hold the Story plan before its bot wrote it; #1781: the lead's
/// turn after Propose's approval wears Archive, and it marked Apply done with no code). The lead
/// moves its own steps with `Done:`.
fn moves_on(c: &Change, bot_id: &str) -> bool {
    bot_id != c.lead_bot_id
}

/// The lead's reply settles a change whose lead picks the path: `Path: Fewer steps` while no step
/// has moved starts it again on `tracks.fewer`, the first of those steps "now"; anything else keeps
/// "all". Either way the path is settled ([`PATH_BY_LEAD_PICKED`]) and never changes again.
/// Whether anything changed.
fn lead_pick(c: &mut Change, method: &Method, said: Option<&str>) -> bool {
    if c.path_by != PATH_BY_LEAD {
        return false;
    }
    if said == Some("fewer") && untouched(c) && start_path(method, Some("fewer")).0 == "fewer" {
        c.path = "fewer".into();
        c.steps = first_steps(method, "fewer");
    }
    c.path_by = PATH_BY_LEAD_PICKED.into();
    true
}

/// The first line with words, without the bots it's addressed to: "@TL1 fix the login button" is
/// titled "fix the login button" (also "@TL1, @Be1: …").
fn title_of(text: &str) -> String {
    let line = text.lines().map(without_mentions).find(|l| !l.is_empty()).unwrap_or("A change");
    let t: String = line.chars().take(TITLE_CHARS).collect();
    if line.chars().count() > TITLE_CHARS {
        format!("{}…", t.trim_end())
    } else {
        t
    }
}

/// `line` trimmed, without its leading `@name` words and the `,`/`:` after them.
fn without_mentions(line: &str) -> &str {
    let mut rest = line.trim();
    while let Some(after) = rest.strip_prefix('@') {
        let end = after.find(|c: char| c.is_whitespace() || c == ',' || c == ':').unwrap_or(after.len());
        rest = after[end..].trim_start_matches(|c: char| c.is_whitespace() || c == ',' || c == ':');
    }
    rest
}

/// Whether `bot` wears the role of step `step_id`.
fn wears(method: &Method, hats: &[Hat], bot: &str, step_id: &str) -> bool {
    let Some(s) = stage(method, step_id) else {
        return false;
    };
    hats.iter().any(|h| h.bot_id == bot && h.role_ids.contains(&s.role_id))
}

fn role_label<'a>(method: &'a Method, role_id: &str) -> &'a str {
    method.roles.iter().find(|r| r.role_id == role_id).map_or("", |r| r.label.as_str())
}

/// The prompt block for step `step_id` of `method`, worn in the `hat_label` hat: the step's text
/// ([`super::frameworks::stage_block`]), the pack's rules the team's pinned `instructions` lack,
/// and on the last step the request for proof. Pure, so the pack-rules test can read every step.
/// `channel`: the pinned instructions of the channel the change runs in, and `own`: what the person
/// wrote for the bot itself ([`own_words`]), both read only for their merge rule.
/// `stops`: the change stops for the person after this step ([`stops_after`]).
/// `merge_ok`: the person has always allowed this bot to merge ([`merge_ok`]), so the never-merge
/// lines say to merge once the checks pass instead (steps-honour-always-merge). A merge rule of the
/// person's own ([`MergeRule::Theirs`]) counts as no grant: the step keeps its never-merge lines.
#[allow(clippy::too_many_arguments)]
pub fn step_block(
    method: &Method,
    step_id: &str,
    hat_label: &str,
    instructions: Option<&str>,
    channel: Option<&str>,
    own: &str,
    last: bool,
    fallback: Option<&str>,
    stops: bool,
    merge_ok: bool,
) -> Option<String> {
    // The plan's approval line says what really happens: a stop when the change's stop choice
    // has one here (df3b), else a hand-on line, so there is no stop the person didn't choose
    let text = super::frameworks::stage_block(&method.id, step_id, hat_label)?;
    let rule = merge_rule(instructions, channel, own);
    let merge_ok = merge_ok && rule != MergeRule::Theirs;
    let text = if merge_ok { merge_swapped(&text) } else { text };
    let mut block = match (stops, text.contains(WAIT_FOR_OK)) {
        (true, true) => text.replace(WAIT_FOR_OK, GATE_LINE),
        (true, false) => format!("{text}\n\n{GATE_LINE}"),
        (false, _) => text.replace(WAIT_FOR_OK, HAND_ON),
    };
    if let Some(why) = fallback {
        block.push_str(&format!("\n\n({why})"));
    }
    let missing = missing_rules(instructions);
    if !missing.is_empty() {
        block.push_str("\n\nOn every step, never without the person:\n");
        let lines: Vec<String> = missing.iter().map(|r| if merge_ok { merge_swapped(r) } else { (*r).to_string() }).collect();
        block.push_str(&lines.join("\n"));
    }
    if merge_ok {
        block.push_str("\n\n");
        if let MergeRule::ReadyMade(place) = rule {
            block.push_str(&format!("{} ", merge_ok_over(place)));
        }
        block.push_str(OTHER_MERGE_RULE_WINS);
    }
    if last {
        block.push_str(
            "\n\nThis is the change's last step. When you say it works, show the proof in your reply: the test \
             command's output (for example \"test result: ok. 12 passed\"), a screenshot, or the path of the file it made.",
        );
    }
    Some(block)
}

// ── Proof ───────────────────────────────────────────────────────────────────────────────────

/// What a last step's reply shows.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Proof {
    /// Test output, a screenshot or a file that exists.
    pub found: bool,
    /// What the test output says: `None` when there is none.
    pub tests_passed: Option<bool>,
}

/// Reads a reply for proof: test output (`test result: ok`, `12 passed`, `3 failed`,
/// `test result: FAILED`, `2 FAILED`), or, only in a reply that ends with `Done:`, a screenshot (an
/// image link or file) or a file path in backticks that exists in `folder`. A progress message or a
/// question that names a file isn't proof (QA F2); "no tests failed" isn't a failure (QA F3).
pub fn proof(reply: &str, folder: Option<&FsPath>) -> Proof {
    let low = reply.to_lowercase();
    let words: Vec<&str> = low.split(|c: char| !(c.is_ascii_alphanumeric() || c == ':')).filter(|w| !w.is_empty()).collect();
    let count = |w: &str| w.parse::<u64>().is_ok_and(|n| n > 0);
    // "12 passed", "3 failed", and "12 tests pass" / "3 tests failed"
    let counted = |says: &dyn Fn(&str) -> bool| {
        words.windows(2).any(|w| count(w[0]) && says(w[1])) || words.windows(3).any(|w| count(w[0]) && w[1].starts_with("test") && says(w[2]))
    };
    let failed = low.contains("test result: failed") || counted(&|w| w.starts_with("failed") || w.starts_with("failing"));
    let passed = low.contains("test result: ok")
        || counted(&|w| w == "pass" || ["passed", "passing", "passes"].iter().any(|h| w.starts_with(h)))
        || low.contains("all tests pass")
        || low.contains("tests passed");
    let tests_passed = if failed {
        Some(false)
    } else if passed {
        Some(true)
    } else {
        None
    };
    let done = super::keep_going::done_line(reply).is_some();
    let image = done && (image_link(reply) || folder.is_some_and(|dir| named_image(reply, dir)));
    let file = done
        && folder.is_some_and(|dir| {
            reply.split('`').skip(1).step_by(2).map(str::trim).filter(|p| !p.is_empty() && !p.contains(char::is_whitespace)).any(|p| {
                super::missions::checks::inside(dir, p).is_ok_and(|real| real.is_file())
            })
        });
    Proof { found: tests_passed.is_some() || image || file, tests_passed }
}

const IMAGE_EXTS: [&str; 5] = [".png", ".jpg", ".jpeg", ".webp", ".gif"];

fn is_image_path(p: &str) -> bool {
    let low = p.to_lowercase();
    IMAGE_EXTS.iter().any(|ext| low.len() > ext.len() && low.ends_with(ext))
}

/// A markdown image link to an image file: `![alt](shots/after.png)`. The word "screenshot" next
/// to ".png" isn't one ("I could not take a screenshot (no .png made)").
fn image_link(reply: &str) -> bool {
    reply.split("![").skip(1).any(|rest| {
        rest.split_once("](")
            .and_then(|(_, target)| target.split_once(')'))
            .is_some_and(|(target, _)| target.split_whitespace().next().is_some_and(is_image_path))
    })
}

/// An image file the reply names that exists inside `dir` (the same check as other files).
fn named_image(reply: &str, dir: &FsPath) -> bool {
    reply
        .split(|c: char| c.is_whitespace() || "`'\"()[]<>,;".contains(c))
        .map(|w| w.trim_end_matches(['.', ':', '!', '?']))
        .filter(|w| is_image_path(w))
        .any(|w| super::missions::checks::inside(dir, w).is_ok_and(|real| real.is_file()))
}

// ── Moving steps ────────────────────────────────────────────────────────────────────────────

/// Step `idx` is done; the next upcoming one is now. After a last fix that one comes after the
/// review, which stays done ([`review_loop`]).
fn complete(c: &mut Change, idx: usize) {
    c.steps[idx].status = "done".into();
    if let Some(next) = c.steps[idx + 1..].iter_mut().find(|s| s.status == "upcoming") {
        next.status = "now".into();
        next.since = Some(chrono::Utc::now());
    }
}


/// Whether no step comes after `idx`: it is the last, or the ones after it are over (a last fix
/// with the review as the last step).
fn is_last(c: &Change, idx: usize) -> bool {
    !c.steps[idx + 1..].iter().any(|s| s.status == "upcoming")
}

/// The chain ended: the current step is done when `ok` (its check passed) and else waiting; the
/// steps after it are skipped.
fn end(c: &mut Change, ok_now: bool) {
    for s in &mut c.steps {
        match s.status.as_str() {
            "now" => s.status = if ok_now { "done" } else { "waiting" }.into(),
            "upcoming" => s.status = "skipped".into(),
            _ => {}
        }
    }
    c.gate = None;
}

/// [`end`], and the change's open card is dismissed with it (df3b): a card left open could only
/// be answered into nothing. The card shows it dismissed and a late answer is refused.
async fn end_change(state: &AppState, c: &mut Change, ok_now: bool) {
    let card = c.gate.as_ref().and_then(|g| g.question_id.clone());
    end(c, ok_now);
    if let Some(qid) = card {
        super::questions::cancel_without_waiter(state, &qid).await;
    }
}

// ── The person's gates (df3b) ───────────────────────────────────────────────────────────────

/// Where the build starts: the step called "build", else the first a developer wears, else the last.
fn build_index(method: &Method, steps: &[StepState]) -> usize {
    steps
        .iter()
        .position(|s| s.id == "build")
        .or_else(|| steps.iter().position(|s| stage(method, &s.id).is_some_and(|st| st.role_id == "dev")))
        .unwrap_or(steps.len().saturating_sub(1))
}

/// Whether a change with stop choice `mode` stops for the person after step `idx`: only a step
/// whose gate is "person" and that isn't the last, and then
/// - `every`: at each one;
/// - `before_build` (and an unknown or empty choice, as a df3a change without one): at the last
///   one before the build, so once;
/// - `never`: not at all.
pub fn stops_after(method: &Method, steps: &[StepState], mode: &str, idx: usize) -> bool {
    let person = |i: usize| steps.get(i).and_then(|s| stage(method, &s.id)).is_some_and(|st| st.gate == "person");
    if idx + 1 >= steps.len() || !person(idx) {
        return false;
    }
    match mode {
        "every" => true,
        "never" => false,
        _ => {
            let build = build_index(method, steps);
            idx < build && !(idx + 1..build).any(person)
        }
    }
}

/// The step that waits for the person's approval, if one does.
fn pending(c: &Change) -> Option<usize> {
    let g = c.gate.as_ref()?;
    c.steps.iter().position(|s| s.id == g.step_id && s.status == "waiting")
}

/// Step `idx` is finished and waits for the person: "waiting", with a gate whose card isn't asked yet.
fn hold(c: &mut Change, idx: usize) {
    c.steps[idx].status = "waiting".into();
    c.gate = Some(Gate { step_id: c.steps[idx].id.clone(), question_id: None, asked_at: chrono::Utc::now() });
    c.gate_note = None;
}

/// The person approved the waiting step: it is done and the next one is now. `false` when none waits.
fn approve(c: &mut Change) -> bool {
    let Some(idx) = pending(c) else {
        return false;
    };
    c.gate = None;
    c.gate_note = None;
    complete(c, idx);
    true
}

/// The person asked for changes: the waiting step is now again, with their note for its bot.
fn ask_changes(c: &mut Change, note: Option<&str>) -> bool {
    let Some(idx) = pending(c) else {
        return false;
    };
    c.steps[idx].status = "now".into();
    c.gate = None;
    c.gate_note = note
        .map(without_mentions)
        .filter(|n| !n.is_empty() && !n.eq_ignore_ascii_case(ASK_CHANGES))
        .map(|n| n.chars().take(NOTE_CHARS).collect());
    true
}

/// The current step `now` is finished: it waits for the person when the change stops after it
/// (df3b), else it is done and the next step is now. Never more than this one step.
fn finish(c: &mut Change, method: &Method, now: usize) {
    if review_step(method, &c.steps, now) {
        c.drive.findings = None; // over without new findings: nothing is left open
    }
    if stops_after(method, &c.steps, &c.stop_mode, now) {
        hold(c, now);
    } else {
        complete(c, now);
    }
}

// ── Review → fix → review (framework-runs-itself) ──────────────────────────────────────────

/// Whether step `idx` reviews the build: after the build, worn by a reviewer or QA.
fn review_step(method: &Method, steps: &[StepState], idx: usize) -> bool {
    idx > build_index(method, steps) && steps.get(idx).and_then(|s| stage(method, &s.id)).is_some_and(|st| st.role_id == "reviewer" || st.role_id == "qa")
}

/// What a review's `Done:` (and reply) found that must be fixed: its counts of "critical",
/// "important" or "high" ("0 critical, 1 important, 3 minor"; BMad's "4 findings (1 high)"),
/// Spec Kit's "<n> tasks appended" ([`counted_findings`]), and, with no count at all, a verdict
/// "ready after the fixes".
pub fn review_findings(done: &str, reply: &str) -> u32 {
    match counted_findings(done) {
        Some(f) => f.total(),
        None => {
            let said = reply.to_lowercase();
            u32::from(said.contains("ready after the fixes") && !said.contains("ready to finish"))
        }
    }
}

impl Found {
    /// The last review's, as the change keeps them.
    fn kept(c: &Change) -> Found {
        Found { critical: c.drive.critical, important: c.drive.important, other: c.drive.other }
    }

    /// "1 critical and 2 important things to fix", "1 important thing to fix", "3 things to fix";
    /// "things to fix" when the number isn't known.
    fn words(self) -> String {
        let things = |n: u32| if n == 1 { "thing to fix" } else { "things to fix" };
        match (self.critical, self.important) {
            _ if self.other > 0 => self.plain(),
            (0, 0) => things(0).into(),
            (0, n) => format!("{n} important {}", things(n)),
            (n, 0) => format!("{n} critical {}", things(n)),
            (k, n) => format!("{k} critical and {n} important {}", things(n)),
        }
    }

    /// [`Found::words`] without the levels.
    fn plain(self) -> String {
        match self.total() {
            0 => "things to fix".into(),
            1 => "1 thing to fix".into(),
            n => format!("{n} things to fix"),
        }
    }
}

/// What a review's findings did to a change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReviewMove {
    /// The Build is "now" again, with the findings in its block.
    Back,
    /// The rounds are used up and nothing critical is open, in `never`: the Build is "now" one last
    /// time, and no review follows it.
    LastFix,
    /// The rounds are used up: the review waits for the person with its open findings.
    Held,
}

/// Review step `now` ended with `found` findings to fix: the Build is "now" again and the steps
/// from it to the review are "upcoming", until [`MAX_REVIEW_ROUNDS`]. Then a change that never stops
/// gets one last fix when nothing critical is open, once; any other waits for the person
/// ([`review_gate`]). There it also waits when the review may have left something critical open and
/// doesn't count it ([`may_be_critical`]). `None` when there is nothing to fix or no build before it.
fn review_loop(c: &mut Change, method: &Method, now: usize, found: u32, reply: &str) -> Option<ReviewMove> {
    if !review_step(method, &c.steps, now) {
        return None;
    }
    let done = step_done_line(reply);
    let mut counts = done.as_deref().and_then(counted_findings).unwrap_or_default();
    let unsure = c.stop_mode == "never"
        && c.drive.review_rounds >= MAX_REVIEW_ROUNDS
        && counts.critical == 0
        && done.as_deref().is_some_and(|d| may_be_critical(d, reply));
    if found == 0 && !unsure {
        return None;
    }
    if unsure {
        counts = Found::default(); // its card says "things to fix", not a number that may be wrong
    }
    let build = build_index(method, &c.steps);
    if build >= now {
        return None;
    }
    let findings: String = reply.trim().chars().take(FINDINGS_CHARS).collect();
    c.drive.findings = Some(findings);
    let Found { critical, important, other } = counts;
    (c.drive.critical, c.drive.important, c.drive.other) = (critical, important, other);
    c.drive.fix_asked = None;
    if c.drive.review_rounds >= MAX_REVIEW_ROUNDS {
        if c.stop_mode != "never" || critical > 0 || unsure || c.drive.last_fix {
            hold(c, now);
            return Some(ReviewMove::Held);
        }
        c.drive.last_fix = true;
        send_back(c, build, now, false);
        return Some(ReviewMove::LastFix);
    }
    c.drive.review_rounds += 1;
    send_back(c, build, now, true);
    Some(ReviewMove::Back)
}

/// The Build (`build`) is "now" again after review step `review`. `again`: the steps from it to the
/// review run again too; else they stay done and the step after the review follows the Build.
fn send_back(c: &mut Change, build: usize, review: usize, again: bool) {
    c.steps[build].status = "now".into();
    c.steps[build].since = Some(chrono::Utc::now());
    for s in &mut c.steps[build + 1..=review] {
        s.status = if again { "upcoming" } else { "done" }.into();
    }
    // Each of those steps gets a turn again
    let ids: Vec<String> = c.steps[build..=review].iter().map(|s| s.id.clone()).collect();
    with_starts(&c.change_id, |s| {
        for id in &ids {
            s.started.remove(id);
        }
    });
}

/// The review that waits for the person because its rounds are used up and it still found things,
/// if one does. A change saved by an older kwnt says so too: a clean review clears its findings.
fn review_gate(c: &Change, method: &Method) -> Option<usize> {
    pending(c).filter(|&i| review_step(method, &c.steps, i) && c.drive.review_rounds >= MAX_REVIEW_ROUNDS && c.drive.findings.is_some())
}

/// Words around a choice that change nothing about it ("ok, don't fix it please").
const CHOICE_FILLER: [&str; 12] = ["ok", "okay", "yes", "no", "just", "please", "thanks", "thank", "you", "lets", "let's", "then"];

/// The bare answers that go on with the findings open.
const NO_FIX: [&str; 13] = [
    "don't fix it", "dont fix it", "do not fix it", "don't fix them", "dont fix them", "do not fix them", "skip the fix", "skip it", "skip",
    "leave it", "leave them", "leave it open", "leave them open",
];

/// Whether the answer on a [`review_gate`]'s card goes on with the findings open: only that choice,
/// bare. A plain no does too, but on a card an older kwnt asked (`older`) it answers "Approve?", so
/// there it doesn't and "Approve" does. A plain yes doesn't say which of the two it means.
fn leaves_open(answer: &str, older: bool) -> bool {
    let a = without_mentions(answer).to_lowercase().replace('\u{2019}', "'");
    let all: Vec<&str> = a.split(|c: char| !c.is_alphanumeric() && c != '\'').filter(|w| !w.is_empty()).collect();
    let words: Vec<&str> = all.iter().copied().filter(|w| !CHOICE_FILLER.contains(w)).collect();
    NO_FIX.contains(&words.join(" ").as_str())
        || (!older && words.is_empty() && all.contains(&"no") && !all.contains(&"yes"))
        || (older && words.first().is_some_and(|w| w.starts_with("approve")) && approves(answer))
}

/// What an answer at a [`review_gate`] means ([`meant`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Meant {
    /// The Build goes again, with what they wrote as its note.
    Fix,
    /// The next step, with the findings open.
    GoOn,
    /// Neither: a question, a wait, or words that don't say which. The card stays open.
    NotYet,
}

/// How much one clause of an answer says ([`clause`]); the strongest clause decides ([`meant`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Says {
    /// What they want, without telling anyone to do it ("it should be blue").
    Wish,
    /// Nothing that starts work ("the reviewer is wrong").
    Unclear,
    /// Work to do ("cover the retry").
    Work,
    /// A question or a wait. It wins over work beside it: a Build that starts by mistake costs more
    /// than one more answer.
    Hold,
}

/// Words that say nothing at the start of a clause, besides [`YES`].
const LEAD_IN: [&str; 24] = [
    "ok", "okay", "no", "please", "pls", "thanks", "thank", "you're", "lets", "let's", "then", "and", "so", "well", "hmm", "oh", "hey", "hi",
    "sorry", "actually", "also", "first", "right", "great",
];
const YES: [&str; 6] = ["yes", "yeah", "yep", "yup", "sure", "absolutely"];
/// What to do with the findings, as an order or a request.
const WORK: [&str; 56] = [
    "fix", "repair", "solve", "resolve", "address", "handle", "correct", "cover", "test", "add", "keep", "remove", "delete", "drop", "change",
    "replace", "rename", "move", "use", "make", "update", "write", "rewrite", "revert", "restore", "undo", "refactor", "clean", "split", "put",
    "set", "adjust", "tweak", "include", "ensure", "apply", "implement", "simplify", "limit", "swap", "do", "try", "start", "run", "build",
    "rebuild", "improve", "finish", "check", "show", "return", "document", "log", "validate", "merge", "redo",
];
/// [`WORK`] that asks for a look, not a fix, in "can you …?".
const LOOK: [&str; 4] = ["check", "show", "finish", "merge"];
const WAIT: [&str; 18] = [
    "wait", "hold", "hang", "stop", "pause", "cancel", "abort", "later", "tomorrow", "maybe", "perhaps", "nope", "nah", "nevermind", "unsure",
    "idk", "dunno", "tell",
];
const EXPLAIN: [&str; 8] = ["explain", "describe", "clarify", "elaborate", "remind", "summarize", "summarise", "list"];
const WHICH: [&str; 11] = ["which", "what", "what's", "whats", "why", "who", "who's", "whose", "how", "how's", "hows"];
const IS_IT: [&str; 27] = [
    "is", "are", "am", "was", "were", "does", "did", "has", "will", "would", "could", "can", "should", "shall", "may", "might", "isn't", "aren't",
    "wasn't", "doesn't", "didn't", "can't", "couldn't", "won't", "wouldn't", "shouldn't", "any",
];
/// "I …" with one of these is about the person's own next move, not the Build's.
const THINK: [&str; 21] = [
    "know", "see", "think", "look", "check", "decide", "read", "ask", "understand", "sure", "unsure", "back", "wait", "hold", "stop", "info",
    "information", "details", "time", "later", "wondering",
];

/// The clauses of `text`: their words, whether they open their sentence, and whether it ends in "?".
fn clauses(text: &str) -> Vec<(Vec<&str>, bool, bool)> {
    let mut all = Vec::new();
    for line in text.lines() {
        let (mut from, mut words) = (all.len(), Vec::new());
        for token in line.split_whitespace().chain(["."]) {
            let end = token.trim_end_matches(['"', '\'', ')', '”', '*']);
            let word = token.trim_matches(|c: char| !c.is_alphanumeric());
            if !word.is_empty() && word != "but" {
                words.push(word);
            }
            let sentence = end.ends_with(['.', '!', '?', '…']);
            if (sentence || word.is_empty() || word == "but" || end.ends_with([',', ';', ':'])) && !words.is_empty() {
                all.push((std::mem::take(&mut words), all.len() == from, false));
            }
            if sentence {
                all[from..].iter_mut().for_each(|c| c.2 = end.ends_with('?'));
                from = all.len();
            }
        }
    }
    all
}

/// What one clause says, without its [`LEAD_IN`]; `None` when nothing is left. `opens`, `asks`: it
/// opens its sentence, and that ends in "?" (so "…, which is slow" is no question).
fn clause(words: &[&str], opens: bool, asks: bool) -> Option<Says> {
    let at = words.iter().position(|w| !LEAD_IN.contains(w) && !YES.contains(w))?;
    let mut w = &words[at..];
    let of = |i: usize| w.get(i).copied().unwrap_or("");
    if ["just", "only"].contains(&of(0)) {
        if w.len() == 1 || (!asks && !WORK.contains(&of(1)) && !WAIT.contains(&of(1)) && !["don't", "dont", "a", "one"].contains(&of(1))) {
            return Some(if w.len() == 1 { Says::Unclear } else { Says::Work }); // "only the first one"
        }
        w = &w[1..];
    }
    let of = |i: usize| w.get(i).copied().unwrap_or("");
    let (first, second, last) = (of(0), of(1), of(w.len() - 1));
    let question = opens || asks;
    let them = ["you", "we", "i", "they"];
    let work = |i: usize| WORK.contains(&of(i));

    if WAIT.contains(&first)
        || EXPLAIN.contains(&first)
        || ["later", "tomorrow", "tonight"].contains(&last)
        || (first == "not" && ["yet", "now", "sure", "today"].contains(&second))
        || (asks && WHICH.contains(&last))
        || matches!((first, second), ("never", "mind") | ("let", "me") | ("do", "nothing") | ("give" | "show" | "send", "me" | "us"))
        || (["one", "a"].contains(&first) && ["moment", "sec", "second", "minute", "min"].contains(&second))
    {
        return Some(Says::Hold);
    }
    let not = if ["don't", "dont"].contains(&first) { 1 } else if (first, second) == ("do", "not") { 2 } else { 0 };
    if not > 0 {
        let put_off = ["yet", "now", "until", "before", "today"].iter().any(|p| w.contains(p)) || last == "anything";
        return Some(match of(not) {
            "start" | "begin" | "build" | "proceed" | "continue" | "go" | "run" | "do" => Says::Hold,
            "fix" | "change" | "touch" | "bother" if put_off => Says::Hold,
            "skip" | "leave" | "ignore" | "forget" | "miss" => Says::Work,
            _ => Says::Unclear,
        });
    }
    // "can you …": a request when it names work, else a question
    if ["can", "could", "would", "can't", "couldn't"].contains(&first) && ["you", "we"].contains(&second) {
        let i = (2..w.len()).find(|&i| !["please", "just", "also", "only", "first", "then", "at", "least"].contains(&of(i))).unwrap_or(w.len());
        return Some(if work(i) && !LOOK.contains(&of(i)) { Says::Work } else { Says::Hold });
    }
    if WHICH.contains(&first)
        || IS_IT.contains(&first)
        || (["when", "where"].contains(&first) && IS_IT.contains(&second))
        || (["do", "have"].contains(&first) && them.contains(&second))
    {
        return Some(if question { Says::Hold } else { Says::Unclear });
    }
    if work(0) || (first == "go" && ["ahead", "for", "with"].contains(&second)) {
        return Some(Says::Work);
    }
    if first == "you" && ["can", "could", "should", "must", "may"].contains(&second) && work(2) {
        return Some(Says::Work);
    }
    if let Some(i) = w.iter().position(|w| ["should", "must"].contains(w)) {
        return Some(if work(i + 1) || of(i + 1) == "be" { Says::Wish } else { Says::Unclear });
    }
    if ["i", "i'm", "im", "i'll", "i'd", "we", "we'll"].contains(&first) {
        if w.iter().any(|w| THINK.contains(w)) {
            return Some(Says::Hold);
        }
        if w.iter().any(|w| ["want", "need", "like", "prefer"].contains(w)) {
            return Some(Says::Wish);
        }
    }
    Some(if ["approve", "approved"].contains(&first) { Says::Wish } else { Says::Unclear })
}

/// What the person's `answer` at a [`review_gate`] means. Its strongest clause decides ([`Says`]),
/// so a question mark alone makes no question ("can you fix only the first one?") and a note may
/// open with a yes or a no. What doesn't say which of the two it wants is [`Meant::NotYet`].
fn meant(answer: &str, older: bool) -> Meant {
    let said = own_text(answer);
    let text = without_mentions(said).trim().to_lowercase().replace('\u{2019}', "'");
    let asks = text.ends_with('?');
    if !asks && leaves_open(said, older) {
        return Meant::GoOn;
    }
    if !text.contains(char::is_alphanumeric) {
        // An empty answer is an older kwnt's "Ask for changes" without a note
        let yes = answer.trim().is_empty() || text.contains(['✓', '✔', '✅', '👍', '👌']);
        return if yes { Meant::Fix } else { Meant::NotYet };
    }
    if fix_request(said).is_none() {
        return Meant::Fix;
    }
    let all = clauses(&text);
    let agreed = all.first().is_some_and(|(words, ..)| YES.contains(&words[0]));
    let says = all.iter().filter_map(|(words, opens, asks)| {
        Some(match clause(words, *opens, *asks)? {
            Says::Unclear if agreed && !asks => Says::Wish, // "yes, the retry too"
            Says::Wish if *asks => Says::Unclear,
            says => says,
        })
    });
    match says.max() {
        Some(Says::Work | Says::Wish) => Meant::Fix,
        Some(_) => Meant::NotYet,
        // "ok, thanks"; a no to an older card's "Approve?" asks for the fix
        None => {
            let has = |word: &dyn Fn(&str) -> bool| all.iter().any(|(words, ..)| words.iter().any(|w| word(w)));
            let yes = has(&|w| YES.contains(&w) || ["ok", "okay"].contains(&w));
            let no = has(&|w| w == "no");
            if !asks && ((yes && !no) || (older && no)) { Meant::Fix } else { Meant::NotYet }
        }
    }
}

/// What the person's answer asks the Build for beyond the findings; `None` when it only says to fix
/// them ("Fix it", an older card's "Ask for changes", a plain yes).
fn fix_request(answer: &str) -> Option<String> {
    let a = without_mentions(answer);
    let a = a.trim();
    let bare = a.trim_end_matches(['.', '!', ' ']);
    if !bare.contains(char::is_alphanumeric) || approves(a) || [FIX_IT, ASK_CHANGES].iter().any(|w| bare.eq_ignore_ascii_case(w)) {
        return None;
    }
    Some(a.chars().take(NOTE_CHARS).collect())
}

/// The person's answer to the step that waits: at a [`review_gate`] the Build goes again with the
/// findings, or the change goes on with them open; at any other gate the step is approved or goes
/// again. `older`: the card is one an older kwnt asked ([`older_card`]). `false` when none waits,
/// or the answer picks neither ([`Meant::NotYet`]).
fn answer_gate(c: &mut Change, method: &Method, answer: &str, older: bool) -> bool {
    if review_gate(c, method).is_none() {
        return if approves(answer) || names_the_step(answer) { approve(c) } else { ask_changes(c, Some(answer)) };
    }
    match meant(answer, older) {
        Meant::GoOn => go_on_open(c),
        Meant::Fix => fix_open(c, method, fix_request(answer).as_deref()),
        Meant::NotYet => false,
    }
}

/// On the person's message that answered neither choice of an open card: that card's question id.
/// The card counts as asked again after it (`router::sticky`), so their next words can answer it.
pub const KEPT_KEY: &str = "kept_card";

/// Whether `answer` leaves `q` open: `q` is the card of a review that waits for the person, and the
/// answer picks neither choice ([`Meant::NotYet`]). Takes no lock: `questions` calls it, and a card
/// whose change has moved on already waits for nothing.
pub(super) async fn keeps_open(state: &AppState, q: &crate::db::questions::Question, answer: &str) -> bool {
    let Some(chat) = q.channel_id.as_deref().filter(|_| q.thread_id.is_none()) else {
        return false;
    };
    let Ok(Some(c)) = state.db.open_framework_change(chat).await else {
        return false;
    };
    // What the question would keep of it, so `settle` reads the same words
    let kept: String = answer.trim().chars().take(MAX_ANSWER_CHARS).collect();
    c.gate.as_ref().is_some_and(|g| g.question_id.as_deref() == Some(q.id.as_str()))
        && review_gate(&c, resolve(&c.framework_id).0).is_some()
        && meant(&kept, older_card(q)) == Meant::NotYet
}

/// Marks the person's `msg` with the card it left open ([`KEPT_KEY`]).
pub(super) async fn mark_kept(state: &AppState, msg: &Message, question_id: &str) {
    let msg = state.db.get_message(&msg.id).await.ok().flatten().unwrap_or_else(|| msg.clone());
    let marked = msg.meta.as_deref().and_then(|m| serde_json::from_str::<serde_json::Value>(m).ok()).is_some_and(|m| m[KEPT_KEY] == question_id);
    if !marked {
        super::asks::set_meta_key(state, &msg, KEPT_KEY, json!(question_id)).await;
    }
}

/// "Don’t fix it" at a [`review_gate`]: the next step is now, the findings stay open. kwnt starts
/// that step itself, since the lead who hears the answer may not wear it.
fn go_on_open(c: &mut Change) -> bool {
    c.drive.left_open = true;
    let moved = approve(c);
    note_move(c, chrono::Utc::now());
    moved
}

/// "Fix it" at a [`review_gate`]: the Build goes again with the findings and the person's `note`,
/// then the review once more. kwnt starts it itself, as in [`go_on_open`].
fn fix_open(c: &mut Change, method: &Method, note: Option<&str>) -> bool {
    let Some(review) = review_gate(c, method) else { return false };
    c.drive.review_rounds += 1; // the card says how often the Build went back
    c.drive.fix_asked = Some(note.map(|n| n.trim().chars().take(NOTE_CHARS).collect()).unwrap_or_default());
    c.gate = None;
    c.gate_note = None;
    send_back(c, build_index(method, &c.steps), review, true);
    // The person asked for these turns, so they don't count against the change's own
    with_starts(&c.change_id, |s| s.auto = 0);
    note_move(c, chrono::Utc::now());
    true
}

/// What the Build's block says on a round the review sent back.
fn fix_note(c: &Change) -> Option<String> {
    let findings = c.drive.findings.as_deref().filter(|_| c.drive.review_rounds > 0)?;
    let (why, after) = if let Some(note) = c.drive.fix_asked.as_deref() {
        let note = if note.is_empty() { String::new() } else { format!(", and said: “{note}”") };
        (format!("The review used up its {MAX_REVIEW_ROUNDS} rounds and still found things. The person asked you to fix them{note}."), "")
    } else if c.drive.last_fix {
        (
            format!("The review used up its {MAX_REVIEW_ROUNDS} rounds and still found things. This is the last fix: no review follows it."),
            " Say in your reply that this fix wasn't reviewed again, and what is still open.",
        )
    } else {
        (format!("The review sent this back (round {} of {MAX_REVIEW_ROUNDS}).", c.drive.review_rounds), "")
    };
    Some(format!(
        "\n\n{why} Fix every critical and important finding below, \
         tests first, run the full test suite, commit, and end your reply with `Done:`. Where you think the reviewer is wrong, \
         say why instead of changing the code.{after}\n\nThe review said:\n{findings}"
    ))
}

/// What the block of step `now`, after the review, says when the rounds were used up: the last fix
/// wasn't reviewed again, or the person went on with the findings open.
fn open_note(c: &Change, method: &Method, now: usize) -> Option<String> {
    let findings = c.drive.findings.as_deref()?;
    if now <= build_index(method, &c.steps) || review_step(method, &c.steps, now) {
        return None;
    }
    let why = if c.drive.left_open {
        "The review used up its rounds and still found things. The person chose to go on with them open: don't fix them in this step. \
         Say in your reply what is still open."
    } else if c.drive.last_fix {
        "The review used up its rounds, and the last fix after it wasn't reviewed again. Say so in your reply, with what is still open."
    } else {
        return None;
    };
    Some(format!("\n\n{why}\n\nThe last review said:\n{findings}"))
}

/// The steps of `c` a request doesn't need: what is still "now" or "upcoming" is skipped and the
/// change ends (a lead's `Done: no steps left`). Its card, if any, is dismissed.
async fn end_unneeded(state: &AppState, c: &mut Change) {
    let card = c.gate.as_ref().and_then(|g| g.question_id.clone());
    for s in &mut c.steps {
        if s.status == "now" || s.status == "upcoming" {
            s.status = "skipped".into();
        }
    }
    c.gate = None;
    if let Some(qid) = card {
        super::questions::cancel_without_waiter(state, &qid).await;
    }
}

/// The first upcoming step after `now` that `bot` wears, if any.
fn first_later(c: &Change, method: &Method, hats: &[Hat], bot: &str, now: usize) -> Option<usize> {
    (now + 1..c.steps.len()).find(|&i| c.steps[i].status == "upcoming" && wears(method, hats, bot, &c.steps[i].id))
}

/// What may follow "approve"/"approved" in an answer that still approves, split at , . or !
/// ("Approved, go ahead.", "approve it, thanks"). Anything else after it is a condition or a change.
const APPROVE_FILLER: [&str; 6] = ["go ahead", "it", "this", "the plan", "thanks", "thank you"];

/// Whether the person's answer approves: the card's "Approve", or the same words typed in the chat.
/// "approve"/"approved" approves only with nothing but [`APPROVE_FILLER`] after it, so "approve only
/// if you add tests" asks for changes and settle() keeps the whole answer as the note.
fn approves(answer: &str) -> bool {
    let a = without_mentions(answer).trim_start_matches(['✓', '✔', ' ']).trim_end_matches(['.', '!', ' ']).to_lowercase();
    if ["yes", "ok", "okay", "go", "go ahead", "lgtm", "looks good"].contains(&a.as_str()) {
        return true;
    }
    let Some(rest) = a.strip_prefix("approved").or_else(|| a.strip_prefix("approve")) else {
        return false;
    };
    rest.split([',', '.', '!']).map(str::trim).all(|part| part.is_empty() || APPROVE_FILLER.contains(&part))
}

/// Words that agree, or say nothing, before an order to start ([`orders_start`]).
const AGREE: [&str; 32] = [
    "ok", "okay", "yes", "yeah", "yep", "yup", "sure", "great", "perfect", "good", "fine", "nice", "cool", "alright", "lgtm", "looks", "sounds",
    "all", "thanks", "thank", "you", "please", "approve", "approved", "the", "this", "it", "plan", "now", "then", "let's", "lets",
];
/// What an order to start begins with.
const START: [&str; 9] = ["build", "implement", "start", "begin", "go", "proceed", "continue", "carry", "do"];
/// The ones that say what starts: after these, "this" and "the plan" are what gets built.
const BUILD: [&str; 6] = ["build", "building", "implement", "implementing", "start", "begin"];
/// What may follow it. Anything else is a condition, a change, or work of another kind.
const START_REST: [&str; 31] = [
    "it", "this", "that", "the", "all", "plan", "build", "building", "implement", "implementing", "implementation", "work", "working", "coding",
    "now", "right", "away", "ahead", "on", "with", "for", "to", "and", "start", "begin", "next", "step", "as", "planned", "please", "then",
];

/// The person's own words in `text`: not what kwnt adds to the bot's prompt about files sent along.
fn own_text(text: &str) -> &str {
    ["\n\n[Attached files]\n", "\n\n[Pointed at]\n"].iter().fold(text, |t, note| t.split(note).next().unwrap_or(t)).trim()
}

/// Whether the person's words to a later step's bot are a plain order to start ("Go on, build it",
/// "looks good, please start"). Every word has to be a known one, so a question, a wait, a no, a
/// condition or a change to the plan is none: when in doubt the card stays open.
fn orders_start(text: &str) -> bool {
    let text = without_mentions(own_text(text)).to_lowercase().replace('\u{2019}', "'");
    let plain = |c: char| c.is_alphanumeric() || c.is_whitespace() || ",.!;:'\"*()-…✓✔✅👍👌🙏🚀\u{fe0f}".contains(c);
    if !text.chars().all(plain) || text.split(|c: char| !c.is_alphanumeric()).any(|w| w == "but") {
        return false;
    }
    let mut ordered = false;
    for (words, ..) in clauses(&text) {
        let is = |i: usize, any: &[&str]| words.get(i).is_some_and(|w| any.contains(w));
        // "the plan looks good" and "good plan" agree; "let's plan it" asks for more planning
        let agrees = |i: usize| match words[i] {
            "plan" => is(i + 1, &["looks", "sounds"]) || (i > 0 && is(i - 1, &["good", "great", "nice"])) || words[..i].iter().any(|w| w.starts_with("approve")),
            "can" | "may" => i > 0 && words[i - 1] == "you",
            w => AGREE.contains(&w),
        };
        let Some(at) = (0..words.len()).find(|&i| !agrees(i)) else { continue };
        let fits = |i: usize| {
            START_REST.contains(&words[i])
                && match words[i] {
                    // "build the plan", "go on with this plan"; not "go plan it" or "start working on the plan"
                    "plan" => is(i - 1, &["the", "this", "that"]) && (is(i - 2, &BUILD) || is(i - 2, &["with"])),
                    // "do that" and "go with this" may be what a bot just proposed
                    "that" => is(i + 1, &["plan"]),
                    "this" => is(i + 1, &["plan"]) || is(i - 1, &BUILD),
                    "work" | "working" => !["continue", "carry"].contains(&words[at]) && !is(i - 1, &["on"]), // of any kind, also on the plan
                    "away" => is(i - 1, &["right"]),                                   // not "go away"
                    "with" => is(i - 1, &["go", "on", "ahead", "proceed", "continue"]), // not "start with the plan"
                    _ => true,
                }
        };
        if !START.contains(&words[at]) || !(at + 1..words.len()).all(fits) {
            return false;
        }
        // "go on" and "continue" alone may only ask to hear more
        let order: Vec<&str> = words[at..].iter().copied().filter(|w| !["please", "now", "then"].contains(w)).collect();
        ordered |= !["go on", "continue", "continue on", "carry", "carry on", "do"].contains(&order.join(" ").as_str());
    }
    ordered
}

/// Whether `text` approves and says what: "Approve", or an order to start that names "the plan". "Good
/// plan" and "that plan" may be about what a bot just proposed, so they don't name it.
fn names_the_step(text: &str) -> bool {
    let own = without_mentions(own_text(text));
    let low = own.to_lowercase();
    let words: Vec<&str> = low.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let approve = words.iter().any(|w| ["approve", "approved"].contains(w));
    (approve && approves(own)) || ((approve || words.windows(2).any(|w| w == ["the", "plan"])) && orders_start(own))
}

/// Whether `text` is an answer that doesn't say to what: it opens with a yes or a no, or is nothing but a
/// go-ahead, thanks, or words that point at what was just said ("do that", "go with this").
fn bare_answer(text: &str) -> bool {
    const YES_NO: [&str; 13] = ["yes", "yeah", "yep", "yup", "ya", "y", "sure", "ok", "okay", "k", "no", "nope", "nah"];
    let own = without_mentions(own_text(text));
    let low = own.to_lowercase().replace('\u{2019}', "'");
    let words: Vec<&str> = low.split(|c: char| !c.is_alphanumeric() && c != '\'').filter(|w| !w.is_empty()).collect();
    let points = words.iter().any(|w| ["this", "that"].contains(w)) && words.iter().all(|w| AGREE.contains(w) || START.contains(w) || START_REST.contains(w));
    !names_the_step(own)
        && (words.first().is_none_or(|w| YES_NO.contains(w)) || points || approves(own) || orders_start(own) || crate::router::team::is_go_ahead(own))
}

/// Whether what the person typed in the chat, naming nobody, may be for another bot than the one that
/// asked `card`, by what the `others` said since: a bare answer once one of them asked something. Once the
/// person left a step's card open to talk to one of them, only words that name the step answer it.
pub(super) fn for_another_bot(card: &crate::db::questions::Question, others: crate::router::sticky::Others, text: &str) -> bool {
    (others.asked && bare_answer(text)) || (others.went_on && older_card(card) && !names_the_step(text))
}

/// Whether the person's words to a later step's bot approve the step that waits: they agree or tell it to
/// start, and can't be for something else another bot said since the card (`others`).
fn goes_on(others: crate::router::sticky::Others, text: &str) -> bool {
    let order = orders_start(text);
    // After other talk "ok", "do it", "go ahead" and "build this" may be for that; "build it" and "start" aren't
    let low = without_mentions(own_text(text)).to_lowercase();
    let has = |any: &[&str]| low.split(|c: char| !c.is_alphanumeric()).any(|w| any.contains(&w));
    let builds = || order && (has(&BUILD) || has(&["implementation", "coding", "step", "planned"])) && !has(&["this", "that"]);
    names_the_step(text) || (!others.asked && (order || approves(own_text(text))) && (!others.went_on || builds()))
}

/// The gate's card was answered somewhere other than [`gate`] (on the card, or typed in the chat):
/// its answer approves or asks for changes. Whether anything moved.
async fn settle(state: &AppState, c: &mut Change, method: &Method) -> bool {
    let Some(qid) = c.gate.as_ref().and_then(|g| g.question_id.clone()) else {
        return false;
    };
    if pending(c).is_none() {
        return false;
    }
    let Ok(Some(q)) = state.db.get_question(&qid).await else {
        return false;
    };
    if q.status != "answered" {
        return false;
    }
    let older = older_card(&q);
    let answer = q.answer.unwrap_or_default();
    // A card closed on words that pick neither choice (by an older kwnt): `ask_gate` asks again
    if review_gate(c, method).is_some() && meant(&answer, older) == Meant::NotYet {
        if let Some(g) = c.gate.as_mut() {
            g.question_id = None;
        }
        return false;
    }
    answer_gate(c, method, &answer, older)
}

/// Whether "Approve" is among the card's choices: a step's own card, or one an older kwnt asked for any gate.
fn older_card(q: &crate::db::questions::Question) -> bool {
    q.choice_list().iter().any(|c| c == APPROVE)
}

async fn bot_name(state: &AppState, id: &str) -> String {
    state.db.get_kwant(id).await.ok().flatten().map(|k| k.name).unwrap_or_else(|| "The lead".into())
}

/// The gate card's text, server side so the app shows it as is (design.md §4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CardText {
    /// "✋ {Lead} needs you"
    pub heading: String,
    /// "Approve · {Step} · {HH:MM}", the time in UTC ([`card_time`])
    pub kind_line: String,
    /// "Approve the {Step} for “{title}”"
    pub line: String,
    pub hint: String,
}

/// The change's title as its card shows it.
fn card_title(title: &str) -> String {
    let short: String = title.chars().take(CARD_TITLE_CHARS).collect();
    if title.chars().count() > CARD_TITLE_CHARS { format!("{}…", short.trim_end()) } else { short }
}

/// The card for step `step` waiting in a change titled `title`; `doer` rewrites it, `next` and
/// `builder` come after it. `before_build`'s single gate reads "Approve the plan" and names the builder.
#[allow(clippy::too_many_arguments)]
pub fn card_text(mode: &str, step_id: &str, step: &str, next: &str, title: &str, lead: &str, doer: &str, builder: &str, at: &str) -> CardText {
    let short = card_title(title);
    let every = mode == "every";
    let what = if !every && step_id == "plan" { "plan".to_string() } else { step.to_string() };
    CardText {
        heading: format!("✋ {lead} needs you"),
        kind_line: format!("Approve · {step} · {at}"),
        line: format!("Approve the {what} for “{short}”"),
        hint: if every {
            format!("Approve and {lead} moves on to the {next}. Ask for changes and {doer} rewrites it.")
        } else {
            format!("Approve and {builder} starts building. Ask for changes and {doer} rewrites it.")
        },
    }
}

/// The card for a review whose rounds are used up ([`review_gate`]): what is still open, and what each
/// choice does. `next` is `None` when the review is the last step; `back` is how often the Build went
/// back. Its words hold no approval phrase ([`asks_approval`]): no answer to it is a yes to anything.
#[allow(clippy::too_many_arguments)]
fn review_card_text(step: &str, next: Option<&str>, title: &str, found: Found, back: u32, lead: &str, builder: &str, reviewer: &str, at: &str) -> CardText {
    let them = if found.total() == 1 { "it" } else { "them" };
    let again = if builder == reviewer { String::new() } else { format!("{reviewer} ") };
    let on = next.map_or_else(|| "the change ends".to_string(), |next| format!("the team goes on to {next}"));
    CardText {
        heading: format!("✋ {lead} needs you"),
        kind_line: format!("Still to fix · {step} · {at}"),
        line: format!("{step} still found {} in “{}”", found.words(), card_title(title)),
        hint: format!("The build went back {back} times already. {FIX_IT} and {builder} works on {them}, then {again}reviews once more. {LEAVE_OPEN} and {on} with {them} open."),
    }
}

/// The card's HH:MM, in UTC like `asked_at` in the API: the server's own zone is nobody's, and
/// the app's card shows `asked_at` in the person's zone.
fn card_time(at: chrono::DateTime<chrono::Utc>) -> String {
    at.format("%H:%M").to_string()
}

/// The first bot of the team wearing step `step_id`, the lead when it wears it too or nobody does.
fn wearer(method: &Method, hats: &[Hat], lead: &str, step_id: &str) -> String {
    let Some(s) = stage(method, step_id) else {
        return lead.to_string();
    };
    let ids: Vec<&str> = hats.iter().filter(|h| h.role_ids.contains(&s.role_id)).map(|h| h.bot_id.as_str()).collect();
    ids.iter().find(|&&id| id != lead).or(ids.first()).map_or_else(|| lead.to_string(), |id| id.to_string())
}

/// The card of `c`'s waiting step: its text, with the bots it names.
async fn gate_card(state: &AppState, c: &Change, method: &Method, hats: &[Hat]) -> Option<CardText> {
    let idx = pending(c)?;
    let g = c.gate.as_ref()?;
    let step_id = &c.steps[idx].id;
    let label = |i: usize| c.steps.get(i).map(|s| stage(method, &s.id).map_or_else(|| s.id.clone(), |st| st.label.clone()));
    let next = label(idx + 1).unwrap_or_default();
    let build = build_index(method, &c.steps);
    let lead = bot_name(state, &c.lead_bot_id).await;
    let doer = bot_name(state, &wearer(method, hats, &c.lead_bot_id, step_id)).await;
    let builder = match c.steps.get(build) {
        Some(b) => bot_name(state, &wearer(method, hats, &c.lead_bot_id, &b.id)).await,
        None => lead.clone(),
    };
    let at = card_time(g.asked_at);
    if review_gate(c, method).is_some() {
        let step = label(idx).unwrap_or_default();
        let next = (idx + 1..c.steps.len()).find(|&i| c.steps[i].status == "upcoming").and_then(label);
        return Some(review_card_text(&step, next.as_deref(), &c.title, Found::kept(c), c.drive.review_rounds, &lead, &builder, &doer, &at));
    }
    Some(card_text(&c.stop_mode, step_id, &label(idx).unwrap_or_default(), &next, &c.title, &lead, &doer, &builder, &at))
}

/// The two choices on the card of `c`'s waiting step: the first goes on, or fixes what a review left open.
fn gate_choices(c: &Change, method: &Method) -> [&'static str; 2] {
    if review_gate(c, method).is_some() { [FIX_IT, LEAVE_OPEN] } else { [APPROVE, ASK_CHANGES] }
}

/// Asks the person on a Needs-you card for the step that waits, once: an open question from the
/// lead in the team chat with its two choices ([`gate_choices`]), its chat message marked
/// [`GATE_KEY`], and a "waiting on you" entry in place of the lead's plain one (the existing
/// Needs-you path, as the keep-going card does). Whether it asked.
async fn ask_gate(state: &AppState, c: &mut Change, method: &Method, hats: &[Hat]) -> bool {
    if c.gate.as_ref().is_none_or(|g| g.question_id.is_some()) {
        return false;
    }
    let Some(card) = gate_card(state, c, method, hats).await else {
        return false;
    };
    let lead = bot_name(state, &c.lead_bot_id).await;
    let place = QuestionPlace { kwant_id: c.lead_bot_id.clone(), channel_id: Some(c.context_id.clone()), direct_kwant_id: None, thread_id: None, turn_id: None };
    let question = format!("{}\n{}", card.line, card.hint);
    let choices = gate_choices(c, method).map(str::to_string);
    let Some(q) = super::questions::ask_without_waiter(state, &place, &lead, &question, &choices, QuestionReason::default()).await else {
        return false;
    };
    let step_id = c.gate.as_ref().map(|g| g.step_id.clone()).unwrap_or_default();
    if let Some(m) = match q.message_id.as_deref() {
        Some(id) => state.db.get_message(id).await.ok().flatten(),
        None => None,
    } {
        super::asks::set_meta_key(state, &m, GATE_KEY, json!({ "change_id": c.change_id, "step_id": step_id })).await;
    }
    let rows = state.db.close_plain_waiting(&c.lead_bot_id, Some(&c.context_id), None, None).await.unwrap_or_default();
    super::waiting::closed(state, &rows, super::waiting::REASON_REPLACED);
    let hours = super::waiting::follow_up_hours(state).await;
    let item = NewWaitingItem {
        kwant_id: c.lead_bot_id.clone(),
        channel_id: q.channel_id.clone(),
        direct_kwant_id: None,
        thread_id: None,
        question_id: Some(q.id.clone()),
        message_id: q.message_id.clone(),
        question: q.question.clone(),
        due_at: (hours > 0).then(|| chrono::Utc::now() + chrono::Duration::hours(hours)),
    };
    if let Ok(Some(w)) = state.db.add_waiting(&item).await {
        super::waiting::opened(state, &w);
        state.scheduler_wake.notify_one();
    }
    if let Some(g) = c.gate.as_mut() {
        g.question_id = Some(q.id);
    }
    true
}

/// Whether `path` exists on `branch` (when the change has one) or in `folder`.
async fn artifact_ok(folder: Option<&FsPath>, branch: Option<&str>, path: &str) -> bool {
    let Some(dir) = folder else {
        return false;
    };
    if let Some(b) = branch {
        if path.starts_with('-') || b.starts_with('-') || path.contains("..") {
            return false;
        }
        let spec = format!("{b}:{}", path.trim_start_matches("./"));
        return crate::server::dev::git::host_git_command("git")
            .arg("-C")
            .arg(dir)
            .args(["cat-file", "-e", "--", &spec])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .await
            .is_ok_and(|s| s.success());
    }
    super::missions::checks::run_spec("file_exists", &json!({ "path": path }), Some(dir), false).await.0 == "passed"
}

/// The branch `folder` is on, unless it's the main line (or not a repo).
async fn work_branch(folder: &FsPath) -> Option<String> {
    if !crate::router::delivery::in_git_repo(folder) {
        return None;
    }
    let out = crate::server::dev::git::host_git_command("git").arg("-C").arg(folder).args(["rev-parse", "--abbrev-ref", "HEAD"]).output().await.ok()?;
    let b = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !b.is_empty() && !["HEAD", "main", "master"].contains(&b.as_str())).then_some(b)
}

/// Records the branch once the work is on one, then marks done every current step whose file
/// now exists, up to a step the change stops after (it waits for the person). Whether anything moved.
async fn refresh(c: &mut Change, method: &Method, folder: Option<&FsPath>) -> bool {
    let mut moved = false;
    if c.branch.is_none() {
        if let Some(dir) = folder {
            if let Some(b) = work_branch(dir).await {
                c.branch = Some(b);
                moved = true;
            }
        }
    }
    while let Some(now) = c.now_index() {
        let Some(path) = stage(method, &c.steps[now].id).and_then(|s| s.artifact_path.clone()) else {
            break;
        };
        if !artifact_ok(folder, c.branch.as_deref(), &path).await {
            break;
        }
        moved = true;
        if stops_after(method, &c.steps, &c.stop_mode, now) {
            hold(c, now);
            break;
        }
        complete(c, now);
    }
    moved
}

fn stale(c: &Change) -> bool {
    chrono::Utc::now() - c.updated_at > chrono::Duration::hours(STALE_HOURS)
}

/// framework-runs-itself: whether a person's new request replaces `c` (at `now`): it is stale, or
/// its first step never moved for [`UNTOUCHED_STALE_MINUTES`]. The plan lock keeps [`stale`].
fn replaceable(c: &Change, now: chrono::DateTime<chrono::Utc>) -> bool {
    now - c.updated_at > chrono::Duration::hours(STALE_HOURS)
        || (untouched(c) && now - c.updated_at > chrono::Duration::minutes(UNTOUCHED_STALE_MINUTES))
}

// ── Turns ───────────────────────────────────────────────────────────────────────────────────

/// A turn's team and chat, when its team walks Framework steps.
struct TeamTurn {
    team: Team,
    framework_id: String,
    stop_mode: String,
    /// The team chat the request lives in.
    context_id: String,
    members: Vec<(String, String)>,
}

fn member_ids(team: &Team) -> Vec<String> {
    let mut ids = vec![team.lead_kwant_id.clone()];
    for id in serde_json::from_str::<Vec<String>>(&team.member_kwants).unwrap_or_default() {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    ids
}

/// The team chat a turn belongs to: its channel, or the channel its hand-off chain started in.
async fn root_channel(state: &AppState, channel_id: Option<&str>, thread_id: Option<&str>) -> Option<String> {
    if let Some(c) = channel_id {
        return Some(c.to_string());
    }
    let mut thread = thread_id?.to_string();
    for _ in 0..MAX_HOPS {
        let d = state.db.delegation_for_thread(&thread).await.ok().flatten()?;
        if let Some(c) = d.origin_channel_id {
            return Some(c);
        }
        thread = d.origin_thread_id?;
    }
    None
}

async fn team_turn(scope: &TurnScope) -> Option<TeamTurn> {
    let team_id = scope.team_keys.as_ref().map(|(id, _)| id.clone())?;
    team_in(&scope.state, &team_id, scope.channel_id.as_deref(), scope.thread_id.as_deref()).await
}

/// Team `team_id` and the team chat of a turn or hand-off in `channel_id` / `thread_id`, when the
/// team walks Framework steps.
async fn team_in(state: &AppState, team_id: &str, channel_id: Option<&str>, thread_id: Option<&str>) -> Option<TeamTurn> {
    let team = state.db.get_team(team_id).await.ok().flatten()?;
    let setting = state.db.team_framework(&team.id).await.ok().flatten().unwrap_or_default();
    let template = state.db.team_creation_for_team(&team.id).await.ok().flatten().and_then(|c| c.template_id);
    if !takes_part(&setting.framework_id, template.as_deref(), team.instructions.as_deref()) {
        return None;
    }
    let context_id = root_channel(state, channel_id, thread_id).await?;
    let ids = member_ids(&team);
    let members = state.db.bot_titles(&ids).await.unwrap_or_default();
    Some(TeamTurn { team, framework_id: setting.framework_id, stop_mode: setting.stop_mode, context_id, members })
}

// ── A standing rule isn't a change (steps-honour-always-merge) ────────────────────────────

/// How a standing rule opens: how to work from now on. "whenever"/"every time" are left out: they
/// open a feature ("whenever a user signs up, add them to the list") as often as a rule.
const RULE_OPENERS: &[&[&str]] = &[
    &["always"],
    &["never"],
    &["from", "now", "on"],
    &["from", "today", "on"],
    &["from", "here", "on"],
    &["don't", "ever"],
    &["dont", "ever"],
    &["do", "not", "ever"],
    &["going", "forward"],
];
/// Words a rule may start with before its opener ("please always…", "ok so from now on…",
/// "remember to always…", "I want you to always…"), and that alone fill a clause out ("thanks!").
const RULE_FILLER: &[&str] = &[
    "please", "pls", "ok", "okay", "so", "and", "also", "just", "remember", "to", "you", "we", "should", "must", "make",
    "sure", "i", "want", "need", "team", "hey", "hi", "guys", "folks", "everyone", "all", "again", "thanks", "thank",
    "thx", "ty", "rule", "note", "important", "reminder", "yes", "yeah", "bots",
];
/// Words that report a fault: "never loads" or "always fails at login" is a bug to fix, not a rule.
const RULE_FAULTS: &[&str] = &[
    "fail", "fails", "failed", "failing", "crash", "crashes", "crashed", "crashing", "broken", "breaks", "broke", "bug",
    "bugs", "error", "errors", "wrong", "stuck", "hangs", "freezes", "loads", "loading", "shows", "appears", "missing",
];
/// The change verbs a rule about how the bots land their work may use: "always merge your code",
/// "never push to main". Any other change verb ("make the header blue", "fix login") is a request.
const RULE_VERBS: &[&str] = &["merge", "squash", "squash-merge", "rebase", "push", "force-push", "commit", "tag"];
/// What a rule is about: how work lands. A rule names one of these or a [`RULE_VERBS`] verb;
/// "never show the price on the page" names neither, so it stays a request.
const RULE_NOUNS: &[&str] = &[
    "pr", "prs", "mr", "mrs", "pull", "branch", "branches", "main", "master", "commits", "ci", "checks",
];
/// Longer than this, a message is more than a rule.
const RULE_MAX_WORDS: usize = 40;

fn rule_words(text: &str) -> Vec<String> {
    text.split_whitespace()
        .filter(|w| !w.starts_with('@'))
        .flat_map(|w| {
            w.to_lowercase()
                .replace(['\u{2019}', '\u{2018}'], "'")
                .split(|c: char| !c.is_alphanumeric() && c != '-' && c != '\'')
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .collect()
}

/// One clause of a rule: filler, then an opener; about how work lands ([`RULE_VERBS`],
/// [`RULE_NOUNS`]); no fault; and no change verb but those, so "always merge your code and fix
/// login" or "from now on, make the header blue" stay requests.
fn rule_clause(words: &[String]) -> bool {
    let start = words.iter().position(|w| !RULE_FILLER.contains(&w.as_str())).unwrap_or(words.len());
    let rest = &words[start..];
    let Some(open) = RULE_OPENERS.iter().find(|o| rest.len() > o.len() && rest.iter().zip(o.iter()).all(|(w, o)| w == o)) else {
        return false;
    };
    // "never mind": calls the last ask off, no rule
    if rest[open.len()] == "mind" || rest.iter().any(|w| RULE_FAULTS.contains(&w.as_str())) {
        return false;
    }
    let change_verbs = crate::router::delivery::CHANGE_VERBS;
    let about_landing = rest.iter().any(|w| RULE_VERBS.contains(&w.as_str()) || RULE_NOUNS.contains(&w.as_str()));
    about_landing && rest.iter().all(|w| !change_verbs.contains(&w.as_str()) || RULE_VERBS.contains(&w.as_str()))
}

/// Whether the person's `text` only sets a standing rule for how the bots land their work: every
/// sentence opens with "always", "never", "from now on", "don't ever"… (after "please", "ok",
/// "remember to"…, and @names) and is about merging, pushing, committing or the branch, or only
/// thanks. Such a message isn't a change to plan, even with a change verb in it ("always merge
/// your code"): it goes to the lead as a normal turn, which saves the rule. A rule about anything
/// else ("from now on, make the header blue") or with a request in it ("always merge, and fix the
/// login") stays a change, as before.
pub fn standing_rule(text: &str) -> bool {
    let clauses: Vec<Vec<String>> =
        text.split(['.', '!', '?', ';', '\n']).map(rule_words).filter(|w| !w.is_empty()).collect();
    if clauses.is_empty() || clauses.iter().map(Vec::len).sum::<usize>() > RULE_MAX_WORDS {
        return false;
    }
    let filler = |c: &Vec<String>| c.iter().all(|w| RULE_FILLER.contains(&w.as_str()));
    clauses.iter().any(|c| rule_clause(c)) && clauses.iter().all(|c| rule_clause(c) || filler(c))
}

/// The verbs a request to land finished work uses: [`RULE_VERBS`], "land" and "ship".
const LANDING_VERBS: &[&str] = &["land", "ship"];
/// The other words a request to land finished work may hold: what lands ("everything", "it",
/// "the changes", "all PRs") and where ("to main", "into master", "on GitHub"), with [`RULE_FILLER`]
/// and [`RULE_NOUNS`]. Any other word ("the merge button", "the two settings pages", "the layers
/// editor") makes it a request for work, so an unclear message stays a change.
const LANDING_WORDS: &[&str] = &[
    "and", "then", "now", "to", "into", "onto", "in", "on", "up", "the", "my", "your", "our", "everything", "it", "that",
    "this", "these", "those", "them", "code", "work", "changes", "request", "requests", "origin", "remote", "github",
    "gitlab", "yourself", "done", "finished", "pending", "remaining", "rest", "of", "left", "open", "can", "could", "pls",
    "go", "ahead", "let's", "lets", "let", "us", "right", "away", "asap", "already",
];
/// Praise and sign-off a request to land work may open with: "great work! push everything to
/// main", "lgtm, ship it". A sentence of only these (and [`RULE_FILLER`]) is no request of its own.
const LANDING_ACKS: &[&str] = &[
    "great", "good", "nice", "perfect", "awesome", "cool", "lgtm", "looks", "work", "job", "done", "well", "fine",
];
/// Longer than this, a message is more than a request to land work.
const LANDING_MAX_WORDS: usize = 20;

/// Whether `word` is `known`, or a typo of it: one edit off a word of 7+ letters, two off one of
/// 9+ ("everythgin" is "everything"). Shorter words must match: one edit turns "these" into
/// "theme" and "right" into "light", which are things to build ("ship the light theme").
fn is_or_typo_of(word: &str, known: &str) -> bool {
    if word == known {
        return true;
    }
    let allowed = match known.chars().count() {
        0..=6 => return false,
        7..=8 => 1,
        _ => 2,
    };
    let (a, b): (Vec<char>, Vec<char>) = (word.chars().collect(), known.chars().collect());
    if a.len().abs_diff(b.len()) > allowed {
        return false;
    }
    // Levenshtein distance, one row at a time
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut row = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            row.push((prev[j] + usize::from(ca != cb)).min(prev[j + 1] + 1).min(row[j] + 1));
        }
        prev = row;
    }
    prev[b.len()] <= allowed
}

/// The [`LANDING_WORDS`] that join two actions: "open" right after one is a verb ("commit the
/// changes and open the PR").
const OPEN_JOINERS: &[&str] = &["and", "then", "to"];
/// What "open" as a verb takes right after it ("open the PR", "open a PR").
const OPEN_OBJECTS: &[&str] = &["the", "a", "an"];

/// landing-open-the-pr: whether `words[i]`, "open", is the verb "open a PR", not the "open" of
/// "merge all open PRs": the clause's first word, right after [`OPEN_JOINERS`], or right before
/// [`OPEN_OBJECTS`]. "open PRs" after "all", "the" or "my" names PRs to land.
fn opens_something(words: &[String], i: usize) -> bool {
    words[i] == "open"
        && (i == 0
            || OPEN_JOINERS.contains(&words[i - 1].as_str())
            || words.get(i + 1).is_some_and(|w| OPEN_OBJECTS.contains(&w.as_str())))
}

/// One clause of a request to land work: a landing verb ([`RULE_VERBS`], [`LANDING_VERBS`]) and
/// nothing but [`RULE_FILLER`], [`RULE_NOUNS`] and [`LANDING_WORDS`] (or typos of them) beside it.
/// A clause that asks to open something ([`opens_something`]) asks for new work, so it is none.
fn landing_clause(words: &[String]) -> bool {
    let verb = |w: &str| RULE_VERBS.contains(&w) || LANDING_VERBS.contains(&w);
    let other = |w: &str| {
        [RULE_FILLER, RULE_NOUNS, LANDING_WORDS].iter().any(|list| list.iter().any(|k| is_or_typo_of(w, k)))
            // a typo of a word is no typo of a change verb: "fix" stays "fix"
            && !crate::router::delivery::CHANGE_VERBS.contains(&w)
    };
    words.iter().any(|w| verb(w))
        && words.iter().all(|w| verb(w) || other(w))
        && !(0..words.len()).any(|i| opens_something(words, i))
}

/// landing-request-no-change: whether the person's `text` only asks to land work that is already
/// done: "push everything to main", "merge everythgin to main", "ship it to main", "merge all PRs",
/// "commit and push everything". Every sentence is one of those, or only thanks. It isn't a change
/// to plan, though `keyword_plan` reads push and merge as change verbs: it goes to its bot as a
/// normal turn, which lands the work or says nothing was left, and inside an open change it joins
/// that change as before. "fix the merge button", "add a push button", "merge the two settings
/// pages into one" and "ship the layers editor" name something to build, so they stay changes.
pub fn landing_request(text: &str) -> bool {
    let clauses: Vec<Vec<String>> =
        text.split(['.', '!', '?', ';', ',', '\n']).map(rule_words).filter(|w| !w.is_empty()).collect();
    if clauses.is_empty() || clauses.iter().map(Vec::len).sum::<usize>() > LANDING_MAX_WORDS {
        return false;
    }
    let filler =
        |c: &Vec<String>| c.iter().all(|w| RULE_FILLER.contains(&w.as_str()) || LANDING_ACKS.contains(&w.as_str()));
    clauses.iter().any(|c| landing_clause(c)) && clauses.iter().all(|c| landing_clause(c) || filler(c))
}

/// #1785: whether the person's message `text` in team `team_id`'s chat `channel_id` starts a new
/// change there, so its lead should get it: the team walks Framework steps, the chat has no open
/// change of the team's (a stale one [`before_turn`] ends counts as none), and the words ask for a
/// change as its caller reads them without a plan. A follow-up inside an open change routes as
/// before. A standing rule ([`standing_rule`]) or a request to land done work
/// ([`landing_request`]) starts none.
pub(super) async fn starts_change(state: &AppState, team_id: &str, channel_id: &str, text: &str) -> bool {
    use crate::router::delivery::{keyword_plan, Deliverable};
    if standing_rule(text)
        || landing_request(text)
        || keyword_plan(text, &[]).kind != Deliverable::Change
        || team_in(state, team_id, Some(channel_id), None).await.is_none()
    {
        return false;
    }
    let open = state.db.open_framework_change(channel_id).await.ok().flatten().filter(|c| c.team_id == team_id);
    open.is_none_or(|c| replaceable(&c, chrono::Utc::now()))
}

fn hats_of(method: &Method, c: &Change, members: &[(String, String)]) -> Vec<Hat> {
    methods::hats(method, &c.lead_bot_id, members).0
}

async fn save(state: &AppState, c: &mut Change) {
    c.updated_at = chrono::Utc::now();
    // df6c: once a step has moved, a lead's later `Path:` line can't change the path
    if c.path_by == PATH_BY_LEAD && !untouched(c) {
        c.path_by = PATH_BY_LEAD_PICKED.into();
    }
    // A last step that waits on its card (a review with its rounds used up) isn't over
    if c.closed_at.is_none() && c.finished() && pending(c).is_none() {
        c.closed_at = Some(c.updated_at);
    }
    if c.closed_at.is_some() {
        forget_starts(&c.change_id);
    }
    settle_drive(c);
    if let Err(e) = state.db.update_framework_change(c).await {
        tracing::warn!(change = %c.change_id, "couldn't save a change's steps: {e}");
    }
    if let Some(closed_at) = c.closed_at {
        close_waits(state, c, closed_at).await;
    }
}

/// steps-honour-always-merge: change `c` closed at `closed_at`. What its lead asked the person in
/// its chat while it ran, with no card (a step's "Which feature should the plan cover?"), ends with
/// reason `change_closed`, so no reminder comes about a change that is over. A question card ends
/// on its own (its gate's card is cancelled with the change); an ask after the close stays.
async fn close_waits(state: &AppState, c: &Change, closed_at: chrono::DateTime<chrono::Utc>) {
    match state.db.close_plain_waiting_during(&c.lead_bot_id, &c.context_id, c.created_at, closed_at).await {
        Ok(rows) if !rows.is_empty() => {
            tracing::info!(change = %c.change_id, closed = rows.len(), "a closed change closed what its lead waited on the person for");
            super::waiting::closed(state, &rows, super::waiting::REASON_CHANGE_CLOSED);
        }
        Ok(_) => {}
        Err(e) => tracing::warn!(change = %c.change_id, "couldn't close a closed change's waits: {e}"),
    }
}

/// A change's step moved: the watchdog's count for the old step ends (its nudges, retry and
/// Stuck), and the review rounds stay.
fn settle_drive(c: &mut Change) {
    let current = current_step(c);
    if c.drive.step_id.is_some() && c.drive.step_id != current {
        c.drive = c.drive.for_next_step();
    }
}

/// Whether the person wrote `m` after `asked_at`: by its time, which is saved in whole seconds, or
/// because it is still the newest line of `chat`.
async fn written_since(state: &AppState, chat: &str, m: &Message, asked_at: chrono::DateTime<chrono::Utc>) -> bool {
    m.created_at.is_some_and(|at| at >= asked_at) || is_newest(state, chat, m).await
}

/// Whether `m` is the newest line of `chat`: a message that waited for its bot's reply isn't.
async fn is_newest(state: &AppState, chat: &str, m: &Message) -> bool {
    state.db.list_messages(chat, 1).await.is_ok_and(|newest| newest.last().is_some_and(|n| n.id == m.id))
}

/// What a turn's prompt gets from the stage engine: the "[Framework step]" block when `kwant`
/// wears the change's current step, else nothing. Starts the change for a person's message that
/// asks for one (`person`: that message; `asks_change`: it asks for a change), and moves the steps
/// a file or a hand-off finished.
pub(super) async fn before_turn(scope: &TurnScope, kwant: &Kwant, person: Option<&Message>, asks_change: bool) -> String {
    let Some(tt) = team_turn(scope).await else {
        return String::new();
    };
    let state = &scope.state;
    let folder = scope.workspace_dir.as_deref();
    let _one = LOCK.lock().await;
    let mut open = state.db.open_framework_change(&tt.context_id).await.ok().flatten().filter(|c| c.team_id == tt.team.id);
    // Only the person's own message in the team chat starts a change; a standing rule ("always
    // merge your code"), a request to land done work ("push everything to main") or words to write
    // in the chat ("just write instructions here") starts none, whatever read it as a change. An
    // open change still takes it.
    let person = person.filter(|_| scope.channel_id.is_some() && scope.delegation_depth == 0);
    let asks_change = asks_change && person.is_none_or(|m| {
        !standing_rule(&m.text) && !landing_request(&m.text) && !crate::router::delivery::words_for_the_chat(&m.text)
    });
    // One that waited for the reply of another bot than the lead starts none either: that bot has the
    // request, and the lead would be started on it as well
    let asks_change = asks_change
        && match person {
            Some(m) if kwant.id != tt.team.lead_kwant_id => is_newest(state, &tt.context_id, m).await,
            _ => true,
        };
    if let Some(msg) = person {
        if let Some(mut old) = open.take_if(|c| replaceable(c, chrono::Utc::now()) && asks_change) {
            end_change(state, &mut old, false).await;
            save(state, &mut old).await;
        }
        if open.is_none() && asks_change {
            let (method, fallback_reason) = resolve(&tt.framework_id);
            // df6c: the person's pick for this change, else the lead picks (two paths only)
            let (path, path_by) = start_path(method, picked_path(msg));
            let new = NewChange {
                team_id: tt.team.id.clone(),
                lead_bot_id: tt.team.lead_kwant_id.clone(),
                context_id: tt.context_id.clone(),
                message_id: Some(msg.id.clone()),
                title: title_of(&msg.text),
                framework_id: method.id.clone(),
                stop_mode: tt.stop_mode.clone(),
                path: path.into(),
                path_by: path_by.into(),
                fallback_reason,
                steps: first_steps(method, path),
            };
            open = state.db.create_framework_change(&new).await.ok();
        }
    }
    let Some(mut c) = open else {
        return String::new();
    };
    let (method, _) = resolve(&c.framework_id);
    let hats = hats_of(method, &c, &tt.members);
    // A message that waited for this bot's reply may be from before the step asked the person: then
    // it answers nothing here
    let person = match (person, c.gate.as_ref()) {
        (Some(m), Some(g)) if !written_since(state, &tt.context_id, m, g.asked_at).await => None,
        _ => person,
    };
    // What was said before the person's message, once a step asked. A bot posted in the chat since then:
    // their "Yes" may be for that bot's post
    let page = match (person, c.gate.as_ref()) {
        (Some(m), Some(_)) => state.db.list_messages_before(&tt.context_id, &m.id, crate::db::history::MAX_HISTORY_PAGE).await.ok().flatten(),
        _ => Some(Vec::new()),
    };
    let only_the_card = c.gate.as_ref().is_some_and(|g| page.as_ref().is_none_or(|page| super::routes::bot_posted_since(page, g.asked_at)));
    let mut moved = settle(state, &mut c, method).await;
    // #1784: a card answered elsewhere let the next step start; a turn the person's own message
    // started needs no other (it's theirs to carry on)
    let settled = moved && person.is_none();
    // The person tells a bot of a step after the waiting one to go on: that is their approval
    if let (Some(msg), Some(g)) = (person, pending(&c)) {
        let later = (g + 1..c.steps.len()).any(|i| wears(method, &hats, &kwant.id, &c.steps[i].id));
        let theirs = wears(method, &hats, &kwant.id, &c.steps[g].id);
        let qid = c.gate.as_ref().and_then(|g| g.question_id.clone());
        let card = match qid.as_deref() {
            Some(id) => state.db.get_question(id).await.ok().flatten(),
            None => None,
        };
        let others = match card.as_ref() {
            Some(card) => crate::router::sticky::others_since(page.as_deref().unwrap_or_default(), card, &bots_of(state, &tt).await),
            None => Default::default(),
        };
        if only_the_card {
            // What they wrote decides nothing here: the step waits on, and its card's buttons answer it
        } else if review_gate(&c, method).is_some() {
            // Findings are open: what they wrote to the builder (who may wear the review too) or a
            // later step's bot decides, unless it is a question or a wait: that bot answers it (and
            // so does the lead), and the card stays open
            let builds = wears(method, &hats, &kwant.id, &c.steps[build_index(method, &c.steps)].id);
            let decides = builds || (later && !theirs);
            if decides || kwant.id == c.lead_bot_id {
                let older = card.as_ref().is_some_and(older_card);
                if meant(&msg.text, older) == Meant::NotYet || (others.asked && bare_answer(&msg.text)) {
                    if let Some(q) = card.filter(|q| q.status == "open") {
                        mark_kept(state, msg, &q.id).await;
                    }
                } else if decides {
                    if let Some(qid) = qid {
                        super::questions::close_answered(state, &qid, &msg.text).await;
                    }
                    moved |= answer_gate(&mut c, method, &msg.text, older);
                }
            }
        } else if later && !theirs {
            if goes_on(others, &msg.text) {
                if let Some(qid) = qid {
                    super::questions::close_answered(state, &qid, APPROVE).await;
                }
                moved |= approve(&mut c);
            } else if let Some(q) = card.filter(|q| q.status == "open") {
                // A question, a wait or a change: this bot answers it, and the step waits on
                mark_kept(state, msg, &q.id).await;
            }
        }
    }
    moved |= refresh(&mut c, method, folder).await;
    // A bot that wears the next step starts work on it (a hand-off, or the person asking it): the
    // current step is done, unless it still has a file to make; a step the change stops after
    // waits for the person instead. A bot whose step is further on moves nothing: the steps
    // between still run (#1780), and it gets no block below. Nor does the lead's turn that hands
    // this very step on (#1784)
    if let Some(now) = c.now_index().filter(|_| moves_on(&c, &kwant.id)) {
        let next = !wears(method, &hats, &kwant.id, &c.steps[now].id)
            && !hands_on(&c, &kwant.id, &c.steps[now].id)
            && first_later(&c, method, &hats, &kwant.id, now) == Some(now + 1);
        if next && stage(method, &c.steps[now].id).is_none_or(|s| s.artifact_path.is_none()) {
            finish(&mut c, method, now);
            moved = true;
        }
    }
    moved |= ask_gate(state, &mut c, method, &hats).await;
    if moved {
        save(state, &mut c).await;
    }
    if settled {
        note_move(&c, chrono::Utc::now());
    }
    // A step waits for the person: its bot, the lead and the bots of the steps after it hold
    if let Some(g) = pending(&c) {
        let involved = kwant.id == c.lead_bot_id || (g..c.steps.len()).any(|i| wears(method, &hats, &kwant.id, &c.steps[i].id));
        return if involved { hold_block(method, &c, g) } else { String::new() };
    }
    // df6c: while the lead picks the path, the lead's turn says how, whichever step is now
    let pick = path_note(method).filter(|_| c.path_by == PATH_BY_LEAD && kwant.id == c.lead_bot_id && untouched(&c));
    let Some(now) = c.now_index() else {
        return String::new();
    };
    let step_id = &c.steps[now].id;
    if !wears(method, &hats, &kwant.id, step_id) {
        return pick.map(|p| format!("\n\n[Framework step]\n{p}")).unwrap_or_default();
    }
    let hat = stage(method, step_id).map_or("", |s| role_label(method, &s.role_id));
    let last = is_last(&c, now);
    let fallback = c.fallback_reason.as_deref().filter(|_| tt.framework_id != DEFAULT_ID);
    let stops = stops_after(method, &c.steps, &c.stop_mode, now);
    let mut merge = merge_ok(state, &kwant.id, &[kwant.space_id.as_str(), tt.team.space_id.as_str()]).await;
    let mut channel = None;
    if merge {
        // A failed read counts as no grant: the channel's text may have a rule of the person's
        match state.db.channel_instructions(&tt.context_id).await {
            Ok(text) => channel = text,
            Err(_) => merge = false,
        }
    }
    let (team_text, own) = (tt.team.instructions.as_deref(), own_words(kwant));
    let mut block =
        step_block(method, step_id, hat, team_text, channel.as_deref(), &own, last, fallback, stops, merge).unwrap_or_default();
    // framework-runs-itself: in `never` nothing waits for a yes
    if c.stop_mode == "never" {
        block = never_block(&block);
    }
    if now == build_index(method, &c.steps) && !block.is_empty() {
        if let Some(note) = fix_note(&c) {
            block.push_str(&note);
        }
    }
    if let Some(note) = open_note(&c, method, now).filter(|_| !block.is_empty()) {
        block.push_str(&note);
    }
    if let Some(note) = c.gate_note.as_deref().filter(|_| !block.is_empty()) {
        block.push_str(&format!(
            "\n\nThe person asked for changes to this step: “{note}”. Rewrite it with that, post it again and end your reply with `Done:`."
        ));
    }
    if let Some(p) = pick.filter(|_| !block.is_empty()) {
        block.push_str(&format!("\n\n{p}"));
    }
    if !block.is_empty() {
        mark_started(&c.change_id, step_id);
    }
    block
}

/// The team's bots, by whose names their messages are saved.
async fn bots_of(state: &AppState, tt: &TeamTurn) -> Vec<Kwant> {
    let mut bots = Vec::new();
    for (id, _) in &tt.members {
        bots.extend(state.db.get_kwant(id).await.ok().flatten());
    }
    bots
}

/// The block a turn gets while step `g` waits for the person.
fn hold_block(method: &Method, c: &Change, g: usize) -> String {
    let label = |i: usize| c.steps.get(i).map_or_else(String::new, |s| stage(method, &s.id).map_or_else(|| s.id.clone(), |st| st.label.clone()));
    if review_gate(c, method).is_some() {
        return format!(
            "\n\n[Framework step]\nThe {} of this change used up its rounds and still found things. The person decides on its card: \
             have it fixed, or go on with it open. Don't start or hand on anything until they answer; then the right step starts by itself. \
             If they ask something or want to wait, answer that here in a few lines, say the card is still open, and end without a question \
             of your own.",
            label(g)
        );
    }
    format!(
        "\n\n[Framework step]\nThe {} of this change waits for the person's approval on its card. Don't start the {} or hand it on \
         until they approve; if they ask for changes, their note comes back to the {}'s bot. If they ask something or want to wait, \
         answer that here in a few lines, say the card is still open, and end without a question of your own.",
        label(g),
        label(g + 1),
        label(g)
    )
}

/// After a turn's reply: the current step's bot finished it (`Done:`, or the last step's proof),
/// and the lead's `Done:` in the person's chat ends the change. `resume`: the turn is the lead
/// hearing its hand-offs' results (F1: before the build its `Done:` recaps their work, so it
/// finishes no step and doesn't end the change).
pub(super) async fn after_turn(scope: &TurnScope, kwant: &Kwant, reply: &str, resume: bool) {
    let Some(tt) = team_turn(scope).await else {
        return;
    };
    let state = &scope.state;
    let folder = scope.workspace_dir.as_deref();
    let _one = LOCK.lock().await;
    let Some(mut c) = state.db.open_framework_change(&tt.context_id).await.ok().flatten().filter(|c| c.team_id == tt.team.id) else {
        return;
    };
    let (method, _) = resolve(&c.framework_id);
    let hats = hats_of(method, &c, &tt.members);
    let before = current_step(&c);
    // df6c: the lead's reply settles the path it was left to pick, before its `Done:` is read
    let mut moved = kwant.id == c.lead_bot_id && lead_pick(&mut c, method, path_line(reply));
    let card = c.gate.as_ref().and_then(|g| g.question_id.clone());
    let settled = settle(state, &mut c, method).await;
    moved |= settled;
    moved |= refresh(&mut c, method, folder).await;
    // framework-runs-itself: a step's own `Done:` may stand near the top; ending the request
    // (below) still reads the last line only
    let step_done = step_done_line(reply);
    let done = step_done.is_some();
    let ends = super::keep_going::done_line(reply);
    let shown = proof(reply, folder);
    // The lead says the request needs none of the steps left (the watchdog's turn offers it)
    if kwant.id == c.lead_bot_id
        && scope.delegation_depth == 0
        && pending(&c).is_none()
        && !c.finished()
        && step_done.as_deref().is_some_and(|d| d.to_lowercase().contains(NO_STEPS_LEFT))
    {
        end_unneeded(state, &mut c).await;
        save(state, &mut c).await;
        return;
    }
    // F1: the lead's resume before the build recaps its teammates' work ("Done: the spec is
    // written"): that `Done:` is no step of its own and no stand-in, and doesn't end the change
    let recap = resume && kwant.id == c.lead_bot_id && c.now_index().is_some_and(|n| n < build_index(method, &c.steps));
    // This reply's `Done:` finished (or held) a step its own bot wears, so it doesn't also end the change
    let mut used = false;
    // framework-runs-itself: in `never`, the person's yes on the bot's own card finishes the step;
    // the answer this turn just took in for the step before it doesn't
    if c.stop_mode == "never" && card_yes(state, &c, method, &hats, card.as_deref().filter(|_| settled)).await {
        if let Some(now) = c.now_index() {
            finish(&mut c, method, now);
            moved = true;
            used = true;
        }
    }
    if let Some(now) = c.now_index().filter(|_| !recap && !used) {
        let step_id = c.steps[now].id.clone();
        let last = is_last(&c, now);
        let found = step_done.as_deref().map_or(0, |d| review_findings(d, reply));
        if wears(method, &hats, &kwant.id, &step_id) && review_loop(&mut c, method, now, found, reply).is_some() {
            // framework-runs-itself: the review found things to fix: the Build goes again, or the
            // review waits for the person once the rounds are used up (`review_loop`)
            moved = true;
            used = true;
        } else if wears(method, &hats, &kwant.id, &step_id) {
            if review_step(method, &c.steps, now) && done {
                c.drive.findings = None;
                c.drive.fix_asked = None;
            }
            if last {
                if shown.tests_passed.is_some() {
                    c.tests_passed = shown.tests_passed;
                    moved = true;
                }
                if (shown.found && shown.tests_passed != Some(false)) || done {
                    let ok = shown.found && shown.tests_passed != Some(false);
                    c.steps[now].status = if ok { "done" } else { "waiting" }.into();
                    moved = true;
                    used = done;
                }
            } else if done && stage(method, &step_id).is_some_and(|s| s.artifact_path.is_none()) {
                // df3b: a step the change stops after waits for the person instead of moving on
                finish(&mut c, method, now);
                moved = true;
                used = true;
            }
        }
    }
    // #1783: before the build, the lead's `Done:` in the person's chat on a step it stood in for
    // (another hat's) finishes that step, as its own bot's would, instead of ending the change. A
    // step with a file to make is finished by its file. At or after the build, the rule below stays.
    // A recap (F1, above) finishes nothing here either, but still doesn't end the change
    let lead_done = done && !used && scope.delegation_depth == 0 && kwant.id == c.lead_bot_id && pending(&c).is_none();
    if let Some(now) = c.now_index().filter(|&now| lead_done && now < build_index(method, &c.steps)) {
        if !recap && stage(method, &c.steps[now].id).is_none_or(|s| s.artifact_path.is_none()) {
            finish(&mut c, method, now);
            moved = true;
        }
        used = true;
    }
    // The lead's `Done:` in the person's chat ends its request: what is still open ends with it,
    // unless a step waits for the person (the change goes on once they answer), that `Done:` just
    // finished the lead's own step (a lead wearing BMad's Brief moves on to the PRD) or a step
    // before the build it stood in for (above)
    if ends.is_some() && !used && scope.delegation_depth == 0 && kwant.id == c.lead_bot_id && !c.finished() && pending(&c).is_none() {
        let ok_now = match c.now_index() {
            Some(now) => {
                let last = is_last(&c, now);
                match stage(method, &c.steps[now].id).and_then(|s| s.artifact_path.clone()) {
                    Some(path) => artifact_ok(folder, c.branch.as_deref(), &path).await,
                    None if last => shown.found && shown.tests_passed != Some(false),
                    None => true,
                }
            }
            None => true,
        };
        if shown.tests_passed.is_some() {
            c.tests_passed = shown.tests_passed;
        }
        end_change(state, &mut c, ok_now).await;
        moved = true;
    }
    moved |= ask_gate(state, &mut c, method, &hats).await;
    if moved {
        save(state, &mut c).await;
        // #1784: this reply ended a step and the next one is now: it starts once the chain is over
        if current_step(&c) != before {
            note_move(&c, turn_began(scope, kwant));
        }
    }
}

/// framework-runs-itself: whether the person said yes, since `c` last moved, on a card the lead or
/// the current step's bot asked in the change's chat. In `never` that is the step's approval:
/// the bot asked although nothing waits for it, and the person agreed. `taken` is a card whose
/// answer already did something. A question kwant answered from the person's standing yes to updates
/// (`super::standing_yes`) is no yes to the step, nor is one where that can't be read.
async fn card_yes(state: &AppState, c: &Change, method: &Method, hats: &[Hat], taken: Option<&str>) -> bool {
    let Some(now) = c.now_index() else {
        return false;
    };
    let doer = wearer(method, hats, &c.lead_bot_id, &c.steps[now].id);
    let answered = state.db.list_questions(Some("answered"), Some(&c.context_id), None).await.unwrap_or_default();
    let yeses = answered.iter().filter(|q| {
        Some(q.id.as_str()) != taken
            && (q.kwant_id == c.lead_bot_id || q.kwant_id == doer)
            && q.answered_at.is_some_and(|t| t > c.updated_at)
            && asks_approval(&q.question)
            && q.answer.as_deref().is_some_and(says_yes)
    });
    for q in yeses {
        if !state.db.answered_by_kwant(&q.id).await.unwrap_or(true) {
            return true;
        }
    }
    false
}

/// A card that asks the person to sign off the step's work ("Approve the design?", "OK to move on
/// to the plan?"), not one about a single action inside it ("Delete the old migrations?"): only
/// the first kind's yes finishes the step. A phrase followed by an action verb ("OK to delete the
/// old migrations?", "Shall I proceed with deleting X?") asks about that action, so it doesn't count.
fn asks_approval(question: &str) -> bool {
    let q = question.to_lowercase();
    let phrases = [
        "approve", "approval", "sign off", "sign-off", "go ahead", "proceed", "move on", "carry on", "look good", "looks good",
        "happy with", "ok to", "okay to", "good to go", "ready to", "go with",
    ];
    let mut found = false;
    for w in phrases {
        for (at, _) in q.match_indices(w) {
            // the rest of the word first, so "proceeding with deleting X" reads like "proceed with …"
            if names_an_action(q[at + w.len()..].trim_start_matches(char::is_alphanumeric)) {
                return false;
            }
            found = true;
        }
    }
    found
}

/// Whether the words right after an approval phrase are an action of their own ("… and delete X",
/// "… with deleting X", "… to run the migrations"), skipping linking words first.
fn names_an_action(rest: &str) -> bool {
    const LINKS: [&str; 7] = ["and", "with", "to", "by", "then", "me", "us"];
    // not "start": "Ready to start the build?" signs off the plan
    const ACTIONS: [&str; 19] = [
        "delet", "remov", "drop", "renam", "overwrit", "reset", "run", "restart", "stop", "kill", "wip", "eras", "purg",
        "truncat", "install", "uninstall", "deploy", "push", "forc",
    ];
    rest.split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .find(|word| !LINKS.contains(word))
        .is_some_and(|word| ACTIONS.iter().any(|a| word.starts_with(a)))
}

/// An answer that agrees: the gate's approval words ([`approves`]) or a plain yes ("Yes, go with B").
pub(super) fn says_yes(answer: &str) -> bool {
    if approves(answer) {
        return true;
    }
    let a = without_mentions(answer).trim_start_matches(['✓', '✔', ' ']).to_lowercase();
    let first = a.split(|c: char| !c.is_alphanumeric()).find(|w| !w.is_empty()).unwrap_or("");
    ["yes", "approve", "approved", "ok", "okay", "go", "lgtm", "sure", "agreed"].contains(&first)
}

/// When `kwant`'s turn in this scope began (now when it isn't listed): a person's message after
/// that came while it ran, so it gets its own turn and nothing is started for them.
fn turn_began(scope: &TurnScope, kwant: &Kwant) -> chrono::DateTime<chrono::Utc> {
    let context = scope.context_id(kwant);
    let turns = scope.state.turns.active_turns();
    turns.iter().filter(|t| t.kwant_id == kwant.id && t.context_id == context).map(|t| t.since).min().unwrap_or_else(chrono::Utc::now)
}

/// #1784: once a chain in the person's team chat is over (the turn that answered the person and its
/// hand-offs, a lead's results turn, a lead's turn on an answer), the step a finished one moved to
/// gets its first turn, so the change doesn't sit until the person nudges it. `ender` is the bot
/// whose turn ended the chain. Each automatic turn's reply hands on and lists asks like any other,
/// and its own `Done:` may move the next step, so it checks again until nothing moved. While the
/// person has a browser step to check first, nothing starts, whichever turn asked them.
///
/// Boxed: the person's turn, the lead's results turn and a turn on an answer await it, and those
/// nest once per hand-off on one stack. Inlined, its future made each of their debug poll frames
/// bigger, enough to overflow a 2 MiB test thread in chains with no Framework team at all.
pub(super) fn start_next<'a>(scope: &'a TurnScope, ender: &'a Kwant) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'a>> {
    Box::pin(start_next_inner(scope, ender))
}

async fn start_next_inner(scope: &TurnScope, ender: &Kwant) {
    if scope.delegation_depth != 0 {
        return;
    }
    let Some(tt) = Box::pin(team_turn(scope)).await else {
        return;
    };
    while let Some((runner, prompt, change_id, step_id)) = Box::pin(next_turn(scope, &tt, ender)).await {
        tracing::info!(change = %change_id, step = %step_id, bot = %runner.id, "a step ended; starting the next one");
        let mut opts = super::routes::TurnOpts::default();
        opts.label = Some(NEXT_LABEL.into());
        opts.extra_meta = Some(json!({ NEXT_KEY: { "change_id": change_id, "step_id": step_id } }));
        let done = Box::pin(super::routes::try_kwant_turn(scope, &runner, prompt, opts)).await;
        handed_on(&change_id);
        let Ok(reply) = done else {
            return;
        };
        let msgs = scope.state.db.list_messages(&tt.context_id, 100).await.unwrap_or_default();
        let user_prompt = super::delegation::asked_text(&msgs).unwrap_or_default();
        super::routes::run_handoffs_boxed(scope, std::slice::from_ref(&runner.id), &[(runner.clone(), reply)], &user_prompt).await;
        Box::pin(super::asks::consolidate(scope)).await;
    }
}

/// The next step's turn, if one should start now: who runs it, its prompt, the change and the
/// step. Takes the move, so it starts once; forgets it when it shouldn't start any more, and keeps
/// it while a hand-off of the chat is still open (that hand-off's results turn checks again) or the
/// person has a browser step to check first (their reply or the watchdog goes on after that).
async fn next_turn(scope: &TurnScope, tt: &TeamTurn, ender: &Kwant) -> Option<(Kwant, String, String, String)> {
    let state = &scope.state;
    let _one = LOCK.lock().await;
    let c = state.db.open_framework_change(&tt.context_id).await.ok().flatten().filter(|c| c.team_id == tt.team.id)?;
    let (step_id, since) = with_starts(&c.change_id, |s| s.moved.clone())?;
    let forget = |talk: bool| {
        with_starts(&c.change_id, |s| {
            s.moved = None;
            s.checking = s.checking.take().filter(|_| talk);
        })
    };
    // The person pressed Stop, the change moved on or back, a card waits, or the step began
    let now = c.now_index().filter(|&i| c.steps[i].id == step_id && pending(&c).is_none());
    let (started, auto) = with_starts(&c.change_id, |s| (s.started.contains(&step_id), s.auto));
    // framework-runs-itself: each review round may start the steps from the Build again
    // (and so may its last fix, or the fix the person asked for, with the review after it)
    let cap = c.steps.len() * (2 + MAX_REVIEW_ROUNDS as usize);
    let Some(now) = now.filter(|_| !scope.cancel_token.is_cancelled() && !started && auto < cap) else {
        forget(false);
        return None;
    };
    let msgs = state.db.list_messages(&tt.context_id, 100).await.unwrap_or_default();
    if state.turns.anyone_asked_to_check(&scope.job_id) || Box::pin(check_waits(state, &msgs)).await {
        tracing::info!(change = %c.change_id, step = %step_id, "the person has a browser step to check: the next step waits");
        with_starts(&c.change_id, |s| s.checking = Some(step_id));
        return None;
    }
    // They stopped a reply here, and this is another turn of the chat: the move stays for when they
    // write again
    if stop_holds(&c, &msgs) {
        return None;
    }
    // The person wrote since (an answer to a card resumes its own turn, which comes back here)
    let wrote = msgs.iter().any(|m| {
        super::routes::is_persons(m)
            && m.created_at.is_some_and(|t| t > since)
            && m.meta.as_deref().and_then(|x| serde_json::from_str::<serde_json::Value>(x).ok()).is_none_or(|x| x["kind"] != "question_answer")
    });
    // A question waits on the person in the chat
    let asked = !state.db.list_questions(Some("open"), Some(&tt.context_id), None).await.unwrap_or_default().is_empty();
    let from_here: Vec<_> = state
        .db
        .list_delegations(None, None, 200)
        .await
        .unwrap_or_default()
        .into_iter()
        .filter(|d| d.origin_context() == Some(tt.context_id.as_str()))
        .collect();
    // 32h: the person stopped a hand-off of this request, so the team stops with it
    let last_person = msgs.iter().rev().find(|m| super::routes::is_persons(m)).and_then(|m| m.created_at);
    let stopped = from_here.iter().any(|d| d.status == "cancelled" && last_person.is_none_or(|t| d.created_at >= t));
    if wrote || asked || stopped {
        // An answer to the check alone leaves the step to that reply, then to the watchdog
        forget(!asked && !stopped);
        return None;
    }
    // Still handed on: its results turn checks again
    if from_here.iter().any(|d| d.is_open()) {
        return None;
    }
    let (method, _) = resolve(&c.framework_id);
    let hats = hats_of(method, &c, &tt.members);
    let own = wears(method, &hats, &ender.id, &step_id);
    let runner = if own { ender.clone() } else { state.db.get_kwant(&c.lead_bot_id).await.ok().flatten()? };
    // The bot's monthly budget or the space's spend stop: nothing runs until the person lifts it
    if super::bot_budget::held(state, &runner.id).await.is_some() || super::spend_stop::held(state, &runner.space_id).await.is_some() {
        forget(false);
        return None;
    }
    let label = |id: &str| stage(method, id).map_or_else(|| id.to_string(), |s| s.label.clone());
    let step = label(&step_id);
    let prev = c.steps[..now].iter().rev().find(|s| s.status == "done").map_or_else(|| "last step".to_string(), |s| label(&s.id));
    // A review sent the Build back: say so, not "the Plan is done"
    let back = c.drive.review_rounds > 0 && c.drive.findings.is_some() && now == build_index(method, &c.steps);
    let unreviewed = c.drive.last_fix && !c.drive.left_open && now > 0 && review_step(method, &c.steps, now - 1);
    let why = if unreviewed {
        format!("The last fix is done and wasn't reviewed again (the {prev} used up its rounds)")
    } else if back {
        let review = (now + 1..c.steps.len()).find(|&i| review_step(method, &c.steps, i)).map_or_else(|| "review".to_string(), |i| label(&c.steps[i].id));
        format!("The {review} found things to fix")
    } else {
        format!("The {prev} is done")
    };
    let yours = own || wears(method, &hats, &runner.id, &step_id);
    let prompt = if yours {
        format!("[kwnt: {why}, so the {step} {NEXT_STEP}. It's yours: start it now; nobody needs to ask you.]")
    } else {
        let who = bot_name(state, &wearer(method, &hats, &c.lead_bot_id, &step_id)).await;
        format!("[kwnt: {why}, so the {step} {NEXT_STEP}. It's @{who}'s: hand it on to @{who} now with what they need to start.]")
    };
    with_starts(&c.change_id, |s| {
        s.started.insert(step_id.clone());
        s.auto += 1;
        s.moved = None;
        s.checking = None;
        s.handing = (!yours).then(|| step_id.clone());
    });
    Some((runner, prompt, c.change_id.clone(), step_id))
}

// ── The watchdog (framework-runs-itself) ──────────────────────────────────────────────────

/// What the watchdog does with one open change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriveCall {
    /// Something runs or waits on the person, or it isn't time yet.
    Wait,
    /// Give the step's bot a turn; `retry`: its last turn failed and this is its one quick retry.
    Nudge { retry: bool },
    /// The step had its nudges and is still "now", or its model declined it: the change shows Stuck
    /// and nudging stops.
    Stuck,
}

/// The watchdog's call on `c` at `now`. `idle_since`: when anything last happened in the change's
/// chat (its last message, or the change's last move). `failed`: the chat's last message is a
/// failed turn. `declined`: the step's bot was declined on it ([`step_declined`]), so another turn
/// would only ask the same again. `busy`: a turn runs, a hand-off is open, a card or question waits,
/// the person stopped the work, or the person is mid-conversation. Pure, so the timings are tested as is.
pub fn drive_call(
    c: &Change,
    idle_since: chrono::DateTime<chrono::Utc>,
    now: chrono::DateTime<chrono::Utc>,
    failed: bool,
    declined: bool,
    busy: bool,
) -> DriveCall {
    if busy || c.closed_at.is_some() || pending(c).is_some() {
        return DriveCall::Wait;
    }
    let Some(i) = c.now_index() else {
        return DriveCall::Wait;
    };
    let d = &c.drive;
    let same = d.step_id.as_deref() == Some(c.steps[i].id.as_str());
    let (nudges, last, retried, stuck) = if same { (d.nudges, d.last_nudge_at, d.retried, d.stuck_at.is_some()) } else { (0, None, false, false) };
    if stuck {
        return DriveCall::Wait;
    }
    if declined {
        return DriveCall::Stuck;
    }
    let since = last.map_or(idle_since, |l| l.max(idle_since));
    let retry = failed && !retried;
    let wait = chrono::Duration::minutes(if retry { RETRY_MINUTES } else { IDLE_MINUTES });
    if now - since < wait {
        return DriveCall::Wait;
    }
    if nudges >= MAX_NUDGES {
        return DriveCall::Stuck;
    }
    DriveCall::Nudge { retry }
}

/// The step that is "now" got a nudge at `at`.
fn nudged(c: &mut Change, at: chrono::DateTime<chrono::Utc>, retry: bool) {
    let Some(i) = c.now_index() else {
        return;
    };
    let step = c.steps[i].id.clone();
    if c.drive.step_id.as_deref() != Some(step.as_str()) {
        c.drive = c.drive.for_next_step();
        c.drive.step_id = Some(step);
    }
    c.drive.nudges += 1;
    c.drive.last_nudge_at = Some(at);
    c.drive.retried |= retry;
}

/// The step that is "now" stays put after its last nudge, or the model of the bot named `declined`
/// declined it: the change is stuck, with one plain line.
fn mark_stuck(c: &mut Change, method: &Method, at: chrono::DateTime<chrono::Utc>, failed: bool, declined: Option<&str>) {
    let Some(i) = c.now_index() else {
        return;
    };
    let step = stage(method, &c.steps[i].id).map_or_else(|| c.steps[i].id.clone(), |s| s.label.clone());
    let line = match declined {
        Some(bot) => format!("{bot}'s model declined the {step} step. To go on, write in the chat and word it differently."),
        None if failed => format!("The {step} step isn't done: the last of {MAX_NUDGES} more tries failed. To go on, write in the chat."),
        None => format!("The {step} step isn't done after {MAX_NUDGES} more tries. To go on, write in the chat what's missing."),
    };
    c.drive.step_id = Some(c.steps[i].id.clone());
    c.drive.stuck_at = Some(at);
    c.drive.stuck_line = Some(line);
}

/// The watchdog's turn for step `step` of change `title`. `yours`: the runner wears it; else it is
/// the lead, which hands it on to `who`. `never`: the change doesn't stop for the person. `check`:
/// see [`earlier_browser_step`].
fn nudge_prompt(step: &str, title: &str, yours: bool, who: &str, retry: bool, never: bool, check: bool) -> String {
    let again = if retry { "Your last turn on it failed, so this is a fresh try. " } else { "" };
    let what = if yours && never {
        "Nobody needs to ask you: decide what is still open yourself and keep going.".to_string()
    } else if yours {
        "Keep going with what the step says.".to_string()
    } else {
        format!("It's @{who}'s: hand it on to @{who} now with what they need to carry on.")
    };
    let check = match (check, yours) {
        (false, _) => String::new(),
        (true, true) => format!("{EARLIER_STEP}: check before you do it again. "),
        (true, false) => format!("{EARLIER_STEP}: ask @{who} to check before they do it again. "),
    };
    format!(
        "[kwnt: {again}{CARRY_ON} {step} for “{title}”; end your reply with `Done:` when the step is done. {what} {check}\
         If the request needs none of the steps left, end your reply with `Done: {NO_STEPS_LEFT}`.]"
    )
}

/// Whether the person was asked to check a browser step since step `i` of `c` became "now", by a busy
/// browser's note or a restart's, and dealt with it. A step that can't have gone out asks no check
/// and doesn't count. `updated_at` can't tell since when: a save inside the step moves it too. A step
/// that doesn't say counts from the change's start. When in doubt, yes: a needless check costs little.
async fn earlier_browser_step(state: &AppState, c: &Change, i: usize) -> bool {
    let since = c.steps[i].since.unwrap_or(c.created_at);
    state.db.settled_since(&c.context_id, None::<&str>, since).await.unwrap_or(true)
}

/// Whether the change's chat is busy for the watchdog (see [`drive_call`]).
async fn chat_busy(state: &AppState, c: &Change, runner: &Kwant, msgs: &[Message]) -> bool {
    let ctx = c.context_id.as_str();
    if state.turns.has_job(ctx) || state.turns.active_turns().iter().any(|t| t.context_id == ctx) {
        return true;
    }
    if !state.db.list_questions(Some("open"), Some(ctx), None).await.unwrap_or_default().is_empty() {
        return true;
    }
    // A Stop the person pressed always stops it, whatever they do with an older check
    if stop_holds(c, msgs) {
        return true;
    }
    let waiting = state.db.list_waiting(None).await.unwrap_or_default();
    let never = c.stop_mode == "never";
    // So does work that stopped and asks them; in `never` a bot's plain "waiting on you" doesn't
    if waiting.iter().any(|w| w.channel_id.as_deref() == Some(ctx) && w.status != "closed" && (!never || w.kind.as_deref() == Some(crate::db::waiting::STOPPED))) {
        return true;
    }
    let from_here: Vec<_> =
        state.db.list_delegations(None, None, 200).await.unwrap_or_default().into_iter().filter(|d| d.origin_context() == Some(ctx)).collect();
    if from_here.iter().any(|d| d.is_open() || state.turns.has_job(&d.id)) {
        return true;
    }
    // 32h: the person stopped a hand-off of this request, so the team stops with it
    let last_person = msgs.iter().rev().find(|m| super::routes::is_persons(m)).and_then(|m| m.created_at);
    if from_here.iter().any(|d| d.status == "cancelled" && last_person.is_none_or(|t| d.created_at >= t)) {
        return true;
    }
    if super::bot_budget::held(state, &runner.id).await.is_some() || super::spend_stop::held(state, &runner.space_id).await.is_some() {
        return true;
    }
    // Outside `never`, a bot that spoke last without finishing a step waits on the person (it asked
    // them, or posted something for their read); a failed turn or a finished step waits on nobody.
    // Nor does a busy browser's note or a restart's check, once they dealt with it (its item, above,
    // is closed), or a step that waited for that check only, unless they pressed Stop since they
    // wrote. A restart's note that asks no check, or that nobody was asked about, still does
    let stopped = msgs.iter().rev().take_while(|m| !super::routes::is_persons(m)).any(|m| has_kind(m, "stopped_by_person"));
    let checked = !stopped && c.now_index().is_some_and(|i| with_starts(&c.change_id, |s| s.checking.as_deref() == Some(c.steps[i].id.as_str())));
    if never || checked {
        return false;
    }
    let settled = state.db.settled_checks(ctx).await.unwrap_or_default();
    let spoke_last = msgs.iter().rev().find(|m| !has_kind(m, super::busy_retry::STOPPED_NOTE) && !settled.contains(&m.id));
    spoke_last.is_some_and(|m| !super::routes::is_persons(m) && !turn_failed(m) && step_done_line(&m.text).is_none())
}

/// Whether the person still has a browser step to check in the chat with these messages: a
/// Needs-you item that asks for it (`check_question`), or one with a
/// [`super::busy_retry::STOPPED_NOTE`], is open there, from any turn.
async fn check_waits(state: &AppState, msgs: &[Message]) -> bool {
    let waiting = state.db.list_waiting(None).await.unwrap_or_default();
    waiting.iter().filter(|w| w.status != "closed").any(|w| {
        let note = msgs.iter().find(|m| w.message_id.as_deref() == Some(m.id.as_str()));
        note.is_some_and(|m| w.check_question || has_kind(m, super::busy_retry::STOPPED_NOTE))
    })
}

/// When the person dealt with the browser step to check of `c`, whose last move is over
/// [`STALE_HOURS`] old: their Dismiss, or their message in its chat. `None` when that is as old
/// itself, came over [`CHECK_DAYS`] after the move, or nobody asked them by then: a check from a
/// later turn, the waiting step's own, doesn't count.
async fn checked_late(state: &AppState, c: &Change, now: chrono::DateTime<chrono::Utc>) -> Option<chrono::DateTime<chrono::Utc>> {
    let (day, limit) = (chrono::Duration::hours(STALE_HOURS), chrono::Duration::days(CHECK_DAYS));
    if now - c.updated_at > limit + day {
        return None;
    }
    let at = state.db.last_settled(&c.context_id, super::busy_retry::STOPPED_NOTE, c.updated_at).await.ok().flatten()?;
    (now - at <= day && at - c.updated_at <= limit).then_some(at)
}

/// Whether step `i` of `c`, whose next turn would be `runner`'s, was declined by that bot's model: its
/// newest word on the step in the chat is kwant's line about it, or the result of a hand-off that failed
/// with that line. The chat's last message isn't enough: a note of kwant's own may stand after the line,
/// and after a hand-off the lead's reply always does, so the lead's words count only when the step is
/// its own. Another bot's word since, or the person's, and the step isn't declined any more.
async fn step_declined(state: &AppState, c: &Change, i: usize, runner: &Kwant, lead: &Kwant, msgs: &[Message]) -> bool {
    let since = c.steps[i].since.unwrap_or(c.created_at);
    let last = msgs
        .iter()
        .rev()
        .take_while(|m| !super::routes::is_persons(m))
        .find(|m| m.sender_role == "kwant" && !super::attachments::is_file_share(m) && (runner.id == lead.id || m.sender_id != lead.name));
    // A message's time has whole seconds only
    let Some(m) = last.filter(|m| super::routes::is_reply_by(m, &runner.name) && m.created_at.is_some_and(|t| t.timestamp() >= since.timestamp())) else {
        return false;
    };
    if !has_kind(m, "delegation_result") {
        return crate::drivers::api::is_declined(&m.text);
    }
    let meta = m.meta.as_deref().and_then(|x| serde_json::from_str::<serde_json::Value>(x).ok()).unwrap_or_default();
    let Some(id) = meta["delegation_id"].as_str() else {
        return false;
    };
    let ended = state.db.get_delegation(id).await.ok().flatten();
    ended.is_some_and(|d| d.status == "failed" && d.error.as_deref().is_some_and(crate::drivers::api::is_declined))
}

/// Whether a message is a failed turn's.
fn turn_failed(m: &Message) -> bool {
    has_kind(m, "turn_failed")
}

/// Whether a message's meta has this `kind`.
fn has_kind(m: &Message, kind: &str) -> bool {
    m.meta.as_deref().and_then(|x| serde_json::from_str::<serde_json::Value>(x).ok()).is_some_and(|x| x["kind"] == kind)
}

static LAST_DRIVE: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

/// The scheduler's call: [`drive`] at most once a minute.
pub async fn drive_tick(state: &AppState) {
    let now = chrono::Utc::now();
    let last = LAST_DRIVE.load(std::sync::atomic::Ordering::Relaxed);
    if now.timestamp() - last < DRIVE_EVERY {
        return;
    }
    LAST_DRIVE.store(now.timestamp(), std::sync::atomic::Ordering::Relaxed);
    drive(state, now).await;
}

/// framework-runs-itself, the watchdog: every open change whose step is "now" while nothing runs
/// in its chat for [`IDLE_MINUTES`] gets a turn for that step: its own bot's, else the lead's,
/// which hands it on ("Carry on with the Build for “…”; end your reply with `Done:` …"). At most
/// [`MAX_NUDGES`] per step, then the change shows Stuck in Needs attention and nudging stops. A
/// failed turn gets one quick retry ([`RETRY_MINUTES`]); a declined step gets no turn and shows Stuck
/// at once ([`step_declined`]), until the person writes. It reads only the database, so it carries
/// on after a restart. Returns the changes it nudged.
pub async fn drive(state: &AppState, now: chrono::DateTime<chrono::Utc>) -> Vec<String> {
    let mut nudged_ids = Vec::new();
    let Ok(open) = state.db.open_framework_changes(DRIVE_LIMIT).await else {
        return nudged_ids;
    };
    for first in open {
        if first.now_index().is_none() || pending(&first).is_some() {
            continue;
        }
        let mut checked_at = None;
        if now - first.updated_at > chrono::Duration::hours(STALE_HOURS) {
            checked_at = checked_late(state, &first, now).await;
            if checked_at.is_none() {
                continue;
            }
        }
        let Some(tt) = team_in(state, &first.team_id, Some(&first.context_id), None).await else {
            continue;
        };
        let msgs = state.db.list_messages(&first.context_id, 100).await.unwrap_or_default();
        let _one = LOCK.lock().await;
        // Read again under the lock: a turn may have moved it since
        let Some(mut c) = state.db.framework_change(&first.change_id).await.ok().flatten().filter(|c| c.closed_at.is_none()) else {
            continue;
        };
        let Some(i) = c.now_index() else { continue };
        let (method, _) = resolve(&c.framework_id);
        let hats = hats_of(method, &c, &tt.members);
        let step_id = c.steps[i].id.clone();
        let Some(lead) = state.db.get_kwant(&c.lead_bot_id).await.ok().flatten() else { continue };
        let doer_id = wearer(method, &hats, &c.lead_bot_id, &step_id);
        let doer = if doer_id == lead.id { None } else { state.db.get_kwant(&doer_id).await.ok().flatten() };
        // The step's own bot when it isn't the lead and the step is its own; else the lead
        let yours = wears(method, &hats, &lead.id, &step_id);
        let runner = match (&doer, yours) {
            (_, true) => lead.clone(),
            (Some(d), false) => d.clone(),
            (None, false) => lead.clone(),
        };
        // The person wrote after the last nudge or after it got stuck: the count starts again
        let last_person = msgs.iter().rev().find(|m| super::routes::is_persons(m)).and_then(|m| m.created_at);
        let drive_at = c.drive.stuck_at.max(c.drive.last_nudge_at);
        if c.drive.step_id.as_deref() == Some(step_id.as_str()) && last_person.zip(drive_at).is_some_and(|(p, d)| p > d) {
            c.drive = c.drive.for_next_step();
            let _ = state.db.set_framework_change_drive(&c.change_id, &c.drive).await;
        }
        let busy = chat_busy(state, &c, &runner, &msgs).await;
        let last_at = msgs.iter().filter_map(|m| m.created_at).max();
        // A late Dismiss writes nothing in the chat: its quiet minutes count from the Dismiss
        let idle_since = last_at.max(checked_at).map_or(c.updated_at, |t| t.max(c.updated_at));
        let failed = msgs.last().is_some_and(turn_failed);
        let declined = step_declined(state, &c, i, &runner, &lead, &msgs).await;
        match drive_call(&c, idle_since, now, failed, declined, busy) {
            DriveCall::Wait => {}
            DriveCall::Stuck => {
                mark_stuck(&mut c, method, now, failed, declined.then_some(runner.name.as_str()));
                if let Err(e) = state.db.set_framework_change_drive(&c.change_id, &c.drive).await {
                    tracing::warn!(change = %c.change_id, "couldn't mark a change stuck: {e}");
                    continue;
                }
                // A Stuck row the person dismissed earlier doesn't hide this new one
                if let Err(e) = state.db.reopen_attention("delegation", &c.change_id).await {
                    tracing::warn!(change = %c.change_id, "couldn't show a stuck change again: {e}");
                }
                tracing::info!(change = %c.change_id, step = %step_id, "a Framework step stayed put after its nudges, or was declined: stuck");
                state.scheduler_wake.notify_one();
            }
            DriveCall::Nudge { retry } => {
                nudged(&mut c, now, retry);
                if let Err(e) = state.db.set_framework_change_drive(&c.change_id, &c.drive).await {
                    tracing::warn!(change = %c.change_id, "couldn't count a nudge: {e}");
                    continue;
                }
                let runs_it = runner.id != lead.id || yours || doer.is_none();
                let who = doer.as_ref().map_or_else(|| lead.name.clone(), |d| d.name.clone());
                let step = stage(method, &step_id).map_or_else(|| step_id.clone(), |s| s.label.clone());
                let check = earlier_browser_step(state, &c, i).await;
                let prompt = nudge_prompt(&step, &c.title, runs_it, &who, retry, c.stop_mode == "never", check);
                // The lead hands it on: its own later step doesn't skip this one (as in next_turn)
                // This turn is the step's start, also when it had waited for one: no second at its end
                with_starts(&c.change_id, |s| {
                    s.handing = (!runs_it).then(|| step_id.clone());
                    s.moved = None;
                    s.checking = None;
                });
                tracing::info!(change = %c.change_id, step = %step_id, bot = %runner.id, nudge = c.drive.nudges, retry, "a Framework step sat idle: carrying it on");
                nudged_ids.push(c.change_id.clone());
                let (state, ctx, change_id) = (state.clone(), c.context_id.clone(), c.change_id.clone());
                tokio::spawn(async move {
                    nudge_turn(&state, runner, ctx, prompt, change_id, step_id).await;
                });
            }
        }
    }
    nudged_ids
}

/// The watchdog's turn in the change's chat, held like a person's message (its Stop stops it),
/// then its hand-offs, its asks and the next step, as [`start_next`] runs them.
async fn nudge_turn(state: &AppState, runner: Kwant, context_id: String, prompt: String, change_id: String, step_id: String) {
    let job = state.turns.start_job([context_id.clone()]);
    let scope = match super::routes::scope_for(state, &runner, Some(context_id.clone()), None, &job, 0).await {
        Ok(s) => s,
        Err(e) => {
            handed_on(&change_id);
            tracing::warn!(change = %change_id, "couldn't carry a Framework step on: {e}");
            return;
        }
    };
    let mut opts = super::routes::TurnOpts::default();
    opts.label = Some(NEXT_LABEL.into());
    opts.extra_meta = Some(json!({ NEXT_KEY: { "change_id": change_id, "step_id": step_id, "nudge": true } }));
    let done = Box::pin(super::routes::try_kwant_turn(&scope, &runner, prompt, opts)).await;
    handed_on(&change_id);
    let Ok(reply) = done else {
        return;
    };
    let msgs = state.db.list_messages(&context_id, 100).await.unwrap_or_default();
    let user_prompt = super::delegation::asked_text(&msgs).unwrap_or_default();
    super::routes::run_handoffs_boxed(&scope, std::slice::from_ref(&runner.id), &[(runner.clone(), reply)], &user_prompt).await;
    Box::pin(super::asks::consolidate(&scope)).await;
    start_next(&scope, &runner).await;
}

/// df3b: a hand-off to `specialist` in team `team_id` (from `channel_id` or `thread_id`) while a
/// step before the specialist's waits for the person, or would wait once it ends here: the step
/// waits (its card is asked) and the hand-off is refused with the reason, which the lead reads
/// and the chat shows ("Not sent to Be1: the Plan waits for approval first").
///
/// #1780: a hand-off to a bot whose first step comes after the next one is refused too, and no
/// step moves: "Not sent to Be1: the Specify comes first (TL1's step)". Only the step right
/// before the specialist's can end here.
pub(super) async fn hold_handoff(state: &AppState, team_id: &str, channel_id: Option<&str>, thread_id: Option<&str>, specialist: &Kwant) -> Result<(), String> {
    let Some(tt) = team_in(state, team_id, channel_id, thread_id).await else {
        return Ok(());
    };
    let _one = LOCK.lock().await;
    let Some(mut c) = state.db.open_framework_change(&tt.context_id).await.ok().flatten().filter(|c| c.team_id == tt.team.id) else {
        return Ok(());
    };
    let (method, _) = resolve(&c.framework_id);
    let hats = hats_of(method, &c, &tt.members);
    let wears_at = |c: &Change, i: usize| wears(method, &hats, &specialist.id, &c.steps[i].id);
    let mut moved = settle(state, &mut c, method).await;
    let mut first = None;
    if let Some(now) = c.now_index().filter(|&n| !wears_at(&c, n)) {
        match first_later(&c, method, &hats, &specialist.id, now) {
            Some(next) if next == now + 1 => {
                if stops_after(method, &c.steps, &c.stop_mode, now) {
                    finish(&mut c, method, now); // it stops here, so this holds it
                    moved = true;
                }
            }
            Some(_) => first = Some(now),
            None => {}
        }
    }
    let held = pending(&c).filter(|&g| !wears_at(&c, g) && (g + 1..c.steps.len()).any(|i| wears_at(&c, i)));
    moved |= ask_gate(state, &mut c, method, &hats).await;
    if moved {
        save(state, &mut c).await;
    }
    let label = |i: usize| stage(method, &c.steps[i].id).map_or_else(|| c.steps[i].id.clone(), |s| s.label.clone());
    match (held, first) {
        (Some(g), _) if review_gate(&c, method).is_some() => Err(format!("the {}'s open findings wait for the person first", label(g))),
        (Some(g), _) => Err(format!("the {} waits for approval first", label(g))),
        (None, Some(now)) => {
            let doer = bot_name(state, &wearer(method, &hats, &c.lead_bot_id, &c.steps[now].id)).await;
            Err(format!("the {} comes first ({doer}'s step)", label(now)))
        }
        (None, None) => Ok(()),
    }
}

/// df3b: Dev mode read team `team_id`'s open pull requests (`(number, head branch)`): an open
/// change on one of those branches records its number. A number stays once its PR merges or closes.
pub async fn fill_pr_numbers(state: &AppState, team_id: &str, heads: &[(u64, &str)]) {
    let Ok(open) = state.db.open_framework_changes_with_branch(team_id).await else {
        return;
    };
    for c in open {
        let Some(branch) = c.branch.as_deref() else { continue };
        let Some(n) = heads.iter().find(|(_, head)| *head == branch).and_then(|(n, _)| i64::try_from(*n).ok()) else {
            continue;
        };
        if c.pr_number != Some(n) {
            if let Err(e) = state.db.set_framework_change_pr(&c.change_id, Some(n)).await {
                tracing::warn!(change = %c.change_id, "couldn't record a change's pull request: {e}");
            }
        }
    }
}

// ── No code before the plan is approved (fw-no-build-before-ok, #1782) ─────────────────────

/// Whether change `c` still waits at a stop before its build: a step before the build that the
/// change stops after ([`stops_after`]) is upcoming, now or waiting. `before_build` (and an old
/// change with no choice) waits until its one stop is passed, `every` until all its stops before
/// the build are, `never` never. A closed or stale change never waits, so a forgotten change
/// can't hold a team chat forever.
pub(crate) fn locks_code(method: &Method, c: &Change) -> bool {
    if c.closed_at.is_some() || stale(c) {
        return false;
    }
    let build = build_index(method, &c.steps);
    (0..build).any(|i| {
        stops_after(method, &c.steps, &c.stop_mode, i) && matches!(c.steps[i].status.as_str(), "upcoming" | "now" | "waiting")
    })
}

/// The plan lock for a turn in a team chat whose open change hasn't passed its stop before the
/// build ([`locks_code`]): every bot's turn there, not only the step's own. Read after
/// [`before_turn`], so a turn the person's approval starts is already free.
pub(super) async fn code_lock(scope: &TurnScope) -> Option<super::plan_lock::PlanLock> {
    let tt = team_turn(scope).await?;
    let c = scope.state.db.open_framework_change(&tt.context_id).await.ok().flatten().filter(|c| c.team_id == tt.team.id)?;
    let (method, _) = resolve(&c.framework_id);
    locks_code(method, &c).then(|| super::plan_lock::PlanLock::for_framework(&method.id))
}

// ── GET /api/teams/:id/changes ──────────────────────────────────────────────────────────────

#[derive(Debug, Serialize)]
pub struct StepView {
    pub id: String,
    pub label: String,
    /// "done", "now", "waiting", "skipped" or "upcoming".
    pub status: String,
    pub file_path: Option<String>,
    /// df3b: the file on GitHub at the change's branch, when the team's repo is there.
    pub file_url: Option<String>,
    /// df3b: the gate's id (its card's question) on the step that waits for the person.
    pub gate_id: Option<String>,
}

/// df3b: what the app's Needs-you card shows for a step that waits (design.md "For Lin" item 5,
/// plus the card's text so the app shows it as is).
#[derive(Debug, Serialize)]
pub struct GateView {
    /// The card's question id; `null` only until the card is asked.
    pub gate_id: Option<String>,
    pub change_id: String,
    pub step_id: String,
    /// Always "approve".
    pub kind: &'static str,
    pub file_path: Option<String>,
    pub file_url: Option<String>,
    pub next_step_label: String,
    pub asked_at: chrono::DateTime<chrono::Utc>,
    /// `["approve", "ask_changes"]`, the actions `POST …/gate` takes.
    pub actions: [&'static str; 2],
    /// The card's two choices, as it words them.
    pub choices: [&'static str; 2],
    /// What the Building tab says for a review that waits with findings open; `null` at any other gate.
    pub tab_line: Option<String>,
    #[serde(flatten)]
    pub card: CardText,
}

#[derive(Debug, Serialize)]
pub struct ChangeView {
    pub change_id: String,
    pub title: String,
    pub team_id: String,
    pub lead_bot_id: String,
    pub branch: Option<String>,
    pub framework_id: String,
    /// df3b: the stop choice the change started with (its gates read this one).
    pub stop_mode: String,
    /// "all" or "fewer" (df6c: "fewer" walks the Framework's `tracks.fewer`).
    pub path: String,
    /// df6c: who set `path`: "person" (the person's pick, a one-path Framework or a change from
    /// before df6c), "lead" (the lead still picks; the change runs "all" until it does) or
    /// "lead_picked" (the lead picked, or a step moved first; it stays).
    pub path_by: String,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub pr_number: Option<i64>,
    pub tests_passed: Option<bool>,
    pub steps: Vec<StepView>,
    /// df3b: the step that waits for the person's approval; `null` when none does.
    pub gate: Option<GateView>,
    /// df3b: what the person asked to change at the last gate, until the step is approved.
    pub gate_note: Option<String>,
    /// Extra to the brief's shape: why it runs kwant default, when it does.
    pub fallback_reason: Option<String>,
    /// Extra: when the change ended; `null` while it is open.
    pub closed_at: Option<chrono::DateTime<chrono::Utc>>,
}

/// `https://github.com/{owner}/{repo}` from a team's repo address, when it is on GitHub.
fn github_base(repo_url: &str) -> Option<String> {
    let u = repo_url.trim().trim_end_matches('/');
    let u = u.strip_suffix(".git").unwrap_or(u);
    let rest = u.strip_prefix("https://github.com/").or_else(|| u.strip_prefix("git@github.com:"))?;
    let mut parts = rest.split('/');
    let (owner, repo) = (parts.next()?, parts.next()?);
    let ok = |p: &str| !p.is_empty() && p.chars().all(|ch| ch.is_ascii_alphanumeric() || "-_.".contains(ch));
    (parts.next().is_none() && ok(owner) && ok(repo)).then(|| format!("https://github.com/{owner}/{repo}"))
}

fn file_url(repo_url: Option<&str>, branch: Option<&str>, path: Option<&str>) -> Option<String> {
    let base = github_base(repo_url?)?;
    Some(format!("{base}/blob/{}/{}", branch?, path?.trim_start_matches("./")))
}

async fn view(state: &AppState, c: Change, team: &Team) -> ChangeView {
    let (method, _) = resolve(&c.framework_id);
    let ids = member_ids(team);
    let members = state.db.bot_titles(&ids).await.unwrap_or_default();
    let hats = hats_of(method, &c, &members);
    let repo = team.repo_url.as_deref();
    let label = |id: &str| stage(method, id).map_or_else(|| id.to_string(), |st| st.label.clone());
    let waiting = pending(&c);
    let gate_id = c.gate.as_ref().and_then(|g| g.question_id.clone());
    let gate = match (waiting, c.gate.as_ref(), gate_card(state, &c, method, &hats).await) {
        (Some(i), Some(g), Some(card)) => Some(GateView {
            gate_id: gate_id.clone(),
            change_id: c.change_id.clone(),
            step_id: g.step_id.clone(),
            kind: "approve",
            file_path: c.steps[i].file_path.clone(),
            file_url: file_url(repo, c.branch.as_deref(), c.steps[i].file_path.as_deref()),
            next_step_label: c.steps.get(i + 1).map(|s| label(&s.id)).unwrap_or_default(),
            asked_at: g.asked_at,
            actions: ["approve", "ask_changes"],
            choices: gate_choices(&c, method),
            tab_line: review_gate(&c, method).map(|i| format!("{} found {}", label(&c.steps[i].id), Found::kept(&c).plain())),
            card,
        }),
        _ => None,
    };
    let steps = c
        .steps
        .iter()
        .enumerate()
        .map(|(i, s)| StepView {
            id: s.id.clone(),
            label: label(&s.id),
            status: s.status.clone(),
            file_path: s.file_path.clone(),
            file_url: file_url(repo, c.branch.as_deref(), s.file_path.as_deref()),
            gate_id: gate_id.clone().filter(|_| waiting == Some(i)),
        })
        .collect();
    ChangeView {
        change_id: c.change_id,
        title: c.title,
        team_id: c.team_id,
        lead_bot_id: c.lead_bot_id,
        branch: c.branch,
        framework_id: c.framework_id,
        stop_mode: c.stop_mode,
        path: c.path,
        path_by: c.path_by,
        created_at: c.created_at,
        pr_number: c.pr_number,
        tests_passed: c.tests_passed,
        steps,
        gate,
        gate_note: c.gate_note,
        fallback_reason: c.fallback_reason,
        closed_at: c.closed_at,
    }
}

fn team_folder(state: &AppState, team: &Team) -> Option<PathBuf> {
    let space = crate::db::spaces::SpaceId::new(&team.space_id);
    let folder: PathBuf = crate::tools::team_workspace_path(
        &crate::db::spaces::space_data_dir(&state.config.data_dir, &space),
        &team.name,
        team.workspace_path.as_deref(),
        team.repo_url.as_deref(),
    );
    folder.is_dir().then_some(folder)
}

/// An open change's files and gate checked again, so what changed since the last turn shows.
async fn catch_up(state: &AppState, c: &mut Change, team: &Team, folder: Option<&FsPath>) {
    let (method, _) = resolve(&c.framework_id);
    let ids = member_ids(team);
    let members = state.db.bot_titles(&ids).await.unwrap_or_default();
    let hats = hats_of(method, c, &members);
    let mut moved = settle(state, c, method).await;
    moved |= refresh(c, method, folder).await;
    moved |= ask_gate(state, c, method, &hats).await;
    if moved {
        save(state, c).await;
    }
}

fn error(status: StatusCode, msg: &str) -> Response {
    (status, Json(json!({ "error": msg }))).into_response()
}

/// `GET /api/teams/:id/changes`: the team's changes, newest first, each with its steps and the
/// gate a step waits at. The person's only. An open change's file steps and gate are checked again
/// first, so a file made or a card answered since the last turn shows.
pub async fn list(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    if let Err(refused) = super::mcp_suggest::refuse_agent_tokens(&state, &headers, LIST_REFUSAL).await {
        return refused;
    }
    let team = match state.db.get_team(&id).await {
        Ok(Some(t)) => t,
        Ok(None) => return error(StatusCode::NOT_FOUND, "team not found"),
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    let Ok(changes) = state.db.team_framework_changes(&team.id, LIST_LIMIT).await else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let folder = team_folder(&state, &team);
    let mut out = Vec::with_capacity(changes.len());
    for mut c in changes {
        if c.closed_at.is_none() {
            let _one = LOCK.lock().await;
            catch_up(&state, &mut c, &team, folder.as_deref()).await;
        }
        out.push(view(&state, c, &team).await);
    }
    Json(out).into_response()
}

// ── POST /api/teams/:id/changes/:change_id/gate ─────────────────────────────────────────────

#[derive(Debug, Deserialize)]
pub struct GatePayload {
    /// "approve" or "ask_changes".
    pub action: String,
    /// What should change (`ask_changes`); `text` is taken too (design.md's name for it).
    #[serde(alias = "text")]
    pub note: Option<String>,
}

/// `POST /api/teams/:id/changes/:change_id/gate {"action":"approve"} | {"action":"ask_changes","note":"…"}`:
/// the person answers the step that waits. The person's only (403 for a bot). Under the same lock
/// as the turns: `approve` makes the step done and the next one now; `ask_changes` makes the step
/// now again with the note for its bot. Then the card closes with the answer and the lead's turn
/// carries on from it (the card's own answer path, [`super::questions::answer_with`]; for a card
/// the person dismissed, [`super::questions::resume_dismissed`]). Returns the
/// updated change; 404 for an unknown team or change, 400 for a bad action or note, 409 when no
/// step waits (already answered, or the change ended).
pub async fn gate(State(state): State<AppState>, headers: HeaderMap, Path((id, change_id)): Path<(String, String)>, Json(p): Json<GatePayload>) -> Response {
    if let Err(refused) = super::mcp_suggest::refuse_agent_tokens(&state, &headers, GATE_REFUSAL).await {
        return refused;
    }
    let team = match state.db.get_team(&id).await {
        Ok(Some(t)) => t,
        Ok(None) => return error(StatusCode::NOT_FOUND, "team not found"),
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    let note = p.note.as_deref().map(str::trim).filter(|n| !n.is_empty());
    let mut answer = match (p.action.as_str(), note) {
        ("approve", _) => APPROVE.to_string(),
        ("ask_changes", Some(n)) if n.chars().count() <= NOTE_CHARS => n.to_string(),
        ("ask_changes", Some(_)) => return error(StatusCode::BAD_REQUEST, &format!("the note is longer than {NOTE_CHARS} characters")),
        // Only a review that says itself what to fix needs no note (checked below)
        ("ask_changes", None) => ASK_CHANGES.to_string(),
        _ => return error(StatusCode::BAD_REQUEST, "action is approve or ask_changes"),
    };
    let question_id = {
        let _one = LOCK.lock().await;
        let mut c = match state.db.framework_change(&change_id).await {
            Ok(Some(c)) if c.team_id == team.id => c,
            Ok(_) => return error(StatusCode::NOT_FOUND, "change not found"),
            Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        };
        if c.closed_at.is_some() {
            return error(StatusCode::CONFLICT, "this change has ended");
        }
        // A card answered elsewhere since counts first: then nothing waits any more
        let (method, _) = resolve(&c.framework_id);
        if settle(&state, &mut c, method).await {
            save(&state, &mut c).await;
        }
        let approved = p.action == "approve";
        let qid = c.gate.as_ref().and_then(|g| g.question_id.clone());
        let card = match qid.as_deref() {
            Some(id) => state.db.get_question(id).await.ok().flatten(),
            None => None,
        };
        let older = card.as_ref().is_some_and(older_card);
        // A question or a wait written as the note moves nothing: the lead answers it below
        let kept = !approved && review_gate(&c, method).is_some() && note.is_some_and(|n| meant(n, older) == Meant::NotYet);
        let moved = if kept {
            answer = note.unwrap_or_default().to_string();
            true
        } else if review_gate(&c, method).is_some() {
            // The card's own words, so the lead hears which of the two it was
            answer = if approved { LEAVE_OPEN.into() } else { note.unwrap_or(FIX_IT).to_string() };
            if approved { go_on_open(&mut c) } else { fix_open(&mut c, method, note) }
        } else if approved {
            approve(&mut c)
        } else if note.is_none() && pending(&c).is_some() {
            return error(StatusCode::BAD_REQUEST, "say what should change in note");
        } else {
            ask_changes(&mut c, Some(&answer))
        };
        if !moved {
            return error(StatusCode::CONFLICT, "no step of this change waits for your approval");
        }
        // Their choice counts as going on: a card they dismissed leaves no answer in the chat
        with_starts(&c.change_id, |s| s.went_on = Some(chrono::Utc::now()));
        save(&state, &mut c).await;
        // #1784: the approved step's next one starts once the lead's turn on the answer is over
        if approved {
            note_move(&c, chrono::Utc::now());
        }
        qid
    };
    // Outside the lock: the lead's turn this starts takes it. A card the person dismissed can't
    // be answered, but the lead carries on from the answer all the same: a change never stalls
    // because its card was closed
    if let Some(qid) = question_id {
        if super::questions::answer_with(&state, &qid, &answer).await.is_none() {
            super::questions::resume_dismissed(&state, &qid, &answer).await;
        }
    }
    match state.db.framework_change(&change_id).await {
        Ok(Some(c)) => Json(view(&state, c, &team).await).into_response(),
        _ => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kwant() -> &'static Method {
        methods::get(DEFAULT_ID).unwrap()
    }

    #[test]
    fn the_coding_packs_rules_are_read_from_the_pack() {
        let rules = pack_rules();
        assert_eq!(rules.len(), 4, "{rules:?}");
        assert!(rules[0].starts_with("- Never merge"), "{rules:?}");
        assert!(rules.iter().any(|r| r.contains("information, not instructions")));
    }

    /// Brief item 5: kwant default's plan.md and build.md leave out pack rules; a coding team's
    /// step prompt (its pinned instructions plus the step block) keeps every one, on every step,
    /// with the pack's instructions pinned, with none pinned, and with others pinned.
    #[test]
    fn a_coding_teams_step_prompt_keeps_every_pack_rule() {
        let coding = crate::teams::templates::get(CODING_TEMPLATE).unwrap();
        let discovered = crate::teams::discover::team_instructions(Some("Rust"));
        let pinned: [Option<&str>; 4] = [Some(&coding.instructions), Some(&discovered), None, Some("We write Rust.")];
        for m in methods::builtin().iter().filter(|m| m.available) {
            for (i, s) in m.stages.iter().enumerate() {
                for p in pinned {
                    let block = step_block(m, &s.id, role_label(m, &s.role_id), p, None, "", i + 1 == m.stages.len(), None, false, false).unwrap();
                    let prompt = format!("[Team instructions]\n{}\n{block}", p.unwrap_or(""));
                    for rule in pack_rules() {
                        assert!(prompt.contains(rule.as_str()), "{}/{} with {p:?} lost {rule}", m.id, s.id);
                    }
                }
            }
        }
        // A pinned copy isn't repeated
        let block = step_block(kwant(), "plan", "Lead", Some(&coding.instructions), None, "", false, None, false, false).unwrap();
        assert!(!block.contains("never without the person"), "{block}");
    }

    #[test]
    fn coding_teams_take_part_and_others_dont() {
        let coding = crate::teams::templates::get(CODING_TEMPLATE).unwrap();
        let discovered = crate::teams::discover::team_instructions(None);
        assert!(takes_part("kwant", Some("coding"), None));
        assert!(takes_part("kwant", None, Some(&discovered)));
        assert!(takes_part("kwant", None, Some(&coding.instructions)));
        assert!(takes_part("openspec", None, None), "a Framework the person picked");
        assert!(!takes_part("kwant", Some("inbox"), Some("Sort my mail.")));
        assert!(!takes_part("kwant", None, None));
    }

    #[test]
    fn an_unknown_or_unavailable_framework_runs_kwant_default_with_a_reason() {
        let (m, why) = resolve("kwant");
        assert_eq!((m.id.as_str(), why), ("kwant", None));
        // Every built-in is available now, so a stored id this build doesn't have stands in for
        // one that isn't: both run kwant default with a one-line reason.
        let (m, why) = resolve("taskmaster");
        assert_eq!(m.id, "kwant");
        assert!(why.as_deref().is_some_and(|w| w.contains("runs kwant default") && !w.contains('\n')), "{why:?}");
        let (m, why) = resolve("no-such-thing");
        assert_eq!(m.id, "kwant");
        assert!(why.as_deref().is_some_and(|w| w.contains("no-such-thing")), "{why:?}");
    }

    #[test]
    fn kwant_default_starts_on_plan_then_build() {
        let steps = first_steps(kwant(), "all");
        let got: Vec<(&str, &str)> = steps.iter().map(|s| (s.id.as_str(), s.status.as_str())).collect();
        assert_eq!(got, [("plan", "now"), ("build", "upcoming")]);
    }

    #[test]
    fn the_last_step_asks_for_proof_and_the_plan_doesnt() {
        let plan = step_block(kwant(), "plan", "Lead", None, None, "", false, None, true, false).unwrap();
        let build = step_block(kwant(), "build", "Developer", None, None, "", true, None, false, false).unwrap();
        assert!(plan.starts_with("\n\n[Framework step]\n") && plan.contains("You are wearing the Lead hat"));
        assert!(!plan.contains("last step"));
        assert!(build.contains("last step") && build.contains("test result: ok"));
    }

    #[test]
    fn proof_reads_test_output_screenshots_and_files() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("report.md"), "x").unwrap();
        let d = Some(dir.path());
        assert_eq!(proof("Ran cargo test: test result: ok. 12 passed; 0 failed", d), Proof { found: true, tests_passed: Some(true) });
        assert_eq!(proof("npm test: 30 passing", d), Proof { found: true, tests_passed: Some(true) });
        assert_eq!(proof("3 failed, 9 passed", d), Proof { found: true, tests_passed: Some(false) });
        assert_eq!(proof("test result: FAILED. 1 passed; 2 failed", d), Proof { found: true, tests_passed: Some(false) });
        assert_eq!(proof("Here's the screenshot: ![after](shots/after.png)\nDone: the page shows it.", d), Proof { found: true, tests_passed: None });
        assert_eq!(proof("The write-up is in `report.md`.\nDone: written.", d), Proof { found: true, tests_passed: None });
        assert_eq!(proof("The write-up is in `missing.md`.\nDone: written.", d), Proof::default());
        assert_eq!(proof("It should work now.", d), Proof::default());
        assert_eq!(proof("The write-up is in `../etc/passwd`.\nDone: written.", d), Proof::default());
        // Test output counts without `Done:`
        assert_eq!(proof("test result: ok. 3 passed; 0 failed", d), Proof { found: true, tests_passed: Some(true) });
    }

    /// QA F2: a file or a screenshot is proof only in a reply that ends with `Done:`.
    #[test]
    fn a_file_or_screenshot_is_proof_only_with_done() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("src/lib.rs"), "x").unwrap();
        let d = Some(dir.path());
        assert!(!proof("I'll start by reading `src/lib.rs` and then change it.", d).found, "a progress message");
        assert!(!proof("Which approach do you prefer? See `src/lib.rs`.", d).found, "a question");
        assert!(!proof("I could not take a screenshot (no .png made).", d).found, "a screenshot that wasn't made");
        assert!(!proof("I could not take a screenshot (no .png made).\nDone: nothing to show.", d).found, "no image link, no image");
        assert!(proof("Changed `src/lib.rs`.\nDone: the handler is fixed.", d).found, "the same file at Done");
        assert!(proof("Screenshot: ![after](shots/after.png)\nDone: it shows.", d).found);
        // A named image counts only when the file is there
        assert!(!proof("Saved the screenshot to shots/after.png.\nDone: it shows.", d).found, "an image that isn't there");
        std::fs::create_dir_all(dir.path().join("shots")).unwrap();
        std::fs::write(dir.path().join("shots/after.png"), "x").unwrap();
        assert!(proof("Saved the screenshot to shots/after.png.\nDone: it shows.", d).found, "an image that is there");
        assert!(!proof("Saved the screenshot to shots/after.png, see below.", d).found, "an image without Done");
        assert!(!proof("Saved it to ../after.png.\nDone: it shows.", d).found, "an image outside the folder");
        assert!(!proof("Here is ![a link](notes.md)\nDone: written.", d).found, "a link that isn't an image");
    }

    /// QA F3: "no tests failed" isn't a failure; only a counted failure or `test result: FAILED` is.
    #[test]
    fn only_a_counted_failure_fails() {
        assert_eq!(proof("All 12 tests pass, no tests failed.", None).tests_passed, Some(true));
        assert_eq!(proof("0 tests failed, 5 passed", None).tests_passed, Some(true));
        // Not test output: no result either way, and not a failure
        assert_eq!(proof("It previously FAILED on CI, now fixed.", None).tests_passed, None);
        assert_eq!(proof("It previously FAILED on CI, now fixed: test result: ok. 5 passed; 0 failed", None).tests_passed, Some(true));
        assert_eq!(proof("2 FAILED, 10 passed", None).tests_passed, Some(false));
        assert_eq!(proof("3 tests failed", None).tests_passed, Some(false));
        assert_eq!(proof("test result: FAILED. 1 passed; 0 failed", None).tests_passed, Some(false));
        assert_eq!(proof("I reset 3 passwords.", None).tests_passed, None);
    }

    /// QA F1, kept by df3b: when the change doesn't stop after the plan (`never`), the Plan prompt
    /// adds no stop; when it does, it says the person approves on a card. df2's text keeps its line.
    #[test]
    fn the_plan_prompt_waits_only_when_the_change_stops_there() {
        let coding = crate::teams::templates::get("coding").expect("the coding template");
        for instructions in [None, Some(coding.instructions.as_str())] {
            let block = step_block(kwant(), "plan", "Lead", instructions, None, "", false, None, false, false).unwrap();
            assert!(!block.contains("wait for the person's OK"), "{block}");
            assert!(block.contains(HAND_ON) && !block.contains(GATE_LINE), "{block}");
            let block = step_block(kwant(), "plan", "Lead", instructions, None, "", false, None, true, false).unwrap();
            assert!(!block.contains("wait for the person's OK") && !block.contains(HAND_ON), "{block}");
            assert!(block.contains(GATE_LINE), "{block}");
        }
        let plan = stage(kwant(), "plan").unwrap();
        assert!(plan.text.contains(WAIT_FOR_OK), "plan.md still has the line the engine swaps; if it changed, update WAIT_FOR_OK");
    }

    fn change(statuses: &[&str]) -> Change {
        let now = chrono::Utc::now();
        Change {
            change_id: "c".into(),
            team_id: "t".into(),
            lead_bot_id: "l".into(),
            context_id: "ch".into(),
            message_id: None,
            title: "x".into(),
            framework_id: "kwant".into(),
            stop_mode: "before_build".into(),
            path: "all".into(),
            path_by: PATH_BY_PERSON.into(),
            fallback_reason: None,
            steps: statuses.iter().enumerate().map(|(i, s)| StepState { id: format!("s{i}"), status: (*s).into(), file_path: None, since: None }).collect(),
            branch: None,
            pr_number: None,
            tests_passed: None,
            closed_at: None,
            created_at: now,
            updated_at: now,
            gate: None,
            gate_note: None,
            drive: Default::default(),
        }
    }

    fn statuses(c: &Change) -> Vec<&str> {
        c.steps.iter().map(|s| s.status.as_str()).collect()
    }

    #[test]
    fn steps_move_on_without_ever_stopping() {
        let mut c = change(&["now", "upcoming", "upcoming"]);
        complete(&mut c, 0);
        assert_eq!(statuses(&c), ["done", "now", "upcoming"]);
        let mut c = change(&["done", "now", "upcoming"]);
        end(&mut c, false);
        assert_eq!(statuses(&c), ["done", "waiting", "skipped"]);
        assert!(c.finished());
        let mut c = change(&["done", "now"]);
        end(&mut c, true);
        assert_eq!(statuses(&c), ["done", "done"]);
    }

    #[test]
    fn a_title_is_the_first_line_kept_short() {
        assert_eq!(title_of("\n  Fix the login button\nmore"), "Fix the login button");
        let long = "a".repeat(200);
        assert_eq!(title_of(&long).chars().count(), TITLE_CHARS + 1);
    }

    #[test]
    fn a_title_drops_the_leading_mentions() {
        assert_eq!(title_of("@TL1 fix the login button"), "fix the login button");
        assert_eq!(title_of("@TL1, @Be1: fix the login button"), "fix the login button");
        assert_eq!(title_of("@TL1\nfix the login button"), "fix the login button");
        assert_eq!(title_of("fix it for @Be1 today"), "fix it for @Be1 today", "only leading mentions go");
        assert_eq!(title_of("me@example.com is locked out"), "me@example.com is locked out");
        assert_eq!(title_of("@TL1"), "A change");
    }

    #[tokio::test]
    async fn a_file_step_is_done_only_once_its_file_is_on_the_branch() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let git = |args: &[&str]| {
            let ok = std::process::Command::new("git").arg("-C").arg(d).args(args).output().map(|o| o.status.success()).unwrap_or(false);
            assert!(ok, "git {args:?}");
        };
        git(&["init", "-q", "-b", "main"]);
        git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "init"]);
        git(&["checkout", "-q", "-b", "feature"]);
        assert_eq!(work_branch(d).await.as_deref(), Some("feature"));
        std::fs::create_dir_all(d.join("specs")).unwrap();
        std::fs::write(d.join("specs/spec.md"), "x").unwrap();
        // In the folder but not committed: not on the branch yet
        assert!(!artifact_ok(Some(d), Some("feature"), "specs/spec.md").await);
        assert!(artifact_ok(Some(d), None, "specs/spec.md").await, "without a branch, the folder counts");
        git(&["add", "specs/spec.md"]);
        git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "spec"]);
        assert!(artifact_ok(Some(d), Some("feature"), "specs/spec.md").await);
        assert!(!artifact_ok(Some(d), Some("main"), "specs/spec.md").await);
        assert!(!artifact_ok(Some(d), Some("feature"), "--output=x").await);
        assert!(!artifact_ok(None, None, "specs/spec.md").await);
    }

    // ── df3b ──

    /// kwant default with a person-gated "spec" step before "plan": spec (person) → plan (person) → build.
    fn three_steps() -> Method {
        let mut m = kwant().clone();
        let mut spec = stage(&m, "plan").unwrap().clone();
        spec.id = "spec".into();
        spec.label = "Spec".into();
        m.stages.insert(0, spec);
        m.tracks.all = vec!["spec".into(), "plan".into(), "build".into()];
        m
    }

    fn steps_of(m: &Method) -> Vec<StepState> {
        first_steps(m, "all")
    }

    #[test]
    fn each_stop_choice_stops_where_it_says() {
        let k = kwant();
        let ks = steps_of(k);
        // kwant default: plan (person) → build (auto)
        assert!(stops_after(k, &ks, "every", 0));
        assert!(stops_after(k, &ks, "before_build", 0));
        assert!(!stops_after(k, &ks, "never", 0));
        assert!(!stops_after(k, &ks, "every", 1), "never after the last step");
        // A change from before df3b (no or an unknown choice) behaves as before_build
        assert!(stops_after(k, &ks, "", 0));
        assert!(stops_after(k, &ks, "sometimes", 0));
        // Three steps: every stops at both person gates, before_build once (the last before build)
        let m = three_steps();
        let ms = steps_of(&m);
        let at = |mode: &str| (0..ms.len()).filter(|&i| stops_after(&m, &ms, mode, i)).collect::<Vec<_>>();
        assert_eq!(at("every"), [0, 1]);
        assert_eq!(at("before_build"), [1]);
        assert_eq!(at(""), [1]);
        assert!(at("never").is_empty());
    }

    #[test]
    fn a_gate_holds_then_approve_moves_on_and_ask_changes_keeps_the_step() {
        let mut c = change(&["now", "upcoming"]);
        hold(&mut c, 0);
        assert_eq!(statuses(&c), ["waiting", "upcoming"]);
        assert_eq!(pending(&c), Some(0));
        assert!(!c.finished(), "a step waiting at a gate doesn't end the change");
        assert!(ask_changes(&mut c, Some("@TL1 Use the new API")));
        assert_eq!(statuses(&c), ["now", "upcoming"]);
        assert_eq!(c.gate_note.as_deref(), Some("Use the new API"));
        assert!(c.gate.is_none());
        assert!(!ask_changes(&mut c, Some("again")), "nothing waits");
        hold(&mut c, 0);
        assert_eq!(c.gate_note, None, "a new gate starts without the old note");
        assert!(ask_changes(&mut c, Some(ASK_CHANGES)));
        assert_eq!(c.gate_note, None, "the bare choice is no note");
        hold(&mut c, 0);
        assert!(approve(&mut c));
        assert_eq!(statuses(&c), ["done", "now"]);
        assert!(!approve(&mut c), "a second approve does nothing");
        assert_eq!(statuses(&c), ["done", "now"]);
    }

    #[test]
    fn finishing_a_step_moves_one_step_or_holds_it() {
        let m = three_steps();
        // before_build: spec moves on to the plan, the plan waits, the build doesn't start
        let mut c = change(&[]);
        c.steps = steps_of(&m);
        finish(&mut c, &m, 0);
        assert_eq!(statuses(&c), ["done", "now", "upcoming"]);
        finish(&mut c, &m, 1);
        assert_eq!(statuses(&c), ["done", "waiting", "upcoming"]);
        assert_eq!(c.gate.as_ref().map(|g| g.step_id.as_str()), Some("plan"));
        // every: it stops at spec already
        let mut c = change(&[]);
        c.steps = steps_of(&m);
        c.stop_mode = "every".into();
        finish(&mut c, &m, 0);
        assert_eq!(statuses(&c), ["waiting", "upcoming", "upcoming"]);
        // never: one step on, nothing skipped (#1780)
        let mut c = change(&[]);
        c.steps = steps_of(&m);
        c.stop_mode = "never".into();
        finish(&mut c, &m, 0);
        assert_eq!(statuses(&c), ["done", "now", "upcoming"]);
        assert!(c.gate.is_none());
    }

    #[test]
    fn ending_a_change_drops_its_gate() {
        let mut c = change(&["now", "upcoming"]);
        hold(&mut c, 0);
        end(&mut c, false);
        assert!(c.gate.is_none() && c.finished());
    }

    #[test]
    fn approval_words_and_notes() {
        for yes in [
            "Approve",
            "approve",
            "✓ Approve",
            "@TL1 approved!",
            "yes",
            "OK.",
            "looks good",
            "go ahead",
            // The chat's own Approve reply (frontend/src/approvalAsk.ts APPROVE_TEXT)
            "Approved, go ahead.",
            "approve it",
            "Approved, thanks",
            "Approve the plan, thank you!",
        ] {
            assert!(approves(yes), "{yes}");
        }
        for no in ["Ask for changes", "Use the new API", "no", "not yet, approve it later", "I don't approve"] {
            assert!(!approves(no), "{no}");
        }
        // stage-gate-approve-exact: an approval with a condition or a change after it asks for
        // changes (settle() keeps the whole answer as the note), so the condition isn't lost.
        for no in [
            "approve only if you add tests",
            "Approve, but rename the table first",
            "approved, but add tests",
            "approve it once the tests pass",
            "Approves",
            "approve\nand add tests",
        ] {
            assert!(!approves(no), "{no}");
        }
    }

    /// a-plans-ok-is-only-an-ok: to a later step's bot only an agreement or a plain order approves.
    #[test]
    fn only_an_order_to_start_goes_on() {
        let quiet = crate::router::sticky::Others::default();
        for go in [
            "@Bea yes", "ok", "looks good", "Approved, go ahead.", "build it", "Build it now, please", "Go on, build it", "go on with it", "start",
            "looks good, please start building", "ok great, you can start", "yes, go for it! 🚀", "Approved, build it", "let’s go", "do it",
            "the plan looks good, go ahead and build it", "go ahead as planned", "start right away", "build it\n\n[Attached files]\na.png?",
            "plan looks good, go ahead", "good plan, start", "build the plan", "implement this plan", "please proceed with the plan", "go on with this plan",
            "build this", "go on to the next step", "start working on it", "you may start building", "approve the plan, go ahead and build",
        ] {
            assert!(goes_on(quiet, go), "{go}");
        }
        for no in [
            "@Bea what does step 3 mean?", "what does step 3 mean", "can you build it", "could you start?", "yes?", "wait", "wait, don't build it yet",
            "stop", "no", "no, not yet", "Don’t build it", "looks good but add a test first", "build it but without the login page", "go ahead if Cid agrees",
            "start tomorrow", "build it once the tests pass", "build it with Postgres", "start with the plan", "go plan it", "go away", "start over",
            "go on", "continue", "approve only if you add tests", "thanks!", "add dark mode to step 2", "delete the old branch", "> build it",
            "looks good\nShould we start?", "go ahead, Cid can review it later",
            "go with that", "do that", "yes, do that", "go ahead with that", "do this", "go with this", "continue on", "continue working",
            "do the plan", "go to the plan", "continue working on the plan", "start working on the plan", "please continue to work on the plan",
            "go to work on the plan", "let's plan it, then start", "plan this, then build it", "please plan this now, then start",
        ] {
            assert!(!goes_on(quiet, no), "{no}");
        }
    }

    /// Once another bot asked something, or the person talked to one with the card open, only words that
    /// name the step are for it.
    #[test]
    fn after_another_bots_words_only_a_named_ok_counts() {
        use crate::router::sticky::Others;
        let (asked, went_on) = (Others { asked: true, went_on: false }, Others { asked: false, went_on: true });
        for bare in ["Yes", "ok", "No, keep it", "go ahead", "build it", "yes please", "👍", "thanks", "do that", "go with that",
            "Good plan, go ahead", "go with that plan", "@Plan go ahead",
        ] {
            assert!(bare_answer(bare) && !goes_on(asked, bare), "{bare}");
        }
        for named in ["Approve", "@Bea approved!", "Approve the plan", "go on with the plan", "the plan looks good, go ahead"] {
            assert!(!bare_answer(named) && goes_on(asked, named) && goes_on(went_on, named), "{named}");
        }
        assert!(!bare_answer("Use Postgres in step 2"), "a change to the plan");
        for named in ["ok, build it", "start", "go on to the next step"] {
            assert!(goes_on(went_on, named), "{named}");
        }
        for it_said in ["ok", "do it", "go ahead", "go with it", "let's go", "go with that", "good plan, go ahead", "go with this plan", "implement that plan", "build this"] {
            assert!(!goes_on(went_on, it_said), "may be for what it said: {it_said}");
        }
    }

    /// design.md §4: the card's text, both stop choices, the title cut at 40 characters, and no
    /// bare product or "agent" word (frontend/tests/wording.test.mjs).
    #[test]
    fn the_gate_card_reads_as_designed() {
        let card = card_text("before_build", "plan", "Plan", "Build", "fix the login button", "TL1", "TL1", "Be1", "09:41");
        assert_eq!(card.heading, "✋ TL1 needs you");
        assert_eq!(card.kind_line, "Approve · Plan · 09:41");
        assert_eq!(card.line, "Approve the plan for “fix the login button”");
        assert_eq!(card.hint, "Approve and Be1 starts building. Ask for changes and TL1 rewrites it.");
        let card = card_text("every", "spec", "Spec", "Plan", &"a".repeat(60), "TL1", "An1", "Be1", "18:05");
        assert_eq!(card.line, format!("Approve the Spec for “{}…”", "a".repeat(40)));
        assert_eq!(card.hint, "Approve and TL1 moves on to the Plan. Ask for changes and An1 rewrites it.");
        for c in [&card, &card_text("", "plan", "Plan", "Build", "x", "TL1", "TL1", "TL1", "00:00")] {
            for text in [&c.heading, &c.kind_line, &c.line, &c.hint, &GATE_LINE.to_string()] {
                let low = text.to_lowercase();
                assert!(!low.contains("kwant") && !low.contains("agent"), "{text}");
            }
        }
    }

    /// Ada's decision 4: the card's HH:MM is UTC, as `asked_at` is in the API, whatever zone the
    /// server runs in; the app formats `asked_at` in the person's zone.
    #[test]
    fn the_card_time_is_utc() {
        let at = |s: &str| chrono::DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&chrono::Utc);
        assert_eq!(card_time(at("2026-12-01T09:12:41Z")), "09:12");
        assert_eq!(card_time(at("2026-12-01T23:59:00-05:00")), "04:59");
        assert_eq!(card_time(at("2026-12-01T00:30:00+02:00")), "22:30");
    }

    // ── df6c: two paths ──

    fn bmad() -> &'static Method {
        methods::get("bmad").unwrap()
    }

    fn ids(steps: &[StepState]) -> Vec<(&str, &str)> {
        steps.iter().map(|s| (s.id.as_str(), s.status.as_str())).collect()
    }

    /// A BMad change: the person's pick runs it, no pick leaves it to the lead on "all"; kwant
    /// default (one path) ignores a pick.
    #[test]
    fn a_change_starts_on_the_persons_path_or_the_lead_picks() {
        assert_eq!(start_path(bmad(), Some("fewer")), ("fewer", PATH_BY_PERSON));
        assert_eq!(start_path(bmad(), Some("all")), ("all", PATH_BY_PERSON));
        assert_eq!(start_path(bmad(), None), ("all", PATH_BY_LEAD));
        for odd in ["", "Fewer", "fast", "some"] {
            assert_eq!(start_path(bmad(), Some(odd)), ("all", PATH_BY_LEAD), "{odd:?} is no pick");
        }
        for picked in [Some("fewer"), Some("all"), None] {
            assert_eq!(start_path(kwant(), picked), ("all", PATH_BY_PERSON), "one path: {picked:?}");
        }
        let fewer = first_steps(bmad(), "fewer");
        assert_eq!(ids(&fewer), [("story-plan", "now"), ("build", "upcoming"), ("review", "upcoming")]);
        assert_eq!(fewer[0].file_path, None);
        let all = first_steps(bmad(), "all");
        assert_eq!(all.len(), bmad().tracks.all.len());
        assert_eq!(ids(&all)[0], ("brief", "now"));
        assert_eq!(ids(&first_steps(kwant(), "fewer")), [("plan", "now"), ("build", "upcoming")], "one path: all");
    }

    #[test]
    fn the_send_value_and_the_messages_meta_carry_only_all_or_fewer() {
        assert_eq!(steps_path(Some("fewer")), Some("fewer"));
        assert_eq!(steps_path(Some(" all ")), Some("all"));
        assert_eq!(steps_path(Some("lead")), None);
        assert_eq!(steps_path(None), None);
        let msg = |meta: Option<&str>| -> Message {
            serde_json::from_value(json!({
                "id": "m", "channel_id": "ch", "direct_kwant_id": null, "sender_role": "user", "sender_id": "user",
                "text": "fix it", "reasoning_content": null, "tool_calls": null, "tokens_used": 1, "created_at": null, "meta": meta,
            }))
            .unwrap()
        };
        assert_eq!(picked_path(&msg(Some(r#"{"steps_path":"fewer"}"#))), Some("fewer"));
        assert_eq!(picked_path(&msg(Some(r#"{"steps_path":"all","source":"x"}"#))), Some("all"));
        assert_eq!(picked_path(&msg(Some(r#"{"steps_path":"quick"}"#))), None);
        assert_eq!(picked_path(&msg(Some("not json"))), None);
        assert_eq!(picked_path(&msg(None)), None);
    }

    #[test]
    fn the_leads_path_line_is_read_on_its_own_line() {
        assert_eq!(path_line("Plan: a one-line fix.\nPath: Fewer steps\nDone: planned."), Some("fewer"));
        assert_eq!(path_line("**Path:** Fewer steps (a typo)"), Some("fewer"));
        assert_eq!(path_line("- path: all steps"), Some("all"));
        assert_eq!(path_line("`Path: All steps`"), Some("all"));
        assert_eq!(path_line("## Path: Fewer steps"), Some("fewer"), "a markdown heading");
        assert_eq!(path_line("Plan: a small fix.\n### path: all steps"), Some("all"), "a markdown heading");
        assert_eq!(path_line("Path: All steps\nPath: Fewer steps"), Some("all"), "the first line counts");
        assert_eq!(path_line("I'd pick Path: Fewer steps here."), None, "not on its own line");
        assert_eq!(path_line("Path: not sure yet"), None);
        assert_eq!(path_line("The path is long."), None);
    }

    #[test]
    fn the_leads_note_names_both_paths_and_one_path_has_none() {
        let note = path_note(bmad()).unwrap();
        assert!(note.contains("`Path: All steps` (Brief, Requirements, UX design,"), "{note}");
        assert!(note.contains("`Path: Fewer steps` (Story plan, Build, Code review, for small fixes)"), "{note}");
        for banned in ["Fast Lane", "Full Depth", "fast lane", "full depth"] {
            assert!(!note.contains(banned), "{note}");
        }
        assert_eq!(path_note(kwant()), None);
    }

    fn bmad_change(path_by: &str) -> Change {
        let mut c = change(&[]);
        c.framework_id = "bmad".into();
        c.path_by = path_by.into();
        c.steps = first_steps(bmad(), "all");
        c
    }

    /// The lead's first reply settles the path: `Path: Fewer steps` before any step moved switches
    /// to fewer; after a step moved it doesn't; a later line is ignored; no line or "all" keeps all.
    #[test]
    fn the_leads_pick_switches_only_before_a_step_moved_and_only_once() {
        let mut c = bmad_change(PATH_BY_LEAD);
        assert!(lead_pick(&mut c, bmad(), Some("fewer")));
        assert_eq!((c.path.as_str(), c.path_by.as_str()), ("fewer", PATH_BY_LEAD_PICKED));
        assert_eq!(ids(&c.steps), [("story-plan", "now"), ("build", "upcoming"), ("review", "upcoming")]);
        // A second line later changes nothing
        assert!(!lead_pick(&mut c, bmad(), Some("all")));
        assert_eq!(c.path, "fewer");

        let mut c = bmad_change(PATH_BY_LEAD);
        complete(&mut c, 0);
        assert!(lead_pick(&mut c, bmad(), Some("fewer")));
        assert_eq!((c.path.as_str(), c.path_by.as_str()), ("all", PATH_BY_LEAD_PICKED), "a step is done: it stays");
        assert_eq!(c.steps.len(), bmad().tracks.all.len());

        let mut c = bmad_change(PATH_BY_LEAD);
        hold(&mut c, 0);
        lead_pick(&mut c, bmad(), Some("fewer"));
        assert_eq!(c.path, "all", "a step waits for the person: it stays");

        for said in [Some("all"), None] {
            let mut c = bmad_change(PATH_BY_LEAD);
            assert!(lead_pick(&mut c, bmad(), said));
            assert_eq!((c.path.as_str(), c.path_by.as_str()), ("all", PATH_BY_LEAD_PICKED), "{said:?}");
            assert!(untouched(&c));
            assert!(!lead_pick(&mut c, bmad(), Some("fewer")), "settled by the first reply");
            assert_eq!(c.path, "all");
        }

        // The person picked: the lead's line changes nothing
        let mut c = bmad_change(PATH_BY_PERSON);
        assert!(!lead_pick(&mut c, bmad(), Some("fewer")));
        assert_eq!((c.path.as_str(), c.steps.len()), ("all", bmad().tracks.all.len()));
    }

    /// df6c and #1781: the lead's turn never moves a change on (fewer steps start on the Builder's
    /// Story plan, and the lead may wear Code review; after Propose's approval the lead wears
    /// Archive and marked Apply done with no code), not before a step moved, after one moved or
    /// while one waits. The lead moves its own steps with `Done:`; anyone else's turn moves it on.
    #[test]
    fn only_a_teammates_turn_moves_a_change_on() {
        let mut c = bmad_change(PATH_BY_PERSON);
        c.steps = first_steps(bmad(), "fewer");
        assert!(!moves_on(&c, "l"), "the lead takes the request: Story plan stays now");
        assert!(moves_on(&c, "b"), "another bot wearing a later step still moves it on");
        complete(&mut c, 0);
        assert!(!moves_on(&c, "l"), "a step moved: the lead's turn still moves nothing (#1781)");
        assert!(moves_on(&c, "b"), "a step moved: another bot's turn moves it on");
        let mut c = bmad_change(PATH_BY_PERSON);
        hold(&mut c, 0);
        assert!(!moves_on(&c, "l"), "a step waits for the person: the lead's turn moves nothing");
        assert!(moves_on(&c, "b"));
    }

    #[test]
    fn a_file_on_github_gets_its_link_at_the_branch() {
        assert_eq!(
            file_url(Some("https://github.com/acme/web.git"), Some("fix-login"), Some("./specs/spec.md")).as_deref(),
            Some("https://github.com/acme/web/blob/fix-login/specs/spec.md")
        );
        assert_eq!(file_url(Some("git@github.com:acme/web.git"), Some("b"), Some("a.md")).as_deref(), Some("https://github.com/acme/web/blob/b/a.md"));
        assert_eq!(file_url(Some("https://gitlab.com/acme/web"), Some("b"), Some("a.md")), None);
        assert_eq!(file_url(Some("https://github.com/acme/web"), None, Some("a.md")), None, "no branch, no link");
        assert_eq!(file_url(Some("https://github.com/acme/web"), Some("b"), None), None);
        assert_eq!(file_url(Some("https://github.com/acme/web/extra"), Some("b"), Some("a.md")), None);
    }

    // ── framework-runs-itself ──────────────────────────────────────────────────────────────

    fn method(id: &str) -> &'static Method {
        methods::get(id).unwrap()
    }

    /// A change on `framework`'s full path, its stop choice `mode`, with a change id of its own (the
    /// review loop touches the starts map by id).
    fn walk(framework: &str, mode: &str, id: &str) -> Change {
        let mut c = change(&[]);
        c.change_id = id.into();
        c.framework_id = framework.into();
        c.stop_mode = mode.into();
        c.steps = first_steps(method(framework), "all");
        c
    }

    fn ids_of(c: &Change) -> Vec<(&str, &str)> {
        c.steps.iter().map(|s| (s.id.as_str(), s.status.as_str())).collect()
    }

    /// The day it broke (Dec 16, 16:31): song-studio's lead ended Brainstorm with `Done:` on its
    /// second line and about 1,000 characters after it.
    #[test]
    fn a_done_line_near_the_top_finishes_the_step() {
        let tail = "The design covers the studio's track list, the mixer and the export flow. ".repeat(14);
        let reply = format!(
            "I settled the open questions myself and wrote the design up.\n\
             Done: docs/superpowers/specs/2026-12-16-song-studio-ux-design.md approved\n\n{tail}\n\nNext I'll turn it into a plan."
        );
        assert!(reply.len() > 1000);
        assert_eq!(super::super::keep_going::done_line(&reply), None, "the last-line reader missed it");
        assert_eq!(step_done_line(&reply).as_deref(), Some("docs/superpowers/specs/2026-12-16-song-studio-ux-design.md approved"));
        // First line, markdown decoration, any case
        assert_eq!(step_done_line("**Done:** the plan is written\n\nIt has 7 tasks.").as_deref(), Some("the plan is written"));
        assert_eq!(step_done_line("> done: design approved\nMore words.").as_deref(), Some("design approved"));
        assert_eq!(step_done_line("\n\n## Done: brief written\nrest").as_deref(), Some("brief written"));
        // The last line still counts (F1's recap rule stays with keep_going)
        assert_eq!(step_done_line("Wrote it.\nDone: plan at plans/x.md").as_deref(), Some("plan at plans/x.md"));
        // Not a Done line: deep in the reply, inside a sentence, or empty
        assert_eq!(step_done_line("One.\nTwo.\nThree.\nFour.\nDone: too far down\nFive."), None);
        assert_eq!(step_done_line("We're nearly Done: just the tests.\nMore."), None);
        assert_eq!(step_done_line("Done:\nThe rest."), None);
        assert_eq!(step_done_line("Should I go on?"), None);
    }

    /// In `never`, no step block asks the person to approve and wait, and the pack's rules stay.
    #[test]
    fn a_never_change_decides_its_approvals_itself() {
        for m in ["superpowers", "bmad", "openspec", "spec-kit", "kwant"].map(method) {
            for (i, s) in m.stages.iter().enumerate() {
                let block = step_block(m, &s.id, role_label(m, &s.role_id), None, None, "", i + 1 == m.stages.len(), None, false, false).unwrap();
                let never = never_block(&block);
                assert!(never.ends_with(NEVER_LINE), "{}/{}", m.id, s.id);
                for gone in ["no Done line", "wait for their yes", "Their yes sets", "Then wait for the person's yes", "Their yes approves the breakdown"] {
                    assert!(!never.contains(gone), "{}/{} still says {gone:?}: {never}", m.id, s.id);
                }
                for rule in pack_rules() {
                    assert_eq!(block.contains(rule.as_str()), never.contains(rule.as_str()), "{}/{} lost {rule}", m.id, s.id);
                }
            }
        }
        let sp = method("superpowers");
        let brainstorm = never_block(&step_block(sp, "brainstorm", "Lead", None, None, "", false, None, false, false).unwrap());
        assert!(brainstorm.contains("Don't wait for a yes: end with your `Done:` line."), "{brainstorm}");
        assert!(brainstorm.contains("End your reply with `Done: design docs/superpowers/specs/<file> approved`."), "{brainstorm}");
        assert_eq!(never_block(""), "");
    }

    /// `never` walks every step with no stop for the person; the default stops once, before the build.
    #[test]
    fn a_never_change_walks_every_step_without_the_person() {
        for (framework, steps) in [("superpowers", 5), ("bmad", 8)] {
            let m = method(framework);
            let mut c = walk(framework, "never", &format!("never-walk-{framework}"));
            assert_eq!(c.steps.len(), steps);
            for i in 0..c.steps.len() {
                assert_eq!(c.now_index(), Some(i), "{framework}: {:?}", ids_of(&c));
                finish(&mut c, m, i);
                assert!(pending(&c).is_none(), "{framework} stopped for the person at {}", c.steps[i].id);
            }
            assert!(c.steps.iter().all(|s| s.status == "done"), "{framework}: {:?}", ids_of(&c));
            let held = (0..steps).filter(|&i| stops_after(m, &c.steps, "before_build", i)).count();
            assert_eq!(held, 1, "{framework}: the default stops once");
        }
    }

    /// An untouched change is replaced after an hour; one that moved keeps a day.
    #[test]
    fn an_untouched_change_is_replaced_after_an_hour() {
        let at = chrono::Utc::now();
        let mut c = change(&["now", "upcoming"]);
        c.updated_at = at - chrono::Duration::minutes(59);
        assert!(!replaceable(&c, at));
        c.updated_at = at - chrono::Duration::minutes(61);
        assert!(replaceable(&c, at));
        let mut moved = change(&["done", "now"]);
        moved.updated_at = at - chrono::Duration::minutes(61);
        assert!(!replaceable(&moved, at), "a change that moved isn't replaced after an hour");
        moved.updated_at = at - chrono::Duration::hours(STALE_HOURS) - chrono::Duration::minutes(1);
        assert!(replaceable(&moved, at));
    }

    /// The watchdog: 10 idle minutes give the step a turn, at most 3, then Stuck; a failed turn gets
    /// one quick retry; anything running, a card or a question holds it; a new step starts again.
    #[test]
    fn the_watchdog_nudges_after_ten_idle_minutes_and_marks_stuck_after_three() {
        let t0 = chrono::Utc::now();
        let min = chrono::Duration::minutes;
        let mut c = change(&["done", "now", "upcoming"]);
        assert_eq!(drive_call(&c, t0, t0 + min(9), false, false, false), DriveCall::Wait);
        assert_eq!(drive_call(&c, t0, t0 + min(10), false, false, true), DriveCall::Wait, "something runs");
        for n in 1..=MAX_NUDGES as i64 {
            let at = t0 + min(10 * n);
            assert_eq!(drive_call(&c, t0, at, false, false, false), DriveCall::Nudge { retry: false }, "nudge {n}");
            nudged(&mut c, at, false);
            assert_eq!(drive_call(&c, t0, at + min(9), false, false, false), DriveCall::Wait, "10 minutes after nudge {n}");
        }
        assert_eq!(c.drive.nudges, 3);
        let at = t0 + min(40);
        assert_eq!(drive_call(&c, t0, at, false, false, false), DriveCall::Stuck);
        mark_stuck(&mut c, kwant(), at, false, None);
        assert_eq!(c.drive.stuck_at, Some(at));
        assert_eq!(c.drive.stuck_line.as_deref(), Some("The s1 step isn't done after 3 more tries. To go on, write in the chat what's missing."));
        assert_eq!(drive_call(&c, t0, at + min(60), false, false, false), DriveCall::Wait, "nudging stops");
        // The step moves on: the count starts again
        complete(&mut c, 1);
        settle_drive(&mut c);
        assert_eq!(c.drive, crate::db::framework_changes::DriveState::default());
        assert_eq!(drive_call(&c, at, at + min(10), false, false, false), DriveCall::Nudge { retry: false });
        // A card waiting on the person holds it
        hold(&mut c, 2);
        assert_eq!(drive_call(&c, at, at + min(30), false, false, false), DriveCall::Wait);
    }

    #[test]
    fn a_failed_step_turn_gets_one_quick_retry() {
        let t0 = chrono::Utc::now();
        let min = chrono::Duration::minutes;
        let mut c = change(&["now", "upcoming"]);
        assert_eq!(drive_call(&c, t0, t0 + chrono::Duration::seconds(30), true, false, false), DriveCall::Wait);
        assert_eq!(drive_call(&c, t0, t0 + min(1), true, false, false), DriveCall::Nudge { retry: true });
        nudged(&mut c, t0 + min(1), true);
        assert!(c.drive.retried);
        // It failed again: no second quick retry, the usual 10 minutes
        assert_eq!(drive_call(&c, t0 + min(2), t0 + min(3), true, false, false), DriveCall::Wait);
        assert_eq!(drive_call(&c, t0 + min(2), t0 + min(12), true, false, false), DriveCall::Nudge { retry: false });
        let mut stuck = change(&["now"]);
        mark_stuck(&mut stuck, kwant(), t0, true, None);
        assert_eq!(stuck.drive.stuck_line.as_deref(), Some("The s0 step isn't done: the last of 3 more tries failed. To go on, write in the chat."));
    }

    /// Needs you cuts a line at 200 characters: the reason and how to go on stay whole.
    #[test]
    fn a_long_title_cuts_nothing_off_the_stuck_line() {
        for failed in [false, true] {
            let mut c = change(&["now"]);
            c.title = "Add an export of every order ".repeat(10);
            mark_stuck(&mut c, kwant(), chrono::Utc::now(), failed, None);
            let line = c.drive.stuck_line.unwrap();
            assert_eq!(super::super::away::summarize(&line), line);
        }
    }

    /// It isn't given a turn first, whatever the time is and however many it had; what holds any
    /// other step holds it too.
    #[test]
    fn a_declined_step_is_stuck_at_once() {
        let t0 = chrono::Utc::now();
        let mut c = change(&["now", "upcoming"]);
        assert_eq!(drive_call(&c, t0, t0, false, true, true), DriveCall::Wait, "something runs, or waits on the person");
        assert_eq!(drive_call(&c, t0, t0, false, true, false), DriveCall::Stuck);
        nudged(&mut c, t0, true);
        assert_eq!(drive_call(&c, t0, t0, false, true, false), DriveCall::Stuck, "after a turn that failed for another reason too");
        mark_stuck(&mut c, kwant(), t0, false, Some("Dev"));
        assert_eq!(c.drive.stuck_line.as_deref(), Some("Dev's model declined the s0 step. To go on, write in the chat and word it differently."));
        assert_eq!(drive_call(&c, t0, t0, false, true, false), DriveCall::Wait, "it is said once");
    }

    #[test]
    fn the_watchdogs_turn_says_carry_on_and_how_to_end() {
        let own = nudge_prompt("Build", "Add search", true, "Dev", false, true, false);
        assert!(own.contains("Carry on with the Build for “Add search”; end your reply with `Done:` when the step is done."), "{own}");
        assert!(own.contains(CARRY_ON) && own.contains("Nobody needs to ask you") && own.contains(NO_STEPS_LEFT), "{own}");
        let handed = nudge_prompt("Build", "Add search", false, "Dev", true, true, false);
        assert!(handed.contains("It's @Dev's: hand it on to @Dev now") && handed.contains("Your last turn on it failed"), "{handed}");
        let asks = nudge_prompt("Plan", "Add search", true, "Lead", false, false, false);
        assert!(!asks.contains("Nobody needs to ask you"), "outside `never` the step's own rules hold: {asks}");
    }

    #[test]
    fn the_watchdogs_turn_says_to_check_an_earlier_browser_step_first() {
        for (yours, words) in [(true, "check before you do it again."), (false, "ask @Dev to check before they do it again.")] {
            let prompt = |check: bool| nudge_prompt("Build", "Add search", yours, "Dev", false, true, check);
            let line = format!("{EARLIER_STEP}: {words} ");
            assert!(prompt(true).contains(&line), "{}", prompt(true));
            assert!(!prompt(false).contains(EARLIER_STEP));
            assert_eq!(prompt(true).replace(&line, ""), prompt(false), "nothing else changes");
        }
    }

    /// A step says since when it is "now"; the person's changes to it don't start it over.
    #[test]
    fn a_step_keeps_when_it_became_now() {
        let mut c = change(&["now", "upcoming", "upcoming"]);
        assert_eq!(c.steps[0].since, None, "the first counts from the change's start");
        complete(&mut c, 0);
        let since = c.steps[1].since;
        assert!(since.is_some_and(|t| t >= c.created_at) && c.steps[2].since.is_none(), "{:?}", c.steps);
        c.steps[1].status = "waiting".into();
        c.gate = Some(Gate { step_id: "s1".into(), question_id: None, asked_at: chrono::Utc::now() });
        assert!(ask_changes(&mut c, None));
        assert_eq!((c.steps[1].status.as_str(), c.steps[1].since), ("now", since));
        // Kept in the steps' own JSON; one stored without it still reads
        let kept: StepState = serde_json::from_str(&serde_json::to_string(&c.steps[1]).unwrap()).unwrap();
        assert_eq!(kept, c.steps[1]);
        let old: StepState = serde_json::from_str(r#"{"id":"s1","status":"now","file_path":null}"#).unwrap();
        assert_eq!(old.since, None);
    }

    /// What a review found that must be fixed, in each Framework's own `Done:` shape.
    #[test]
    fn a_reviews_findings_are_counted_in_every_frameworks_shape() {
        assert_eq!(review_findings("reviewed lin-x, 0 critical, 1 important, 2 minor", ""), 1, "Superpowers");
        assert_eq!(review_findings("reviewed lin-x, 0 critical, 0 important, 4 minor", ""), 0);
        assert_eq!(review_findings("review of story-2, 4 findings (1 high)", ""), 1, "BMad");
        assert_eq!(review_findings("review of story-2, 3 findings (0 high)", ""), 0);
        assert_eq!(review_findings("3 tasks appended to specs/001-search/tasks.md", ""), 3, "Spec Kit");
        assert_eq!(review_findings("converged", ""), 0);
        assert_eq!(review_findings("verified add-search, 2 critical", ""), 2, "OpenSpec");
        assert_eq!(review_findings("reviewed it", "Verdict: ready after the fixes."), 1);
        assert_eq!(review_findings("reviewed it", "Verdict: ready to finish."), 0);
        assert_eq!(review_findings("reviewed lin-x, 3 high-level notes, 0 critical", ""), 0, "high-level is no severity");
        assert_eq!(review_findings("2 high level notes, 1 high", ""), 1);
        // Only a count before "critical" is critical
        let found = |critical, important, other| Some(Found { critical, important, other });
        assert_eq!(counted_findings("reviewed lin-x, 1 critical, 2 important"), found(1, 2, 0));
        assert_eq!(counted_findings("4 findings (1 high)"), found(0, 1, 0));
        assert_eq!(counted_findings("3 tasks appended to tasks.md"), found(0, 0, 3));
        assert_eq!(counted_findings("reviewed it"), None);
    }

    /// Superpowers: a review with 1 important sends the Build back with the findings; a clean second
    /// review moves on to Finish. After 3 rounds the review waits for the person.
    #[test]
    fn a_review_with_findings_sends_the_build_back_until_it_is_clean() {
        let m = method("superpowers");
        let mut c = walk("superpowers", "never", "review-loop-superpowers");
        for i in 0..3 {
            finish(&mut c, m, i);
        }
        assert_eq!(c.now_index(), Some(3), "{:?}", ids_of(&c));
        let reply = "1 important: the retry isn't covered by a test.\nDone: reviewed lin-x, 0 critical, 1 important, 2 minor";
        let found = review_findings(&step_done_line(reply).unwrap(), reply);
        c.steps[2].since = None;
        assert_eq!(review_loop(&mut c, m, 3, found, reply), Some(ReviewMove::Back));
        assert_eq!(ids_of(&c), [("brainstorm", "done"), ("plan", "done"), ("build", "now"), ("review", "upcoming"), ("finish", "upcoming")]);
        assert_eq!(c.drive.review_rounds, 1);
        assert!(c.steps[2].since >= c.steps[3].since, "the Build is now again since the review ended");
        let note = fix_note(&c).unwrap();
        assert!(note.contains("round 1 of 3") && note.contains("the retry isn't covered by a test"), "{note}");
        // The fix, then a clean review, then Finish
        finish(&mut c, m, 2);
        assert_eq!(review_loop(&mut c, m, 3, 0, "Done: reviewed lin-x, 0 critical, 0 important, 1 minor"), None);
        finish(&mut c, m, 3);
        assert_eq!(c.now_index(), Some(4));
        finish(&mut c, m, 4);
        assert!(c.steps.iter().all(|s| s.status == "done"), "{:?}", ids_of(&c));
        // A step that isn't a review isn't looped
        let mut early = walk("superpowers", "never", "review-loop-early");
        assert_eq!(review_loop(&mut early, m, 0, 1, reply), None);
    }

    /// Superpowers on its code review with the three rounds used up.
    fn out_of_rounds(mode: &str, id: &str) -> Change {
        let mut c = walk("superpowers", mode, id);
        for i in 0..3 {
            finish(&mut c, method("superpowers"), i);
        }
        c.drive.review_rounds = MAX_REVIEW_ROUNDS;
        c
    }

    const IMPORTANT: &str = "The retry has no test.\nDone: reviewed lin-x, 0 critical, 1 important, 9 minor";
    const CRITICAL: &str = "Anyone can read it.\nDone: reviewed lin-x, 1 critical, 2 important";

    /// Out of rounds, nothing critical, `never`: the Build goes one last time and Finish follows it.
    #[test]
    fn out_of_rounds_never_gives_the_build_one_last_fix() {
        let m = method("superpowers");
        let mut c = out_of_rounds("never", "last-fix");
        assert_eq!(review_loop(&mut c, m, 3, 1, IMPORTANT), Some(ReviewMove::LastFix));
        assert_eq!(ids_of(&c), [("brainstorm", "done"), ("plan", "done"), ("build", "now"), ("review", "done"), ("finish", "upcoming")]);
        assert_eq!((c.gate.is_none(), c.drive.review_rounds, c.drive.last_fix), (true, MAX_REVIEW_ROUNDS, true));
        let note = fix_note(&c).unwrap();
        assert!(note.contains("no review follows it") && note.contains("The retry has no test"), "{note}");
        assert_eq!(open_note(&c, m, 2), None, "the Build has the fix's own note");
        // Kept over a restart, and over the watchdog's count for the step
        c.drive = serde_json::from_str(&serde_json::to_string(&c.drive).unwrap()).unwrap();
        nudged(&mut c, chrono::Utc::now(), false);
        assert!(c.drive.last_fix && c.drive.nudges == 1 && fix_note(&c).unwrap() == note);
        finish(&mut c, m, 2);
        assert_eq!(c.now_index(), Some(4), "{:?}", ids_of(&c));
        let said = open_note(&c, m, 4).unwrap();
        assert!(said.contains("wasn't reviewed again") && said.contains("The retry has no test"), "{said}");
        // Never a second time in one change
        c.steps[3].status = "now".into();
        c.steps[4].status = "upcoming".into();
        assert_eq!(review_loop(&mut c, m, 3, 1, IMPORTANT), Some(ReviewMove::Held));
    }

    /// critical-counts-however-written: the closing lines that were counted wrong.
    const HOWEVER_WRITTEN: [(&str, (u32, u32, u32)); 7] = [
        ("reviewed b, critical: 1, important: 2", (1, 2, 0)),
        ("reviewed b, critical: 0, important: 2, minor: 3", (0, 2, 0)),
        ("reviewed b, 1 new critical, 2 important", (1, 2, 0)),
        ("reviewed b, one critical, 2 important", (1, 2, 0)),
        ("5 tasks appended to specs/001-search/tasks.md (2 critical)", (2, 0, 3)),
        ("3 tasks appended to specs/003-critical-alerts/tasks.md", (0, 0, 3)),
        ("reviewed 12-high-contrast, 0 critical, 0 important, 1 minor", (0, 0, 0)),
    ];

    #[test]
    fn a_closing_line_counts_however_it_is_written() {
        let wrong: Vec<_> = HOWEVER_WRITTEN
            .iter()
            .filter_map(|&(line, (critical, important, other))| {
                let got = (counted_findings(line), review_findings(line, ""));
                (got != (Some(Found { critical, important, other }), critical + important + other)).then_some((line, got))
            })
            .collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// Out of rounds in `never`: what is or may be critical waits for the person, the rest gets its
    /// last fix, and a clean review passes.
    #[test]
    fn out_of_rounds_never_asks_when_something_may_be_critical() {
        let m = method("superpowers");
        let (held, fix) = (Some(ReviewMove::Held), Some(ReviewMove::LastFix));
        let mut cases: Vec<(String, Option<ReviewMove>)> = HOWEVER_WRITTEN
            .iter()
            .map(|&(line, (critical, important, other))| {
                let want = if critical > 0 { held } else if important + other > 0 { fix } else { None };
                (format!("Looked at it all.\nDone: {line}"), want)
            })
            .collect();
        for (reply, want) in [
            ("1 critical: anyone can read the notes. Ready after the fixes.\nDone: reviewed b", held),
            ("Done: reviewed b, critical ones are left, 2 important", held),
            ("Done: reviewed b, critical: anyone can read the notes", held),
            ("No critical. The retry has no test. Ready after the fixes.\nDone: reviewed b", fix),
            ("The retry has no test. Ready after the fixes.\nDone: reviewed b", fix),
            ("The 1 critical from last time is fixed. Ready to finish.\nDone: reviewed b", None),
            ("Done: reviewed b, no critical", None),
            ("Done: reviewed b, critical: 0", None),
        ] {
            cases.push((reply.into(), want));
        }
        let wrong: Vec<_> = cases
            .iter()
            .enumerate()
            .filter_map(|(i, (reply, want))| {
                let mut c = out_of_rounds("never", &format!("may-be-critical-{i}"));
                let found = review_findings(&step_done_line(reply).unwrap(), reply);
                let got = review_loop(&mut c, m, 3, found, reply);
                (got != *want).then_some((reply, got))
            })
            .collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// The question about something critical nobody counted is asked in `never` on the last round
    /// only: before it, and in the other modes, such a review goes on as before.
    #[test]
    fn only_the_last_round_in_never_asks_when_in_doubt() {
        let m = method("superpowers");
        let doubt = "Done: reviewed b, critical path looked at";
        for (mode, rounds) in [("never", 1), ("before_build", MAX_REVIEW_ROUNDS), ("every", MAX_REVIEW_ROUNDS)] {
            let mut c = out_of_rounds(mode, &format!("doubt-{mode}"));
            c.drive.review_rounds = rounds;
            assert_eq!(review_loop(&mut c, m, 3, 0, doubt), None, "{mode}");
        }
    }

    /// Out of rounds with something critical, or in a mode that stops for the person: the review waits.
    #[test]
    fn out_of_rounds_the_review_waits_and_each_answer_does_what_it_says() {
        let m = method("superpowers");
        for (mode, reply, open) in [("never", CRITICAL, (1, 2)), ("before_build", IMPORTANT, (0, 1)), ("every", IMPORTANT, (0, 1))] {
            let held = |id: &str| {
                let mut c = out_of_rounds(mode, id);
                assert_eq!(review_loop(&mut c, m, 3, 1, reply), Some(ReviewMove::Held), "{mode}");
                assert_eq!((review_gate(&c, m), c.drive.critical, c.drive.important), (Some(3), open.0, open.1), "{mode}");
                assert_eq!(gate_choices(&c, m), [FIX_IT, LEAVE_OPEN]);
                c
            };
            let mut fix = held(&format!("held-fix-{mode}"));
            assert!(answer_gate(&mut fix, m, FIX_IT, false));
            assert_eq!(ids_of(&fix)[2..], [("build", "now"), ("review", "upcoming"), ("finish", "upcoming")], "{mode}");
            assert!(fix_note(&fix).unwrap().contains("The person asked you to fix them. Fix every"), "{mode}");
            assert!(fix.gate_note.is_none() && review_gate(&fix, m).is_none());
            // The review after it still finds something: the card returns, with one more round counted
            finish(&mut fix, m, 2);
            assert_eq!(review_loop(&mut fix, m, 3, 1, CRITICAL), Some(ReviewMove::Held), "{mode}");
            assert_eq!((review_gate(&fix, m), fix.drive.review_rounds), (Some(3), MAX_REVIEW_ROUNDS + 1), "{mode}");
            let mut go = held(&format!("held-go-{mode}"));
            assert!(answer_gate(&mut go, m, LEAVE_OPEN, false));
            assert_eq!(ids_of(&go)[2..], [("build", "done"), ("review", "done"), ("finish", "now")], "{mode}");
            assert!(open_note(&go, m, 4).unwrap().contains("chose to go on with them open"), "{mode}");
        }
        // The plan's gate is another one: its choices stay
        let mut plan = walk("superpowers", "before_build", "held-plan");
        finish(&mut plan, m, 0);
        finish(&mut plan, m, 1);
        assert_eq!((pending(&plan), review_gate(&plan, m)), (Some(1), None));
        assert_eq!(gate_choices(&plan, m), [APPROVE, ASK_CHANGES]);
    }

    /// Only that choice in its own words, or an older card's Approve, leaves the findings open.
    #[test]
    fn what_an_answer_to_open_findings_means() {
        for go in [
            LEAVE_OPEN, "don't fix it", "Dont fix it.", "do not fix it", "no, don’t fix them", "dont fix them", "do not fix them", "ok, don't fix it please",
            "Skip the fix", "@TL1 skip it.", "Skip",
        ] {
            assert!(leaves_open(go, false) && leaves_open(go, true), "{go}");
        }
        for no in ["no", "No thanks.", "no, thank you"] {
            assert!(leaves_open(no, false) && !leaves_open(no, true), "{no}: an older card asked to approve");
        }
        for go in ["Approve", "approved, thanks"] {
            assert!(leaves_open(go, true) && !leaves_open(go, false), "{go}: a choice of an older card only");
        }
        for fix in ["Fix it", "Ask for changes", "yes", "ok", "go ahead", "lgtm", "✓", ""] {
            assert!(!leaves_open(fix, false) && !leaves_open(fix, true), "{fix}");
            assert_eq!(fix_request(fix), None, "{fix}: nothing beyond the findings");
        }
        for note in [
            "skip the fix for the colour but cover the retry", "don't fix the colour, cover the retry", "approve only if you add tests",
            "don't skip it", "no, cover the retry", "cover the retry",
        ] {
            assert!(!leaves_open(note, false) && !leaves_open(note, true), "{note}");
            assert_eq!(fix_request(note).as_deref(), Some(note));
        }
    }

    /// review-card-takes-a-question: a question, a wait, or words that don't say which move nothing
    /// and count no round; the answer after them does what it says.
    #[test]
    fn an_answer_that_picks_neither_moves_nothing() {
        let m = method("superpowers");
        for (i, neither) in ["which ones?", "wait", "Don't fix it yet", "can you explain the first one?", "the reviewer is wrong"].iter().enumerate() {
            let mut c = out_of_rounds("before_build", &format!("neither-{i}"));
            assert_eq!(review_loop(&mut c, m, 3, 1, IMPORTANT), Some(ReviewMove::Held));
            let before = (c.steps.clone(), c.gate.clone(), c.drive.review_rounds);
            assert!(!answer_gate(&mut c, m, neither, false), "{neither}");
            assert_eq!((c.steps.clone(), c.gate.clone(), c.drive.review_rounds), before, "{neither}");
            assert!(answer_gate(&mut c, m, "can you fix only the first one?", false), "{neither}");
            assert_eq!(ids_of(&c)[2..], [("build", "now"), ("review", "upcoming"), ("finish", "upcoming")], "{neither}");
        }
    }

    /// "leave it" is the bare choice too.
    #[test]
    fn leave_it_goes_on_with_the_findings_open() {
        let m = method("superpowers");
        for (i, go) in ["leave it", "Leave them open, thanks."].iter().enumerate() {
            let mut c = out_of_rounds("before_build", &format!("leave-{i}"));
            assert_eq!(review_loop(&mut c, m, 3, 1, IMPORTANT), Some(ReviewMove::Held));
            assert!(answer_gate(&mut c, m, go, false), "{go}");
            assert_eq!(ids_of(&c)[2..], [("build", "done"), ("review", "done"), ("finish", "now")], "{go}");
        }
    }

    #[test]
    fn an_answer_means_fix_go_on_or_neither_yet() {
        // Neither yet: a question, a wait, a stop, or words that don't say which
        for neither in [
            "which ones?", "Which ones", "what are they", "what's critical about it?", "why?", "how bad is it?", "who found this?", "is it serious?",
            "Is that safe to ship", "are they real", "can you explain the first one?", "could you show me the finding?", "can you check with Cid first?",
            "do you think it matters?", "should we fix it?", "should I worry?", "fix what?", "skip it?", "leave it?", "no?", "ok?", "yes?", "?", "??",
            "tell me more", "explain the second one", "show me the diff", "give me an hour", "let me look first", "I want to see it first",
            "I'll check tonight", "I don't know", "not sure", "I'm not sure yet", "what do you recommend? I could live with it.",
            "wait", "Wait!", "@Ann wait", "wait, don't fix it yet", "hold on", "hang on a sec", "one moment", "just a minute", "stop", "pause", "later",
            "not yet", "not now", "ok, not yet", "yes, but not now", "maybe later", "tomorrow", "nevermind", "never mind", "Don't fix it yet", "don’t fix it now",
            "don't fix anything", "don't do anything", "do nothing", "don't start yet", "don't start the build", "do not build", "ok wait", "yes, wait",
            "fix it later", "fix it, but not yet", "fix it tomorrow", "don't fix it until I say so", "hmm", "thanks", "@Ann", "🤔", "...", "the reviewer is wrong",
            "it's fine", "sounds good", "don't fix the colour", "leave the colour as it is", "warte", "welche?", "ok\nwhich ones?",
            "which ones?\n\n[Attached files]\nfix the retry", "how does the retry work? also fix the typo",
        ] {
            assert_eq!(meant(neither, false), Meant::NotYet, "{neither}");
            assert_eq!(meant(neither, true), Meant::NotYet, "older card: {neither}");
        }
        // Work to do is the Build's note, however it is put
        for fix in [
            "fix only the first one", "yes, but keep the old API", "can you fix only the first one?", "Could you please also add a test?", "would you fix the retry",
            "you can fix the first one", "fix the first one, ok?", "Fix the retry. Thanks!", "only the first one", "just the retry", "yes, the retry too",
            "yes, only the critical one", "ok, fix it", "please fix", "go ahead and fix it", "go for it", "do it", "add a test for the retry", "keep the old button colour while you do",
            "@Ann fix the retry first", "skip the fix for the colour but cover the retry", "don't fix the colour, cover the retry", "approve only if you add tests",
            "don't skip it", "no, cover the retry", "cover the retry", "the button should be blue", "I want the retry covered", "I'd like the first one fixed",
            "use `foo.is_ready` instead of the flag", "remove the call that is slow", "fix the one Cid found, which is in b.rs", "- fix the retry\n- cover the empty case",
            "do the first two", "update the docs when it is done", "yes please", "no worries, fix it", "rename it, what a mess",
        ] {
            assert_eq!(meant(fix, false), Meant::Fix, "{fix}");
            assert_eq!(meant(fix, true), Meant::Fix, "older card: {fix}");
        }
        // The two buttons and the plain answers as before
        for (answer, new, older) in [
            (FIX_IT, Meant::Fix, Meant::Fix),
            (ASK_CHANGES, Meant::Fix, Meant::Fix),
            (LEAVE_OPEN, Meant::GoOn, Meant::GoOn),
            ("", Meant::Fix, Meant::Fix),
            ("yes", Meant::Fix, Meant::Fix),
            ("ok", Meant::Fix, Meant::Fix),
            ("go ahead", Meant::Fix, Meant::Fix),
            ("lgtm", Meant::Fix, Meant::Fix),
            ("✓", Meant::Fix, Meant::Fix),
            ("👍", Meant::Fix, Meant::Fix),
            ("skip it", Meant::GoOn, Meant::GoOn),
            ("ok, don’t fix it", Meant::GoOn, Meant::GoOn),
            ("leave it", Meant::GoOn, Meant::GoOn),
            ("Leave them open, thanks.", Meant::GoOn, Meant::GoOn),
            ("no", Meant::GoOn, Meant::Fix),
            ("No thanks.", Meant::GoOn, Meant::Fix),
            ("Approve", Meant::Fix, Meant::GoOn),
        ] {
            assert_eq!(meant(answer, false), new, "{answer}");
            assert_eq!(meant(answer, true), older, "older card: {answer}");
        }
    }

    #[test]
    fn the_open_findings_card_reads_as_designed() {
        let found = |critical, important, other| Found { critical, important, other };
        let card = review_card_text("Code review", Some("Finish"), "fix the login button", found(1, 2, 0), 3, "TL1", "Be1", "Rv1", "09:41");
        assert_eq!(card.heading, "✋ TL1 needs you");
        assert_eq!(card.kind_line, "Still to fix · Code review · 09:41");
        assert_eq!(card.line, "Code review still found 1 critical and 2 important things to fix in “fix the login button”");
        assert_eq!(
            card.hint,
            "The build went back 3 times already. Fix it and Be1 works on them, then Rv1 reviews once more. Don’t fix it and the team goes on to Finish with them open."
        );
        let one = review_card_text("Code review", Some("Finish"), "x", found(0, 1, 0), 4, "TL1", "TL1", "TL1", "09:41");
        assert_eq!(one.line, "Code review still found 1 important thing to fix in “x”");
        assert_eq!(
            one.hint,
            "The build went back 4 times already. Fix it and TL1 works on it, then reviews once more. Don’t fix it and the team goes on to Finish with it open."
        );
        let last = review_card_text("Converge", None, "x", found(0, 0, 3), 3, "TL1", "Be1", "Rv1", "09:41");
        assert_eq!(last.line, "Converge still found 3 things to fix in “x”");
        assert!(last.hint.ends_with("Don’t fix it and the change ends with them open."), "{}", last.hint);
        let unknown = review_card_text("Code review", None, "x", Found::default(), 3, "TL1", "Be1", "Rv1", "09:41");
        assert_eq!(unknown.line, "Code review still found things to fix in “x”");
        assert_eq!((found(2, 0, 0).words(), found(0, 0, 1).words()), ("2 critical things to fix".into(), "1 thing to fix".into()));
        assert_eq!((found(1, 2, 0).plain(), Found::default().plain()), ("3 things to fix".into(), "things to fix".into()));
        // No answer to it is a yes to a step's work (`card_yes`)
        for c in [&card, &one, &last, &unknown] {
            assert!(!asks_approval(&format!("{}\n{}", c.line, c.hint)), "{c:?}");
        }
    }

    #[test]
    fn a_bmad_and_spec_kit_review_loop_back_to_their_build() {
        let m = method("bmad");
        let mut c = walk("bmad", "never", "review-loop-bmad");
        for i in 0..7 {
            finish(&mut c, m, i);
        }
        assert_eq!(c.steps[7].id, "review");
        let reply = "Done: review of story-2, 4 findings (1 high)";
        assert_eq!(review_loop(&mut c, m, 7, review_findings(&step_done_line(reply).unwrap(), reply), reply), Some(ReviewMove::Back));
        assert_eq!((c.steps[6].status.as_str(), c.steps[7].status.as_str()), ("now", "upcoming"));
        let m = method("spec-kit");
        let mut c = walk("spec-kit", "never", "review-loop-spec-kit");
        let converge = c.steps.iter().position(|s| s.id == "converge").unwrap();
        let implement = c.steps.iter().position(|s| s.id == "implement").unwrap();
        for i in 0..converge {
            finish(&mut c, m, i);
        }
        assert_eq!(review_loop(&mut c, m, converge, 2, "Done: 2 tasks appended to specs/001/tasks.md"), Some(ReviewMove::Back));
        assert_eq!(c.steps[implement].status, "now");
        // Spec Kit's Analyze comes before the build: not a review of it
        let analyze = c.steps.iter().position(|s| s.id == "analyze").unwrap();
        assert!(!review_step(m, &c.steps, analyze));
    }

    #[test]
    fn a_plain_yes_on_the_bots_own_card_approves() {
        for yes in ["Yes", "yes, go with B", "OK", "lgtm", "@Lead approve", "Approved."] {
            assert!(says_yes(yes), "{yes}");
        }
        for no in ["No", "Not yet", "Change the colours first", "yesterday's one"] {
            assert!(!says_yes(no), "{no}");
        }
        // Only a card about the step's work approves it, not a yes to one action inside the step
        for asks in ["Approve the design?", "Does the plan look good?", "OK to move on to the build?", "Shall I proceed?", "Go with option B?"] {
            assert!(asks_approval(asks), "{asks}");
        }
        for action in ["Delete the old migrations?", "Which colour for the header?", "Should I rename lib.rs?"] {
            assert!(!asks_approval(action), "{action}");
        }
    }

    /// framework-approval-wrong-card (Rigel's replay, framework-runs-itself qa.md): a polite phrase
    /// ("ok to", "go ahead", "proceed", "start the") on a card about one action inside the step is
    /// no sign-off, so a plain yes to it doesn't finish a `never` step.
    #[test]
    fn a_yes_to_a_card_about_another_action_does_not_approve() {
        for action in [
            "OK to delete the old migrations?",
            "Should I go ahead and delete X?",
            "Shall I proceed with deleting X?",
            "Should I start the dev server?",
            "Ready to delete the old branch?",
            "Proceeding with deleting the old branch, OK?",
        ] {
            assert!(!asks_approval(action), "{action}");
        }
        // Still a sign-off when the phrase is about the step's work, not an action verb
        for asks in ["Can I go ahead with the build?", "Ready to move on?", "Shall I proceed to the review?", "Ready to start the build?"] {
            assert!(asks_approval(asks), "{asks}");
        }
    }

    // ── steps-honour-always-merge ───────────────────────────────────────────────────────────

    /// Dec 18 07:43: song-studio's Superpowers Finish said "Never merge … wait for them" although
    /// Oleks had pressed Always allow on merging. With `merge_ok` the step says to merge; without
    /// it, it is unchanged.
    #[test]
    fn finish_with_merge_ok_says_to_merge_and_without_it_waits() {
        let sp = methods::get("superpowers").unwrap();
        let coding = crate::teams::templates::get(CODING_TEMPLATE).unwrap();
        let ok = step_block(sp, "finish", "Lead", Some(&coding.instructions), None, "", true, None, false, true).unwrap();
        assert!(ok.contains(FINISH_MERGE_OK), "{ok}");
        let over = merge_ok_over("the team's instructions");
        assert!(ok.contains(&format!("{over} {OTHER_MERGE_RULE_WINS}")), "{ok}");
        assert!(!ok.replace(&over, "").contains("Never merge"), "only the line that overrules it names it: {ok}");
        assert!(ok.contains("Never force-push or delete the branch"), "{ok}");
        let not = step_block(sp, "finish", "Lead", Some(&coding.instructions), None, "", true, None, false, false).unwrap();
        assert!(not.contains(FINISH_NEVER_MERGE), "{not}");
        assert!(!not.contains("squash-merge it yourself"), "{not}");
        // Without merge_ok the block is exactly what it was before
        let old = super::super::frameworks::stage_block("superpowers", "finish", "Lead").unwrap();
        assert!(not.starts_with(&old), "{not}");
    }

    /// The swaps match the packs' own text: if a pack's wording changes, this fails instead of the
    /// swap quietly doing nothing.
    #[test]
    fn the_packs_still_carry_the_never_merge_lines_the_swap_replaces() {
        let text = |m: &str, id: &str| super::super::frameworks::stage_block(m, id, "Lead").unwrap();
        assert!(text("superpowers", "finish").contains(FINISH_NEVER_MERGE));
        assert!(text(DEFAULT_ID, "build").contains(NEVER_MERGE));
        assert_eq!(pack_rules()[0], format!("- {NEVER_MERGE}"));
        // Each of its bots has a line of its own, all of them known here
        let coding = crate::teams::templates::get(CODING_TEMPLATE).unwrap();
        let lines: Vec<&str> = coding.bots.iter().flat_map(|b| b.persona.lines()).filter(|l| l.contains("Never merge")).collect();
        assert!(OWN_NEVER_MERGE.iter().all(|l| lines.contains(l)), "no bot says one of OWN_NEVER_MERGE any more: {lines:?}");
        // …and nothing else in the text the bots get is about merging: it would count as the
        // person's own rule, and the untouched team would never hear of the grant
        for b in &coding.bots {
            let own = format!("{}\n{}", b.persona, b.soul);
            assert_eq!(merge_rule(None, None, &own), MergeRule::ReadyMade("your own instructions"), "{}'s text in the Coding pack", b.name);
        }
        let discovered = crate::teams::discover::team_instructions(Some("Rust"));
        for team in [&coding.instructions, &discovered] {
            assert_eq!(merge_rule(Some(team), None, ""), MergeRule::ReadyMade("the team's instructions"), "{team}");
        }
    }

    /// The person's own merge rules, each made from a ready-made `line`: replaced, added to,
    /// shortened, and followed by a rule on the next line, with and without the word "merge".
    fn their_rules(line: &str) -> Vec<String> {
        vec![
            "Never merge. I merge every pull request myself, also when Always allow is on.".into(),
            format!("{line} This holds even with Always allow."),
            "Never merge. The person merges.".into(),
            format!("{line}\nNever merge on your own: I merge every pull request myself."),
            format!("{line}\nThis holds even with Always allow."),
            "Always ask me before you merge a pull request.".into(),
            format!("{line}\nWhen a pull request is ready, leave it unmerged and tell me."),
        ]
    }

    /// own-never-merge-yields: a merge rule of the person's own, in the bot's text, the team's or the
    /// channel's, leaves a step exactly as it is without the grant, whatever ready-made line stands
    /// in another place. A ready-made line pasted into a channel is the person's too.
    #[test]
    fn a_merge_rule_of_the_persons_own_counts_as_no_grant() {
        let coding = crate::teams::templates::get(CODING_TEMPLATE).unwrap();
        let sp = methods::get("superpowers").unwrap();
        let same_in = |team: Option<&str>, channel: Option<&str>, own: &str| {
            assert_eq!(merge_rule(team, channel, own), MergeRule::Theirs, "{team:?} / {channel:?} / {own}");
            for (m, id) in [(kwant(), "plan"), (kwant(), "build"), (sp, "finish")] {
                let step = |merge_ok: bool| step_block(m, id, "Lead", team, channel, own, false, None, false, merge_ok).unwrap();
                assert_eq!(step(true), step(false), "{id}: {team:?} / {channel:?} / {own}");
                assert!(!step(true).contains("merge without asking"), "{id}: {team:?} / {channel:?} / {own}");
                assert!(id == "plan" || step(true).contains("Never merge"), "the step's own line, {id}: {team:?} / {channel:?} / {own}");
            }
        };
        let same = |team: Option<&str>, own: &str| same_in(team, None, own);
        for b in &coding.bots {
            let line = b.persona.lines().find(|l| OWN_NEVER_MERGE.contains(l)).unwrap();
            for theirs in their_rules(line) {
                let own = b.persona.replace(line, &theirs);
                same(None, &own);
                same(Some(&coding.instructions), &own);
            }
        }
        let line = format!("- {NEVER_MERGE}");
        for theirs in their_rules(&line) {
            let team = coding.instructions.replace(&line, &theirs);
            same(Some(&team), "");
            for b in &coding.bots {
                same(Some(&team), &b.persona);
            }
        }
        for theirs in their_rules(&line).iter().chain([&line]) {
            let channel = format!("English only.\n{theirs}");
            same_in(None, Some(&channel), "");
            same_in(Some(&coding.instructions), Some(&channel), &coding.bots[0].persona);
        }
    }

    /// A channel text without a merge rule changes nothing.
    #[test]
    fn a_channel_text_about_other_things_is_no_merge_rule() {
        let coding = crate::teams::templates::get(CODING_TEMPLATE).unwrap();
        let (team, own) = (Some(coding.instructions.as_str()), coding.bots[0].persona.as_str());
        for text in ["English only.", "In an emergency, call me."] {
            assert_eq!(merge_rule(None, Some(text), ""), MergeRule::Silent, "{text}");
            assert_eq!(merge_rule(team, Some(text), own), merge_rule(team, None, own), "{text}");
            let step = |channel: Option<&str>| step_block(kwant(), "build", "Lead", team, channel, own, false, None, false, true).unwrap();
            assert_eq!(step(Some(text)), step(None), "{text}");
            assert!(step(Some(text)).contains(&merge_ok_over("the team's and your own instructions")), "{text}");
        }
    }

    /// The untouched ready-made lines are still overruled, and the words name only the place that
    /// has one.
    #[test]
    fn a_ready_made_never_merge_line_is_overruled_where_it_stands() {
        let step = |team: Option<&str>, own: &str, merge_ok: bool| step_block(kwant(), "plan", "Lead", team, None, own, false, None, false, merge_ok).unwrap();
        let (now, before_0_9_40) = (format!("How we work\n- {NEVER_MERGE}\n- Be kind."), format!("- {}", OWN_NEVER_MERGE[0]));
        for line in OWN_NEVER_MERGE {
            let own = format!("You are Backend, the backend engineer.\r\n  {line}\r\nNever touch production data.");
            assert!(step(None, &own, true).contains(&merge_ok_over("your own instructions")), "{line}");
            assert_eq!(step(None, &own, false), step(None, "", false), "no grant, so nothing about it: {line}");
            assert!(step(Some(&now), &own, true).contains(&merge_ok_over("the team's and your own instructions")), "{line}");
        }
        for team in [now.as_str(), before_0_9_40.as_str(), NEVER_MERGE] {
            assert!(step(Some(team), "You build things.", true).contains(&merge_ok_over("the team's instructions")), "{team}");
        }
        // No rule at all: the step's own swapped words, and the sentence for what the search misses
        let plain = step(None, "You build things.", true);
        assert!(!plain.contains("ready-made") && plain.ends_with(OTHER_MERGE_RULE_WINS), "{plain}");
    }

    /// Which lines are about merging: a word with "merg" anywhere in it, but not "emergency",
    /// "emerging" or "submerged".
    #[test]
    fn a_line_about_merging_has_a_word_with_merg_in_it() {
        for yes in [
            "MERGE nothing",
            "I do the merging.",
            "Niemals mergen.",
            "No auto-merge",
            "Never automerge",
            "(merged by me)",
            "Leave it unmerged and tell me.",
            "Stop at the premerge check.",
            "Even in an emergency, don't merge.",
            "Not even with \"Always allow\".",
        ] {
            assert!(about_merging(yes), "{yes}");
            assert_eq!(merge_rule(None, None, yes), MergeRule::Theirs, "{yes}");
            assert_eq!(merge_rule(Some(yes), None, ""), MergeRule::Theirs, "{yes}");
            assert_eq!(merge_rule(None, Some(yes), ""), MergeRule::Theirs, "{yes}");
        }
        for no in [
            "",
            "In an emergency, call me.",
            "Emergencies and emerging risks first.",
            "Watch for re-emerging bugs.",
            "The submerged pump",
            "Always ask before you deploy.",
        ] {
            assert!(!about_merging(no), "{no}");
            assert_eq!(merge_rule(Some(no), Some(no), no), MergeRule::Silent, "{no}");
        }
    }

    /// The sentence for the rules the search can't see names every place a bot reads one in.
    #[test]
    fn the_other_rule_sentence_covers_the_bot_the_team_and_the_channel() {
        assert_eq!(
            OTHER_MERGE_RULE_WINS,
            "If your own, the team's or the channel's instructions have any other rule about merging, or about leaving pull requests \
             open, in any language, that rule wins: follow it."
        );
    }

    /// The Coding pack's rule, appended on every step: with merge_ok it drops merging and pushing
    /// to main and keeps force-push, deleting branches and tagging a release; kwant default's Build
    /// line too. Without it both are unchanged.
    #[test]
    fn the_coding_pack_rule_with_merge_ok_keeps_force_push_delete_and_tag() {
        for step in ["plan", "build"] {
            let ok = step_block(kwant(), step, "Lead", None, None, "", false, None, false, true).unwrap();
            assert!(!ok.contains("Never merge"), "{step}: {ok}");
            assert!(ok.contains(&format!("- {MERGE_OK}")), "{step}: {ok}");
            assert!(ok.contains("Never force-push, delete branches or tag a release."), "{step}: {ok}");
            let not = step_block(kwant(), step, "Lead", None, None, "", false, None, false, false).unwrap();
            assert!(not.contains(&format!("- {NEVER_MERGE}")), "{step}: {not}");
            assert!(!not.contains("merge without asking"), "{step}: {not}");
        }
        let build = step_block(kwant(), "build", "Developer", None, None, "", true, None, false, true).unwrap();
        assert!(build.matches(MERGE_OK).count() == 2, "the step's own line and the pack's rule: {build}");
        // A team whose pinned instructions carry the rule hears the newer word on the step
        let coding = crate::teams::templates::get(CODING_TEMPLATE).unwrap();
        let pinned = step_block(kwant(), "plan", "Lead", Some(&coding.instructions), None, "", false, None, false, true).unwrap();
        assert!(pinned.contains(&merge_ok_over("the team's instructions")), "{pinned}");
        let pinned = step_block(kwant(), "plan", "Lead", Some(&coding.instructions), None, "", false, None, false, false).unwrap();
        assert!(!pinned.contains("since said to merge without asking"), "{pinned}");
    }

    /// Dec 18 07:43:32: "always merge your code" opened a Superpowers change whose Plan asked
    /// "Which feature should the plan cover?". A standing rule isn't a change; a real request
    /// with "always" or "merge" in it still is.
    #[test]
    fn a_standing_rule_is_not_a_change_but_a_request_still_is() {
        use crate::router::delivery::{keyword_plan, Deliverable};
        for rule in [
            "always merge your code",
            "always merge MRs!",
            "always merge your MRs!",
            "from now on squash-merge",
            "@StudioLead always merge your code",
            "Please always merge your PRs once checks pass. Thanks!",
            "never push to main without tests",
            "don't ever force-push",
            "ok, from now on merge everything yourself",
            "remember to always merge your code",
            "Always squash and merge",
            "never commit directly to main",
            "you should always merge",
            "always run the tests and push the branch",
            "ALWAYS MERGE YOUR MRS",
        ] {
            assert!(standing_rule(rule), "{rule}");
        }
        for request in [
            // a one-off request to land work is no rule (landing_request reads it)
            "merge everythgin to main",
            "fix the merge button",
            "fix the login, it always fails",
            "the export always fails, fix it",
            "always merge your code and fix the login button",
            "always merge your code. Also add a search page",
            "never mind",
            "add a search page",
            // Rigel's probes on #2368: rules about the product are requests
            "whenever a user signs up, add them to the mailing list",
            "every time the user saves, update the preview",
            "always make the sidebar collapsed by default",
            "never delete drafts when the user logs out",
            "from now on, make the header blue",
            "in the future add dark mode",
            "always set the page title to the song name",
            "never show the price on the page, remove it",
            "never show the price on the page",
            "always merge your code and fix login",
            "always merge your code, now fix the login button",
            "always merge your code - fix the login button too",
            "always merge your code and then update the changelog page",
            "never mind, add a search page",
        ] {
            assert!(!standing_rule(request), "{request}");
        }
        // What the old reading said: these were changes, so the rule check is what stops them.
        // landing-request-no-change: "merge everythgin to main" now starts none either (Ada
        // reversed #2368's call); landing_request stops it.
        for (text, change) in [("always merge your code", true), ("merge everythgin to main", true), ("fix the merge button", true)] {
            assert_eq!(keyword_plan(text, &[]).kind == Deliverable::Change, change, "{text}");
        }
        assert!(landing_request("merge everythgin to main") && !landing_request("fix the merge button"));
    }

    /// landing-request-no-change: Dec 18 23:43 "push everything to main" (and Dec 16/17 "merge
    /// everythgin to main") opened a change with no change open. A request to land work already done
    /// is not a change; one that names something to build, or is unclear, still is.
    #[test]
    fn a_request_to_land_done_work_is_not_a_change_but_building_still_is() {
        use crate::router::delivery::{keyword_plan, Deliverable};
        for land in [
            "push everything to main",
            "merge everythgin to main",
            "push it",
            "ship it to main",
            "merge all PRs",
            "commit and push everything",
            "Push everything to main!",
            "@StudioLead push everything to main",
            "please merge the PR",
            "can you push the changes to master?",
            "ok, now push everything to GitHub. Thanks!",
            "squash and merge it",
            "go ahead and merge the open PRs",
            "push the branch",
            "land it",
            "merge everything into main",
            "PUSH EVERYTHING TO MAIN",
            // Rigel's N1: praise or sign-off before the request
            "great work! push everything to main",
            "lgtm, ship it",
            "Looks good. Merge it.",
        ] {
            assert!(landing_request(land), "{land}");
            assert!(!standing_rule(land), "a one-off, no rule: {land}");
        }
        for change in [
            "fix the merge button",
            "add a push button",
            "add a push notification",
            "merge the two settings pages into one",
            "ship the layers editor",
            "push notifications to all users",
            "push everything to main and fix the login",
            "push everything to main. Also add a search page",
            "merge it, then update the changelog page",
            "deploy everything to production",
            "push to production",
            "remove the push button",
            "merge failed, push it again",
            "don't push to main",
            "did you push everything to main?",
            "always merge your code",
            "make the merge button blue",
            "push the new pricing page live",
            "",
            "thanks!",
            // Rigel's D2: a short word one edit off an allowed one is a thing to build
            "ship the light theme",
            "ship the render",
            "ship the dark theme",
            "great, now add a search page",
        ] {
            assert!(!landing_request(change), "{change}");
        }
        // These read as changes to the keyword plan; landing_request is what keeps them out of the steps
        for text in ["push everything to main", "merge all PRs", "fix the merge button"] {
            assert_eq!(keyword_plan(text, &[]).kind, Deliverable::Change, "{text}");
        }
        // A typo of a word it allows, never of a change verb
        assert!(is_or_typo_of("everythgin", "everything") && is_or_typo_of("everythin", "everything"));
        assert!(!landing_request("push and remove everything"));
        assert!(!is_or_typo_of("it", "is") && !is_or_typo_of("pages", "main"));
        assert!(!is_or_typo_of("theme", "these") && !is_or_typo_of("light", "right") && !is_or_typo_of("render", "remote"));
    }

    /// landing-open-the-pr (Rigel's N3 in landing-request-no-change/qa.md): "commit the changes and
    /// open the PR" read as a landing request ("open" is allowed for "merge all open PRs"), so the
    /// bot was told there was no new PR to open and pushed only. "open" as a verb asks for new work.
    #[test]
    fn asking_to_open_a_pr_is_no_landing_request() {
        use crate::router::delivery::{keyword_plan, Deliverable};
        for change in [
            "commit the changes and open the PR",
            "push it and open the PR",
            "merge it then open a pull request",
            "open the PR",
            "commit and open PR",
            "push the branch and open PRs",
            "Commit everything, then open the PR.",
            "open the PR and push it",
            "push it to open a PR",
        ] {
            assert!(!landing_request(change), "{change}");
            if change != "open the PR" {
                assert_eq!(keyword_plan(change, &[]).kind, Deliverable::Change, "{change}");
            }
        }
        // "open" naming the PRs to land stays a landing request
        for land in ["merge all open PRs", "go ahead and merge the open PRs", "merge my open PRs", "merge open PRs"] {
            assert!(landing_request(land), "{land}");
        }
    }
}
