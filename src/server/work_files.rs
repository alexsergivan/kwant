//! Clears the chats' temp folders ([`crate::drivers::work_files`]) some hours after each chat's
//! last turn. The same rule covers what a kwant that was killed left behind.

use super::AppState;
use crate::drivers::work_files;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

/// The first sweep waits until the turns a restart cut off run again.
const FIRST_SWEEP: Duration = Duration::from_secs(5 * 60);
const SWEEP_EVERY: Duration = Duration::from_secs(15 * 60);

/// How long after it ended a hand-off's folder waits for a lead that still has work: the longest
/// usage limits reset weekly.
const HANDED_IN: chrono::Duration = chrono::Duration::days(7);

/// One sweep of `root` as of `now`. A chat with a turn that runs, waits in line or is about to
/// come, or with open work ([`crate::db::Database::chats_with_open_work`]), keeps its folder. When
/// that can't be read, nothing is removed.
pub async fn sweep(state: &AppState, root: PathBuf, now: SystemTime) -> usize {
    let open = match state.db.chats_with_open_work(chrono::Utc::now() - HANDED_IN).await {
        Ok(open) => open,
        Err(e) => {
            tracing::warn!(error = %e, "couldn't tell which chats still have work; their temp folders stay");
            return 0;
        }
    };
    let turns = state.turns.clone();
    let removed = tokio::task::spawn_blocking(move || work_files::sweep(&root, now, |chat| open.contains(chat) || turns.on_its_way(chat)))
        .await
        .unwrap_or(0);
    if removed > 0 {
        tracing::info!(removed, "cleared the temp folders of chats at rest");
    }
    removed
}

/// Runs [`sweep`] every [`SWEEP_EVERY`] until shutdown.
pub fn spawn(state: AppState, shutdown: tokio_util::sync::CancellationToken) {
    tokio::spawn(async move {
        let mut wait = FIRST_SWEEP;
        loop {
            tokio::select! {
                _ = shutdown.cancelled() => return,
                _ = tokio::time::sleep(wait) => {}
            }
            sweep(&state, work_files::root(), SystemTime::now()).await;
            wait = SWEEP_EVERY;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::broker::PermissionBroker;
    use crate::config::Config;
    use crate::db::parked::NewParkedTurn;
    use crate::db::Database;
    use crate::drivers::work_files::WorkFolder;
    use crate::router::LayaRouter;
    use crate::tools::ToolRunner;

    /// Everything that goes on by itself or when the person answers keeps its chat's folder, and
    /// what a waiting lead was handed keeps its own; what only lies there done or stuck doesn't.
    #[tokio::test]
    async fn only_a_chat_with_no_work_left_loses_its_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let config = Config { data_dir: tmp.path().to_path_buf(), ..Config::default() };
        let state = AppState::new(config.clone(), db, ToolRunner::new(tmp.path().join("workspace")), PermissionBroker::new(), LayaRouter::new(config.laya_url.clone()));
        let now = chrono::Utc::now();
        let parked = |thread: &str| NewParkedTurn {
            kwant_id: "k".into(),
            channel_id: None,
            direct_kwant_id: None,
            thread_id: Some(thread.into()),
            delegation_id: None,
            depth: 0,
            prompt: "hi".into(),
            retry_at: now + chrono::Duration::hours(30),
            reason: "usage_limit",
        };
        state.db.park_turn(&parked("parked")).await.unwrap().unwrap();
        let done = state.db.park_turn(&parked("retried")).await.unwrap().unwrap();
        state.db.set_parked_status(&done.id, "done").await.unwrap();
        for stmt in [
            "INSERT INTO running_turns (turn_id, kwant_id, kwant_name, thread_id, started_at) VALUES ('t', 'k', 'K', 'cut-off', '2026-12-29 10:00:00')",
            "INSERT INTO running_turns (turn_id, kwant_id, kwant_name, started_at) VALUES ('u', 'direct', 'K', '2026-12-29 10:00:00')",
            "INSERT INTO questions (id, kwant_id, thread_id, question, choices, status, created_at) VALUES ('q', 'k', 'asked', '?', '[]', 'open', '2026-12-29 10:00:00')",
            "INSERT INTO questions (id, kwant_id, thread_id, question, choices, status, created_at) VALUES ('r', 'k', 'answered', '?', '[]', 'answered', '2026-12-29 10:00:00')",
            "INSERT INTO approvals (id, turn_id, kwant_id, tool_name, parameters, status, resume) VALUES ('a', 't', 'k', 'Bash', '{}', 'waiting', '{\"channel_id\":\"card\"}')",
            "INSERT INTO delegations (id, thread_id, lead_kwant_id, specialist_kwant_id, origin_thread_id, task, title, status, created_at) \
             VALUES ('d', 'hand-off', 'k', 's', 'lead', 'x', 'x', 'running', '2026-12-29 10:00:00')",
            "INSERT INTO delegations (id, thread_id, lead_kwant_id, specialist_kwant_id, origin_thread_id, task, title, status, created_at, ended_at) \
             VALUES ('f', 'for-parked', 'k', 's', 'parked', 'x', 'x', 'completed', '2026-01-01', strftime('%Y-%m-%dT%H:%M:%S+00:00', 'now', '-6 days'))",
            "INSERT INTO delegations (id, thread_id, lead_kwant_id, specialist_kwant_id, origin_thread_id, task, title, status, created_at, ended_at) \
             VALUES ('g', 'its-helper', 's', 'u', 'for-parked', 'x', 'x', 'completed', '2026-01-01', strftime('%Y-%m-%dT%H:%M:%S+00:00', 'now', '-6 days'))",
            "INSERT INTO delegations (id, thread_id, lead_kwant_id, specialist_kwant_id, origin_thread_id, task, title, status, created_at, ended_at) \
             VALUES ('h', 'long-ago', 'k', 's', 'parked', 'x', 'x', 'completed', '2026-01-01', strftime('%Y-%m-%dT%H:%M:%S+00:00', 'now', '-8 days'))",
            "INSERT INTO mcp_suggestions (id, space_id, kwant_id, channel_id, registry_name, registry_version, title, description, reason, plan, status, created_at) \
             VALUES ('s', 'default', 'k', 'app', 'x', '1', 'x', 'x', 'x', '{}', 'pending', '2026-01-01')",
            "INSERT INTO missions (id, space_id, title, status, lead_kwant_id, channel_id, budget_tokens, created_by, created_at, updated_at) \
             VALUES ('m', 'default', 'x', 'active', 'k', 'mission', 1, 'person', '2026-01-01', '2026-01-01')",
            "INSERT INTO tasks (id, space_id, mission_id, title, state, budget_tokens, source_kind, created_by, created_at, updated_at) \
             VALUES ('due', 'default', 'm', 'x', 'ready', 1, 'mission', 'person', '2026-01-01', '2026-01-01')",
            "INSERT INTO tasks (id, space_id, title, state, budget_tokens, source_kind, thread_id, created_by, created_at, updated_at) \
             VALUES ('checked', 'default', 'x', 'review', 1, 'chat', 'check-waits', 'person', '2026-01-01', '2026-01-01')",
            "INSERT INTO outcome_checks (id, task_id, kind, spec, status, requested_by, created_at) VALUES ('c', 'checked', 'http', '{}', 'waiting', 'person', '2026-01-01')",
            "INSERT INTO tasks (id, space_id, title, state, budget_tokens, source_kind, thread_id, created_by, created_at, updated_at) \
             VALUES ('again', 'default', 'x', 'failed', 1, 'chat', 'tries-again', 'person', '2026-01-01', '2026-01-01')",
            "INSERT INTO task_failures (id, task_id, attempt, source, class, summary, created_at) VALUES ('f', 'again', 1, 'turn', 'transient', 'x', '2026-01-01')",
            "INSERT INTO autofix_attempts (id, task_id, failure_id, strategy, idempotency_key, status, reason, created_at) \
             VALUES ('a', 'again', 'f', 'wait_and_retry', 'x', 'scheduled', 'x', '2026-01-01')",
            "INSERT INTO tasks (id, space_id, title, state, budget_tokens, source_kind, thread_id, created_by, created_at, updated_at) \
             VALUES ('lies', 'default', 'x', 'review', 1, 'chat', 'for-review', 'person', '2026-01-01', '2026-01-01')",
            "INSERT INTO tasks (id, space_id, title, state, budget_tokens, source_kind, thread_id, created_by, created_at, updated_at) \
             VALUES ('tried', 'default', 'x', 'review', 1, 'chat', 'tried-again', 'person', '2026-01-01', '2026-01-01')",
            "INSERT INTO task_failures (id, task_id, attempt, source, class, summary, created_at) VALUES ('i', 'tried', 1, 'turn', 'transient', 'x', '2026-01-01')",
            "INSERT INTO autofix_attempts (id, task_id, failure_id, strategy, idempotency_key, status, reason, created_at) \
             VALUES ('b', 'tried', 'i', 'wait_and_retry', 'y', 'running', 'x', '2026-01-01')",
            "INSERT INTO delegations (id, thread_id, lead_kwant_id, specialist_kwant_id, origin_thread_id, task, title, status, created_at) \
             VALUES ('e', 'handed-in', 'k', 's', 'lead-2', 'x', 'x', 'completed', '2026-12-29 10:00:00')",
        ] {
            sqlx::query(stmt).execute(state.db.pool_for_tests()).await.unwrap_or_else(|e| panic!("{stmt}: {e}"));
        }
        let in_line = state.turns.start_job(["in-line"]);
        let root = tmp.path().join("kwnt-work-1a2b3c4d");
        let busy = ["parked", "cut-off", "direct", "asked", "card", "hand-off", "lead", "for-parked", "its-helper", "app", "mission", "check-waits", "tries-again", "in-line"];
        let rest = ["retried", "answered", "handed-in", "lead-2", "long-ago", "for-review", "tried-again", "quiet"];
        let folder = |chat: &str| WorkFolder::take(&root, chat).unwrap().path().to_path_buf();
        let (busy, rest) = (busy.map(folder), rest.map(folder));
        let later = SystemTime::now() + Duration::from_secs(48 * 3600);
        assert_eq!(sweep(&state, root.clone(), later).await, rest.len());
        assert!(busy.iter().all(|f| f.is_dir()), "{busy:?}");
        assert!(rest.iter().all(|f| !f.exists()), "{rest:?}");
        drop(in_line);
        assert_eq!(sweep(&state, root.clone(), later).await, 1, "the job is over");
        // When the open work can't be read, everything stays
        sqlx::query("ALTER TABLE questions RENAME TO gone").execute(state.db.pool_for_tests()).await.unwrap();
        folder("quiet");
        assert_eq!(sweep(&state, root, later).await, 0);
    }
}
