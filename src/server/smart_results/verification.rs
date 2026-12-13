//! `verification`: a mission task's own outcome checks, attached to its "Verified: ..." / "Failed:
//! ..." report line (`crate::server::missions::task_chat_line`). Every row, label and count comes
//! from the stored checks, never from the reply's text, so the block is `kwant_data` provenance
//! and needs no reply-containment check. It is a snapshot taken when the report is posted; each
//! check carries the time it finished.

use sqlx::SqliteConnection;

use crate::db::missions::OutcomeCheck;
use crate::db::models::MessageExtra;
use crate::server::missions::autofix::{redact, redact_value};

use super::{Block, Check, Provenance, Source, Verification, VerificationTarget};

const MAX_CHECKS: usize = 20;
const MAX_TEXT: usize = 300;
const MAX_LABEL: usize = 120;

/// The verification block for a message whose `meta` is a task report
/// (`{"kind": "mission", "task_id": ...}`) and whose task has at least one outcome check (the
/// newest 20 are listed, the summary counts them all); `None` for every other message (including a
/// plain mission-chat line). A database error just means no block.
pub async fn candidate(conn: &mut SqliteConnection, extra: &MessageExtra) -> Option<Block> {
    let meta = extra.meta.as_ref()?;
    if meta.get("kind").and_then(|v| v.as_str()) != Some("mission") {
        return None;
    }
    let task_id = meta.get("task_id").and_then(|v| v.as_str())?;
    let title: String = match sqlx::query_scalar("SELECT title FROM tasks WHERE id = ?").bind(task_id).fetch_optional(&mut *conn).await {
        Ok(Some(t)) => t,
        Ok(None) => return None,
        Err(e) => {
            tracing::warn!("smart results: couldn't read task {task_id} for its verification: {e}");
            return None;
        }
    };
    let rows = match sqlx::query_as::<_, OutcomeCheck>("SELECT * FROM outcome_checks WHERE task_id = ? ORDER BY created_at, rowid")
        .bind(task_id)
        .fetch_all(&mut *conn)
        .await
    {
        Ok(rows) => rows,
        Err(e) => {
            tracing::warn!("smart results: couldn't read the checks of task {task_id}: {e}");
            return None;
        }
    };
    from_rows(task_id, &title, &rows)
}

/// The block for `rows` (oldest first), or `None` when there are none. `passed` and the total count
/// every row, so "N of M" stays true; `checks` lists only the newest `MAX_CHECKS` (the contract's
/// cap), oldest first, and the summary says so when some were left out.
pub(super) fn from_rows(task_id: &str, title: &str, rows: &[OutcomeCheck]) -> Option<Block> {
    if rows.is_empty() {
        return None;
    }
    let passed = rows.iter().filter(|c| status(&c.status) == "passed").count();
    let shown = &rows[rows.len().saturating_sub(MAX_CHECKS)..];
    let checks: Vec<Check> = shown
        .iter()
        .map(|c| Check {
            id: c.id.clone(),
            label: label(c),
            kind: c.kind.clone(),
            status: status(&c.status).into(),
            excerpt: c.output_excerpt.as_deref().map(|e| safe(&redact(e), MAX_TEXT)).filter(|e| !e.trim().is_empty()),
            checked_at: c.finished_at.map(|t| t.to_rfc3339()),
        })
        .collect();
    let mut summary = format!("{passed} of {} checks passed", rows.len());
    if shown.len() < rows.len() {
        summary.push_str(&format!(" (newest {} shown)", shown.len()));
    }
    Some(Block::Verification(Verification {
        id: "b0".into(),
        title: None,
        source: Source::slot(),
        provenance: Provenance::kwant_data(format!("task:{task_id}")),
        target: VerificationTarget { kind: "task".into(), id: task_id.into(), title: safe(title, MAX_TEXT) },
        summary,
        checks,
    }))
}

/// A check's stored status in the contract's four words: anything that hasn't finished (waiting
/// for approval, queued, running) is `pending`, and is never counted as passed.
fn status(stored: &str) -> &'static str {
    match stored {
        "passed" => "passed",
        "failed" => "failed",
        "error" => "error",
        _ => "pending",
    }
}

/// "command cargo test", "http https://...", "file_exists path": the check's kind and its main
/// field, redacted.
fn label(c: &OutcomeCheck) -> String {
    let spec = redact_value(&c.spec_value());
    let main = ["command", "url", "path"].iter().find_map(|k| spec.get(k).and_then(|v| v.as_str())).unwrap_or("");
    safe(format!("{} {}", c.kind, main).trim(), MAX_LABEL)
}

/// `text` cut to `max` characters (with an ellipsis), angle brackets turned into look-alike quote
/// marks so a hostile excerpt can never read as markup, and control characters dropped.
pub(super) fn safe(text: &str, max: usize) -> String {
    let cleaned: String = text
        .chars()
        .map(|c| match c {
            '<' => '\u{2039}',
            '>' => '\u{203a}',
            c if c.is_control() && c != '\n' => ' ',
            c => c,
        })
        .collect();
    if cleaned.chars().count() <= max {
        return cleaned;
    }
    let mut out: String = cleaned.chars().take(max.saturating_sub(1)).collect();
    out.push('\u{2026}');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    fn check(n: usize, status: &str) -> OutcomeCheck {
        OutcomeCheck {
            id: format!("c{n}"),
            task_id: "t1".into(),
            kind: "command".into(),
            spec: "{}".into(),
            required: true,
            approved: true,
            status: status.into(),
            output_excerpt: None,
            checked_by: Some("kwant".into()),
            requested_by: "person".into(),
            approved_by: Some("person".into()),
            evidence_id: None,
            created_at: Utc::now(),
            started_at: None,
            finished_at: Some(Utc::now()),
            waiting_since: None,
            next_run_at: None,
            wait_until: None,
            runs: 0,
            wait_round: 0,
            timed_out_at: None,
        }
    }

    /// Rows numbered from 1, oldest first: `passed` passed ones, then `failed` failed ones.
    fn rows(passed: usize, failed: usize) -> Vec<OutcomeCheck> {
        (1..=passed + failed).map(|n| check(n, if n <= passed { "passed" } else { "failed" })).collect()
    }

    fn verification(block: Option<Block>) -> Verification {
        match block.expect("a task with checks carries its proof") {
            Block::Verification(v) => v,
            _ => panic!("expected a Verification block"),
        }
    }

    #[test]
    fn a_task_with_more_than_20_checks_still_shows_its_proof() {
        let rows = rows(15, 6);
        assert_eq!(rows.len(), 21);
        let v = verification(from_rows("t1", "Ship it", &rows));
        assert_eq!(v.summary, "15 of 21 checks passed (newest 20 shown)", "the summary counts every check");
        assert_eq!(v.checks.len(), MAX_CHECKS, "the list stays within the contract's 20");
        assert_eq!(v.checks[0].id, "c2", "only the oldest check is left out");
        assert_eq!(v.checks[19].id, "c21", "the newest check is listed last");
        assert_eq!(v.checks.iter().filter(|c| c.status == "failed").count(), 6);
    }

    #[test]
    fn a_task_with_up_to_20_checks_is_unchanged() {
        let v = verification(from_rows("t1", "Ship it", &rows(2, 1)));
        assert_eq!(v.summary, "2 of 3 checks passed");
        assert_eq!(v.checks.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["c1", "c2", "c3"]);
        let v = verification(from_rows("t1", "Ship it", &rows(20, 0)));
        assert_eq!(v.summary, "20 of 20 checks passed");
        assert_eq!(v.checks.len(), 20);
    }

    #[test]
    fn a_task_with_no_checks_has_no_block() {
        assert!(from_rows("t1", "Ship it", &[]).is_none());
    }
}
