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
//!   when a bot that wears a later step starts work on it through the usual hand-off (a step with
//!   none), or when its bot's reply ends with `Done:`. The last step asks for proof (test output, a
//!   screenshot or a file) and [`proof`] reads it.
//! - **No new stops.** The team's `stop_mode` is recorded and not acted on: every gate is "the lead
//!   decides" (df3b adds the person's gates). Nothing here holds or starts a turn; a step without
//!   its file or proof when the chain ends is "waiting", which only shows.
//! - **Can't run it.** A Framework this build doesn't have, or one that isn't available, runs kwant
//!   default for that change, with a one-line reason on the change.
//! - **Pack rules stay.** The Coding pack's "Never without you" lines are in every step's prompt:
//!   the team's pinned instructions carry them, and a step block adds any line they lack.
//!
//! `GET /api/teams/:id/changes` ([`list`]) lists a team's changes for the person.

use super::routes::TurnScope;
use super::AppState;
use crate::db::framework_changes::{Change, NewChange, StepState};
use crate::db::models::{Kwant, Message, Team};
use crate::teams::methods::{self, Hat, Method, Stage, DEFAULT_ID};
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::Serialize;
use serde_json::json;
use std::path::{Path as FsPath, PathBuf};
use std::sync::OnceLock;

/// Said to a bot's turn token on the list (the auth layer refuses it first, in the same words).
pub const LIST_REFUSAL: &str = "only the person reads a team's changes";
/// An open change nobody moved for this long is ended when the person asks for something new.
pub const STALE_HOURS: i64 = 24;
/// Hand-offs followed back to the team chat at most (a hand-off's own hand-off, …).
const MAX_HOPS: usize = 6;
/// Characters of the person's message a change's title keeps.
const TITLE_CHARS: usize = 80;
/// Changes the list returns at most.
const LIST_LIMIT: i64 = 50;
/// The template a team made from the Coding pack records.
const CODING_TEMPLATE: &str = "coding";

/// One change's read-modify-write at a time: a lead's turn and its hand-offs can end together.
static LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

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

/// kwant default's plan step 5 ends with this approval line (packs/methods/kwant/stages/plan.md).
pub const WAIT_FOR_OK: &str = "For anything bigger, wait for the person's OK.";
/// What a step prompt says instead while no gate exists (df3a): no new stop for a coding lead.
pub const HAND_ON: &str = "For anything bigger, post the plan, then hand each step on.";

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

/// The steps a change walks, the first one "now".
fn first_steps(method: &Method) -> Vec<StepState> {
    method
        .tracks
        .all
        .iter()
        .enumerate()
        .filter_map(|(i, id)| {
            let s = stage(method, id)?;
            Some(StepState { id: s.id.clone(), status: if i == 0 { "now" } else { "upcoming" }.into(), file_path: s.artifact_path.clone() })
        })
        .collect()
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
pub fn step_block(method: &Method, step_id: &str, hat_label: &str, instructions: Option<&str>, last: bool, fallback: Option<&str>) -> Option<String> {
    // No surprise stops: df3a never waits on the person, so the plan's approval line becomes a
    // hand-on line here. The Framework's own text keeps it; df3b brings the gate back with stop_mode.
    let mut block = super::frameworks::stage_block(&method.id, step_id, hat_label)?.replace(WAIT_FOR_OK, HAND_ON);
    if let Some(why) = fallback {
        block.push_str(&format!("\n\n({why})"));
    }
    let missing = missing_rules(instructions);
    if !missing.is_empty() {
        block.push_str("\n\nOn every step, never without the person:\n");
        block.push_str(&missing.join("\n"));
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

/// Step `idx` is done; the next upcoming one is now.
fn complete(c: &mut Change, idx: usize) {
    c.steps[idx].status = "done".into();
    if let Some(next) = c.steps.get_mut(idx + 1).filter(|s| s.status == "upcoming") {
        next.status = "now".into();
    }
}

/// A bot wearing step `later` started on it: the current step is done, the ones between skipped.
fn advance_to(c: &mut Change, now: usize, later: usize) {
    c.steps[now].status = "done".into();
    for s in &mut c.steps[now + 1..later] {
        if s.status == "upcoming" {
            s.status = "skipped".into();
        }
    }
    c.steps[later].status = "now".into();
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
/// now exists. Whether anything moved.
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
        complete(c, now);
        moved = true;
    }
    moved
}

fn stale(c: &Change) -> bool {
    chrono::Utc::now() - c.updated_at > chrono::Duration::hours(STALE_HOURS)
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
    let state = &scope.state;
    let team_id = scope.team_keys.as_ref().map(|(id, _)| id.clone())?;
    let team = state.db.get_team(&team_id).await.ok().flatten()?;
    let setting = state.db.team_framework(&team.id).await.ok().flatten().unwrap_or_default();
    let template = state.db.team_creation_for_team(&team.id).await.ok().flatten().and_then(|c| c.template_id);
    if !takes_part(&setting.framework_id, template.as_deref(), team.instructions.as_deref()) {
        return None;
    }
    let context_id = root_channel(state, scope.channel_id.as_deref(), scope.thread_id.as_deref()).await?;
    let ids = member_ids(&team);
    let members = state.db.bot_titles(&ids).await.unwrap_or_default();
    Some(TeamTurn { team, framework_id: setting.framework_id, stop_mode: setting.stop_mode, context_id, members })
}

fn hats_of(method: &Method, c: &Change, members: &[(String, String)]) -> Vec<Hat> {
    methods::hats(method, &c.lead_bot_id, members).0
}

async fn save(state: &AppState, c: &mut Change) {
    c.updated_at = chrono::Utc::now();
    if c.closed_at.is_none() && c.finished() {
        c.closed_at = Some(c.updated_at);
    }
    if let Err(e) = state.db.update_framework_change(c).await {
        tracing::warn!(change = %c.change_id, "couldn't save a change's steps: {e}");
    }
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
    // Only the person's own message in the team chat starts a change
    let person = person.filter(|_| scope.channel_id.is_some() && scope.delegation_depth == 0);
    if let Some(msg) = person {
        if let Some(mut old) = open.take_if(|c| stale(c) && asks_change) {
            end(&mut old, false);
            save(state, &mut old).await;
        }
        if open.is_none() && asks_change {
            let (method, fallback_reason) = resolve(&tt.framework_id);
            let new = NewChange {
                team_id: tt.team.id.clone(),
                lead_bot_id: tt.team.lead_kwant_id.clone(),
                context_id: tt.context_id.clone(),
                message_id: Some(msg.id.clone()),
                title: title_of(&msg.text),
                framework_id: method.id.clone(),
                stop_mode: tt.stop_mode.clone(),
                path: "all".into(),
                fallback_reason,
                steps: first_steps(method),
            };
            open = state.db.create_framework_change(&new).await.ok();
        }
    }
    let Some(mut c) = open else {
        return String::new();
    };
    let (method, _) = resolve(&c.framework_id);
    let hats = hats_of(method, &c, &tt.members);
    let mut moved = refresh(&mut c, method, folder).await;
    // A bot that wears a later step starts work on it (a hand-off, or the person asking it): the
    // steps before it are done, as long as none of them still has a file to make
    if let Some(now) = c.now_index() {
        if !wears(method, &hats, &kwant.id, &c.steps[now].id) {
            let later = (now + 1..c.steps.len()).find(|&i| c.steps[i].status == "upcoming" && wears(method, &hats, &kwant.id, &c.steps[i].id));
            if let Some(later) = later {
                let free = (now..later).all(|i| stage(method, &c.steps[i].id).is_none_or(|s| s.artifact_path.is_none()));
                if free {
                    advance_to(&mut c, now, later);
                    moved = true;
                }
            }
        }
    }
    if moved {
        save(state, &mut c).await;
    }
    let Some(now) = c.now_index() else {
        return String::new();
    };
    let step_id = &c.steps[now].id;
    if !wears(method, &hats, &kwant.id, step_id) {
        return String::new();
    }
    let hat = stage(method, step_id).map_or("", |s| role_label(method, &s.role_id));
    let last = now + 1 == c.steps.len();
    let fallback = c.fallback_reason.as_deref().filter(|_| tt.framework_id != DEFAULT_ID);
    step_block(method, step_id, hat, tt.team.instructions.as_deref(), last, fallback).unwrap_or_default()
}

/// After a turn's reply: the current step's bot finished it (`Done:`, or the last step's proof),
/// and the lead's `Done:` in the person's chat ends the change.
pub(super) async fn after_turn(scope: &TurnScope, kwant: &Kwant, reply: &str) {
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
    let mut moved = refresh(&mut c, method, folder).await;
    let done = super::keep_going::done_line(reply).is_some();
    let shown = proof(reply, folder);
    if let Some(now) = c.now_index() {
        let step_id = c.steps[now].id.clone();
        let last = now + 1 == c.steps.len();
        if wears(method, &hats, &kwant.id, &step_id) {
            if last {
                if shown.tests_passed.is_some() {
                    c.tests_passed = shown.tests_passed;
                    moved = true;
                }
                if (shown.found && shown.tests_passed != Some(false)) || done {
                    let ok = shown.found && shown.tests_passed != Some(false);
                    c.steps[now].status = if ok { "done" } else { "waiting" }.into();
                    moved = true;
                }
            } else if done && stage(method, &step_id).is_some_and(|s| s.artifact_path.is_none()) {
                complete(&mut c, now);
                moved = true;
            }
        }
    }
    // The lead's `Done:` in the person's chat ends its request: what is still open ends with it
    if done && scope.delegation_depth == 0 && kwant.id == c.lead_bot_id && !c.finished() {
        let ok_now = match c.now_index() {
            Some(now) => {
                let last = now + 1 == c.steps.len();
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
        end(&mut c, ok_now);
        moved = true;
    }
    if moved {
        save(state, &mut c).await;
    }
}

// ── GET /api/teams/:id/changes ──────────────────────────────────────────────────────────────

#[derive(Debug, Serialize)]
pub struct StepView {
    pub id: String,
    pub label: String,
    /// "done", "now", "waiting", "skipped" or "upcoming".
    pub status: String,
    pub file_path: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ChangeView {
    pub change_id: String,
    pub title: String,
    pub team_id: String,
    pub lead_bot_id: String,
    pub branch: Option<String>,
    pub framework_id: String,
    pub path: String,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub pr_number: Option<i64>,
    pub tests_passed: Option<bool>,
    pub steps: Vec<StepView>,
    /// Extra to the brief's shape: why it runs kwant default, when it does.
    pub fallback_reason: Option<String>,
    /// Extra: when the change ended; `null` while it is open.
    pub closed_at: Option<chrono::DateTime<chrono::Utc>>,
}

fn view(c: Change) -> ChangeView {
    let (method, _) = resolve(&c.framework_id);
    let steps = c
        .steps
        .iter()
        .map(|s| StepView {
            id: s.id.clone(),
            label: stage(method, &s.id).map_or_else(|| s.id.clone(), |st| st.label.clone()),
            status: s.status.clone(),
            file_path: s.file_path.clone(),
        })
        .collect();
    ChangeView {
        change_id: c.change_id,
        title: c.title,
        team_id: c.team_id,
        lead_bot_id: c.lead_bot_id,
        branch: c.branch,
        framework_id: c.framework_id,
        path: c.path,
        created_at: c.created_at,
        pr_number: c.pr_number,
        tests_passed: c.tests_passed,
        steps,
        fallback_reason: c.fallback_reason,
        closed_at: c.closed_at,
    }
}

/// `GET /api/teams/:id/changes`: the team's changes, newest first, each with its steps. The
/// person's only. An open change's file steps are checked again first, so a file made since the
/// last turn shows.
pub async fn list(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    if let Err(refused) = super::mcp_suggest::refuse_agent_tokens(&state, &headers, LIST_REFUSAL).await {
        return refused;
    }
    let team = match state.db.get_team(&id).await {
        Ok(Some(t)) => t,
        Ok(None) => return (StatusCode::NOT_FOUND, Json(json!({ "error": "team not found" }))).into_response(),
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    let Ok(changes) = state.db.team_framework_changes(&team.id, LIST_LIMIT).await else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let space = crate::db::spaces::SpaceId::new(&team.space_id);
    let folder: PathBuf = crate::tools::team_workspace_path(
        &crate::db::spaces::space_data_dir(&state.config.data_dir, &space),
        &team.name,
        team.workspace_path.as_deref(),
        team.repo_url.as_deref(),
    );
    let folder = folder.is_dir().then_some(folder);
    let mut out = Vec::with_capacity(changes.len());
    for mut c in changes {
        if c.closed_at.is_none() {
            let _one = LOCK.lock().await;
            let (method, _) = resolve(&c.framework_id);
            if refresh(&mut c, method, folder.as_deref()).await {
                save(&state, &mut c).await;
            }
        }
        out.push(view(c));
    }
    Json(out).into_response()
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
                    let block = step_block(m, &s.id, role_label(m, &s.role_id), p, i + 1 == m.stages.len(), None).unwrap();
                    let prompt = format!("[Team instructions]\n{}\n{block}", p.unwrap_or(""));
                    for rule in pack_rules() {
                        assert!(prompt.contains(rule.as_str()), "{}/{} with {p:?} lost {rule}", m.id, s.id);
                    }
                }
            }
        }
        // A pinned copy isn't repeated
        let block = step_block(kwant(), "plan", "Lead", Some(&coding.instructions), false, None).unwrap();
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
        let (m, why) = resolve("superpowers");
        assert_eq!(m.id, "kwant");
        assert!(why.as_deref().is_some_and(|w| w.contains("isn't available yet") && !w.contains('\n')), "{why:?}");
        let (m, why) = resolve("no-such-thing");
        assert_eq!(m.id, "kwant");
        assert!(why.as_deref().is_some_and(|w| w.contains("no-such-thing")), "{why:?}");
    }

    #[test]
    fn kwant_default_starts_on_plan_then_build() {
        let steps = first_steps(kwant());
        let got: Vec<(&str, &str)> = steps.iter().map(|s| (s.id.as_str(), s.status.as_str())).collect();
        assert_eq!(got, [("plan", "now"), ("build", "upcoming")]);
    }

    #[test]
    fn the_last_step_asks_for_proof_and_the_plan_doesnt() {
        let plan = step_block(kwant(), "plan", "Lead", None, false, None).unwrap();
        let build = step_block(kwant(), "build", "Developer", None, true, None).unwrap();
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

    /// QA F1: a coding lead's Plan prompt on kwant default adds no stop; df2's text keeps its line.
    #[test]
    fn the_plan_prompt_never_waits_for_the_persons_ok() {
        let coding = crate::teams::templates::get("coding").expect("the coding template");
        for instructions in [None, Some(coding.instructions.as_str())] {
            let block = step_block(kwant(), "plan", "Lead", instructions, false, None).unwrap();
            assert!(!block.contains("wait for the person's OK"), "{block}");
            assert!(block.contains(HAND_ON), "{block}");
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
            fallback_reason: None,
            steps: statuses.iter().enumerate().map(|(i, s)| StepState { id: format!("s{i}"), status: (*s).into(), file_path: None }).collect(),
            branch: None,
            pr_number: None,
            tests_passed: None,
            closed_at: None,
            created_at: now,
            updated_at: now,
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
        let mut c = change(&["now", "upcoming", "upcoming"]);
        advance_to(&mut c, 0, 2);
        assert_eq!(statuses(&c), ["done", "skipped", "now"]);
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
}
