//! 0.9.0 V1 Review inbox: `GET /api/inbox` joins what `GET /api/away` lists (questions,
//! approvals, delegations, routine runs) with the tasks waiting in review, in one sorted queue
//! with Mira's groups (release-090/designs/v1-review-inbox.md, ENG) and Ada's D1-D5.
//!
//! The server decides what is safe to approve: `one_tap`, `batchable` and `rollback_ok` are
//! computed here, never in the client. Nothing held is ever one tap or batchable, a `needs_you`
//! never batches, and a verdict of `none` gets neither.
//!
//! Until Juno's verifier (V2/V3, branch juno-090-verifier) lands, review items use Mira's
//! fallbacks: verdict `none` with "{passed} of {total} required checks passed.", round 1 of
//! [`MAX_ROUNDS`] (no Round chip), acceptance lines as `not_checked`, `couldnt_verify` empty, and
//! the last send-back's note with the bot's summary as `previous_round` (no flips, no diff).
//! [`verdict_of`] already maps Juno's serialized `TaskVerdict` (D1) for when it does.
//!
//! "What done looks like" ([`criteria_of`]) reads the task's V3 contract when it has one: each
//! criterion with the status this round's verdict froze for it (`criteria_status`, §9.4), or its
//! live status without a verdict, then one row per must_not_change entry from `scope_status`.
//! Acceptance lines as `not_checked` are only the fallback for a task with no stored contract.
//!
//! `POST /api/away/seen` only moves the marker: every item carries `unread` (newer than the
//! marker). Since 0.9.5 B, finished and failed items stay listed for 7 days whether seen or not;
//! review items stay until they are approved, sent back or rolled back. Done items (finished,
//! failed, to review) and team jobs carry the answer, the trail and the why
//! ([`super::inbox_done`]).
//!
//! needs-you-one-count (the badge said 99+ while the page listed 2):
//! - R1: `counts.needs_you` is the page's Needs you: the Waiting on you and Failed or stuck rows,
//!   the review rows listed (the last [`REVIEW_RECENT_DAYS`] days), the Low-risk card as one row,
//!   open questions past the list's cap, and the pre-push cards that need the person
//!   ([`needs_you`], Mira's decision A for 0.12.6). `counts.badge` equals it, so every client
//!   shows the same number. Seen or unseen doesn't change it; older reviews never count.
//! - R3: review items are listed for [`REVIEW_RECENT_DAYS`] days after they moved to review.
//!   Older ones still To review are counted in `counts.to_review_older` and listed only with
//!   `?older=1` (each with `older: true`); an older one that waits on the person stays listed.
//!   Nothing is approved, sent back or deleted.
//! - R4: a failed hand-off that was dealt with later moves to Finished with `worked_later`
//!   ([`worked_later_any_run`], [`crate::db::Database::later_finish`]).
//!
//! needs-you-fyi-leaves (Oleks, Dec 12: "auto expire ones that just informative"): a review item
//! with nothing to decide ([`fyi`]: a worked-ahead result, a routine's result with "No required
//! checks yet.") carries `fyi: true` and stays in Needs you for [`FYI_HOURS`] hours after it moved
//! to review (`fyi_until`). Then it is listed in Finished for Done's 7 days, never in the Low-
//! risk card or with Approve, and it stops counting in `needs_you`, `badge` and `to_review_older`.
//! The task's state doesn't change: nothing is approved, sent back, rolled back or deleted.

use super::inbox_done;
use super::away::{self, item, last_seen, rfc3339, waiting_approvals, MAX_ITEMS, STUCK_AFTER_MINUTES};
use super::missions::contract::{self, Contract};
use super::spaces::Scope;
use super::AppState;
use crate::db::checkpoints::Checkpoint;
use crate::db::dev_mode::DevCardRow;
use crate::db::dev_prepush::PrepushRow;
use crate::db::missions::{Evidence, OpenCard, OutcomeCheck, Task, TaskEvent};
use crate::db::spaces::SpaceId;
use crate::db::verifier::TaskVerdict;
use crate::db::DbError;
use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use chrono::{DateTime, Duration, Utc};
use serde_json::{json, Value};
use std::cmp::Ordering;

/// Rounds a task gets before it comes back to the person whatever the verdict (Juno §4).
pub const MAX_ROUNDS: i64 = 2;
/// Send-backs after which the item asks how to go on (Mira §6) and waits on the person.
pub const SEND_BACKS_TO_ASK: i64 = 3;
/// The Low-risk card appears only when this many items qualify (Mira §5).
pub const BATCH_MIN: usize = 2;
/// Most review tasks read per call.
const MAX_REVIEW: i64 = 100;
/// needs-you-fyi-leaves: most older review tasks read per call to tell [`fyi`] ones from the
/// rest, so they don't count in `to_review_older`. Only older ones past this are counted unchecked.
const MAX_OLDER_SCAN: i64 = 1000;
/// needs-you-one-count R3: review items are listed this many days after they moved to review.
pub const REVIEW_RECENT_DAYS: i64 = 14;
/// needs-you-fyi-leaves: hours an [`fyi`] review item stays in Needs you after it moved to review.
pub const FYI_HOURS: i64 = 24;
/// The newest pre-push cards read for the ones that need the person.
const PREPUSH_READ: i64 = 50;
/// Lines of a check's output shown as its tail.
const TAIL_LINES: usize = 12;
const TAIL_CHARS: usize = 1200;
const ARGS_CHARS: usize = 2000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    WaitingOnYou = 1,
    FailedOrStuck = 2,
    ToReview = 3,
    Finished = 4,
}

impl Group {
    pub fn key(self) -> &'static str {
        match self {
            Group::WaitingOnYou => "waiting_on_you",
            Group::FailedOrStuck => "failed_or_stuck",
            Group::ToReview => "to_review",
            Group::Finished => "finished",
        }
    }
    fn of_key(key: &str) -> Group {
        match key {
            "waiting_on_you" => Group::WaitingOnYou,
            "failed_or_stuck" => Group::FailedOrStuck,
            "to_review" => Group::ToReview,
            _ => Group::Finished,
        }
    }
}

/// What the rules of Mira §5 and the grouping need to know about one review item.
#[derive(Debug, Clone, Default)]
pub struct ReviewFacts {
    /// `pass`, `fail`, `needs_you` or `none`.
    pub result: String,
    pub confidence: Option<String>,
    pub risk: Option<String>,
    pub round_n: i64,
    pub round_max: i64,
    /// Times the person sent it back.
    pub send_backs: i64,
    /// `stale` or `approve_error` is set.
    pub approve_failed: bool,
    pub couldnt_verify: usize,
    /// Any held action still waits for Deny / Allow once.
    pub held_pending: bool,
    /// Every required check that counts passed (`checks_summary.status == passed`).
    pub required_passed: bool,
    /// Checks that leave something to settle ([`checks_to_settle`]).
    pub checks_to_settle: usize,
    /// The task's evidence links a pull request ([`task_pr`]).
    pub pr: bool,
}

/// Mira's grouping: needs_you, a fail in the last round and the 3rd send-back wait on the person;
/// a failed approve is failed or stuck; pass or none is to review; a fail before the last round
/// isn't listed (the bot is on its next round).
pub fn group_of(f: &ReviewFacts) -> Option<Group> {
    if f.result == "needs_you" || f.send_backs >= SEND_BACKS_TO_ASK {
        return Some(Group::WaitingOnYou);
    }
    if f.result == "fail" && f.round_n >= f.round_max {
        return Some(Group::WaitingOnYou);
    }
    if f.approve_failed {
        return Some(Group::FailedOrStuck);
    }
    match f.result.as_str() {
        "fail" => None,
        _ => Some(Group::ToReview),
    }
}

fn high_confidence_pass(f: &ReviewFacts) -> bool {
    f.result == "pass" && f.confidence.as_deref() == Some("high") && f.couldnt_verify == 0 && !f.held_pending
}

/// Inline Approve: Pass, high confidence, nothing it couldn't check, nothing held, risk not high.
pub fn one_tap(f: &ReviewFacts) -> bool {
    high_confidence_pass(f) && f.risk.as_deref() != Some("high")
}

/// Low-risk card: [`one_tap`]'s rules with risk low and every required check passed. A
/// `needs_you` never qualifies (D4): its result isn't `pass`.
pub fn batchable(f: &ReviewFacts) -> bool {
    high_confidence_pass(f) && f.risk.as_deref() == Some("low") && f.required_passed
}

/// needs-you-fyi-leaves: the checks on a task that leave something to settle: any required check
/// (counting or not, whatever its status), any check waiting for the person's approval, and any
/// check that failed or errored, optional ones too.
pub fn checks_to_settle(checks: &[OutcomeCheck]) -> usize {
    checks.iter().filter(|c| c.required || !c.approved || matches!(c.status.as_str(), "failed" | "error")).count()
}

/// needs-you-fyi-leaves: an FYI item, a review with nothing for the person to decide. Its verdict
/// is `pass` or `none` (no question, no fail, so [`group_of`] says To review), no check to settle
/// ([`checks_to_settle`]: the "No required checks yet." case), nothing the verifier couldn't
/// check, no held send or approval, never sent back, no failed approve, risk not high, and no pull
/// request (merging one is a decision). Everything else keeps the To review behaviour.
pub fn fyi(f: &ReviewFacts) -> bool {
    matches!(f.result.as_str(), "pass" | "none")
        && f.checks_to_settle == 0
        && f.couldnt_verify == 0
        && !f.held_pending
        && f.send_backs == 0
        && !f.approve_failed
        && f.risk.as_deref() != Some("high")
        && !f.pr
}

/// When an [`fyi`] item that moved to review at `in_review_since` leaves Needs you.
pub fn fyi_until(in_review_since: DateTime<Utc>) -> DateTime<Utc> {
    in_review_since + Duration::hours(FYI_HOURS)
}

/// Roll back: a before_run checkpoint to go back to, and the work hasn't landed through the Dev
/// desk (a merged PR can't be rolled back from here in 0.9).
pub fn rollback_ok(checkpoints: &[Checkpoint], landed: bool) -> bool {
    !landed && checkpoints.iter().any(|c| c.kind == "before_run" && !c.failed())
}

/// Within to_review: high 0, medium or none 1, low 2; 0 in the other groups.
pub fn risk_rank(group: Group, risk: Option<&str>) -> i64 {
    match (group, risk) {
        (Group::ToReview, Some("high")) => 0,
        (Group::ToReview, Some("low")) => 2,
        (Group::ToReview, _) => 1,
        _ => 0,
    }
}

/// An unread finished item sorts before every read one; `10^13` ms is past the year 2286.
const READ_OFFSET: i64 = 10_000_000_000_000;

/// Groups 1-3: oldest first (`since_ms`). Finished: not read first, then newest, folded into one
/// number so the key stays `[group_rank, risk_rank, age_key, kwant_name, id]` like the fixtures.
pub fn age_key(group: Group, at_ms: i64, unread: bool) -> i64 {
    match group {
        Group::Finished => (if unread { 0 } else { READ_OFFSET }) - at_ms,
        _ => at_ms,
    }
}

pub fn sort_key(group: Group, risk: Option<&str>, at_ms: i64, unread: bool, kwant_name: &str, id: &str) -> Value {
    json!([group as i64, risk_rank(group, risk), age_key(group, at_ms, unread), kwant_name, id])
}

fn cmp_keys(a: &Value, b: &Value) -> Ordering {
    let (Some(a), Some(b)) = (a.as_array(), b.as_array()) else {
        return Ordering::Equal;
    };
    for (x, y) in a.iter().zip(b.iter()) {
        let o = match (x, y) {
            (Value::Number(x), Value::Number(y)) => x.as_i64().unwrap_or(0).cmp(&y.as_i64().unwrap_or(0)),
            (Value::String(x), Value::String(y)) => x.to_lowercase().cmp(&y.to_lowercase()).then_with(|| x.cmp(y)),
            _ => Ordering::Equal,
        };
        if o != Ordering::Equal {
            return o;
        }
    }
    a.len().cmp(&b.len())
}

/// Sorts `items` by their `sort_key`, then takes the batchable ones out as the Low-risk card when
/// at least [`BATCH_MIN`] qualify. Returns (items, batch items).
pub fn sort_and_batch(mut items: Vec<Value>) -> (Vec<Value>, Vec<Value>) {
    items.sort_by(|a, b| cmp_keys(&a["sort_key"], &b["sort_key"]));
    let qualifying = items.iter().filter(|i| i["batchable"] == json!(true)).count();
    if qualifying < BATCH_MIN {
        return (items, Vec::new());
    }
    items.into_iter().partition(|i| i["batchable"] != json!(true))
}

/// needs-you-one-count R1, decision A (Mira, 0.12.6): the one Needs you number
/// (`counts.needs_you`, and `counts.badge` with it) is the rows the Needs you list shows: the
/// Waiting on you and Failed or stuck rows, the review rows listed (moved to review in the last
/// [`REVIEW_RECENT_DAYS`] days, the Low-risk card's items taken out), the Low-risk card as one
/// row when it shows, plus the open questions past the list's cap ([`MAX_ITEMS`]) and the
/// pre-push cards that need the person. Older reviews (`counts.to_review_older`, listed only with
/// `?older=1`) and finished work never count, seen or not; nor do [`fyi`] items once they moved
/// to Finished ([`fyi_leave`]) or were dropped from the older ones ([`split_older`]).
pub fn needs_you(waiting_rows: i64, failed_rows: i64, review_rows: i64, batch_card: bool, unlisted_questions: i64, prepush_needs_you: i64) -> i64 {
    waiting_rows + failed_rows + review_rows + i64::from(batch_card) + unlisted_questions.max(0) + prepush_needs_you
}

/// needs-you-one-count R4: whether any later finish of the same bot answers failed hand-off
/// (`status`, error `text`), not only one in its own thread or its own retried board task. Yes
/// for an interrupted hand-off (a restart cut it off) and for a temporary failure
/// ([`super::missions::autofix::classify`] says `transient`: a busy browser through kwnt's own
/// retries, a timeout, a 5xx), unless the busy step or one before it may have reached outside
/// ([`super::busy_retry::Exit::check_first`]: only the person can check whether it went through).
/// Quota, auth and unknown failures need their own thread or task to finish. So does a hand-off
/// whose Claude, Codex or Grok couldn't be started, though AutoFix waits and retries a board task
/// for it: nothing of it ran, so another job's finish says nothing about this work.
pub fn worked_later_any_run(status: &str, text: &str) -> bool {
    if status == "interrupted" {
        return true;
    }
    super::missions::autofix::classify("turn", "error", text) == "transient"
        && !super::busy_retry::gave_up(text).is_some_and(|exit| exit.check_first())
        && !crate::drivers::cli::ends_with_start_failure(text)
}

/// needs-you-one-count R4: the later finish that answers failed or stuck row `row`, if any. Only a
/// failed or interrupted hand-off can be worked later; anything else is `None` without a lookup.
/// `GET /api/inbox` and `GET /api/away` share it, so both move the same failures.
pub(super) async fn worked_later(db: &crate::db::Database, row: &crate::db::away::AwayRow) -> Result<Option<crate::db::away::LaterFinish>, DbError> {
    if row.kind != "delegation" || !matches!(row.status.as_str(), "failed" | "interrupted") {
        return Ok(None);
    }
    let any_run = worked_later_any_run(&row.status, row.body.as_deref().unwrap_or(""));
    db.later_finish(&row.id, &row.kwant_id, row.thread_id.as_deref(), row.at, any_run).await
}

/// The `worked_later` field of a failed hand-off moved to Finished: when and where it was done.
pub fn worked_later_json(f: &crate::db::away::LaterFinish) -> Value {
    json!({
        "at": rfc3339(f.at),
        "kind": f.kind,
        "id": f.id,
        "title": f.title,
        "link": {"thread_id": f.thread_id, "channel_id": f.channel_id, "direct_kwant_id": f.direct_kwant_id},
    })
}

// ---- D1: Juno's TaskVerdict onto Mira's verdict ----

fn engine_of(model: &str) -> String {
    let m = model.to_ascii_lowercase();
    let e = if m.contains("claude") || m.contains("opus") || m.contains("sonnet") || m.contains("haiku") || m.contains("fable") {
        "Claude"
    } else if m.contains("gpt") || m.contains("codex") || m.starts_with("o3") || m.starts_with("o4") {
        "Codex"
    } else if m.contains("grok") {
        "Grok"
    } else if m.contains("gemini") {
        "Gemini"
    } else {
        model
    };
    e.to_string()
}

/// Mira's `verdict` from Juno's latest `TaskVerdict` as JSON (D1), else `none` with the checks
/// line. `steps_run` counts steps not `skipped`.
pub fn verdict_of(latest: Option<&Value>, checks_line: &str) -> Value {
    let Some(v) = latest.filter(|v| v["verdict"].is_string()) else {
        return json!({
            "id": null, "result": "none", "confidence": null, "line": checks_line,
            "checker": null, "checked_at": null, "steps_run": null, "steps_total": null,
        });
    };
    let steps = v["steps"].as_array();
    let model = v["model"].as_str().unwrap_or("");
    let checker = (!model.is_empty()).then(|| {
        json!({
            "engine": engine_of(model),
            "model": model,
            "tier_note": if v["difference"] == json!("tier") { json!("different_tier") } else { Value::Null },
        })
    });
    let line = v["summary"].as_str().filter(|s| !s.trim().is_empty()).map(away::summarize).unwrap_or_else(|| checks_line.to_string());
    json!({
        "id": v["id"],
        "result": v["verdict"],
        "confidence": v["confidence"],
        "line": line,
        "checker": checker,
        "checked_at": v["created_at"],
        "steps_run": steps.map(|s| s.iter().filter(|x| x["status"] != json!("skipped")).count()),
        "steps_total": steps.map(Vec::len),
    })
}

// ---- Review items ----

/// What a review item is built from; read by [`gather`], turned into JSON by [`review_item`].
pub struct ReviewInput {
    pub task: Task,
    pub kwant_name: String,
    pub project: Option<String>,
    pub in_review_since: DateTime<Utc>,
    pub checks: Vec<OutcomeCheck>,
    pub evidence: Vec<Evidence>,
    pub checkpoints: Vec<Checkpoint>,
    pub events: Vec<TaskEvent>,
    /// The owner's open approvals in the task's chat.
    pub held: Vec<(OpenCard, Option<String>)>,
    /// Dev desk review card for the task's PR, and whether a landed card exists for it.
    pub dev_review: Option<DevCardRow>,
    pub landed: bool,
    /// Juno's latest verdict of this review round as JSON ([`current_verdict`]).
    pub latest: Option<Value>,
    /// The task's stored V3 contract, if it has one.
    pub contract: Option<Contract>,
}

fn acceptance_lines(acceptance: &str) -> Vec<String> {
    acceptance
        .lines()
        .map(|l| l.trim().trim_start_matches(['-', '*', '•', ' ']).trim())
        .map(|l| {
            // "1. text" / "1) text"
            let digits = l.chars().take_while(char::is_ascii_digit).count();
            match (digits, l[digits..].chars().next()) {
                (1..=3, Some('.' | ')')) => l[digits + 1..].trim(),
                _ => l,
            }
        })
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect()
}

/// Mira's `source` for who wrote a criterion (V1 ENG, D1): the person's send-back note is
/// `person_note`; the lead's, the owner's and the acceptance lines are the task's.
fn source_of(by: &str) -> &'static str {
    match by {
        "person" => "person_note",
        _ => "task",
    }
}

/// The first of a criterion's evidence ids that is on the task, as `{kind, ref, label}`.
fn criterion_evidence(ids: &[String], evidence: &[Evidence]) -> Value {
    ids.iter()
        .find_map(|id| evidence.iter().find(|e| &e.id == id))
        .map(|e| json!({"kind": e.kind, "ref": away::mask_words(e.uri.as_deref().unwrap_or(&e.id)), "label": e.label}))
        .unwrap_or(Value::Null)
}

/// "What done looks like" (Mira's `criteria`). With a stored contract: one row per criterion, its
/// status from `latest` (this round's verdict) `criteria_status` so the list agrees with the
/// verdict shown above it, or the contract's live status when there is no verdict (or it froze
/// none); a `met` that is only a claim reads `claim_only`; a criterion the verdict didn't judge is
/// `not_checked`. Then one `must_not_change` row per entry, from the verdict's `scope_status`.
/// Without a contract, the acceptance lines, all `not_checked`.
pub fn criteria_of(contract: Option<&Contract>, acceptance: &str, latest: Option<&Value>, evidence: &[Evidence]) -> Vec<Value> {
    let row = |i: usize, text: &str, status: &str, source: &str, evidence: Value, round: i64| {
        json!({"index": i + 1, "text": text, "status": status, "source": source, "evidence": evidence, "note": null, "round_added": round})
    };
    let Some(c) = contract else {
        return acceptance_lines(acceptance).iter().enumerate().map(|(i, text)| row(i, text, "not_checked", "task", Value::Null, 1)).collect();
    };
    let on_task = contract::on_task(evidence);
    let judged = latest.and_then(|v| v["criteria_status"].as_array()).filter(|a| !a.is_empty());
    let mut out: Vec<Value> = c
        .criteria
        .iter()
        .map(|k| {
            let (status, claim) = match judged {
                Some(list) => match list.iter().find(|s| s["id"].as_str() == Some(k.id.as_str())) {
                    Some(s) => (s["status"].as_str().unwrap_or("not_checked"), s["claim"].as_bool().unwrap_or_else(|| contract::is_claim(k, &on_task))),
                    None => ("not_checked", false),
                },
                None => (k.status.as_str(), contract::is_claim(k, &on_task)),
            };
            let status = match status {
                "met" if claim => "claim_only",
                "met" => "met",
                "not_met" => "not_met",
                _ => "not_checked",
            };
            (k, status)
        })
        .enumerate()
        .map(|(i, (k, status))| row(i, &k.text, status, source_of(&k.by), criterion_evidence(&k.evidence, evidence), k.round_added.max(1)))
        .collect();
    let scope = latest.and_then(|v| v["scope_status"].as_array());
    for m in &c.must_not_change {
        let status = scope
            .and_then(|a| a.iter().find(|s| s["entry"].as_str() == Some(m.as_str())))
            .and_then(|s| s["status"].as_str())
            .filter(|s| matches!(*s, "met" | "not_met"))
            .unwrap_or("not_checked");
        out.push(row(out.len(), m, status, "must_not_change", Value::Null, 1));
    }
    out
}

/// A person's send-backs: review → ready by the person, oldest first.
fn send_backs(events: &[TaskEvent]) -> Vec<&TaskEvent> {
    events
        .iter()
        .filter(|e| e.actor == "person" && e.from_state.as_deref() == Some("review") && e.to_state.as_deref() == Some("ready"))
        .collect()
}

fn tail(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(TAIL_LINES);
    let joined = lines[start..].iter().map(|l| away::mask_words(l)).collect::<Vec<_>>().join("\n");
    let n = joined.chars().count();
    match n > TAIL_CHARS {
        true => format!("…{}", joined.chars().skip(n - TAIL_CHARS + 1).collect::<String>()),
        false => joined,
    }
}

fn check_json(task: &Task, c: &OutcomeCheck) -> Option<Value> {
    let result = match c.status.as_str() {
        "passed" => "pass",
        "failed" | "error" => "fail",
        _ => return None,
    };
    let spec = c.spec_value();
    let command = ["command", "url", "path", "note"].iter().find_map(|k| spec[*k].as_str()).unwrap_or("");
    let owner = task.owner_kwant_id.as_deref().unwrap_or("");
    let ran_by = match c.checked_by.as_deref() {
        Some(by) if !by.is_empty() && by != owner => "checker",
        _ => "author",
    };
    let excerpt = c.output_excerpt.as_deref().unwrap_or("");
    let summary = match excerpt.trim().is_empty() {
        true => format!("{} check {}", c.kind, c.status),
        false => away::summarize(excerpt),
    };
    Some(json!({
        "name": c.kind,
        "command": away::mask_words(command),
        "result": result,
        "summary": summary,
        "ran_by": ran_by,
        "output_tail": tail(excerpt),
    }))
}

/// A GitHub-style PR link: (repo, number).
fn pr_of_url(url: &str) -> Option<(String, u64)> {
    let rest = url.strip_prefix("https://")?;
    let parts: Vec<&str> = rest.split('/').collect();
    match parts.as_slice() {
        [_host, owner, name, "pull" | "pulls" | "merge_requests", n, ..] => Some((format!("{owner}/{name}"), n.parse().ok()?)),
        [_host, owner, name, "-", "merge_requests", n, ..] => Some((format!("{owner}/{name}"), n.parse().ok()?)),
        _ => None,
    }
}

/// The task's PR, from its url evidence; the newest one wins.
pub fn task_pr(evidence: &[Evidence]) -> Option<(String, u64, String)> {
    evidence.iter().rev().filter(|e| e.kind == "url").find_map(|e| {
        let url = e.uri.as_deref()?;
        let (repo, n) = pr_of_url(url)?;
        Some((repo, n, url.to_string()))
    })
}

fn pr_json(pr: Option<&(String, u64, String)>, card: Option<&DevCardRow>) -> Value {
    let facts: Value = card.and_then(|c| serde_json::from_str(&c.facts).ok()).unwrap_or(Value::Null);
    let Some((repo, number, url)) = pr else {
        return Value::Null;
    };
    let files = facts["files"].as_array();
    let sum = |k: &str| files.map(|f| f.iter().filter_map(|x| x[k].as_u64()).sum::<u64>()).unwrap_or(0);
    json!({
        "repo": repo,
        "number": number,
        "url": facts["links"]["pr"].as_str().unwrap_or(url),
        "add": sum("additions"),
        "del": sum("deletions"),
        "files": files.map(Vec::len).unwrap_or(0),
        "ci": facts["ci"].as_str().unwrap_or("none"),
    })
}

fn gate_of(details: &Value, tool_name: &str) -> &'static str {
    if details.get("payment_reason").is_some() {
        return "payment";
    }
    let text = format!("{tool_name} {}", details["arguments"]).to_ascii_lowercase();
    match text.contains("merge") {
        true => "merge",
        false => "approval",
    }
}

fn clip(text: &str, max: usize) -> String {
    match text.chars().count() > max {
        true => format!("{}…", text.chars().take(max - 1).collect::<String>()),
        false => text.to_string(),
    }
}

/// One held action: an approval the task's bot waits on, with the approval card's redaction.
fn held_json(card: &OpenCard, parameters: Option<&str>) -> Value {
    let params = parameters.unwrap_or("");
    let details = away::masked_details(serde_json::from_str(params).unwrap_or(Value::Null));
    let tool = details["tool"].as_str().unwrap_or(&card.text).to_string();
    let args = serde_json::to_string_pretty(&details["arguments"]).unwrap_or_default();
    json!({
        "approval_id": card.id,
        "tool_name": card.text,
        "summary": away::approval_summary(params),
        "args_display": clip(&format!("{tool} {args}"), ARGS_CHARS),
        "gate": gate_of(&details, &card.text),
        "status": "pending",
        "resolved_at": null,
        "result_line": null,
    })
}

/// D7: the verifier's hold (v2-v3-contract §3.4) on a task in review: a required `peer_review`
/// check with `requested_by = "verifier"`, `status = pending` and `spec.verifier = true`, made at
/// or after the task's last move to review. Read from the checks table, so it is the same with or
/// without the verifier's code (#502).
pub fn verifier_hold(checks: &[OutcomeCheck], in_review_since: DateTime<Utc>) -> Option<&OutcomeCheck> {
    checks
        .iter()
        .filter(|c| {
            c.kind == "peer_review"
                && c.required
                && c.requested_by == "verifier"
                && c.status == "pending"
                && c.spec_value()["verifier"] == json!(true)
                && c.created_at >= in_review_since
        })
        .max_by_key(|c| c.created_at)
}

/// D7 "Being checked": the task is in review, the verifier's hold is pending, and no verdict has
/// come in for it (none at all, or only one from before the hold was made: an earlier round's).
pub fn being_checked(task_state: &str, checks: &[OutcomeCheck], in_review_since: DateTime<Utc>, latest: Option<&Value>) -> bool {
    if task_state != "review" {
        return false;
    }
    let Some(hold) = verifier_hold(checks, in_review_since) else { return false };
    let verdict_at = latest
        .filter(|v| v["verdict"].is_string())
        .map(|v| v["created_at"].as_str().and_then(|t| DateTime::parse_from_rfc3339(t).ok()).map(|t| t.with_timezone(&Utc)));
    match verdict_at {
        None => true,
        // A verdict we can't date is taken as this round's
        Some(None) => false,
        Some(Some(at)) => at < hold.created_at,
    }
}

/// While kwant re-checks a task by itself (a stale Approve or Check again found the work changed
/// since the last check, `verifier::recheck`): it is being checked, and the pending hold is a
/// re-check's. The inbox item then carries `rechecking: true`, so the screen can say why.
pub fn rechecking(task_state: &str, checks: &[OutcomeCheck], in_review_since: DateTime<Utc>, latest: Option<&Value>) -> bool {
    being_checked(task_state, checks, in_review_since, latest)
        && verifier_hold(checks, in_review_since).is_some_and(|h| h.spec_value()["recheck"].is_string())
}

/// The task's newest verdict as the JSON [`verdict_of`] and [`review_item`] read (`verdict`,
/// `confidence`, `risk_tier`, `risk_reasons`, `round`, `steps`, `couldnt_verify`, `difference`,
/// `summary`, `created_at`, `id`, `model`), when it belongs to this review round: made since the
/// task's last move to review and not overturned. An earlier round's pass must not offer Approve.
pub fn current_verdict(v: &TaskVerdict, in_review_since: DateTime<Utc>) -> Option<Value> {
    if v.created_at < in_review_since || v.overturned_at.is_some() {
        return None;
    }
    serde_json::to_value(v).ok()
}

/// A watcher's open item (`watch::waiting_items`) or a stopped item (`away::stopped_items`) in
/// Waiting on you, keyed like the away items.
fn watch_item(mut v: Value, last_seen: Option<DateTime<Utc>>) -> Value {
    let at = v["timestamp"].as_str().and_then(|t| DateTime::parse_from_rfc3339(t).ok()).map(|t| t.with_timezone(&Utc));
    let at_ms = at.map(|t| t.timestamp_millis()).unwrap_or(0);
    let unread = match (last_seen, at) {
        (Some(s), Some(a)) => a > s,
        _ => true,
    };
    let name = v["kwant_name"].as_str().unwrap_or("").to_string();
    let id = v["id"].as_str().unwrap_or("").to_string();
    v["group"] = json!(Group::WaitingOnYou.key());
    v["sort_key"] = sort_key(Group::WaitingOnYou, None, at_ms, unread, &name, &id);
    v["unread"] = json!(unread);
    v
}

/// 0.9.5: a connection only the person can fix (`tool_failures::needs_you`) as a Waiting-on-you
/// row, "Gmail needs you to sign in again for Ben" or, for `cause` "reconnect", "Google Calendar
/// needs to be connected again for TechLead"; the row's Reconnect opens Settings › Connections
/// and the row itself opens the chat with the line. Its id is the line's message id.
pub fn connection_item(at: DateTime<Utc>, v: &Value, last_seen: Option<DateTime<Utc>>) -> Value {
    let unread = last_seen.is_none_or(|s| at > s);
    let name = v["kwant_name"].as_str().unwrap_or("").to_string();
    let id = v["message_id"].as_str().unwrap_or("").to_string();
    let title = super::tool_failures::inbox_title(v["connection"].as_str().unwrap_or("A connection"), v["cause"].as_str().unwrap_or(""), &name);
    json!({
        "kind": "connection",
        "id": id,
        "kwant_id": v["kwant_id"],
        "kwant_name": name,
        "title": title,
        "summary": "",
        "status": "open",
        "timestamp": rfc3339(at),
        "link": {"thread_id": v["thread_id"], "channel_id": v["channel_id"], "direct_kwant_id": v["direct_kwant_id"]},
        "connection": v["connection"],
        "cause": v["cause"],
        "fix": v["fix"],
        "group": Group::WaitingOnYou.key(),
        "sort_key": sort_key(Group::WaitingOnYou, None, at.timestamp_millis(), unread, &name, &id),
    })
}

/// party-card-and-results: a Photo Wall's waiting photos (`inbox_pockets::wall_needs_you`) as one
/// Waiting-on-you row; its title and summary come with it.
pub fn wall_item(at: DateTime<Utc>, mut v: Value, last_seen: Option<DateTime<Utc>>) -> Value {
    let unread = last_seen.is_none_or(|s| at > s);
    let name = v["kwant_name"].as_str().unwrap_or("").to_string();
    let id = v["id"].as_str().unwrap_or("").to_string();
    v["status"] = json!("open");
    v["timestamp"] = json!(rfc3339(at));
    v["group"] = json!(Group::WaitingOnYou.key());
    v["sort_key"] = sort_key(Group::WaitingOnYou, None, at.timestamp_millis(), unread, &name, &id);
    v["unread"] = json!(unread);
    v
}

/// pa13a: a front desk guest the bot handed to the person (`desk_turns::needs_you`, as listed on
/// /api/waiting) as a Waiting-on-you row, "Emma needs you" / "Sea-view flat · Guest Guide". Every
/// field of the /api/waiting item stays (the card's Allow row reads them); the Inbox fields are
/// added. Its id is `desk:<code>:<guest>`, the same as the card's, so answering in either place
/// closes both.
pub fn desk_item(at: DateTime<Utc>, mut v: Value, last_seen: Option<DateTime<Utc>>) -> Value {
    let unread = last_seen.is_none_or(|s| at > s);
    let name = v["kwant_name"].as_str().unwrap_or("").to_string();
    let id = v["id"].as_str().unwrap_or("").to_string();
    let title = format!("{} needs you", v["guest_name"].as_str().unwrap_or("A guest"));
    // pa13b: a Booking Desk's item says so
    let kind = if v["mode"] == "booking" { "Booking Desk" } else { "Guest Guide" };
    let summary = match v["pocket_title"].as_str().unwrap_or("") {
        "" => kind.to_string(),
        place => format!("{place} · {kind}"),
    };
    v["title"] = json!(title);
    v["summary"] = json!(summary);
    v["status"] = json!("open");
    v["timestamp"] = json!(rfc3339(at));
    v["link"] = json!({"thread_id": v["thread_id"], "channel_id": v["channel_id"], "direct_kwant_id": v["direct_kwant_id"]});
    v["group"] = json!(Group::WaitingOnYou.key());
    v["sort_key"] = sort_key(Group::WaitingOnYou, None, at.timestamp_millis(), unread, &name, &id);
    v["unread"] = json!(unread);
    v
}

/// This round's "couldn't verify" entries (`what`, `why`) from the verdict ([`current_verdict`]).
fn couldnt_of(latest: Option<&Value>) -> Vec<Value> {
    latest
        .and_then(|v| v["couldnt_verify"].as_array())
        .map(|a| a.iter().filter(|x| x["what"].is_string()).map(|x| json!({"what": x["what"], "why": x["why"].as_str().unwrap_or("")})).collect())
        .unwrap_or_default()
}

/// A review item, and the facts its group and buttons came from; `None` when it isn't listed.
pub fn review_item(r: &ReviewInput, last_seen: Option<DateTime<Utc>>) -> Option<(Value, ReviewFacts)> {
    let t = &r.task;
    let summary = super::missions::checks_summary(t, &r.checks);
    let required: Vec<&OutcomeCheck> = r.checks.iter().filter(|c| c.required && super::missions::counts(t, c)).collect();
    let passed = required.iter().filter(|c| c.status == "passed").count();
    let checks_line = match required.len() {
        0 => "No required checks yet.".to_string(),
        n => format!("{passed} of {n} required checks passed."),
    };
    let verdict = verdict_of(r.latest.as_ref(), &checks_line);
    let latest = r.latest.as_ref();

    // Risk: Juno's risk_tier, else the Dev desk card's
    let card: Value = r.dev_review.as_ref().and_then(|c| c.card.as_deref()).and_then(|c| serde_json::from_str(c).ok()).unwrap_or(Value::Null);
    let (risk, reasons) = match latest.and_then(|v| v["risk_tier"].as_str()) {
        Some(tier) => (Some(tier.to_string()), latest.map(|v| v["risk_reasons"].clone()).unwrap_or(Value::Null)),
        None => (card["risk"]["level"].as_str().map(String::from), card["risk"]["reasons"].clone()),
    };
    let reasons: Vec<String> = reasons.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    let risk = risk.filter(|r| matches!(r.as_str(), "low" | "medium" | "high"));

    let backs = send_backs(&r.events);
    let round_n = latest.and_then(|v| v["round"].as_i64()).unwrap_or(1).max(1);
    let couldnt = couldnt_of(latest);
    let held: Vec<Value> = r.held.iter().map(|(c, p)| held_json(c, p.as_deref())).collect();
    let pr = task_pr(&r.evidence);

    let facts = ReviewFacts {
        result: verdict["result"].as_str().unwrap_or("none").to_string(),
        confidence: verdict["confidence"].as_str().map(String::from),
        risk: risk.clone(),
        round_n,
        round_max: MAX_ROUNDS,
        send_backs: backs.len() as i64,
        approve_failed: false,
        couldnt_verify: couldnt.len(),
        held_pending: !held.is_empty(),
        required_passed: summary["status"] == json!("passed"),
        checks_to_settle: checks_to_settle(&r.checks),
        pr: pr.is_some(),
    };
    let group = group_of(&facts)?;
    let is_fyi = fyi(&facts);

    let criteria = criteria_of(r.contract.as_ref(), &t.acceptance, latest, &r.evidence);
    let count = |s: &str| criteria.iter().filter(|c| c["status"] == json!(s)).count();
    let criteria_summary = json!({
        "met": count("met") + count("claim_only"),
        "total": criteria.len(),
        "not_met": count("not_met"),
        "not_checked": count("not_checked"),
    });

    // Back from a send-back: the person's note and what the bot said when it came back
    let previous_round = backs.last().filter(|b| b.created_at <= r.in_review_since).map(|b| {
        let note = b.detail_value()["reason"].as_str().map(away::mask_words).unwrap_or_default();
        let bot = r
            .events
            .iter()
            .rev()
            .find(|e| e.to_state.as_deref() == Some("review") && e.created_at >= b.created_at)
            .and_then(|e| e.detail_value()["reason"].as_str().map(away::summarize))
            .unwrap_or_default();
        json!({"sent_back_at": rfc3339(b.created_at), "note": note, "flips": [], "diff": {"files": 0, "add": 0, "del": 0}, "bot_summary": bot})
    });

    let screenshots: Vec<Value> = r
        .evidence
        .iter()
        .filter(|e| e.kind == "screenshot")
        .filter_map(|e| e.uri.as_deref().filter(|u| u.starts_with("https://") || u.starts_with("http://")).map(|u| json!({"url": u, "caption": e.label})))
        .collect();

    let at_ms = r.in_review_since.timestamp_millis();
    let link = json!({"thread_id": t.thread_id, "channel_id": t.channel_id, "direct_kwant_id": t.direct_kwant_id});
    let unread = last_seen.is_none_or(|s| r.in_review_since > s);
    let mut item = json!({
        "kind": "review",
        "id": t.id,
        "kwant_id": t.owner_kwant_id.clone().unwrap_or_default(),
        "kwant_name": r.kwant_name,
        "title": t.title,
        "summary": verdict["line"],
        "status": t.state,
        "timestamp": rfc3339(r.in_review_since),
        "link": link,
        "group": group.key(),
        "sort_key": sort_key(group, risk.as_deref(), at_ms, unread, &r.kwant_name, &t.id),
        "task_id": t.id,
        "mission_id": t.mission_id,
        "project": r.project,
        "in_review_since": rfc3339(r.in_review_since),
        "round": {"n": round_n, "max": MAX_ROUNDS},
        "send_backs": backs.len(),
        "verdict": verdict,
        "being_checked": being_checked(&t.state, &r.checks, r.in_review_since, latest),
        "risk": {"level": risk, "reasons": reasons},
        "criteria": criteria,
        "criteria_summary": criteria_summary,
        "couldnt_verify": couldnt,
        "decisions": {"total": 0, "top": []},
        "evidence": {
            "checks": r.checks.iter().filter_map(|c| check_json(t, c)).collect::<Vec<_>>(),
            "screenshots": screenshots,
            "pr": pr_json(pr.as_ref(), r.dev_review.as_ref()),
        },
        "held_actions": held,
        "previous_round": previous_round,
        "stale": null,
        "approve_error": null,
        "one_tap": one_tap(&facts),
        "batchable": batchable(&facts),
        "rollback_ok": rollback_ok(&r.checkpoints, r.landed),
        "fyi": is_fyi,
        "fyi_until": is_fyi.then(|| rfc3339(fyi_until(r.in_review_since))),
    });
    // The verdict on screen judged files that changed since: no inline Approve and not in Approve
    // all until the re-check's own verdict is in (the server would refuse it anyway).
    if rechecking(&t.state, &r.checks, r.in_review_since, latest) {
        item["rechecking"] = json!(true);
        item["one_tap"] = json!(false);
        item["batchable"] = json!(false);
    }
    Some((item, facts))
}

/// An away item in its inbox group: waiting, failed (or stuck) and finished.
fn away_item(row: crate::db::away::AwayRow, group: Group, last_seen: Option<DateTime<Utc>>) -> Value {
    let at = row.at;
    let unread = last_seen.is_none_or(|s| at > s);
    let mut v = item(row);
    let name = v["kwant_name"].as_str().unwrap_or("").to_string();
    let id = v["id"].as_str().unwrap_or("").to_string();
    v["group"] = json!(group.key());
    v["sort_key"] = sort_key(group, None, at.timestamp_millis(), unread, &name, &id);
    v["unread"] = json!(unread);
    v
}

// ---- Reading ----

/// The owner's approvals that wait in the task's chat: its thread, else its channel, else its
/// direct chat. With their stored parameters, for the summary.
async fn held_for(state: &AppState, task: &Task) -> Result<Vec<(OpenCard, Option<String>)>, DbError> {
    let Some(owner) = task.owner_kwant_id.as_deref() else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for card in state.db.open_cards_of(owner).await? {
        if card.kind != "approval" {
            continue;
        }
        let same = match (&task.thread_id, &task.channel_id, &task.direct_kwant_id) {
            (Some(t), _, _) => card.thread_id.as_ref() == Some(t),
            (None, Some(c), _) => card.thread_id.is_none() && card.channel_id.as_ref() == Some(c),
            (None, None, Some(d)) => card.thread_id.is_none() && card.channel_id.is_none() && card.direct_kwant_id.as_ref() == Some(d),
            _ => false,
        };
        if same {
            let params = state.db.get_approval(&card.id).await?.map(|a| a.parameters);
            out.push((card, params));
        }
    }
    Ok(out)
}

fn same_pr(row: &DevCardRow, repo: &str, number: u64, url: &str) -> bool {
    let facts: Value = serde_json::from_str(&row.facts).unwrap_or(Value::Null);
    facts["links"]["pr"].as_str() == Some(url) || (facts["repo"].as_str().is_some_and(|r| r.eq_ignore_ascii_case(repo)) && facts["pr"].as_u64() == Some(number))
}

async fn gather(state: &AppState, space: &SpaceId, tasks: Vec<Task>) -> Result<Vec<ReviewInput>, DbError> {
    if tasks.is_empty() {
        return Ok(Vec::new());
    }
    let reviews = state.db.dev_cards(space.as_str(), "review", None, 100).await?;
    let landed = state.db.dev_cards(space.as_str(), "landed", None, 100).await?;
    let ids: Vec<String> = tasks.iter().map(|t| t.id.clone()).collect();
    let mut verdicts = state.db.latest_verdicts(&ids).await?;
    let mut out = Vec::with_capacity(tasks.len());
    for task in tasks {
        let events = state.db.task_events(&task.id, 500).await?;
        let since = review_since(&task, &events);
        let kwant_name = match task.owner_kwant_id.as_deref() {
            Some(k) => state.db.get_kwant(k).await?.map(|k| k.name),
            None => None,
        }
        .unwrap_or_else(|| "A bot".into());
        let project = match task.mission_id.as_deref() {
            Some(m) => state.db.get_mission(m).await?.map(|m| m.title),
            None => None,
        };
        let evidence = state.db.list_evidence(&task.id).await?;
        let contract = state.db.get_contract(&task.id).await?.and_then(|row| serde_json::from_str::<Contract>(&row.body).ok());
        let pr = task_pr(&evidence);
        let dev_review = pr.as_ref().and_then(|(repo, n, url)| reviews.iter().find(|c| same_pr(c, repo, *n, url)).cloned());
        let is_landed = pr.as_ref().is_some_and(|(repo, n, url)| landed.iter().any(|c| same_pr(c, repo, *n, url)));
        out.push(ReviewInput {
            checks: state.db.list_checks(&task.id).await?,
            checkpoints: state.db.checkpoints_of(&task.id).await?,
            held: held_for(state, &task).await?,
            kwant_name,
            project,
            in_review_since: since,
            evidence,
            events,
            dev_review,
            landed: is_landed,
            latest: verdicts.remove(&task.id).and_then(|v| current_verdict(&v, since)),
            contract,
            task,
        });
    }
    Ok(out)
}

/// When the task last moved to review: its newest move there, else its last update.
fn review_since(task: &Task, events: &[TaskEvent]) -> DateTime<Utc> {
    events.iter().rev().find(|e| e.to_state.as_deref() == Some("review")).map(|e| e.created_at).unwrap_or(task.updated_at)
}

/// The pre-push cards that need the person, by the one rule in [`super::dev::prepush::needs_you`]
/// (the Inbox badge's `prepush_needs_you`, and each space's needs-you count).
pub fn prepush_needs_you(cards: &[PrepushRow]) -> i64 {
    cards.iter().filter(|c| super::dev::prepush::needs_you(c)).count() as i64
}

// ---- space-needs-you-count: Waiting on you, counted per space ----

/// Whether a task in review waits on the person, as [`review_item`] groups it: [`group_of`] on
/// the only facts that decide Waiting on you, this round's verdict (`latest`, as
/// [`current_verdict`] gives it), its round and the person's send-backs.
pub fn review_waits(latest: Option<&Value>, send_backs: usize) -> bool {
    let facts = ReviewFacts {
        result: latest.and_then(|v| v["verdict"].as_str()).unwrap_or("none").to_string(),
        round_n: latest.and_then(|v| v["round"].as_i64()).unwrap_or(1).max(1),
        round_max: MAX_ROUNDS,
        send_backs: send_backs as i64,
        ..Default::default()
    };
    group_of(&facts) == Some(Group::WaitingOnYou)
}

/// Splits tasks in review into those that wait on the person and the rest, without building
/// their items: one read of their latest verdicts, and each task's events (for its round and
/// send-backs).
async fn split_waiting(state: &AppState, tasks: Vec<Task>) -> Result<(Vec<Task>, Vec<Task>), DbError> {
    if tasks.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let ids: Vec<String> = tasks.iter().map(|t| t.id.clone()).collect();
    let mut verdicts = state.db.latest_verdicts(&ids).await?;
    let (mut waits, mut rest) = (Vec::new(), Vec::new());
    for task in tasks {
        let events = state.db.task_events(&task.id, 500).await?;
        let since = review_since(&task, &events);
        let latest = verdicts.remove(&task.id).and_then(|v| current_verdict(&v, since));
        match review_waits(latest.as_ref(), send_backs(&events).len()) {
            true => waits.push(task),
            false => rest.push(task),
        }
    }
    Ok((waits, rest))
}

/// The space's tasks in review that wait on the person, whatever their age.
async fn reviews_waiting(state: &AppState, space: &SpaceId) -> Result<i64, DbError> {
    let tasks = state.db.list_tasks(space, Some("review"), None, None, MAX_REVIEW).await?;
    Ok(split_waiting(state, tasks).await?.0.len() as i64)
}

/// needs-you-fyi-leaves: splits older tasks in review into those that wait on the person
/// ([`review_waits`]), the [`fyi`] ones (past Done's 7 days, so listed and counted nowhere) and
/// the rest. Reads each task's latest verdict, events, checks, evidence and held approvals once;
/// risk is the verdict's `risk_tier` (the Dev desk card's risk only matters with a PR, and a task
/// with a PR is never FYI).
async fn split_older(state: &AppState, tasks: Vec<Task>) -> Result<(Vec<Task>, Vec<Task>), DbError> {
    if tasks.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let ids: Vec<String> = tasks.iter().map(|t| t.id.clone()).collect();
    let mut verdicts = state.db.latest_verdicts(&ids).await?;
    let (mut waits, mut rest) = (Vec::new(), Vec::new());
    for task in tasks {
        let events = state.db.task_events(&task.id, 500).await?;
        let since = review_since(&task, &events);
        let latest = verdicts.remove(&task.id).and_then(|v| current_verdict(&v, since));
        let backs = send_backs(&events).len();
        if review_waits(latest.as_ref(), backs) {
            waits.push(task);
            continue;
        }
        let latest = latest.as_ref();
        let facts = ReviewFacts {
            result: latest.and_then(|v| v["verdict"].as_str()).unwrap_or("none").to_string(),
            risk: latest.and_then(|v| v["risk_tier"].as_str()).map(String::from),
            send_backs: backs as i64,
            couldnt_verify: couldnt_of(latest).len(),
            held_pending: !held_for(state, &task).await?.is_empty(),
            checks_to_settle: checks_to_settle(&state.db.list_checks(&task.id).await?),
            pr: task_pr(&state.db.list_evidence(&task.id).await?).is_some(),
            ..Default::default()
        };
        if !fyi(&facts) {
            rest.push(task);
        }
    }
    Ok((waits, rest))
}

/// needs-you-one-count R3: the review tasks to build items for and how many older ones are
/// folded away. Recent ones (moved to review in the last [`REVIEW_RECENT_DAYS`] days, at most
/// [`MAX_REVIEW`]) are always listed. Of the older ones (newest first, at most
/// [`MAX_OLDER_SCAN`] read), those that wait on the person are listed too; [`fyi`] ones are
/// dropped (needs-you-fyi-leaves, [`split_older`]); the rest are counted, and listed only with
/// `show_older` (the newest [`MAX_REVIEW`] of them). Only older ones past the scan are added to
/// the count unchecked.
/// Returns (tasks to gather, ids of the older ones that wait only to be checked, older count).
async fn review_window(
    state: &AppState,
    space: &SpaceId,
    now: DateTime<Utc>,
    show_older: bool,
) -> Result<(Vec<Task>, std::collections::HashSet<String>, i64), DbError> {
    let cutoff = now - Duration::days(REVIEW_RECENT_DAYS);
    let (mut tasks, _) = state.db.review_tasks_by_age(space, cutoff, false, MAX_REVIEW).await?;
    let (older, older_total) = state.db.review_tasks_by_age(space, cutoff, true, MAX_OLDER_SCAN).await?;
    let read = older.len() as i64;
    let (waits, mut rest) = split_older(state, older).await?;
    let older_count = rest.len() as i64 + (older_total - read).max(0);
    rest.truncate(MAX_REVIEW as usize);
    let older_ids = rest.iter().map(|t| t.id.clone()).collect();
    tasks.extend(waits);
    if show_older {
        tasks.extend(rest);
    }
    Ok((tasks, older_ids, older_count))
}

/// `counts.needs_you` of a space (`GET /api/spaces`): the open things in it that wait on the
/// person. That is what [`get`] lists in Waiting on you (`counts.waiting_on_you`: open
/// questions, approvals, watch items, stopped work and open human steps, connections only the
/// person can fix, front desk guests, Photo Walls with waiting photos, and tasks in review that
/// wait on the person) plus the pre-push cards holding a push ([`prepush_needs_you`], in the
/// Inbox badge but not a row). Counted from the same sources without building the Inbox; open
/// questions are counted whole, where the Inbox lists at most [`MAX_ITEMS`].
///
/// `approvals` and `watch` are how many approvals and watch items wait in the space, read once
/// by the caller (the space view shares them with `unread`).
///
/// needs-you-one-count, decision A: this stays the "something here waits for your answer" count
/// and is not the Inbox's one number. Nothing in the app reads it as a number (it was made for
/// the space rail's dot, #1602), it has never counted Failed or stuck, and counting the recent
/// reviews and the Low-risk card the way [`get`] does would build every space's review items
/// (verdicts, checks, held actions) on each `GET /api/spaces`. A client that wants a space's
/// Inbox number reads `GET /api/inbox?space=`.
pub async fn needs_you_count(state: &AppState, space: &SpaceId, approvals: usize, watch: usize) -> Result<i64, DbError> {
    let questions = state.db.away_count_open_questions(space).await?;
    let stopped = away::stopped_items(state, space, false).await.len();
    let (connections, desks) = match state.db.list_kwants(space).await {
        Ok(kwants) => (super::tool_failures::needs_you(state, &kwants).await.len(), super::desk_turns::needs_you(state, &kwants).await.len()),
        Err(_) => (0, 0),
    };
    let walls = super::inbox_pockets::wall_needs_you(state, space).await.unwrap_or_default().len();
    let reviews = reviews_waiting(state, space).await?;
    let prepush = prepush_needs_you(&state.db.prepush_cards(space.as_str(), PREPUSH_READ).await?);
    let rows = approvals + watch + stopped + connections + desks + walls;
    Ok(questions + rows as i64 + reviews + prepush)
}

#[derive(Debug, serde::Deserialize)]
pub struct InboxQuery {
    pub since: Option<String>,
    /// needs-you-one-count R3: `1` or `true` also lists the review items older than
    /// [`REVIEW_RECENT_DAYS`] days; `0`, `false` or absent doesn't. Anything else is a 400.
    pub older: Option<String>,
}

/// `?older=`: `Some(show)` for `1`/`true`/`0`/`false` (or empty, absent), `None` for anything else.
pub fn parse_older(raw: Option<&str>) -> Option<bool> {
    match raw.map(str::trim).unwrap_or("") {
        "" | "0" | "false" => Some(false),
        "1" | "true" => Some(true),
        _ => None,
    }
}

/// `GET /api/inbox?since=<RFC 3339>&older=1&space=`: `since` bounds finished and failed items and
/// team jobs. It defaults to 7 days ago, and an older one is cut to that
/// ([`inbox_done::done_since`]): done items stay for 7 days, seen or not. `older=1` also lists
/// the review items folded into `counts.to_review_older` (R3). The badge is `counts.needs_you`
/// (R1), not the unseen count.
pub async fn get(State(state): State<AppState>, Scope(space): Scope, Query(q): Query<InboxQuery>) -> Response {
    let now = Utc::now();
    let Some(show_older) = parse_older(q.older.as_deref()) else {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "older must be 1 or 0" }))).into_response();
    };
    let Ok(seen) = last_seen(&state, &space).await else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let since = match q.since.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        None => inbox_done::done_since(now, None),
        Some(s) => match DateTime::parse_from_rfc3339(s) {
            Ok(t) => inbox_done::done_since(now, Some(t.with_timezone(&Utc))),
            Err(_) => {
                let msg = "since must be an RFC 3339 time, e.g. 2026-10-17T09:00:00Z";
                return (StatusCode::BAD_REQUEST, Json(json!({ "error": msg }))).into_response();
            }
        },
    };
    let stuck_before = now - Duration::minutes(STUCK_AFTER_MINUTES);

    let result = async {
        let mut waiting = state.db.away_open_questions(&space, MAX_ITEMS).await?;
        let approvals = waiting_approvals(&state, &space).await?;
        let waiting_count = state.db.away_count_open_questions(&space).await? + approvals.len() as i64;
        waiting.extend(approvals);
        // Open questions past the list's cap still need the person (R1)
        let unlisted_questions = waiting_count - waiting.len() as i64;
        let finished = state.db.away_finished(&space, since, MAX_ITEMS).await?;
        let failed = state.db.away_failed(&space, since, stuck_before, MAX_ITEMS).await?;
        let prepush_needs_you = prepush_needs_you(&state.db.prepush_cards(space.as_str(), PREPUSH_READ).await?);
        let (review_tasks, older_ids, to_review_older) = review_window(&state, &space, now, show_older).await?;
        let reviews = gather(&state, &space, review_tasks).await?;
        let team_jobs = inbox_done::team_jobs(&state, &space, since, seen).await?;
        // pa4c: pockets whose results were posted, listed like other finished work
        let pockets = super::inbox_pockets::items(&state, &space, since, seen).await?;
        // The answer, trail and why of each done item; R4: a failed hand-off dealt with later
        // moves to Finished with when and where
        let mut done = Vec::with_capacity(finished.len() + failed.len());
        for (row, group) in failed.into_iter().map(|r| (r, Group::FailedOrStuck)).chain(finished.into_iter().map(|r| (r, Group::Finished))) {
            let facts = inbox_done::away_facts(&state, &row.kind, &row.id).await?;
            let worked = match group == Group::FailedOrStuck {
                true => worked_later(&state.db, &row).await?,
                false => None,
            };
            let group = if worked.is_some() { Group::Finished } else { group };
            done.push((row, group, facts, worked));
        }
        let mut review_facts = Vec::with_capacity(reviews.len());
        for r in &reviews {
            review_facts.push(inbox_done::task_facts(&state, &r.task, &r.kwant_name, r.in_review_since).await?);
        }
        Ok::<_, DbError>((waiting, unlisted_questions, done, prepush_needs_you, reviews, review_facts, older_ids, to_review_older, team_jobs, pockets))
    }
    .await;
    let Ok((waiting, unlisted_questions, done, prepush_needs_you, reviews, review_facts, older_ids, to_review_older, team_jobs, pockets)) = result else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    // What a mission watcher left for the person (P1), listed and counted as on /api/away
    let watch = super::missions::watch::waiting_items(&state, &space).await;
    // Work that stopped and waits for the person to resume it (0.9.5), as on /api/away, but
    // titled with the person's request it was working on (33m)
    let stopped = away::stopped_items(&state, &space, true).await;
    // A connection only the person can fix (0.9.5), and (pa13a) a front desk guest waiting for
    // the person, both as listed on /api/waiting
    let (connections, desks) = match state.db.list_kwants(&space).await {
        Ok(kwants) => (super::tool_failures::needs_you(&state, &kwants).await, super::desk_turns::needs_you(&state, &kwants).await),
        Err(_) => (Vec::new(), Vec::new()),
    };
    // party-card-and-results: an open Photo Wall with photos waiting for the host, one row per wall
    let walls = super::inbox_pockets::wall_needs_you(&state, &space).await.unwrap_or_default();

    let mut items: Vec<Value> = Vec::new();
    items.extend(waiting.into_iter().map(|r| away_item(r, Group::WaitingOnYou, seen)));
    items.extend(watch.into_iter().map(|v| watch_item(v, seen)));
    items.extend(stopped.into_iter().map(|v| watch_item(v, seen)));
    // 22i: the same `action`, `dismissable`, `task_id` and `link.thread_kwant_id` as /api/away
    // puts on these items, so an away item comes through here unchanged
    away::annotate(&state, &mut items).await;
    items.extend(connections.into_iter().map(|(at, v)| connection_item(at, &v, seen)));
    items.extend(desks.into_iter().map(|(at, v)| desk_item(at, v, seen)));
    items.extend(walls.into_iter().map(|(at, v)| wall_item(at, v, seen)));
    // An approval's title is its own question when the call names what it is about (Iris's #539).
    // `question` is sent only then, so the Inbox can tell it from today's tool title, which stays
    // in `title` when there is none (every screen prints `title`).
    for v in items.iter_mut().filter(|v| v["kind"] == "approval") {
        if let Some(q) = inbox_done::approval_question(&v["details"]) {
            v["title"] = json!(q);
            v["question"] = json!(q);
        }
    }
    // done-rows-fold-handoffs: a finished hand-off folded into its team job's row has no row of
    // its own (a failed or stuck one keeps it, also once it worked later).
    let folded = inbox_done::folded_ids(&team_jobs);
    let mut done_items = Vec::with_capacity(done.len());
    for (row, group, facts, worked) in done {
        // The row's `source` is `{kind: "delegation", delegation_id: row.id}`
        if group == Group::Finished && worked.is_none() && row.kind == "delegation" && folded.contains(&row.id) {
            continue;
        }
        let mut v = away_item(row, group, seen);
        let unread = v["unread"].as_bool().unwrap_or(true);
        inbox_done::apply(&mut v, &facts, unread);
        if let Some(w) = &worked {
            // Only on a row that worked later, so every other away item stays as /api/away has it
            v["worked_later"] = worked_later_json(w);
            // finished-sorts-by-fix: sorted by when the fix finished, as on /api/away; read or
            // not stays the row's own
            let name = v["kwant_name"].as_str().unwrap_or("").to_string();
            let id = v["id"].as_str().unwrap_or("").to_string();
            v["sort_key"] = sort_key(group, None, w.at.timestamp_millis(), unread, &name, &id);
        }
        done_items.push(v);
    }
    away::annotate(&state, &mut done_items).await;
    for v in done_items.iter_mut().filter(|v| v.get("worked_later").is_some()) {
        // R4: done, so no Retry (Mira's design); Dismiss stays
        v["action"] = Value::Null;
    }
    items.extend(done_items);
    for (r, facts) in reviews.iter().zip(&review_facts) {
        if let Some((mut v, _)) = review_item(r, seen) {
            inbox_done::apply(&mut v, facts, seen.is_none_or(|s| r.in_review_since > s));
            mark_older(&mut v, older_ids.contains(&r.task.id));
            if fyi_leave(&mut v, r.in_review_since, since, now) {
                items.push(v);
            }
        }
    }
    items.extend(team_jobs);
    items.extend(pockets);
    Json(response(items, prepush_needs_you, unlisted_questions, to_review_older, since, seen, now)).into_response()
}

/// needs-you-fyi-leaves: an [`fyi`] review item [`FYI_HOURS`] hours after it moved to review is
/// a Finished row: sorted as finished work, no Approve, never in the Low-risk card, no
/// `fyi_until`. Before then, and for every other item, nothing changes. Returns false when it
/// moved to review before `since` (Done's 7 days, [`inbox_done::done_since`]): then it isn't listed.
pub fn fyi_leave(v: &mut Value, in_review_since: DateTime<Utc>, since: DateTime<Utc>, now: DateTime<Utc>) -> bool {
    if v["fyi"] != json!(true) || now < fyi_until(in_review_since) {
        return true;
    }
    if in_review_since < since {
        return false;
    }
    let unread = v["unread"].as_bool().unwrap_or(true);
    let (name, id) = (v["kwant_name"].as_str().unwrap_or("").to_string(), v["id"].as_str().unwrap_or("").to_string());
    v["group"] = json!(Group::Finished.key());
    v["sort_key"] = sort_key(Group::Finished, None, in_review_since.timestamp_millis(), unread, &name, &id);
    v["one_tap"] = json!(false);
    v["batchable"] = json!(false);
    v["fyi_until"] = Value::Null;
    true
}

/// R3: `older` on a review item; an older one is listed only with `?older=1`, never in the
/// Low-risk card (the card would take it out of the opened Older list).
pub fn mark_older(v: &mut Value, older: bool) {
    v["older"] = json!(older);
    if older {
        v["batchable"] = json!(false);
    }
}

/// The response from the unsorted items: sorted, the Low-risk card taken out, counts and badge.
/// `to_review` counts the recent review items only (listed and in the card), the same with or
/// without `?older=1`; `to_review_older` the older ones; `needs_you` and `badge` R1's number:
/// the recent review rows left after the card is taken out, and the card as 1 when it shows.
/// The card is the client's `batchRow()`: [`sort_and_batch`] makes one only from 2 or more
/// [`batchable`] items, which have a `pass` verdict (never `none`, so never "Being checked"), and
/// a re-checking item is never batchable; `stale` is always null here.
pub fn response(
    items: Vec<Value>,
    prepush_needs_you: i64,
    unlisted_questions: i64,
    to_review_older: i64,
    since: DateTime<Utc>,
    seen: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
) -> Value {
    let (items, batch) = sort_and_batch(items);
    let in_group = |g: Group| items.iter().filter(|i| Group::of_key(i["group"].as_str().unwrap_or("")) == g && i["older"] != json!(true)).count();
    let needs = needs_you(
        in_group(Group::WaitingOnYou) as i64,
        in_group(Group::FailedOrStuck) as i64,
        in_group(Group::ToReview) as i64,
        !batch.is_empty(),
        unlisted_questions,
        prepush_needs_you,
    );
    let counts = json!({
        "waiting_on_you": in_group(Group::WaitingOnYou),
        "failed_or_stuck": in_group(Group::FailedOrStuck),
        "to_review": in_group(Group::ToReview) + batch.len(),
        "to_review_older": to_review_older,
        "finished": in_group(Group::Finished),
        "needs_you": needs,
        "badge": needs,
    });
    let batch_json = match batch.is_empty() {
        true => Value::Null,
        false => json!({"ids": batch.iter().map(|i| i["id"].clone()).collect::<Vec<_>>(), "count": batch.len()}),
    };
    json!({
        "now": rfc3339(now),
        "since": rfc3339(since),
        "last_seen": seen.map(rfc3339),
        "counts": counts,
        "items": items,
        "batch": batch_json,
        "batch_items": batch,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(result: &str) -> ReviewFacts {
        ReviewFacts {
            result: result.into(),
            confidence: Some("high".into()),
            risk: Some("low".into()),
            round_n: 1,
            round_max: MAX_ROUNDS,
            required_passed: true,
            ..Default::default()
        }
    }

    #[test]
    fn grouping_follows_mira() {
        assert_eq!(group_of(&facts("needs_you")), Some(Group::WaitingOnYou));
        assert_eq!(group_of(&facts("pass")), Some(Group::ToReview));
        assert_eq!(group_of(&facts("none")), Some(Group::ToReview));
        // A fail before the round limit isn't listed: the bot is on its next round
        assert_eq!(group_of(&facts("fail")), None);
        assert_eq!(group_of(&ReviewFacts { round_n: 2, ..facts("fail") }), Some(Group::WaitingOnYou));
        assert_eq!(group_of(&ReviewFacts { send_backs: 3, ..facts("pass") }), Some(Group::WaitingOnYou));
        assert_eq!(group_of(&ReviewFacts { send_backs: 2, ..facts("pass") }), Some(Group::ToReview));
        assert_eq!(group_of(&ReviewFacts { approve_failed: true, ..facts("pass") }), Some(Group::FailedOrStuck));
        // needs_you wins over a failed approve
        assert_eq!(group_of(&ReviewFacts { approve_failed: true, ..facts("needs_you") }), Some(Group::WaitingOnYou));
    }

    /// space-needs-you-count: a task in review waits on the person exactly when `group_of` puts
    /// it in Waiting on you.
    #[test]
    fn review_waits_follows_the_grouping() {
        let v = |verdict: &str, round: i64| json!({"verdict": verdict, "round": round});
        assert!(!review_waits(None, 0), "no verdict: to review");
        assert!(!review_waits(None, 2));
        assert!(review_waits(None, 3), "the 3rd send-back asks");
        assert!(review_waits(Some(&v("needs_you", 1)), 0));
        assert!(!review_waits(Some(&v("pass", 1)), 0));
        assert!(!review_waits(Some(&v("fail", 1)), 0), "the bot's next round");
        assert!(review_waits(Some(&v("fail", 2)), 0), "a fail in the last round");
        assert!(!review_waits(Some(&json!({"round": 2})), 0), "no verdict string is none");
    }

    #[test]
    fn nothing_held_or_unverified_is_one_tap_or_batchable() {
        let ok = facts("pass");
        assert!(one_tap(&ok) && batchable(&ok));
        let held = ReviewFacts { held_pending: true, ..ok.clone() };
        assert!(!one_tap(&held) && !batchable(&held));
        let couldnt = ReviewFacts { couldnt_verify: 1, ..ok.clone() };
        assert!(!one_tap(&couldnt) && !batchable(&couldnt));
        for r in ["none", "needs_you", "fail"] {
            assert!(!one_tap(&facts(r)) && !batchable(&facts(r)), "{r}");
        }
        let medium_conf = ReviewFacts { confidence: Some("medium".into()), ..ok.clone() };
        assert!(!one_tap(&medium_conf) && !batchable(&medium_conf));
        // Medium risk: one tap, not batchable; high risk: neither
        let medium = ReviewFacts { risk: Some("medium".into()), ..ok.clone() };
        assert!(one_tap(&medium) && !batchable(&medium));
        let unknown = ReviewFacts { risk: None, ..ok.clone() };
        assert!(one_tap(&unknown) && !batchable(&unknown));
        let high = ReviewFacts { risk: Some("high".into()), ..ok.clone() };
        assert!(!one_tap(&high) && !batchable(&high));
        let checks_open = ReviewFacts { required_passed: false, ..ok };
        assert!(one_tap(&checks_open) && !batchable(&checks_open));
    }

    #[test]
    fn risk_and_age_keys() {
        assert_eq!(risk_rank(Group::ToReview, Some("high")), 0);
        assert_eq!(risk_rank(Group::ToReview, Some("medium")), 1);
        assert_eq!(risk_rank(Group::ToReview, None), 1);
        assert_eq!(risk_rank(Group::ToReview, Some("low")), 2);
        for g in [Group::WaitingOnYou, Group::FailedOrStuck, Group::Finished] {
            assert_eq!(risk_rank(g, Some("low")), 0);
            assert_eq!(risk_rank(g, Some("high")), 0);
        }
        // Groups 1-3: oldest first
        assert!(age_key(Group::ToReview, 1_000, true) < age_key(Group::ToReview, 2_000, true));
        assert_eq!(age_key(Group::WaitingOnYou, 1_700_000_000_000, false), 1_700_000_000_000);
        // Finished: unread first, then newest
        let (old_unread, new_unread) = (age_key(Group::Finished, 1_700_000_000_000, true), age_key(Group::Finished, 1_800_000_000_000, true));
        let (old_read, new_read) = (age_key(Group::Finished, 1_700_000_000_000, false), age_key(Group::Finished, 1_800_000_000_000, false));
        assert!(new_unread < old_unread && old_unread < new_read && new_read < old_read);
        assert!(old_read < 9_007_199_254_740_991, "stays a safe JS integer");
    }

    fn it(group: Group, risk: Option<&str>, at: i64, unread: bool, name: &str, id: &str, batchable: bool) -> Value {
        json!({"id": id, "kind": "review", "group": group.key(), "sort_key": sort_key(group, risk, at, unread, name, id), "batchable": batchable})
    }

    fn ids(items: &[Value]) -> Vec<&str> {
        items.iter().map(|i| i["id"].as_str().unwrap()).collect()
    }

    #[test]
    fn sort_order_across_the_four_groups() {
        let items = vec![
            it(Group::Finished, None, 5_000, false, "Ann", "f-read-new", false),
            it(Group::Finished, None, 1_000, true, "Ann", "f-unread-old", false),
            it(Group::Finished, None, 4_000, true, "Ann", "f-unread-new", false),
            it(Group::ToReview, Some("low"), 1_000, true, "Ann", "r-low", false),
            it(Group::ToReview, None, 3_000, true, "Ann", "r-none-new", false),
            it(Group::ToReview, Some("medium"), 2_000, true, "Ann", "r-medium-old", false),
            it(Group::ToReview, Some("high"), 9_000, true, "Ann", "r-high", false),
            it(Group::FailedOrStuck, None, 7_000, true, "Ann", "x-new", false),
            it(Group::FailedOrStuck, None, 6_000, true, "Ann", "x-old", false),
            it(Group::WaitingOnYou, None, 8_000, true, "zed", "w-zed", false),
            it(Group::WaitingOnYou, None, 8_000, true, "Bea", "w-bea-2", false),
            it(Group::WaitingOnYou, None, 8_000, true, "Bea", "w-bea-1", false),
            it(Group::WaitingOnYou, None, 9_500, true, "Ann", "w-late", false),
        ];
        let (sorted, batch) = sort_and_batch(items);
        assert!(batch.is_empty());
        assert_eq!(
            ids(&sorted),
            [
                "w-bea-1", "w-bea-2", "w-zed", "w-late", // oldest first, then name A→Z (any case), then id
                "x-old", "x-new",
                "r-high", "r-medium-old", "r-none-new", "r-low", // highest risk first, medium = none by age
                "f-unread-new", "f-unread-old", "f-read-new",
            ]
        );
    }

    #[test]
    fn batch_needs_two_and_leaves_the_queue() {
        let one = vec![it(Group::ToReview, Some("low"), 1, true, "A", "a", true), it(Group::ToReview, Some("high"), 2, true, "B", "b", false)];
        let (items, batch) = sort_and_batch(one);
        assert_eq!(ids(&items), ["b", "a"]);
        assert!(batch.is_empty(), "a single qualifying item stays a normal row");
        let two = vec![
            it(Group::ToReview, Some("low"), 1, true, "A", "a", true),
            it(Group::ToReview, Some("high"), 2, true, "B", "b", false),
            it(Group::ToReview, Some("low"), 3, true, "C", "c", true),
        ];
        let now = Utc::now();
        let r = response(two, 1, 0, 0, now, None, now);
        assert_eq!(ids(r["items"].as_array().unwrap()), ["b"]);
        assert_eq!(r["batch"], json!({"ids": ["a", "c"], "count": 2}));
        assert_eq!(ids(r["batch_items"].as_array().unwrap()), ["a", "c"]);
        assert_eq!(r["counts"]["to_review"], 3, "the card's items still count as to review");
        // needs-you-one-count decision A (0.12.6): the pre-push card, the review row left and the
        // card as one row. The card's two items aren't counted one by one.
        assert_eq!(r["counts"]["needs_you"], 3);
        assert_eq!(r["counts"]["badge"], 3);
    }

    #[test]
    fn badge_arithmetic() {
        // needs-you-one-count decision A (0.12.6): the rows the Needs you list shows
        assert_eq!(needs_you(0, 0, 0, false, 0, 0), 0);
        assert_eq!(needs_you(2, 0, 0, false, 0, 0), 2, "Waiting on you rows");
        assert_eq!(needs_you(2, 1, 0, false, 0, 0), 3, "plus Failed or stuck rows");
        assert_eq!(needs_you(2, 1, 3, false, 0, 0), 6, "plus the review rows listed");
        assert_eq!(needs_you(2, 1, 3, true, 0, 0), 7, "plus the Low-risk card as one row");
        assert_eq!(needs_you(2, 1, 3, true, 3, 0), 10, "plus open questions past the list's cap");
        assert_eq!(needs_you(2, 1, 3, true, 3, 2), 12, "plus pre-push cards that need you");
        assert_eq!(needs_you(2, 1, 0, false, -1, 0), 3, "never fewer than the rows");
        let now = Utc::now();
        let items = vec![
            json!({"id": "q1", "kind": "question", "group": "waiting_on_you", "sort_key": sort_key(Group::WaitingOnYou, None, 1, true, "A", "q1")}),
            json!({"id": "f1", "kind": "delegation", "group": "finished", "sort_key": sort_key(Group::Finished, None, 1, true, "A", "f1")}),
            it(Group::WaitingOnYou, None, 2, true, "A", "r1", false),
            it(Group::ToReview, None, 2, true, "A", "r2", false),
        ];
        // Decision A: the 2 rows that wait on the person and the review row; not the finished one
        let r = response(items, 0, 0, 0, now, None, now);
        assert_eq!(r["counts"]["needs_you"], 3);
        assert_eq!(r["counts"]["badge"], 3);
        assert_eq!(r["counts"]["waiting_on_you"], 2);
        assert_eq!(r["counts"]["finished"], 1);
        assert_eq!(r["batch"], Value::Null);
    }

    /// The reported shape: 100 seen review items over 14 days old, 1 ask, 1 failed hand-off.
    /// Needs you and the badge say 2, never 102, with the backlog folded away or listed by
    /// `?older=1` (each `older: true`).
    #[test]
    fn a_review_backlog_never_counts_as_needs_you() {
        let now = Utc::now();
        let asks = || {
            vec![
                json!({"id": "ask", "kind": "stopped", "group": "waiting_on_you", "sort_key": sort_key(Group::WaitingOnYou, None, 1, false, "Publisher", "ask")}),
                json!({"id": "fail", "kind": "delegation", "group": "failed_or_stuck", "sort_key": sort_key(Group::FailedOrStuck, None, 1, false, "Publisher", "fail")}),
            ]
        };
        let r = response(asks(), 0, 0, 100, now, None, now);
        assert_eq!(r["counts"]["needs_you"], 2);
        assert_eq!(r["counts"]["badge"], 2);
        assert_eq!((r["counts"]["to_review"].as_i64(), r["counts"]["to_review_older"].as_i64()), (Some(0), Some(100)));
        let mut items = asks();
        items.extend((0..100).map(|n| {
            let mut v = it(Group::ToReview, Some("low"), n, false, "Architect", &format!("r{n}"), true);
            mark_older(&mut v, true);
            v
        }));
        let opened = response(items, 0, 0, 100, now, None, now);
        assert_eq!(opened["counts"], r["counts"], "?older=1 lists them and counts nothing more");
    }

    /// needs-you-one-count decision A (Mira, 0.12.6), her new-server fixture: 2 asks and 100
    /// reviews over 14 days old is 2; 3 recent reviews make it 5; a Low-risk card of 2 adds 1
    /// (one row, its items not counted one by one); a single batchable item is no card and is
    /// counted as its own row only. Older reviews never count, with or without `?older=1`.
    #[test]
    fn decision_a_counts_the_rows_the_needs_you_list_shows() {
        let now = Utc::now();
        let ask = |id: &str| json!({"id": id, "kind": "question", "group": "waiting_on_you", "sort_key": sort_key(Group::WaitingOnYou, None, 1, false, "Publisher", id)});
        let recent = |id: &str, batchable: bool| {
            let mut v = it(Group::ToReview, Some("low"), 5, false, "Architect", id, batchable);
            mark_older(&mut v, false);
            v
        };
        let older = || {
            (0..100).map(|n| {
                let mut v = it(Group::ToReview, Some("low"), n, false, "Architect", &format!("old{n}"), true);
                mark_older(&mut v, true);
                v
            })
        };
        let counts = |items: Vec<Value>| {
            let r = response(items, 0, 0, 100, now, None, now);
            assert_eq!(r["counts"]["badge"], r["counts"]["needs_you"], "{}", r["counts"]);
            assert_eq!(r["counts"]["to_review_older"], 100);
            (r["counts"]["needs_you"].as_i64().unwrap(), r["batch"]["count"].as_i64().unwrap_or(0))
        };
        let with_older = |mut items: Vec<Value>| {
            items.extend(older());
            items
        };

        let base = vec![ask("a1"), ask("a2")];
        assert_eq!(counts(base.clone()), (2, 0), "2 asks, 0 recent reviews");
        assert_eq!(counts(with_older(base.clone())), (2, 0), "?older=1");

        let mut three = base.clone();
        three.extend([recent("r1", false), recent("r2", false), recent("r3", false)]);
        assert_eq!(counts(three.clone()), (5, 0), "plus 3 recent reviews");
        assert_eq!(counts(with_older(three.clone())), (5, 0), "?older=1");

        let mut card = three.clone();
        card.extend([recent("b1", true), recent("b2", true)]);
        assert_eq!(counts(card.clone()), (6, 2), "a Low-risk card of 2 is one more row");
        assert_eq!(counts(with_older(card)), (6, 2), "?older=1: older items never join the card");

        let mut single = three.clone();
        single.push(recent("b1", true));
        assert_eq!(counts(single.clone()), (6, 0), "one batchable item is no card: its own row, no +1 for a card");
        let mut no_card = base.clone();
        no_card.push(recent("b1", true));
        assert_eq!(counts(no_card), (3, 0), "the 2 asks and the single item's row");
    }

    #[test]
    fn older_review_items_are_counted_apart_and_never_batch() {
        let now = Utc::now();
        let mut a = it(Group::ToReview, Some("low"), 1, false, "A", "old1", true);
        let mut b = it(Group::ToReview, Some("low"), 2, false, "A", "old2", true);
        mark_older(&mut a, true);
        mark_older(&mut b, true);
        let mut fresh = it(Group::ToReview, None, 3, true, "A", "new", false);
        mark_older(&mut fresh, false);
        let r = response(vec![a, b, fresh], 0, 0, 7, now, None, now);
        assert_eq!(r["batch"], Value::Null, "older items stay rows in the opened list");
        assert_eq!(ids(r["items"].as_array().unwrap()).len(), 3);
        assert_eq!(r["counts"]["to_review"], 1, "the same as without ?older=1");
        assert_eq!(r["counts"]["to_review_older"], 7);
        assert_eq!(r["counts"]["needs_you"], 1, "decision A: the recent row only, never the older ones");
        assert_eq!(find_id(&r, "new")["older"], false);
        assert_eq!(find_id(&r, "old1")["older"], true);
        assert_eq!(find_id(&r, "old1")["batchable"], false);
    }

    fn find_id<'a>(r: &'a Value, id: &str) -> &'a Value {
        r["items"].as_array().unwrap().iter().find(|i| i["id"] == id).unwrap()
    }

    #[test]
    fn older_param_is_strict() {
        assert_eq!(parse_older(None), Some(false));
        assert_eq!(parse_older(Some("")), Some(false));
        assert_eq!(parse_older(Some("0")), Some(false));
        assert_eq!(parse_older(Some("false")), Some(false));
        assert_eq!(parse_older(Some("1")), Some(true));
        assert_eq!(parse_older(Some(" true ")), Some(true));
        assert_eq!(parse_older(Some("yes")), None);
        assert_eq!(parse_older(Some("2")), None);
        assert_eq!(parse_older(Some("1; DROP")), None);
    }

    #[test]
    fn which_failures_any_later_run_answers() {
        let busy = "The person says the browser is back. Error: the browser stayed busy after 2 automatic retries of `browser_open`";
        assert!(worked_later_any_run("failed", busy), "a busy-browser give-up");
        let outward = "the browser was busy at `send_email`, a step that may reach outside (a send, a post, a payment), so it wasn't run again";
        assert!(!worked_later_any_run("failed", outward), "only the person can check whether it went through");
        let acted = crate::server::run_again::check_first(Some("the browser was busy at `browser_act`"));
        assert!(!worked_later_any_run("failed", &acted), "nor whether an earlier step did");
        assert!(worked_later_any_run("failed", "Request timed out (504)"), "a temporary error");
        assert!(worked_later_any_run("interrupted", ""), "a restart cut it off");
        assert!(!worked_later_any_run("failed", "401 from the host"), "a login problem needs its own thread or task");
        assert!(!worked_later_any_run("failed", "429 usage limit reached"), "quota");
        assert!(!worked_later_any_run("failed", "The page said the episode title is missing"), "unknown");
    }

    /// failed-start-waits-before-retry: AutoFix waits and retries a board task whose program
    /// couldn't be started, but a hand-off nothing ran of isn't answered by another job's finish.
    #[test]
    fn a_hand_off_that_couldnt_start_needs_its_own_work_done() {
        for name in ["Claude", "Codex", "Grok"] {
            for place in [" on this computer", ""] {
                let s = format!("kwant couldn't start {name}{place}. Check that it's installed, then try again. If it still doesn't start, the reason is in kwant's log.");
                assert!(crate::drivers::cli::is_start_failure(&s), "{s}");
                assert!(!worked_later_any_run("failed", &s), "{s}");
                assert!(!worked_later_any_run("failed", &format!("the bot's turn failed: {s}")), "{s}");
            }
        }
    }

    fn check(kind: &str, required: bool, by: &str, status: &str, spec: Value, at: DateTime<Utc>) -> OutcomeCheck {
        OutcomeCheck {
            id: format!("c-{kind}-{by}-{status}"),
            task_id: "t".into(),
            kind: kind.into(),
            spec: spec.to_string(),
            required,
            approved: true,
            status: status.into(),
            output_excerpt: None,
            checked_by: None,
            requested_by: by.into(),
            approved_by: Some("kwant".into()),
            evidence_id: None,
            created_at: at,
            started_at: None,
            finished_at: None,
            waiting_since: None,
            next_run_at: None,
            wait_until: None,
            runs: 0,
            wait_round: 0,
            timed_out_at: None,
        }
    }

    /// needs-you-fyi-leaves: only a review with nothing to decide is an FYI item; each thing to
    /// decide, alone, keeps it a review.
    #[test]
    fn fyi_is_a_review_with_nothing_to_decide() {
        let quiet = ReviewFacts { result: "none".into(), round_n: 1, round_max: MAX_ROUNDS, ..Default::default() };
        assert!(fyi(&quiet), "no checks yet, no verdict: FYI");
        assert!(fyi(&ReviewFacts { result: "pass".into(), confidence: Some("high".into()), risk: Some("medium".into()), ..quiet.clone() }));
        assert!(fyi(&ReviewFacts { risk: Some("low".into()), ..quiet.clone() }));
        let not = [
            ("a question", ReviewFacts { result: "needs_you".into(), ..quiet.clone() }),
            ("a fail", ReviewFacts { result: "fail".into(), ..quiet.clone() }),
            ("a check to settle", ReviewFacts { checks_to_settle: 1, ..quiet.clone() }),
            ("couldn't verify", ReviewFacts { couldnt_verify: 1, ..quiet.clone() }),
            ("a held send", ReviewFacts { held_pending: true, ..quiet.clone() }),
            ("sent back once", ReviewFacts { send_backs: 1, ..quiet.clone() }),
            ("a failed approve", ReviewFacts { approve_failed: true, ..quiet.clone() }),
            ("risk high", ReviewFacts { risk: Some("high".into()), ..quiet.clone() }),
            ("a pull request", ReviewFacts { pr: true, ..quiet.clone() }),
        ];
        for (what, f) in not {
            assert!(!fyi(&f), "{what} is something to decide");
        }
    }

    /// Required (any status, approved or not), waiting for approval, or failed: to settle. An
    /// optional check that passed or still runs isn't.
    #[test]
    fn checks_to_settle_counts_what_the_person_would_decide() {
        let at = Utc::now();
        assert_eq!(checks_to_settle(&[]), 0);
        let optional = |status: &str| check("command", false, "person", status, json!({}), at);
        assert_eq!(checks_to_settle(&[optional("passed"), optional("pending"), optional("running")]), 0);
        assert_eq!(checks_to_settle(&[optional("failed")]), 1);
        assert_eq!(checks_to_settle(&[optional("error")]), 1);
        assert_eq!(checks_to_settle(&[check("command", true, "person", "passed", json!({}), at)]), 1);
        let unapproved = OutcomeCheck { approved: false, status: "needs_approval".into(), ..optional("pending") };
        assert_eq!(checks_to_settle(&[unapproved]), 1);
    }

    /// An FYI item is in Needs you for 24 h, then a Finished row while Done keeps it (7 days),
    /// then not listed. Other review items never move.
    #[test]
    fn fyi_leave_moves_after_a_day_and_drops_past_done() {
        let now = Utc::now();
        let since = now - Duration::days(7);
        let item = |fyi: bool, at: DateTime<Utc>| {
            json!({"id": "t1", "kwant_name": "Ada", "group": "to_review", "fyi": fyi, "fyi_until": rfc3339(fyi_until(at)),
                   "one_tap": true, "batchable": true, "unread": false, "sort_key": sort_key(Group::ToReview, None, at.timestamp_millis(), false, "Ada", "t1")})
        };
        let fresh = now - Duration::hours(23);
        let mut v = item(true, fresh);
        let before = v.clone();
        assert!(fyi_leave(&mut v, fresh, since, now));
        assert_eq!(v, before, "under 24 h: unchanged");

        let day = now - Duration::hours(FYI_HOURS);
        let mut v = item(true, day);
        assert!(fyi_leave(&mut v, day, since, now));
        assert_eq!((v["group"].as_str(), v["one_tap"].clone(), v["batchable"].clone(), v["fyi_until"].clone()), (Some("finished"), json!(false), json!(false), Value::Null), "{v}");
        assert_eq!(v["sort_key"], sort_key(Group::Finished, None, day.timestamp_millis(), false, "Ada", "t1"));
        assert_eq!(v["fyi"], true);

        let old = now - Duration::days(8);
        assert!(!fyi_leave(&mut item(true, old), old, since, now), "past Done's 7 days: not listed");
        let mut real = item(false, old);
        let before = real.clone();
        assert!(fyi_leave(&mut real, old, since, now));
        assert_eq!(real, before, "a review that isn't FYI never moves");
    }

    /// D7: "Being checked" only for a pending verifier hold made in this review, with no verdict
    /// for it yet.
    #[test]
    fn being_checked_needs_this_reviews_pending_hold_and_no_verdict() {
        let since = Utc::now();
        let at = since + Duration::seconds(1);
        let hold = || check("peer_review", true, "verifier", "pending", json!({"verifier": true}), at);
        assert!(being_checked("review", &[hold()], since, None));
        assert!(!being_checked("review", &[], since, None), "no hold");
        assert!(!being_checked("ready", &[hold()], since, None), "not in review");
        assert!(!being_checked("review", &[check("peer_review", true, "verifier", "passed", json!({"verifier": true}), at)], since, None), "settled");
        assert!(!being_checked("review", &[check("peer_review", true, "verifier", "pending", json!({"verifier": true}), since - Duration::seconds(1))], since, None), "from an earlier review");
        assert!(!being_checked("review", &[check("peer_review", true, "k2", "pending", json!({}), at)], since, None), "a bot's peer review");
        assert!(!being_checked("review", &[check("peer_review", true, "verifier", "pending", json!({}), at)], since, None), "no spec.verifier");
        assert!(!being_checked("review", &[check("peer_review", false, "verifier", "pending", json!({"verifier": true}), at)], since, None), "optional");
        assert!(!being_checked("review", &[check("command", true, "verifier", "pending", json!({"verifier": true}), at)], since, None), "not peer_review");
        // Juno's verdicts (#502): an earlier round's doesn't count, this hold's does
        let verdict = |t: DateTime<Utc>| json!({"verdict": "fail", "created_at": t.to_rfc3339()});
        assert!(being_checked("review", &[hold()], since, Some(&verdict(since - Duration::minutes(5)))));
        assert!(!being_checked("review", &[hold()], since, Some(&verdict(at + Duration::seconds(1)))));
        assert!(!being_checked("review", &[hold()], since, Some(&json!({"verdict": "needs_you"}))), "an undated verdict counts");
        assert!(being_checked("review", &[hold()], since, Some(&json!({"verdict": null}))), "not a verdict");
    }

    /// approve-clears-itself: `rechecking` only while a re-check's hold is the pending one.
    #[test]
    fn rechecking_needs_a_pending_recheck_hold() {
        let since = Utc::now();
        let at = since + Duration::seconds(1);
        let re = |status: &str| check("peer_review", true, "verifier", status, json!({"verifier": true, "recheck": "approve"}), at);
        assert!(rechecking("review", &[re("pending")], since, None));
        assert!(!rechecking("review", &[check("peer_review", true, "verifier", "pending", json!({"verifier": true}), at)], since, None), "a first check");
        assert!(!rechecking("review", &[re("released")], since, None), "settled");
        assert!(!rechecking("review", &[], since, None), "no hold");
        assert!(!rechecking("ready", &[re("pending")], since, None), "not in review");
        let after = json!({"verdict": "pass", "created_at": (at + Duration::seconds(1)).to_rfc3339()});
        assert!(!rechecking("review", &[re("pending")], since, Some(&after)), "its verdict is in");
    }

    #[test]
    fn verdict_falls_back_to_none_and_maps_junos_names() {
        let none = verdict_of(None, "2 of 3 required checks passed.");
        assert_eq!(none["result"], "none");
        assert_eq!(none["id"], Value::Null);
        assert_eq!(none["line"], "2 of 3 required checks passed.");
        assert_eq!(none["checker"], Value::Null);
        let juno = json!({
            "id": "tv_1", "verdict": "pass", "confidence": "high", "model": "claude-opus-5-5", "difference": "tier",
            "steps": [{"status": "passed"}, {"status": "skipped"}, {"status": "failed"}],
            "round": 2, "summary": "All three criteria met.", "created_at": "2026-11-10T15:00:00.000Z",
        });
        let v = verdict_of(Some(&juno), "x");
        assert_eq!(v["id"], "tv_1");
        assert_eq!(v["result"], "pass");
        assert_eq!(v["confidence"], "high");
        assert_eq!(v["line"], "All three criteria met.");
        assert_eq!(v["checker"], json!({"engine": "Claude", "model": "claude-opus-5-5", "tier_note": "different_tier"}));
        assert_eq!(v["steps_run"], 2);
        assert_eq!(v["steps_total"], 3);
        assert_eq!(v["checked_at"], "2026-11-10T15:00:00.000Z");
        let same = verdict_of(Some(&json!({"verdict": "fail", "model": "gpt-5", "difference": "engine"})), "x");
        assert_eq!(same["checker"]["tier_note"], Value::Null);
        assert_eq!(same["checker"]["engine"], "Codex");
    }

    fn checkpoint(kind: &str, error: Option<&str>) -> Checkpoint {
        Checkpoint {
            id: format!("cp_{kind}"),
            task_id: "t1".into(),
            mission_id: None,
            kind: kind.into(),
            claim_id: None,
            turn_id: None,
            attempt: 1,
            manifest_path: String::new(),
            manifest_sha256: String::new(),
            folder: String::new(),
            files: 3,
            bytes: 10,
            skipped: 0,
            git_head: None,
            error: error.map(String::from),
            created_by: "kwant".into(),
            created_at: Utc::now(),
        }
    }

    #[test]
    fn rollback_needs_a_before_run_checkpoint_and_no_landed_card() {
        assert!(rollback_ok(&[checkpoint("before_run", None)], false));
        assert!(!rollback_ok(&[checkpoint("before_run", None)], true), "a Dev desk landed card never rolls back");
        assert!(!rollback_ok(&[checkpoint("after_run", None), checkpoint("manual", None)], false));
        assert!(!rollback_ok(&[checkpoint("before_run", Some("disk full"))], false), "a failed snapshot can't be restored");
        assert!(!rollback_ok(&[], false));
    }

    #[test]
    fn acceptance_lines_become_criteria_text() {
        assert_eq!(acceptance_lines("- one\n* two\n\n3. three\n10) ten\n  plain  "), ["one", "two", "three", "ten", "plain"]);
        assert!(acceptance_lines("  \n").is_empty());
    }

    fn criterion(id: &str, text: &str, status: &str, evidence: &[&str], by: &str, round: i64) -> contract::Criterion {
        contract::Criterion { id: id.into(), text: text.into(), status: status.into(), evidence: evidence.iter().map(|e| e.to_string()).collect(), by: by.into(), round_added: round, needs: None }
    }

    fn shot(id: &str) -> Evidence {
        Evidence {
            id: id.into(),
            task_id: "t1".into(),
            kind: "screenshot".into(),
            label: "Form at 390px".into(),
            uri: Some("https://example.com/shot.png".into()),
            path: None,
            sha256: None,
            bytes: None,
            excerpt: None,
            captured_by: "k1".into(),
            run_id: None,
            captured_at: Utc::now(),
        }
    }

    fn statuses(rows: &[Value]) -> Vec<(&str, &str)> {
        rows.iter().map(|r| (r["status"].as_str().unwrap(), r["source"].as_str().unwrap())).collect()
    }

    /// M3: "What done looks like" reads the contract and this round's verdict, not "not checked"
    /// for every acceptance line (Pixel's shot: "Pass · high confidence" over "0 of 3 met").
    #[test]
    fn criteria_take_the_verdicts_statuses_and_the_contracts_text() {
        let c = Contract {
            criteria: vec![
                criterion("c1", "Error shows under the field", "met", &["ev1"], "acceptance", 1),
                criterion("c2", "Works at 390px", "met", &[], "owner", 1),
                criterion("c3", "Also the empty input", "not_met", &[], "person", 2),
            ],
            must_not_change: vec!["src/db/".into(), "the login flow".into()],
            ..Default::default()
        };
        let ev = [shot("ev1")];
        // The verdict froze c1 met with evidence, c2 met as a claim, c3 not met; the contract's
        // live statuses have moved on since and must not show through
        let mut live = c.clone();
        live.criteria[2].status = "met".into();
        let verdict = json!({
            "verdict": "fail",
            "criteria_status": [{"id": "c1", "status": "met", "claim": false}, {"id": "c2", "status": "met", "claim": true}, {"id": "c3", "status": "not_met", "claim": false}],
            "scope_status": [{"entry": "src/db/", "status": "met"}, {"entry": "the login flow", "status": "not_checked"}],
        });
        let rows = criteria_of(Some(&live), "- ignored", Some(&verdict), &ev);
        assert_eq!(
            statuses(&rows),
            [("met", "task"), ("claim_only", "task"), ("not_met", "person_note"), ("met", "must_not_change"), ("not_checked", "must_not_change")]
        );
        assert_eq!(rows[0], json!({"index": 1, "text": "Error shows under the field", "status": "met", "source": "task", "evidence": {"kind": "screenshot", "ref": "https://example.com/shot.png", "label": "Form at 390px"}, "note": null, "round_added": 1}));
        assert_eq!((rows[1]["evidence"].clone(), rows[2]["round_added"].clone()), (Value::Null, json!(2)));
        assert_eq!((rows[3]["text"].as_str(), rows[4]["index"].as_i64()), (Some("src/db/"), Some(5)));

        // No verdict: the contract's live status; a met with no evidence on the task is a claim
        let rows = criteria_of(Some(&c), "", None, &ev);
        assert_eq!(statuses(&rows)[..3], [("met", "task"), ("claim_only", "task"), ("not_met", "person_note")]);
        assert_eq!((rows[3]["status"].as_str(), rows[4]["status"].as_str()), (Some("not_checked"), Some("not_checked")));
        // ev1 isn't on the task: c1 is a claim too
        assert_eq!(criteria_of(Some(&c), "", None, &[])[0]["status"], "claim_only");

        // A verdict that froze no criteria (stored before §9.4) falls back to the live statuses;
        // a criterion the verdict didn't judge is not checked
        let old = json!({"verdict": "pass", "criteria_status": []});
        assert_eq!(criteria_of(Some(&c), "", Some(&old), &ev)[0]["status"], "met");
        let partial = json!({"verdict": "pass", "criteria_status": [{"id": "c1", "status": "met", "claim": false}]});
        assert_eq!(statuses(&criteria_of(Some(&c), "", Some(&partial), &ev))[..3], [("met", "task"), ("not_checked", "task"), ("not_checked", "person_note")]);

        // evidence-must-match: a criterion that needs check_output isn't met by a screenshot
        let mut needs = c.clone();
        needs.criteria[0].needs = Some("check_output".into());
        assert_eq!(criteria_of(Some(&needs), "", None, &ev)[0]["status"], "claim_only");
        needs.criteria[0].needs = Some("screenshot".into());
        assert_eq!(criteria_of(Some(&needs), "", None, &ev)[0]["status"], "met");

        // No contract: the acceptance lines, all not checked
        let rows = criteria_of(None, "- one\n- two", Some(&verdict), &ev);
        assert_eq!(rows, [
            json!({"index": 1, "text": "one", "status": "not_checked", "source": "task", "evidence": null, "note": null, "round_added": 1}),
            json!({"index": 2, "text": "two", "status": "not_checked", "source": "task", "evidence": null, "note": null, "round_added": 1}),
        ]);
    }

    #[test]
    fn pr_links_parse() {
        assert_eq!(pr_of_url("https://github.com/oleks/kwant/pull/502"), Some(("oleks/kwant".into(), 502)));
        assert_eq!(pr_of_url("https://github.com/oleks/kwant/pull/502/files"), Some(("oleks/kwant".into(), 502)));
        assert_eq!(pr_of_url("https://gitlab.com/a/b/-/merge_requests/7"), Some(("a/b".into(), 7)));
        assert_eq!(pr_of_url("https://github.com/oleks/kwant/issues/5"), None);
        assert_eq!(pr_of_url("http://github.com/oleks/kwant/pull/5"), None);
    }

    #[test]
    fn held_actions_name_their_gate_and_hide_secrets() {
        let card = OpenCard {
            kind: "approval".into(),
            id: "ap1".into(),
            text: "Bash".into(),
            context: None,
            channel_id: None,
            direct_kwant_id: None,
            thread_id: Some("th1".into()),
            thread_kwant_id: None,
        };
        let p = r#"{"tool":"Bash","prod_floor":"merge","arguments":{"command":"gh pr merge 512","api_token":"sk-ant-api03-abcdefghijklmnop1234"}}"#;
        let h = held_json(&card, Some(p));
        assert_eq!(h["gate"], "merge");
        assert_eq!(h["status"], "pending");
        let shown = h.to_string();
        assert!(!shown.contains("sk-ant"), "{shown}");
        assert!(h["args_display"].as_str().unwrap().starts_with("Bash {"));
        let pay = held_json(&card, Some(r#"{"payment_reason":"checkout","arguments":{}}"#));
        assert_eq!(pay["gate"], "payment");
        assert_eq!(held_json(&card, Some(r#"{"arguments":{"to":"x"}}"#))["gate"], "approval");
    }

    #[test]
    fn a_watch_item_waits_on_you_keyed_like_the_away_items() {
        let at = "2026-11-11T06:27:00Z";
        let v = watch_item(json!({"kind": "watch", "id": "wc-1", "kwant_name": "Rigel", "timestamp": at}), None);
        let ms = DateTime::parse_from_rfc3339(at).unwrap().timestamp_millis();
        assert_eq!(v["group"], "waiting_on_you");
        assert_eq!(v["sort_key"], sort_key(Group::WaitingOnYou, None, ms, true, "Rigel", "wc-1"));
        assert_eq!(v["sort_key"][0], json!(1));
    }
}
